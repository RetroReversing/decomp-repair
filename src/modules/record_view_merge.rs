//! record_view_merge: partial record views of the same memory merged into one record a pointer, the locals retyped with it.
//!
//! ```text
//! typedef struct { char pad0[0x3B]; u8 m3B; } Rec_f_a;             typedef struct { char pad0[0x3B]; u8 unk3B; ...
//! typedef struct { char pad0[0x44]; s32 m44; } Rec_f_b;                              s32 unk44; } Rec_b;
//! void *a; void *b;                                          ->    Rec_b *a; Rec_b *b;
//! a = ((Rec_f_g *) G)->m6C;                                        a = G->unk6C;
//! if (((Rec_f_a *) a)->m3B != 3) {                                 if (a->unk3B != 3) {
//!     b = a; ((Rec_f_b *) b)->m44 |= 0x20;                             b = a; b->unk44 |= 0x20;
//! ```
//!
//! A search types what it reads one local at a time: a view for each variable, cast at each use. Which views are one record
//! follows from what is assigned to what, through the whole body, and every step on the way scores worse than the draft.
//! So the views are first taken away again, each member as the offset it is at, and the whole is typed at once by the
//! modules that do that for a first draft (`typed_draft`, with the loops by `typed_record_loops`), before and after what the
//! search held in locals is put back in place (`scaffolded_loops_plain`).
//!
//! Then what typing leaves of a draft is written plainly: a float nothing sets is zero, the two arms of a float to `u32`
//! conversion are the conversion, a member stepped in a local is stepped in place, and a loop with a test at both ends is
//! given both ways, as `while (c)` and as `while (1)` with its first test inside. Case (SN GCC 2.8.1): 2490 -> 65 in one child.
//!
//! Only records nothing but a cast names are views; one a declaration uses, or another record holds, is the file's own.
use super::c_tree::*;
use super::loop_tree::frame_members;
use super::record_layout::stack_offset;
use super::{cs, float_literal_global, scaffolded_loops_plain, typed_draft, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm", "words"],
    order: 191,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_view_merge";
const MOST: usize = 18;
type Text = Vec<char>;

/// The names of the file's records, and those only casts in the function use.
fn views(source: &[char], unit: &Unit, func: &Func) -> BTreeSet<String> {
    let Some(tokens) = lex(source) else { return BTreeSet::new() };
    let is = |k: usize, w: &str| matches!(tokens.get(k), Some((T::P(x), ..)) if *x == w);
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut named: BTreeSet<String> = BTreeSet::new();
    for (k, (t, at, _)) in tokens.iter().enumerate() {
        let T::Id(n) = t else { continue };
        if !unit.is_type(n) {
            continue;
        }
        let inside = *at >= func.start && *at < func.end;
        let declares = k > 0 && is(k - 1, "}") && is(k + 1, ";");
        if inside && k > 0 && is(k - 1, "(") && is(k + 1, "*") && is(k + 2, ")") {
            out.insert(n.clone());
        } else if !declares {
            named.insert(n.clone());
        }
    }
    out.retain(|n| !named.contains(n) && unit.record(&Ty::of(n)).is_some());
    out
}

/// `((View *) p)->m` as `*(T *) ((s8 *) p + K)`; an array member as the address of its first element.
fn lowered(e: E, unit: &Unit, views: &BTreeSet<String>) -> E {
    let e = map_kids(e, &mut |k| lowered(k, unit, views));
    let place = |a: &E, m: &str| -> Option<(E, Ty)> {
        let E::Cast(t, p) = a else { return None };
        if t.ptr != 1 || !t.dims.is_empty() || !views.contains(&t.base) {
            return None;
        }
        let member = unit.record(&Ty::of(&t.base))?.members.iter().find(|x| x.name == m)?;
        let base = cast(Ty::to("s8"), (**p).clone());
        Some((if member.at == 0 { (**p).clone() } else { bin("+", base, num(member.at)) }, member.ty.clone()))
    };
    if let E::Mem(a, m, true) = &e {
        if let Some((at, ty)) = place(a, m) {
            return match ty.dims.len() {
                0 => un("*", cast(ty.pointer(), at)),
                1 => cast(Ty { dims: vec![], ..ty }.pointer(), at),
                _ => e,
            };
        }
    }
    match e {
        E::Un("&", a) => match *a {
            E::Un("*", p) => *p,
            a => un("&", a),
        },
        e => e,
    }
}

/// The value of a literal, or of a local that holds one here.
fn held(e: &E, before: &[S]) -> Option<f64> {
    match e {
        E::Flt(t) => t.trim_end_matches(['f', 'F']).parse().ok(),
        E::Id(n) => before.iter().rev().find_map(|s| match s {
            S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(x) if x == n) => Some(matches!(**v, E::Flt(_)).then(|| held(v, &[])).flatten()),
            _ => None,
        })?,
        _ => None,
    }
}

fn bare(e: &E) -> &E {
    match e {
        E::Cast(t, a) if t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32" | "int") => bare(a),
        e => e,
    }
}

/// `if (x < 2^31) { v = (s32) x; } else { v = (s32) (x - 2^31) | 0x80000000; }`, what a compiler makes of `v = (u32) x;`.
/// What both arms do after it alike stays behind it. The locals so set are put in `words`: they are unsigned.
fn conversions(list: &mut Vec<S>, words: &mut BTreeSet<String>) {
    for s in list.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| conversions(b, words));
    }
    let mut k = 0;
    while k < list.len() {
        if let Some((v, x, rest)) = conversion(&list[k], &list[..k]) {
            if let E::Id(n) = &v {
                words.insert(n.clone());
            }
            let mut new = vec![asg(v, cast(Ty::of("u32"), x))];
            new.extend(rest);
            list.splice(k..=k, new);
        }
        k += 1;
    }
}

fn conversion(s: &S, before: &[S]) -> Option<(E, E, Vec<S>)> {
    let S::If(test, a, b) = s else { return None };
    // (one read from the game's constants has no value here; with the other arm as below it can only be 2^31)
    let limit = |k: &E| held(k, before).map_or(!matches!(k, E::Num(..) | E::Flt(_)), |v| (2147483600.0..=2147483648.0).contains(&v));
    let (x, k, small) = match test {
        E::Un("!", t) => match &**t {
            E::Bin("<=", k, x) if limit(k) => (x, k, true),
            E::Bin(">=", x, k) if limit(k) => (x, k, true),
            _ => return None,
        },
        E::Bin("<", x, k) if limit(k) => (x, k, true),
        E::Bin(">", k, x) if limit(k) => (x, k, true),
        E::Bin("<=", k, x) if limit(k) => (x, k, false),
        E::Bin(">=", x, k) if limit(k) => (x, k, false),
        _ => return None,
    };
    let (low, high) = if small { (a, b) } else { (b, a) };
    let S::Expr(E::Asg("=", v, whole)) = low.first()? else { return None };
    if bare(whole) != &**x || !matches!(**whole, E::Cast(..)) {
        return None;
    }
    let less = |e: &E| matches!(bare(e), E::Bin("-", p, q) if p == x && q == k) && matches!(e, E::Cast(..));
    let top = |e: &E| matches!(e, E::Num(n, _) if *n as u32 == 0x8000_0000);
    // the arm of the large numbers, in one statement or with the difference in a local
    let S::Expr(E::Asg("=", w, first)) = high.first()? else { return None };
    let both = |e: &E, of: &dyn Fn(&E) -> bool| matches!(bare(e), E::Bin("|" | "^", p, q) if of(p) && top(q) || of(q) && top(p));
    let rest = if w == v && both(first, &less) {
        &high[1..]
    } else {
        let S::Expr(E::Asg(op, u, second)) = high.get(1)? else { return None };
        let of = |e: &E| bare(e) == &**w;
        let done = *op == "=" && both(second, &of) || matches!(*op, "|=" | "^=") && w == u && top(second);
        if !less(first) || u != v || !done {
            return None;
        }
        &high[2..]
    };
    (rest == &low[1..]).then(|| ((**v).clone(), (**x).clone(), rest.to_vec()))
}

/// Whether every read of the local comes after a set of it on the way there.
fn fed(list: &[S], name: &str, mut set: bool) -> bool {
    for s in list {
        for e in own(s) {
            let mut stores = false;
            walk(e, &mut |e| stores |= matches!(e, E::Asg("=", a, v) if matches!(&**a, E::Id(n) if n == name) && !uses(v, name)));
            if !stores && !set && uses(e, name) {
                return false;
            }
            set |= stores;
        }
        if !bodies(s).into_iter().all(|b| fed(b, name, set)) {
            return false;
        }
    }
    true
}

/// `k = 2147483648.0f;` that only the conversions read is no store any more.
fn limits(body: &mut Vec<S>) {
    let big = |s: &S| match s {
        S::Expr(E::Asg("=", a, v)) => match (&**a, &**v) {
            (E::Id(n), E::Flt(_)) if held(v, &[]).is_some_and(|v| (2147483600.0..=2147483648.0).contains(&v)) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    };
    let mut names = BTreeSet::new();
    each(body, &mut |s| names.extend(big(s)));
    let members = frame_members(body);
    names.retain(|n| !members.contains(n));
    for n in names {
        let mut less = body.clone();
        fn gone(list: &mut Vec<S>, drop: &dyn Fn(&S) -> bool) {
            list.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| gone(b, drop)));
            list.retain(|s| !drop(s));
        }
        gone(&mut less, &|s| big(s).as_ref() == Some(&n));
        if fed(&less, &n, false) {
            *body = less;
        }
    }
}

/// Float locals nothing sets: m2c's name for the register that holds zero. (A stack cell is no register: a callee set it.)
fn zeros(body: &mut Vec<S>) {
    let mut floats: BTreeSet<String> = BTreeSet::new();
    let mut set: BTreeSet<String> = BTreeSet::new();
    each(body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars {
                if v.ty.is_float() && v.ty.ptr == 0 && v.ty.dims.is_empty() && v.storage.is_empty() {
                    floats.insert(v.name.clone());
                }
                if v.init.is_some() {
                    set.insert(v.name.clone());
                }
            }
        }
    });
    each_expr(body, &mut |e| if let E::Asg(_, a, _) | E::Un("&" | "++" | "--", a) | E::Post(_, a) = e {
        if let E::Id(n) = &**a {
            set.insert(n.clone());
        }
    });
    floats.retain(|n| !set.contains(n) && stack_offset(n).is_none());
    if floats.is_empty() {
        return;
    }
    fn gone(list: &mut Vec<S>, names: &BTreeSet<String>) {
        for s in list.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| !names.contains(&v.name));
            }
            bodies_mut(s).into_iter().for_each(|b| gone(b, names));
        }
        list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
    gone(body, &floats);
    let zero = E::Flt("0.0f".into());
    map_body(body, &mut |e| floats.iter().fold(e, |e, n| subst(e, n, &zero)));
}

/// `while (c) { ..; if (d) break; }` as `while (1) { if (!c) break; ..; if (d) break; }`: with a way out at both ends the
/// compiler keeps the first test in the loop, and turns the other form round.
fn endless(list: &mut Vec<S>) -> bool {
    let mut any = false;
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            any |= endless(b);
        }
        if let S::While(c, b) = s {
            if matches!(b.last(), Some(S::If(_, x, y)) if y.is_empty() && matches!(x[..], [S::Break])) {
                let mut inner = vec![S::If(not(c), vec![S::Break], vec![])];
                inner.append(b);
                *s = S::Loop(inner);
                any = true;
            }
        }
    }
    any
}

/// Zeros and conversions; the locals that became unsigned.
fn plainer(body: &mut Vec<S>) -> BTreeSet<String> {
    let was = body.clone();
    let mut words = BTreeSet::new();
    zeros(body);
    conversions(body, &mut words);
    if *body != was {
        limits(body);
    }
    words
}

/// `t = p->m; t -= x; p->m = t; if (t <= 0) ..` as `p->m -= x; if (p->m <= 0) ..`, where `t` is read no further.
fn staged(body: &mut Vec<S>) {
    let set = |s: &S| match s {
        S::Expr(E::Asg(op, a, v)) => Some((*op, (**a).clone(), (**v).clone())),
        _ => None,
    };
    let steps = |list: &[S], k: usize| -> Option<(usize, S, String, E)> {
        let ("=", E::Id(t), first) = set(list.get(k)?)? else { return None };
        let place = |e: &E| matches!(e, E::Mem(..) | E::Un("*", _)) && !uses(e, &t);
        let step = |op: &str| match op {
            "+" => Some("+="),
            "-" => Some("-="),
            _ => None,
        };
        let (m, how, x, used) = match (&first, set(list.get(k + 1)?)?) {
            (m, (op @ ("+=" | "-="), E::Id(n), x)) if n == t && place(m) => (m.clone(), op, x, 2),
            (E::Bin(op, m, x), _) if place(m) => ((**m).clone(), step(op)?, (**x).clone(), 1),
            _ => return None,
        };
        let last = set(list.get(k + used)?)? == ("=", m.clone(), id(&t));
        (last && !uses(&x, &t)).then(|| (used + 1, S::Expr(E::Asg(how, Box::new(m.clone()), Box::new(x))), t.clone(), m))
    };
    fn at<'a>(body: &'a mut Vec<S>, path: &[(usize, usize)]) -> &'a mut Vec<S> {
        match path {
            [] => body,
            [(k, b), rest @ ..] => at(bodies_mut(&mut body[*k]).swap_remove(*b), rest),
        }
    }
    fn paths(list: &[S], here: &[(usize, usize)], out: &mut Vec<Vec<(usize, usize)>>) {
        out.push(here.to_vec());
        for (k, s) in list.iter().enumerate() {
            for (b, inner) in bodies(s).into_iter().enumerate() {
                paths(inner, &[here, &[(k, b)]].concat(), out);
            }
        }
    }
    let members = frame_members(body);
    let mut tried: Vec<S> = vec![];
    'again: loop {
        let mut all = vec![];
        paths(body, &[], &mut all);
        for path in all {
            for k in 0..at(body, &path).len() {
                let Some((n, one, t, m)) = steps(at(body, &path), k) else { continue };
                if tried.contains(&one) || members.contains(&t) {
                    continue;
                }
                tried.push(one.clone());
                let mut new = body.clone();
                let list = at(&mut new, &path);
                list.splice(k..k + n, [one]);
                if let Some(S::If(test, ..)) = list.get_mut(k + 1) {
                    *test = subst(test.clone(), &t, &m);
                }
                if fed(&new, &t, false) {
                    // the same step elsewhere is asked again
                    tried.pop();
                    *body = new;
                    continue 'again;
                }
            }
        }
        return;
    }
}

/// What a typed child still has of the draft: zeros without a value, conversions written out. With its loops both ways.
fn finished(source: Text, header: &[char], name: &str) -> Vec<Text> {
    let Some((unit, func)) = read(&source, header, name) else { return vec![source] };
    let mut body = func.body.clone();
    let words = plainer(&mut body);
    fn unsigned(list: &mut Vec<S>, words: &BTreeSet<String>) {
        for s in list.iter_mut() {
            if let S::Decl(vars) = s {
                vars.iter_mut().filter(|v| words.contains(&v.name) && v.ty.ptr == 0 && matches!(v.ty.base.as_str(), "s32" | "int")).for_each(|v| v.ty.base = "u32".into());
            }
            bodies_mut(s).into_iter().for_each(|b| unsigned(b, words));
        }
    }
    unsigned(&mut body, &words);
    staged(&mut body);
    let mut out = vec![];
    let mut open = body.clone();
    if endless(&mut open) {
        out.push(rewritten(&source, &unit, &func, &open));
    }
    out.push(if body == func.body { source } else { rewritten(&source, &unit, &func, &body) });
    out
}

/// `static inline char *same(void *p) { return (char *) p; }`: a search's helper that gives back what it is given, by name
/// with the type it gives it.
fn identities(source: &[char], header: &[char]) -> Vec<(String, Ty)> {
    let Some(tokens) = lex(source) else { return vec![] };
    let mut out = vec![];
    for (k, t) in tokens.iter().enumerate() {
        let (T::Id(n), Some((T::P("("), ..))) = (&t.0, tokens.get(k + 1)) else { continue };
        let line = tokens[..k].iter().rev().take(5).take_while(|t| !matches!(t.0, T::P(";" | "}"))).any(|t| matches!(&t.0, T::Id(w) if w == "inline" || w == "__inline__"));
        if !line || out.iter().any(|x: &(String, Ty)| x.0 == *n) {
            continue;
        }
        let Some((_, mut func)) = read(source, header, n) else { continue };
        // (a function's type keeps its stars in the name)
        while let Some(b) = func.ret.base.strip_suffix('*').map(|b| b.trim_end().to_string()) {
            func.ret = Ty { base: b, ptr: func.ret.ptr + 1, ..func.ret };
        }
        if let ([p], [S::Return(Some(e))]) = (&func.params[..], &func.body[..]) {
            let mut e = e;
            while let E::Cast(t, a) = e {
                if t.ptr == 0 && !matches!(t.base.as_str(), "s32" | "u32" | "int") && !t.is_float() {
                    break;
                }
                e = a;
            }
            // (one that changes the kind of number does something)
            if matches!(e, E::Id(x) if *x == p.name) && p.ty.is_float() == func.ret.is_float() && (func.ret.ptr > 0 || func.ret.is_float() || matches!(func.ret.base.as_str(), "s32" | "u32" | "int")) {
                out.push((n.clone(), func.ret.clone()));
            }
        }
    }
    out
}

fn given_back(e: E, names: &[(String, Ty)]) -> E {
    match map_kids(e, &mut |k| given_back(k, names)) {
        E::Call(f, mut a) if a.len() == 1 => match names.iter().find(|n| matches!(&*f, E::Id(x) if *x == n.0)) {
            Some((_, t)) if t.is_float() => a.remove(0),
            Some((_, t)) => cast(t.clone(), a.remove(0)),
            None => E::Call(f, a),
        },
        e => e,
    }
}

/// `#define G_x (((View *) G)->x)`, a search's name for a member of a view, written out where it is read.
fn written_out(source: &[char]) -> Option<Text> {
    let text: String = source.iter().collect();
    let mut macros: Vec<(String, String)> = vec![];
    let mut kept = String::new();
    for line in text.split_inclusive('\n') {
        let place = line.strip_prefix("#define ").and_then(|r| r.trim_end().split_once(' ')).filter(|(n, b)| {
            let ident = n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            ident && b.starts_with("(((") && b.ends_with(')') && b.contains("*) ") && b.contains(")->") && !b.contains(['#', '\\', '"', ','])
        });
        match place {
            Some((n, b)) => macros.push((n.to_string(), b.to_string())),
            None => kept.push_str(line),
        }
    }
    if macros.is_empty() {
        return None;
    }
    let kept: Text = kept.chars().collect();
    let mut out: Text = vec![];
    let mut at = 0;
    for (t, a, b) in lex(&kept)? {
        if let T::Id(n) = &t {
            if let Some(m) = macros.iter().find(|m| m.0 == *n) {
                out.extend(&kept[at..a]);
                out.extend(m.1.chars());
                at = b;
            }
        }
    }
    out.extend(&kept[at..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(Text, Text)> {
    let word: String = name.iter().collect();
    let open = written_out(source);
    let source = open.as_deref().unwrap_or(source);
    // the constants the draft reads from the game's memory, all at once (its last child is the one with them all)
    let named = float_literal_global::variants(source, name, header, asm, words).pop().map(|v| v.1);
    let source = named.as_deref().unwrap_or(source);
    let Some((unit, func)) = read(source, header, &word) else { return vec![] };
    let mut raw = false;
    each(&func.body, &mut |s| raw |= matches!(s, S::Raw(_)));
    let views = views(source, &unit, &func);
    if raw {
        return vec![];
    }
    let mut body = func.body.clone();
    let same = identities(source, header);
    if !same.is_empty() {
        map_body(&mut body, &mut |e| given_back(e, &same));
    }
    map_body(&mut body, &mut |e| lowered(e, &unit, &views));
    let viewed = body != func.body;
    let plain = rewritten(source, &unit, &func, &body);
    // what stood in locals back in place first: every literal, and the address each view was read through
    let mut starts: Vec<Text> = scaffolded_loops_plain::variants(&plain, name, header).into_iter().map(|v| v.1).collect();
    starts.truncate(1);
    // with the conversions written before the typing too: their arms then share what they store
    if let Some((unit, func)) = starts.first().and_then(|t| read(t, header, &word)) {
        let mut body = func.body.clone();
        plainer(&mut body);
        if body != func.body {
            starts.push(rewritten(&starts[0], &unit, &func, &body));
        }
    }
    if viewed {
        starts.push(plain);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for start in starts {
        let most = out.len() + MOST / 3;
        for (_, made) in typed_draft::variants(&start, name, header, asm) {
            for made in finished(made, header, &word) {
                if out.len() < most && !out.iter().any(|x| x.1 == made) {
                    out.push((cs(FAMILY), made));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "record_view_merge.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let words: Vec<(Text, i128)> = match a.get(4) {
        Some(w) if *w != "none" => items(w).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect(),
        _ => vec![],
    };
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &words);
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWS: &str = "typedef struct { char pad0[0x6C]; void *m6C; } Rec_g;\ntypedef struct { char pad0[0x3B]; u8 m3B; } Rec_a;\ntypedef struct { char pad0[0x44]; s32 m44; } Rec_b;\nextern void *D_80100000;\nvoid h(s32);\nvoid f(void) {\n    void *a;\n    void *b;\n\n    a = ((Rec_g *) D_80100000)->m6C;\n    if (((Rec_a *) a)->m3B != 3) {\n        b = a;\n        if (((Rec_a *) a)->m3B == 5) {\n            b = ((Rec_g *) D_80100000)->m6C;\n        }\n        ((Rec_b *) b)->m44 |= 0x20;\n        h(((Rec_a *) a)->m3B);\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs("lw $v0, 0x6c($v1)\nlbu $a0, 0x3b($v0)\nlw $v1, 0x44($v0)\n"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn two_views_of_what_one_member_holds_are_one_record() {
        let out = all(VIEWS);
        assert!(!out.is_empty() && out.len() <= MOST);
        assert!(out.iter().any(|t| t.contains("->unk3B != 3") && t.contains("->unk44 |= 0x20;") && !t.contains("(Rec_a *)")), "{}", out.join("\n=====\n"));
    }

    #[test]
    fn zeros_conversions_and_loops_of_a_typed_child() {
        let source = "void f(f32 x) {\n    f32 zero;\n    f32 top;\n    s32 v;\n    s32 w;\n\n    while (g(zero)) {\n        top = 2147483600.0f;\n        if (!(top <= x)) {\n            v = (s32) x;\n            h(v);\n        } else {\n            w = (s32) (x - top);\n            v = w | 0x80000000;\n            h(v);\n        }\n        if (x == zero) {\n            break;\n        }\n    }\n}\n";
        let out: Vec<String> = finished(cs(source), &[], "f").into_iter().map(|t| t.iter().collect()).collect();
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("while (1) {\n        if (!g(0.0f)) {\n            break;"), "{}", out[0]);
        assert!(out[1].contains("while (g(0.0f)) {") && out[1].contains("    u32 v;") && out[1].contains("v = (u32) x;\n        h(v);\n        if (x == 0.0f)") && !out[1].contains("f32 zero") && !out[1].contains("top = "), "{}", out[1]);
        assert!(finished(cs(&source.replace("top = 2147483600.0f", "top = *(f32 *) 0x215F64")), &[], "f")[1].iter().collect::<String>().contains("v = (u32) x;"));
        // another limit is another program
        assert!(finished(cs(&source.replace("2147483600.0f", "1000.0f")), &[], "f")[1].iter().collect::<String>().contains("0x80000000"));
    }

    #[test]
    fn a_member_stepped_in_a_local_is_stepped_in_place() {
        let source = "typedef struct { f32 a; f32 b; } R;\nvoid f(R *p, f32 dt) {\n    f32 t;\n    f32 u;\n\n    t = p->a;\n    t -= dt;\n    p->a = t;\n    if (t <= 0.0f) {\n        p->a = 0.0f;\n    }\n    u = p->b + dt;\n    p->b = u;\n    g(u);\n}\n";
        let t: String = finished(cs(source), &[], "f").pop().unwrap().into_iter().collect();
        assert!(t.contains("p->a -= dt;\n    if (p->a <= 0.0f) {"), "{t}");
        // read later: the local stays
        assert!(t.contains("u = p->b + dt;\n    p->b = u;\n    g(u);"), "{t}");
    }

    #[test]
    fn constants_read_by_address_are_literals_first() {
        let source = VIEWS.replace("h(((Rec_a *) a)->m3B);", "*(f32 *) ((s8 *) a + 0x50) = *((f32 *) 0x0020E3D4);");
        let asm = "    lui        $at, 0x21\n    lwc1       $f0, -0x1C2C($at)\n    swc1       $f0, 0x50($v0)\n";
        let made = variants(&cs(&source), &cs("f"), &[], &cs(asm), &[(cs("D_0020E3D4"), 0x42A00000)]);
        assert!(made.iter().any(|t| t.1.iter().collect::<String>().contains("->unk50 = 80.0f;")), "{}", made.iter().map(|t| t.1.iter().collect::<String>()).collect::<Vec<_>>().join("\n====\n"));
    }

    #[test]
    fn a_helper_that_gives_back_its_argument_is_its_argument() {
        let source = "static inline char *same(void *p)\n{\n    return (char *) p;\n}\nstatic inline f32 at(s32 p)\n{\n    return *(f32 *) p;\n}\nvoid f(void *a) {\n    *(f32 *) (same(a) + 4) = at(0x100);\n}\n";
        let same = identities(&cs(source), &[]);
        assert_eq!(same.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["same"]);
        let made = variants(&cs(source), &cs("f"), &[], &cs("lwc1 $f0, 0x100($zero)\nswc1 $f0, 4($a0)\n"), &[]);
        assert!(made.iter().any(|t| t.1.iter().collect::<String>().contains("a->unk4 = at(0x100);")), "{}", made.iter().map(|t| t.1.iter().collect::<String>()).collect::<Vec<_>>().join("\n====\n"));
    }

    #[test]
    fn a_macro_for_a_member_is_written_out() {
        let source = "typedef struct { u8 pad0[0x14]; f32 unk14; } S;\nextern char G[];\n#define G_unk14 (((S *) G)->unk14)\n#define SQ(x) ((x) * (x))\nvoid f(void *a) {\n    *(f32 *) ((s8 *) a + 4) = SQ(G_unk14);\n}\n";
        let t: String = written_out(&cs(source)).unwrap().into_iter().collect();
        assert!(t.contains("SQ((((S *) G)->unk14))") && t.contains("#define SQ") && !t.contains("#define G_"), "{t}");
        assert!(written_out(&cs("#define N 4\nvoid f(void) {\n}\n")).is_none());
    }

    #[test]
    fn a_record_a_declaration_names_is_no_view() {
        assert!(all("typedef struct { s32 m0; } Rec_a;\nextern Rec_a *G;\nvoid f(void *a) {\n    G->m0 = ((Rec_a *) a)->m0;\n}\n").is_empty());
        assert!(all("void f(s32 *a) {\n    *a = 1;\n}\n").is_empty());
    }
}
