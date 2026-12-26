//! staged_component_sums: products held one a local, then summed a component at a time as they are stored, as the sums.
//!
//! ```text
//! sx = x * k; sy = y * k; sz = z * k;                     x = x * k + s * d.x;
//! dx = s * d.x; do { dy = (t = s * d.y); } while (0);     y = y * k + s * d.y;
//! dz = s * d.z;                                     ->    z = z * k + s * d.z;
//! p->x = (x = sx + dx); p->y = (y = sy + dy); ..          p->x = x; p->y = y; ..
//! ```
//!
//! A search takes the products apart to move them among each other, with a copy or a one-shot loop where that helped. The
//! sums of the source stand together before the stores: written inside each store, the next component is read again.
//! Every product goes in one child, since one of them alone moves the others' registers.
//!
//! Why no rule: the products of the components stand in any order, and each must be shown to be set once, read once, and to
//! mean the same where the sums go.
use super::c_tree::{asg, bodies_mut, each, each_expr, id, map_kids, read, rewritten, walk, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "staged_component_sums";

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

/// How often each name is read and set in the body.
fn counts(body: &[S]) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Id(n) => out.entry(n.clone()).or_default().0 += 1,
        E::Asg(op, a, _) => {
            if let E::Id(n) = &**a {
                let at = out.entry(n.clone()).or_default();
                at.1 += 1;
                // (the name on the left of a plain `=` is not read)
                if *op == "=" {
                    at.0 = at.0.wrapping_sub(1);
                }
            }
        }
        E::Un("&" | "++" | "--", a) | E::Post(_, a) => {
            if let E::Id(n) = &**a {
                out.entry(n.clone()).or_default().1 += 2;
            }
        }
        _ => {}
    });
    out
}

/// `(t = e)` for a `t` nothing reads as `e`.
fn copies(e: E, dead: &BTreeSet<String>) -> E {
    match map_kids(e, &mut |k| copies(k, dead)) {
        E::Asg("=", a, v) if matches!(&*a, E::Id(n) if dead.contains(n)) => *v,
        e => e,
    }
}

/// One-shot loops and bare blocks of plain statements opened into the list.
fn opened(list: Vec<S>) -> Vec<S> {
    let plain = |b: &[S]| b.iter().all(|s| matches!(s, S::Expr(_)));
    let mut out = vec![];
    for s in list {
        match s {
            S::Do(b, E::Num(0, _)) => {
                let b = opened(b);
                if plain(&b) {
                    out.extend(b);
                } else {
                    out.push(S::Do(b, E::Num(0, "0".into())));
                }
            }
            S::Block(b) => {
                let b = opened(b);
                if plain(&b) {
                    out.extend(b);
                } else {
                    out.push(S::Block(b));
                }
            }
            s => out.push(s),
        }
    }
    out
}

fn names(e: &E) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk(e, &mut |e| if let E::Id(n) = e {
        out.insert(n.clone());
    });
    out
}

/// The list with its staged sums written together, or nothing.
fn summed(list: &[S], floats: &BTreeSet<String>, n: &BTreeMap<String, (usize, usize)>) -> Option<Vec<S>> {
    let list = opened(list.to_vec());
    let set = |s: &S| match s {
        S::Expr(E::Asg("=", a, v)) => match (&**a, &**v) {
            (E::Id(x), v) => Some((x.clone(), v.clone())),
            _ => None,
        },
        _ => None,
    };
    let staged = |e: &E| -> Option<(usize, E)> {
        let E::Id(x) = e else { return None };
        if !floats.contains(x) || n.get(x) != Some(&(1, 1)) {
            return None;
        }
        let k = list.iter().position(|s| set(s).is_some_and(|s| s.0 == *x))?;
        let v = set(&list[k])?.1;
        (matches!(v, E::Bin("*" | "/", ..)) && pure(&v)).then_some((k, v))
    };
    // `v = a + b;` or `M = (v = a + b);`, both sides staged above
    let mut sums: Vec<(usize, String, E, [usize; 2])> = vec![];
    for (k, s) in list.iter().enumerate() {
        let sum = match s {
            S::Expr(E::Asg("=", a, v)) => match (&**a, &**v) {
                (E::Id(x), v) => Some((x, v)),
                (_, E::Asg("=", x, v)) => match &**x {
                    E::Id(x) => Some((x, &**v)),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let Some((x, E::Bin(op @ ("+" | "-"), a, b))) = sum else { continue };
        if let (Some((i, p)), Some((j, q)), true) = (staged(a), staged(b), floats.contains(x)) {
            if i < k && j < k {
                sums.push((k, x.clone(), E::Bin(op, Box::new(p), Box::new(q)), [i, j]));
            }
        }
    }
    if sums.len() < 2 {
        return None;
    }
    let gone: BTreeSet<usize> = sums.iter().flat_map(|s| s.3).collect();
    let (first, place) = (*gone.first()?, *gone.last()?);
    let end = sums.last()?.0;
    if sums[0].0 <= place {
        return None;
    }
    let read: BTreeSet<String> = sums.iter().flat_map(|s| names(&s.2)).collect();
    let results: BTreeSet<String> = sums.iter().map(|s| s.1.clone()).collect();
    for (k, s) in list.iter().enumerate().take(end).skip(first) {
        if gone.contains(&k) {
            continue;
        }
        let S::Expr(e) = s else { return None };
        let own = sums.iter().any(|x| x.0 == k);
        // between the products nothing they read may change; after them no result may be read or set but by its own sum
        let mut bad = false;
        walk(e, &mut |e| match e {
            E::Call(..) if k < place => bad = true,
            E::Asg(_, a, _) | E::Un("++" | "--", a) | E::Post(_, a) => {
                bad |= k < place && !matches!(&**a, E::Id(n) if !read.contains(n));
            }
            _ => {}
        });
        if bad || !own && !names(e).is_disjoint(&results) {
            return None;
        }
    }
    // a sum that reads the result of one above it reads it before that is set in the draft
    for (k, s) in sums.iter().enumerate() {
        if sums[..k].iter().any(|t| names(&s.2).contains(&t.1)) {
            return None;
        }
    }
    let mut out = vec![];
    for (k, s) in list.iter().enumerate() {
        if let Some(x) = sums.iter().find(|x| x.0 == k) {
            if let S::Expr(E::Asg(_, a, v)) = s {
                if matches!(**v, E::Asg(..)) {
                    out.push(S::Expr(E::Asg("=", a.clone(), Box::new(id(&x.1)))));
                }
            }
        } else if !gone.contains(&k) {
            out.push(s.clone());
        }
        if k == place {
            out.extend(sums.iter().map(|x| asg(id(&x.1), x.2.clone())));
        }
    }
    Some(out)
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
    let float = |v: &&Var| v.ty.is_float() && v.ty.ptr == 0 && v.ty.dims.is_empty() && v.storage.is_empty() && !v.ty.quals.contains("volatile");
    let floats: BTreeSet<String> = vars.iter().filter(float).filter(|v| vars.iter().filter(|w| w.name == v.name).count() == 1).map(|v| v.name.clone()).collect();
    if raw || floats.len() < 4 {
        return vec![];
    }
    let mut body = func.body.clone();
    let dead: BTreeSet<String> = counts(&body).into_iter().filter(|(n, c)| c.0 == 0 && floats.contains(n)).map(|x| x.0).collect();
    super::c_tree::map_body(&mut body, &mut |e| copies(e, &dead));
    let n = counts(&body);
    fn go(list: &mut Vec<S>, floats: &BTreeSet<String>, n: &BTreeMap<String, (usize, usize)>) -> bool {
        let mut any = false;
        for s in list.iter_mut() {
            for b in bodies_mut(s) {
                any |= go(b, floats, n);
            }
        }
        if let Some(new) = summed(list, floats, n) {
            *list = new;
            any = true;
        }
        any
    }
    if !go(&mut body, &floats, &n) {
        return vec![];
    }
    let now = counts(&body);
    fn unread(list: &mut Vec<S>, gone: &dyn Fn(&str) -> bool) {
        for s in list.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| v.init.is_some() || !gone(&v.name));
            }
            bodies_mut(s).into_iter().for_each(|b| unread(b, gone));
        }
        list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
    unread(&mut body, &|x| (n.contains_key(x) || dead.contains(x)) && !now.contains_key(x) && floats.contains(x));
    vec![(cs(FAMILY), rewritten(source, &unit, &func, &body))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "staged_component_sums.variants" {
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

    const STAGED: &str = "typedef struct { f32 x; f32 y; } V;\nvoid f(V *p, f32 k, f32 s) {\n    V d;\n    f32 x;\n    f32 y;\n    f32 sx;\n    f32 sy;\n    f32 dx;\n    f32 dy;\n    f32 t;\n\n    x = p->x;\n    y = p->y;\n    g(&d);\n    sx = x * k;\n    sy = y * k;\n    do {\n        dx = s * d.x;\n        dy = (t = s * d.y);\n    } while (0);\n    N = 0;\n    p->x = (x = sx + dx);\n    p->y = (y = sy + dy);\n    h(p);\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn products_of_two_components_are_their_sums() {
        let out = all(STAGED);
        assert!(out[0].contains("    g(&d);\n    x = x * k + s * d.x;\n    y = y * k + s * d.y;\n    N = 0;\n    p->x = x;\n    p->y = y;\n    h(p);"), "{}", out[0]);
        assert!(!out[0].contains("sx") && !out[0].contains("f32 t;"), "{}", out[0]);
    }

    #[test]
    fn a_product_read_twice_or_changed_stays() {
        assert!(all(&STAGED.replace("h(p);", "h(sx);")).is_empty());
        assert!(all(&STAGED.replace("    do {", "    k = 2.0f;\n    do {")).is_empty());
        assert!(all(&STAGED.replace("N = 0;", "N = x;")).is_empty());
        assert!(all(&STAGED.replace("    do {", "    h(&d);\n    do {")).is_empty());
    }
}
