//! address_helpers_opened: calls to a `static inline` helper of plain statements, given addresses, written out on what the
//! addresses name.
//!
//! ```text
//! static inline void scale(V *v, f32 s) { v->x *= s; v->y *= s; }      G.x *= 0.8f;
//! scale(&G, 0.8f); add(&G); add(&H);                             ->    G.y *= 0.8f; T.x += G.x; ..
//! ```
//!
//! An inline function's pointer parameter is a value GCC keeps: the address is worked out once and each member read
//! through it. Where the target names the global in each access, the source had the statements there. (`static_helper_opened`
//! keeps the parameter, as a local, which compiles as the call did.) One child opens every such call, since the first one
//! left alone still holds the address; then each helper alone.
use super::c_tree::{bodies_mut, each, each_expr, map_body, map_kids, read, rewritten, subst, walk, Func, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "address_helpers_opened";
/// Statements in a helper, and children.
const LONGEST: usize = 24;
const MOST: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 99,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The helper when all it does is plain statements on its parameters and what the file declares.
fn helper(source: &[char], header: &[char], name: &str) -> Option<Func> {
    let (_, func) = read(source, header, name)?;
    if !func.storage.contains("inline") || func.body.is_empty() || func.body.len() > LONGEST || func.params.is_empty() {
        return None;
    }
    if !func.body.iter().all(|s| matches!(s, S::Expr(_))) {
        return None;
    }
    let mut set = false;
    each_expr(&func.body, &mut |e| if let E::Asg(_, a, _) | E::Un("&" | "++" | "--", a) | E::Post(_, a) = e {
        set |= matches!(&**a, E::Id(n) if func.params.iter().any(|p| p.name == *n));
    });
    (!set).then_some(func)
}

/// `(&x)->m` as `x.m`, `*&x` as `x`.
fn direct(e: E) -> E {
    match map_kids(e, &mut direct) {
        E::Mem(a, m, true) => match *a {
            E::Un("&", x) => E::Mem(x, m, false),
            a => E::Mem(Box::new(a), m, true),
        },
        E::Un("*", a) => match *a {
            E::Un("&", x) => *x,
            a => E::Un("*", Box::new(a)),
        },
        e => e,
    }
}

/// The call's statements, or nothing when an argument may not mean the same at each of its places.
fn written(f: &Func, args: &[E]) -> Option<Vec<S>> {
    if args.len() != f.params.len() || !args.iter().any(|a| matches!(a, E::Un("&", _))) {
        return None;
    }
    for a in args {
        let place = |x: &E| {
            let mut fixed = true;
            walk(x, &mut |e| fixed &= matches!(e, E::Id(_) | E::Num(..) | E::Mem(_, _, false) | E::Index(..)));
            fixed
        };
        let good = match a {
            E::Un("&", x) => place(x),
            E::Id(_) | E::Num(..) | E::Flt(_) => true,
            E::Un("-", x) => matches!(**x, E::Num(..) | E::Flt(_)),
            _ => false,
        };
        if !good || !pure(a) {
            return None;
        }
    }
    // names of its own the caller could mean otherwise are the file's; parameters are replaced one by one, through names
    // nothing else has
    let mut body = f.body.clone();
    for (k, p) in f.params.iter().enumerate() {
        let own = E::Id(format!("__argument{k}"));
        map_body(&mut body, &mut |e| subst(e, &p.name, &own));
    }
    for (k, a) in args.iter().enumerate() {
        map_body(&mut body, &mut |e| subst(e, &format!("__argument{k}"), a));
    }
    map_body(&mut body, &mut direct);
    Some(body)
}

fn open(list: &mut Vec<S>, helpers: &BTreeMap<String, Func>, only: Option<&str>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < list.len() {
        for b in bodies_mut(&mut list[k]) {
            any |= open(b, helpers, only);
        }
        let new = match &list[k] {
            S::Expr(E::Call(f, args)) => match &**f {
                E::Id(n) if only.map_or(true, |o| o == n) => helpers.get(n).and_then(|f| written(f, args)),
                _ => None,
            },
            _ => None,
        };
        if let Some(new) = new {
            let n = new.len();
            list.splice(k..=k, new);
            k += n;
            any = true;
        } else {
            k += 1;
        }
    }
    any
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let word: String = name.iter().collect();
    if !source.windows(6).any(|w| w.iter().copied().eq("inline".chars())) {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &word) else { return vec![] };
    let mut called: Vec<String> = vec![];
    let mut own: BTreeSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Expr(E::Call(f, _)) => {
            if let E::Id(n) = &**f {
                if !called.contains(n) {
                    called.push(n.clone());
                }
            }
        }
        S::Decl(v) => own.extend(v.iter().map(|v| v.name.clone())),
        S::Raw(_) => raw = true,
        _ => {}
    });
    if raw {
        return vec![];
    }
    // a global the helper names must not be a local here
    let clear = |f: &Func| {
        let mut good = true;
        each_expr(&f.body, &mut |e| if let E::Id(n) = e {
            good &= !own.contains(n) || f.params.iter().any(|p| p.name == *n);
        });
        good
    };
    let helpers: BTreeMap<String, Func> = called.iter().filter_map(|n| Some((n.clone(), helper(source, header, n).filter(|f| clear(f))?))).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let alone = helpers.keys().map(|n| Some(n.as_str())).filter(|_| helpers.len() > 1);
    for only in std::iter::once(None).chain(alone) {
        let mut body = func.body.clone();
        if out.len() < MOST && open(&mut body, &helpers, only) {
            let made = rewritten(source, &unit, &func, &body);
            if !out.iter().any(|x| x.1 == made) {
                out.push((cs(FAMILY), made));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "address_helpers_opened.variants" {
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

    const CALLS: &str = "typedef struct { f32 x; f32 y; } V;\nextern V G;\nextern V H;\nextern V T;\nstatic inline void scale(V *v, f32 s)\n{\n    v->x *= s;\n    v->y *= s;\n}\nstatic inline void add(V *v)\n{\n    T.x += v->x;\n    T.y += v->y;\n}\nvoid f(void) {\n    scale(&G, 0.8f);\n    add(&G);\n    add(&H);\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn every_call_is_its_statements_on_the_globals() {
        let out = all(CALLS);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("void f(void) {\n    G.x *= 0.8f;\n    G.y *= 0.8f;\n    T.x += G.x;\n    T.y += G.y;\n    T.x += H.x;\n    T.y += H.y;\n}"), "{}", out[0]);
        assert!(out[1].contains("scale(&G, 0.8f);\n    T.x += G.x;") && out[2].contains("G.y *= 0.8f;\n    add(&G);"), "{}", out[1]);
    }

    #[test]
    fn a_pointer_argument_or_a_changed_parameter_stays() {
        assert!(all(&CALLS.replace("void f(void) {", "void f(V *p) {").replace("&G", "p").replace("&H", "p + 1")).is_empty());
        let kept = all(&CALLS.replace("    v->y *= s;\n", "    v++;\n    v->x *= s;\n"));
        assert!(kept[0].contains("scale(&G, 0.8f);\n    T.x += G.x;"), "{}", kept[0]);
        // a local that hides a global of the helper
        assert!(all(&CALLS.replace("void f(void) {\n", "void f(void) {\n    V T;\n\n").replace("    scale(&G, 0.8f);\n", "")).is_empty());
    }
}
