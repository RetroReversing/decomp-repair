//! Guards that set a result to 1 one inside the other and share a tail, `v = 1; if (!(A & m)) { v = 1; if (!(B & m)) {
//! w = C & m; goto tail; } } return v; .. tail: v = 1; if (w == 0) { return 0; } return v;`, as the test they were:
//! `if ((A & m) || (B & m) || (C & m)) { return 1; } return 0;`.
//!
//! m2c writes the blocks as the compiler left them: cross-jumping had merged the ends of several arms into one, and each
//! operand's address in a temporary. The compiler merges them again from the plain form; from the gotos it builds other
//! blocks, and no arm rewritten alone brings the score down. So every shared tail that returns is first copied to its
//! gotos, then each list that returns 1 or 0 on every path is read as a decision and, when it is a chain, written as one
//! `||`. A guard round the rest of a body, `if (!(c)) { ..long.. } return 1;`, becomes the early return.
//!
//! The second child also reads a global array used only as `G[0] + i` under a pointer cast as the pointer it holds:
//! `extern u8 *G; .. G[i]`, with the addresses the arms share put back in each and the masks after the loads.
//!
//! Case: KMC GCC 2.7.2 -O2, a 200-instruction N64 grid test of eight arms: 10730 -> 0; without the pointer 2755.
//!
//! Not a JSON rule: it follows gotos into another arm, copies what is there, and evaluates each arm's paths.
use super::c_tree::{bin, bodies_mut, each, each_expr, id, map_body, map_kids, read, rewritten, walk, Ty, Unit, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "shared_tail_or_chain";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Env = BTreeMap<String, E>;
/// Statements a copied tail may have, and copies in all.
const TAIL: usize = 12;
const COPIES: usize = 40;

fn returns(list: &[S]) -> bool {
    match list.last() {
        Some(S::Return(_)) => true,
        Some(S::If(_, a, b)) => returns(a) && returns(b),
        Some(S::Block(b)) => returns(b),
        _ => false,
    }
}

fn size(list: &[S]) -> usize {
    let mut n = 0;
    each(list, &mut |_| n += 1);
    n
}

/// What runs from each label on until a return, `after` being what follows the list.
fn tails(list: &[S], after: &[S], out: &mut BTreeMap<String, Vec<S>>) {
    for (k, s) in list.iter().enumerate() {
        let rest = || {
            let mut rest: Vec<S> = vec![];
            for s in list[k + 1..].iter().chain(after) {
                if !matches!(s, S::Label(_)) {
                    rest.push(s.clone());
                }
                if returns(&rest) {
                    break;
                }
            }
            rest
        };
        match s {
            S::Label(l) => {
                let rest = rest();
                if returns(&rest) && size(&rest) <= TAIL {
                    out.insert(l.clone(), rest);
                }
            }
            S::If(_, a, b) => {
                tails(a, &rest(), out);
                tails(b, &rest(), out);
            }
            S::Block(b) => tails(b, &rest(), out),
            _ => {}
        }
    }
}

/// Every goto to a tail that returns replaced by the tail; how many there were.
fn copied(list: &mut Vec<S>, tails: &BTreeMap<String, Vec<S>>) -> usize {
    let mut n = 0;
    let mut k = 0;
    while k < list.len() {
        if let S::Goto(l) = &list[k] {
            if let Some(tail) = tails.get(l) {
                let tail = tail.clone();
                let len = tail.len();
                list.splice(k..=k, tail);
                k += len;
                n += 1;
                continue;
            }
        }
        for b in bodies_mut(&mut list[k]) {
            n += copied(b, tails);
        }
        k += 1;
    }
    n
}

fn drop_labels(list: &mut Vec<S>, used: &[String]) {
    list.retain(|s| !matches!(s, S::Label(l) if !used.contains(l)));
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            drop_labels(b, used);
        }
    }
}

/// What a list that returns on every path decides.
enum Decision {
    Value(i64),
    Test(E, Box<Decision>, Box<Decision>),
}

fn held(e: &E, env: &Env) -> E {
    match e {
        E::Id(n) => env.get(n).cloned().unwrap_or_else(|| e.clone()),
        e => map_kids(e.clone(), &mut |k| held(&k, env)),
    }
}

fn decided(list: &[S], env: &mut Env, locals: &BTreeMap<String, Ty>, left: &mut usize) -> Option<Decision> {
    *left = left.checked_sub(1)?;
    let (s, rest) = list.split_first()?;
    match s {
        S::Expr(E::Asg("=", a, v)) => {
            let E::Id(n) = &**a else { return None };
            // a narrow local would cut its value
            let whole = locals.get(n).is_some_and(|t| t.ptr > 0 || matches!(t.base.as_str(), "s32" | "u32" | "int"));
            if !whole || !pure(v) {
                return None;
            }
            env.insert(n.clone(), held(v, env));
            decided(rest, env, locals, left)
        }
        S::Return(Some(v)) => match held(v, env) {
            E::Num(v, _) => Some(Decision::Value(v)),
            _ => None,
        },
        S::If(c, a, b) => {
            if !pure(c) {
                return None;
            }
            let arm = |arm: &[S], left: &mut usize| {
                let all: Vec<S> = arm.iter().chain(rest).cloned().collect();
                decided(&all, &mut env.clone(), locals, left)
            };
            let (yes, no) = (arm(a, left)?, arm(b, left)?);
            let mut c = held(c, env);
            // `x == 0` and `!x` are the test the other way round
            let mut turned = false;
            loop {
                c = match c {
                    E::Un("!", x) => *x,
                    E::Bin("==", x, z) if matches!(*z, E::Num(0, _)) => *x,
                    c => {
                        break if turned { Some(Decision::Test(c, Box::new(no), Box::new(yes))) } else { Some(Decision::Test(c, Box::new(yes), Box::new(no))) };
                    }
                };
                turned = !turned;
            }
        }
        S::Label(_) => decided(rest, env, locals, left),
        _ => None,
    }
}

/// The operands of a decision that is 1 as soon as one of them holds, else 0.
fn chain(d: &Decision) -> Option<Vec<E>> {
    match d {
        Decision::Value(0) => Some(vec![]),
        Decision::Test(c, yes, no) if matches!(**yes, Decision::Value(1)) => {
            let mut out = vec![c.clone()];
            out.extend(chain(no)?);
            Some(out)
        }
        _ => None,
    }
}

fn number(v: i64) -> E {
    E::Num(v, v.to_string())
}

fn chained(list: &mut Vec<S>, locals: &BTreeMap<String, Ty>, n: &mut usize) {
    if returns(list) {
        for k in 0..list.len() {
            let tests = decided(&list[k..], &mut Env::new(), locals, &mut 200).as_ref().and_then(chain);
            if let Some(tests) = tests.filter(|t| t.len() > 1) {
                let mut tests = tests.into_iter();
                let first = tests.next().unwrap_or_else(|| number(0));
                let all = tests.fold(first, |a, b| bin("||", a, b));
                list.truncate(k);
                list.push(S::If(all, vec![S::Return(Some(number(1)))], vec![]));
                list.push(S::Return(Some(number(0))));
                *n += 1;
                break;
            }
        }
    }
    for s in list {
        for b in bodies_mut(s) {
            chained(b, locals, n);
        }
    }
}

/// `if (!(c)) { long } short`, both returning, as `if (c) { short } long`; arms of one length too.
fn early(list: &mut Vec<S>) {
    for k in 0..list.len() {
        let rest = &list[k + 1..];
        if let S::If(E::Un("!", c), body, other) = &list[k] {
            if other.is_empty() && returns(body) && returns(rest) && size(rest) <= size(body) {
                let flipped = S::If((**c).clone(), rest.to_vec(), vec![]);
                let body = body.clone();
                list.truncate(k);
                list.push(flipped);
                list.extend(body);
                break;
            }
        }
    }
    // the body that came out may start with another
    let again = list.iter().enumerate().any(|(k, s)| {
        matches!(s, S::If(E::Un("!", _), b, o) if o.is_empty() && returns(b) && returns(&list[k + 1..]) && size(&list[k + 1..]) <= size(b))
    });
    if again {
        early(list);
    }
    for s in list {
        for b in bodies_mut(s) {
            early(b);
        }
    }
}

/// Locals nothing reads any more, dropped with what sets them.
fn unread(body: &mut Vec<S>) {
    loop {
        let mut reads: BTreeMap<String, i64> = BTreeMap::new();
        each_expr(body, &mut |e| match e {
            E::Id(n) => *reads.entry(n.clone()).or_default() += 1,
            E::Asg("=", a, _) => {
                if let E::Id(n) = &**a {
                    *reads.entry(n.clone()).or_default() -= 1;
                }
            }
            _ => {}
        });
        let mut gone: Vec<String> = vec![];
        each(body, &mut |s| if let S::Decl(v) = s {
            gone.extend(v.iter().filter(|v| v.init.is_none() && reads.get(&v.name).copied().unwrap_or(0) == 0).map(|v| v.name.clone()));
        });
        let mut tied = vec![];
        each(body, &mut |s| if let S::Expr(E::Asg("=", a, v)) = s {
            if let E::Id(n) = &**a {
                if !pure(v) {
                    tied.push(n.clone());
                }
            }
        });
        gone.retain(|n| !tied.contains(n));
        if gone.is_empty() {
            return;
        }
        fn drop(list: &mut Vec<S>, gone: &[String]) {
            list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if gone.contains(n))));
            for s in list.iter_mut() {
                if let S::Decl(v) = s {
                    v.retain(|v| !gone.contains(&v.name));
                }
                for b in bodies_mut(s) {
                    drop(b, gone);
                }
            }
            list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
        }
        drop(body, &gone);
    }
}

/// `G[0] + i + k` as `(G, i + k)`, for a global array of words.
fn held_pointer(e: &E, unit: &Unit) -> Option<(String, Option<E>, i64)> {
    match e {
        E::Cast(t, a) if t.ptr > 0 && matches!(t.base.as_str(), "u8" | "s8" | "char" | "void") => held_pointer(a, unit),
        E::Index(g, z) => match (&**g, &**z) {
            (E::Id(g), E::Num(0, _)) if unit.globals.get(g).is_some_and(|t| t.dims.len() == 1 && t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32")) => {
                Some((g.clone(), None, 0))
            }
            _ => None,
        },
        E::Bin("+", a, b) => {
            let ((g, i, k), other) = match (held_pointer(a, unit), held_pointer(b, unit)) {
                (Some(x), None) => (x, b),
                (None, Some(x)) => (x, a),
                _ => return None,
            };
            Some(match &**other {
                E::Num(v, _) => (g, i, k + v),
                other => (g, Some(i.map_or(other.clone(), |i| bin("+", i, other.clone()))), k),
            })
        }
        _ => None,
    }
}

/// Locals set once to an address in a held pointer's bytes, or to a narrow parameter cut to its own width, put back where
/// they are read; `v = 1; return v;` as `return 1;`.
fn put_back(body: &mut Vec<S>, unit: &Unit, params: &[Var]) {
    fn uncut(e: E, params: &[Var]) -> E {
        match map_kids(e, &mut |k| uncut(k, params)) {
            E::Bin("&", a, m) if matches!((&*a, &*m), (E::Id(p), E::Num(m, _)) if params.iter().any(|v| v.name == *p && v.ty.ptr == 0
                && matches!((v.ty.base.as_str(), *m), ("u16", 0xFFFF) | ("u8", 0xFF)))) => *a,
            e => e,
        }
    }
    map_body(body, &mut |e| uncut(e, params));
    // one at a time: a value may hold another of them
    while one_back(body, unit, params) {
        unread(body);
    }
    literal(body);
    unread(body);
}

fn one_back(body: &mut Vec<S>, unit: &Unit, params: &[Var]) -> bool {
    let mut sets: BTreeMap<String, Vec<Option<E>>> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().push((*op == "=").then(|| (**v).clone()));
            }
        }
        E::Post(_, a) | E::Un("&" | "++" | "--", a) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().push(None);
            }
        }
        _ => {}
    });
    let fixed = |n: &str| !sets.contains_key(n) || matches!(&sets[n][..], [Some(_)]);
    let mut declared: Vec<String> = vec![];
    each(body, &mut |s| if let S::Decl(v) = s {
        declared.extend(v.iter().filter(|v| v.init.is_none()).map(|v| v.name.clone()));
    });
    for (n, values) in &sets {
        let [Some(value)] = &values[..] else { continue };
        let mut still = pure(value) && declared.contains(n);
        walk(value, &mut |e| if let E::Id(m) = e { still &= fixed(m) && m != n });
        let plain = matches!(value, E::Id(p) if params.iter().any(|v| v.name == *p));
        if still && (plain || held_pointer(value, unit).is_some()) {
            let value = value.clone();
            map_body(body, &mut |e| match e {
                // its own statement is dropped as unread
                E::Asg("=", a, v) if *a == id(n) => E::Asg("=", a, v),
                e => super::c_tree::subst(e, n, &value),
            });
            return true;
        }
    }
    false
}

fn literal(list: &mut Vec<S>) {
    let mut k = 0;
    while k + 1 < list.len() {
        let value = match (&list[k], &list[k + 1]) {
            (S::Expr(E::Asg("=", a, v)), S::Return(Some(r))) if a.as_ref() == r && matches!(**a, E::Id(_)) && matches!(**v, E::Num(..)) => Some((**v).clone()),
            _ => None,
        };
        if let Some(v) = value {
            list.splice(k..=k + 1, [S::Return(Some(v))]);
        }
        k += 1;
    }
    for s in list {
        for b in bodies_mut(s) {
            literal(b);
        }
    }
}

/// The bytes read through a held pointer as its subscripts, and the names of those pointers.
fn subscripted(e: E, unit: &Unit, names: &mut Vec<String>) -> E {
    if let E::Un("*", p) = &e {
        if let E::Cast(t, a) = &**p {
            if t.ptr == 1 && t.base == "u8" {
                if let Some((g, i, k)) = held_pointer(a, unit) {
                    names.push(g.clone());
                    let at = match (i, k) {
                        (None, k) => number(k),
                        (Some(i), 0) => i,
                        (Some(i), k) if k < 0 => bin("-", i, number(-k)),
                        (Some(i), k) => bin("+", i, number(k)),
                    };
                    return E::Index(Box::new(id(&g)), Box::new(at));
                }
            }
        }
    }
    map_kids(e, &mut |k| subscripted(k, unit, names))
}

/// `m & G[i]` as `G[i] & m` where the function's other tests of `m` are written that way.
fn loads_first(body: &mut Vec<S>) {
    let mut first: Vec<String> = vec![];
    each_expr(body, &mut |e| if let E::Bin("&", a, m) = e {
        if let (E::Index(..), E::Id(m)) = (&**a, &**m) {
            first.push(m.clone());
        }
    });
    fn turned(e: E, first: &[String]) -> E {
        match map_kids(e, &mut |k| turned(k, first)) {
            E::Bin("&", m, a) if matches!(*a, E::Index(..)) && matches!(&*m, E::Id(n) if first.contains(n)) => E::Bin("&", a, m),
            e => e,
        }
    }
    map_body(body, &mut |e| turned(e, &first));
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = vec![];
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    let mut locals: BTreeMap<String, Ty> = vars.iter().map(|v| (v.name.clone(), v.ty.clone())).collect();
    if raw || locals.len() != vars.len() {
        return vec![];
    }
    each_expr(&func.body, &mut |e| if let E::Un("&", a) = e {
        if let E::Id(n) = &**a {
            locals.remove(n);
        }
    });
    let mut body = func.body.clone();
    let mut copies = 0;
    for _ in 0..6 {
        let mut found = BTreeMap::new();
        tails(&body, &[], &mut found);
        // a tail that jumps to itself would never end
        found.retain(|l, t| {
            let mut own = false;
            each(t, &mut |s| own |= matches!(s, S::Goto(g) if g == l));
            !own
        });
        let n = copied(&mut body, &found);
        copies += n;
        if n == 0 || copies > COPIES {
            break;
        }
    }
    if copies > COPIES {
        return vec![];
    }
    let mut used = vec![];
    each(&body, &mut |s| if let S::Goto(l) = s { used.push(l.clone()) });
    drop_labels(&mut body, &used);
    let mut chains = 0;
    chained(&mut body, &locals, &mut chains);
    if chains == 0 {
        return vec![];
    }
    early(&mut body);
    unread(&mut body);
    let mut out = vec![];
    // the pointer a global holds
    let mut typed = body.clone();
    put_back(&mut typed, &unit, &func.params);
    let mut names = vec![];
    map_body(&mut typed, &mut |e| subscripted(e, &unit, &mut names));
    names.sort();
    names.dedup();
    loads_first(&mut typed);
    let whole = names.iter().all(|g| {
        let (mut all, mut subscripts) = (0, 0);
        each_expr(&typed, &mut |e| match e {
            E::Id(n) if n == g => all += 1,
            E::Index(a, _) if **a == id(g) => subscripts += 1,
            _ => {}
        });
        // none left of the words it was read as
        let mut words = 0;
        each_expr(&typed, &mut |e| if let E::Bin("+", a, b) = e {
            for x in [a, b] {
                walk(x, &mut |e| words += usize::from(matches!(e, E::Index(a, z) if **a == id(g) && matches!(**z, E::Num(0, _)))));
            }
        });
        let own = unit.tops.iter().filter(|t| t.is_extern && t.vars.iter().any(|v| v.name == *g)).count() == 1;
        all == subscripts && words == 0 && own
    });
    if !names.is_empty() && whole {
        let mut text = rewritten(source, &unit, &func, &typed);
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for t in unit.tops.iter().filter(|t| t.is_extern && t.vars.iter().any(|v| names.contains(&v.name))) {
            let lines: Vec<String> = t
                .vars
                .iter()
                .map(|v| if names.contains(&v.name) { format!("extern u8 *{};", v.name) } else { format!("extern {};", v.ty.declare(&v.name)) })
                .collect();
            edits.push((t.start, t.end, lines.join(" ")));
        }
        edits.sort();
        for (a, b, new) in edits.into_iter().rev() {
            text.splice(a..b, cs(&new));
        }
        out.push((cs(FAMILY), text));
    }
    out.push((cs(FAMILY), rewritten(source, &unit, &func, &body)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "shared_tail_or_chain.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    const DRAFT: &str = "extern s32 G[];\nextern s32 W;\ns32 f(u16 n, s32 k, u8 m) {\n    s32 i;\n    s32 v;\n    s32 w;\n    void *t;\n    void *first;\n\n    i = n & 0xFFFF;\n    first = G[0] + i;\n    if (!(k & 1)) {\n        if (k >= 4) {\n            v = 1;\n            if (!(*(u8 *)((s8 *)(G[0] + i) + -1) & m)) {\n                t = i + W + G[0];\n                v = 1;\n                if (!(*(u8 *)((s8 *)t + 1) & m)) {\n                    w = m & *(u8 *)((s8 *)t + 0);\n                    goto tail;\n                }\n            }\n            return v;\n        }\n        v = 1;\n        if (!(*(u8 *)((s8 *)first + 0) & m)) {\n            w = *(u8 *)((s8 *)(G[0] + i) + 1) & m;\ntail:\n            v = 1;\n            if (w == 0) {\n                return 0;\n            }\n        }\n        return v;\n    }\n    return 1;\n}\n";

    #[test]
    fn arms_that_share_a_tail_become_or_chains() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 2);
        let want = "s32 f(u16 n, s32 k, u8 m) {\n    if (k & 1) {\n        return 1;\n    }\n    if (k >= 4) {\n        if (G[n - 1] & m || G[n + W + 1] & m || G[n + W] & m) {\n            return 1;\n        }\n        return 0;\n    }\n    if (G[n] & m || G[n + 1] & m) {\n        return 1;\n    }\n    return 0;\n}\n";
        let plain = |t: &str| t.replace(['(', ')'], "");
        assert!(plain(&out[0]).contains(&plain(want)) && out[0].starts_with("extern u8 *G;"), "{}", out[0]);
        assert!(out[1].starts_with("extern s32 G[];") && !out[1].contains("goto"), "{}", out[1]);
    }

    #[test]
    fn an_arm_that_does_something_else_stays() {
        assert!(all("s32 f(s32 i, s32 k) {\n    s32 v;\n\n    v = 1;\n    if (!(i & 1)) {\n        g();\n        v = 1;\n        if (!(k & 1)) {\n            return 0;\n        }\n    }\n    return v;\n}\n").is_empty());
        // a value of its own on one path
        assert!(all("s32 f(s32 i, s32 k) {\n    s32 v;\n\n    v = 1;\n    if (!(i & 1)) {\n        v = 2;\n        if (!(k & 1)) {\n            return 0;\n        }\n    }\n    return v;\n}\n").is_empty());
    }
}
