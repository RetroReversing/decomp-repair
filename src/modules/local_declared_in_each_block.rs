//! local_declared_in_each_block: a function-level local that several sibling blocks each set before they read it, declared in
//! each of those blocks.
//!
//! ```text
//! T *dl;                                    if (a) { T *dl; dl = f(1); if (dl == 0) return; g(dl); }
//! if (a) { dl = f(1); ... g(dl); }    ->    if (b) { T *dl; dl = f(2); ... h(dl); }
//! if (b) { dl = f(2); ... h(dl); }
//! ```
//!
//! One local for all the blocks is one pseudo whose references add up, and global allocation gives it a register before
//! a value that lives across the blocks (references over live length). Declared in each block it is a pseudo a block,
//! each with few references, and the crossing value goes first. Nothing changes in what the code does: no block reads
//! what another one left in the local.
//!
//! Children: each such local alone, then all of them. Where the block copies the local and steps the copy (`g = dl;
//! g++;`), a later `dl + 1` is read as `g`, which ends the local's life there; and the function's one-shot loops are
//! opened, whose weights were found for the one shared local.
//! `arm_scratch_block_locals` does this for the arms of a `switch`.
//! Case: a 160-instruction N64 display list builder (SN GCC 2.8.1 -O2), one pointer of a pair in three blocks: 115 -> 0,
//! and 1046 with both of the pair in the blocks.
use super::c_tree::{bodies, bodies_mut, each, each_expr, map_body, map_kids, own, print, read, walk, Func, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "local_declared_in_each_block";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Path = Vec<(usize, usize)>;

fn names(e: &E, name: &str) -> bool {
    let mut hit = false;
    walk(e, &mut |x| hit |= matches!(x, E::Id(n) if n == name));
    hit
}

/// Whether a statement mentions the local, its blocks included.
fn mentions(s: &S, name: &str) -> bool {
    let mut hit = false;
    each_expr(std::slice::from_ref(s), &mut |x| hit |= matches!(x, E::Id(n) if n == name));
    hit
}

/// The blocks that together hold every mention of the local, each setting it first; `None` when there are no such blocks.
fn homes(list: &[S], name: &str, path: &mut Path, out: &mut Vec<Path>) -> Option<()> {
    let used: Vec<usize> = (0..list.len()).filter(|&k| mentions(&list[k], name)).collect();
    let Some(&first) = used.first() else { return Some(()) };
    let cases = list.iter().any(|s| matches!(s, S::Case(_) | S::Default));
    if let S::Expr(E::Asg("=", to, value)) = &list[first] {
        if matches!(&**to, E::Id(n) if n == name) && !names(value, name) {
            if cases {
                return None;
            }
            out.push(path.clone());
            return Some(());
        }
    }
    for k in used {
        if own(&list[k]).into_iter().any(|e| names(e, name)) {
            return None;
        }
        for (n, body) in bodies(&list[k]).into_iter().enumerate() {
            path.push((k, n));
            let found = homes(body, name, path, out);
            path.pop();
            found?;
        }
    }
    Some(())
}

fn list_at<'a>(body: &'a mut Vec<S>, path: &[(usize, usize)]) -> &'a mut Vec<S> {
    let mut at = body;
    for (k, n) in path {
        at = bodies_mut(&mut at[*k]).into_iter().nth(*n).unwrap();
    }
    at
}

/// A label inside a block could be reached past the statement that sets the local.
fn labelled(body: &[S], path: &[(usize, usize)]) -> bool {
    let mut at = body;
    for (k, n) in path {
        at = bodies(&at[*k]).into_iter().nth(*n).unwrap();
    }
    let mut hit = false;
    each(at, &mut |s| hit |= matches!(s, S::Label(_)));
    hit
}

fn written(body: &[S], picked: &[(&Var, Vec<Path>)]) -> Vec<S> {
    let mut out = body.to_vec();
    // declarations go in the heads of the blocks, deepest and last first, so the paths stay right
    let mut places: Vec<(&Path, &Var)> = picked.iter().flat_map(|(v, homes)| homes.iter().map(move |h| (h, *v))).collect();
    places.sort_by(|a, b| b.0.cmp(a.0));
    let mut k = 0;
    while k < places.len() {
        let path = places[k].0;
        let vars: Vec<Var> = places[k..].iter().take_while(|p| p.0 == path).map(|p| p.1.clone()).collect();
        k += vars.len();
        list_at(&mut out, path).insert(0, S::Decl(vars));
    }
    let gone: BTreeSet<&str> = picked.iter().map(|(v, _)| v.name.as_str()).collect();
    for s in out.iter_mut() {
        if let S::Decl(vars) = s {
            vars.retain(|v| !gone.contains(v.name.as_str()));
        }
    }
    out.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    out
}

/// Whether an expression steps the local: `n++`, `++n`, `n += 1`.
fn steps(e: &E, name: &str) -> bool {
    match e {
        E::Post("++", a) | E::Un("++", a) => matches!(&**a, E::Id(n) if n == name),
        E::Asg("+=", a, b) => matches!(&**a, E::Id(n) if n == name) && matches!(&**b, E::Num(1, _)),
        _ => false,
    }
}

/// The expression with every `n + 1` as the copy.
fn taken_over(e: E, name: &str, copy: &str, any: &mut bool) -> E {
    match &e {
        E::Bin("+", a, b) if matches!(&**a, E::Id(n) if n == name) && matches!(&**b, E::Num(1, _)) => {
            *any = true;
            E::Id(copy.to_string())
        }
        _ => map_kids(e, &mut |k| taken_over(k, name, copy, any)),
    }
}

/// In the blocks of a local: `dl + 1` read after `g = dl; ... g++` as `g`, so the local ends where the copy takes over.
/// Whether anything changed.
fn through_copy(list: &mut [S], name: &str) -> bool {
    let copy = list.iter().enumerate().find_map(|(k, s)| match s {
        S::Expr(E::Asg("=", to, from)) => match (&**to, &**from) {
            (E::Id(c), E::Id(n)) if n == name && c != name => Some((k, c.clone())),
            _ => None,
        },
        _ => None,
    });
    let Some((from, copy)) = copy else { return false };
    let (mut stepped, mut any) = (false, false);
    for s in list[from + 1..].iter_mut() {
        let (mut here, mut other) = (0, false);
        each_expr(std::slice::from_ref(s), &mut |e| {
            here += usize::from(steps(e, &copy));
            other |= match e {
                E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => {
                    matches!(&**a, E::Id(n) if *n == copy || n == name) && !steps(e, &copy)
                }
                _ => false,
            };
        });
        let straight = matches!(s, S::Expr(_) | S::Block(_));
        if other || here > 1 || here == 1 && (stepped || !straight) {
            return any;
        }
        if here == 1 {
            stepped = true;
        } else if stepped {
            let mut one = vec![std::mem::replace(s, S::Break)];
            map_body(&mut one, &mut |e| taken_over(e, name, &copy, &mut any));
            *s = one.pop().unwrap();
        }
    }
    any
}

/// A `break` or `continue` that belongs to the loop around the list.
fn leaves(list: &[S]) -> bool {
    list.iter().any(|s| match s {
        S::Break | S::Continue => true,
        S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => false,
        s => bodies(s).into_iter().any(|b| leaves(b)),
    })
}

/// The one-shot loops (`do { } while (0);`) opened: their weight is the other half of the same register order.
fn opened(list: &mut Vec<S>) -> bool {
    let mut any = false;
    let mut out = vec![];
    for mut s in std::mem::take(list) {
        for b in bodies_mut(&mut s) {
            any |= opened(b);
        }
        match s {
            S::Do(inner, E::Num(0, _)) if !leaves(&inner) => {
                any = true;
                if inner.iter().any(|s| matches!(s, S::Decl(_))) {
                    out.push(S::Block(inner));
                } else {
                    out.extend(inner);
                }
            }
            s => out.push(s),
        }
    }
    *list = out;
    any
}

fn printed(source: &[char], func: &Func, body: &[S]) -> Text {
    let mut text = String::new();
    print(body, 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    let mut out = source[..=opening].to_vec();
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    let (mut raw, mut all) = (false, vec![]);
    each(&func.body, &mut |s| match s {
        S::Raw(_) => raw = true,
        S::Decl(v) => all.extend(v.iter().map(|v| v.name.clone())),
        _ => {}
    });
    if raw {
        return vec![];
    }
    let mut taken: BTreeSet<String> = BTreeSet::new();
    each_expr(&func.body, &mut |e| {
        if let E::Un("&", a) = e {
            walk(a, &mut |x| if let E::Id(n) = x { taken.insert(n.clone()); });
        }
    });
    let vars: Vec<Var> = func.body.iter().filter_map(|s| if let S::Decl(v) = s { Some(v.clone()) } else { None }).flatten().collect();
    let mut found: Vec<(&Var, Vec<Path>)> = vec![];
    for v in &vars {
        let plain = v.init.is_none() && v.storage.is_empty() && v.ty.dims.is_empty() && !v.ty.quals.contains("volatile");
        if !plain || taken.contains(&v.name) || all.iter().filter(|n| **n == v.name).count() != 1 {
            continue;
        }
        let mut blocks = vec![];
        if homes(&func.body, &v.name, &mut vec![], &mut blocks).is_none() || blocks.len() < 2 {
            continue;
        }
        if blocks.iter().any(|b| b.is_empty() || labelled(&func.body, b)) {
            continue;
        }
        found.push((v, blocks));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut add = |body: &[S]| {
        let text = (cs(FAMILY), printed(source, &func, body));
        if !out.contains(&text) && out.len() < LIMIT {
            out.push(text);
        }
    };
    for f in &found {
        let mut body = func.body.clone();
        let mut any = false;
        for home in &f.1 {
            any |= through_copy(list_at(&mut body, home), &f.0.name);
        }
        let mut whole = written(&body, std::slice::from_ref(f));
        if any {
            add(&whole);
        }
        if opened(&mut whole) {
            add(&whole);
        }
        add(&written(&func.body, std::slice::from_ref(f)));
    }
    if found.len() > 1 {
        add(&written(&func.body, &found));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "local_declared_in_each_block.variants" {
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
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const LISTS: &str = "void f(s32 a, s32 b) {\n    s32 *p;\n    s32 *q;\n    s32 n;\n\n    n = a + b;\n    if (a) {\n        p = g(1);\n        q = p;\n        if (p == 0) {\n            return;\n        }\n        h(q, n);\n    }\n    if (b) {\n        p = g(2);\n        q = p;\n        k(q, p);\n    }\n}\n";

    #[test]
    fn each_local_alone_then_all() {
        let out = all(LISTS);
        assert_eq!(out.len(), 3, "{out:#?}");
        assert_eq!(out[0].matches("        s32 *p;\n        p = g(").count(), 2, "{}", out[0]);
        assert!(!out[0].contains("\n    s32 *p;") && out[0].contains("\n    s32 *q;"));
        assert!(!out[2].contains("\n    s32 *p;") && !out[2].contains("\n    s32 *q;") && out[2].contains("\n    s32 n;"), "{}", out[2]);
    }

    #[test]
    fn the_stepped_copy_takes_over() {
        let out = all("void f(s32 a, s32 b) {
    s32 *p;
    s32 *q;

    do {
        if (a) {
            p = g(1);
            q = p;
            *q++ = 4;
            h(p + 1);
        }
    } while (0);
    if (b) {
        p = g(2);
        h(p + 1);
    }
}
");
        assert!(out[0].contains("do {") && out[0].contains("*q++ = 4;
            h(q);") && out[0].contains("        s32 *p;
        p = g(2);
        h(p + 1);"), "{}", out[0]);
        assert!(!out[1].contains("while (0)") && out[1].contains("h(q);"), "{}", out[1]);
        assert!(out[2].contains("            h(p + 1);"));
    }

    #[test]
    fn a_value_that_leaves_its_block_stays() {
        // read after the blocks, read before the second block sets it, and a label past the set
        assert!(all(&LISTS.replace("        k(q, p);\n    }\n", "        k(q, p);\n    }\n    k(p, q);\n")).is_empty());
        let out = all(&LISTS.replace("p = g(2);", "k(p);\n        p = g(2);"));
        assert!(out.iter().all(|t| t.contains("\n    s32 *p;")), "{out:#?}");
        assert!(all(&LISTS.replace("        k(q, p);", "again:\n        k(q, p);\n        goto again;")).is_empty());
    }
}
