//! frame_float_vectors: every float slot m2c gave a frame, laid out by offset as the vectors they were, in one child.
//!
//! ```text
//! f32 sp48; s32 n; f32 sp40; f32 sp30[3]; f32 sp28;    Vec sp28; Vec sp40; s32 n; ...
//! t = E;  sp40 = t;  g(&sp40, &sp48);  h(t);        ->  sp40.x = E;  g(&sp40.x, &sp40.z);  h(sp40.x);
//! ```
//!
//! m2c declares a scalar for each `sp` slot, from the top of the frame down and mixed with its temporaries, and carries
//! what it stores there in a temporary of its own. GCC keeps no scalar in the frame that has no address, so slots go
//! missing and the rest move. One vector at a time gains nothing while the others are still out of place, so all are
//! made at once: slots 8 apart, with nothing or a float between, are `{ f32 x, y, z; }`; three-float arrays are the same
//! record; what is left keeps its declaration, and all of it is declared together in the order of its offsets.
//!
//! Children: the vectors, and the vectors with the carried values read from their members; each with the frame declared
//! upwards (GCC) and downwards (IDO). Cases: KMC GCC 2.7.2 -O2, a ray against ellipse test and a three-sided push-out.
use super::c_tree::{asg, bodies_mut, each, each_expr, id, map_body, map_kids, read, rewritten, subst, un, uses, walk, Ty, Unit, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "frame_float_vectors";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn offset(name: &str) -> Option<i64> {
    i64::from_str_radix(name.strip_prefix("sp")?, 16).ok()
}

/// The name of a type `{ f32 x, y, z; }` the source has, or none.
fn vector_type(unit: &Unit) -> Option<String> {
    unit.typedefs.iter().find_map(|(name, ty)| {
        let r = unit.record(&unit.plain(ty))?;
        let good = ty.ptr == 0 && ty.dims.is_empty() && r.members.len() == 3;
        (good && r.members.iter().zip(["x", "y", "z"]).all(|(m, n)| m.name == n && unit.plain(&m.ty) == Ty::of("f32"))).then(|| name.clone())
    })
}

struct Vector {
    name: String,
    at: i64,
    /// Each slot's old name with its member, or the array the record was.
    slots: Vec<(String, &'static str)>,
    array: bool,
}

/// The vectors among the frame's floats.
fn vectors(frame: &[Var], body: &[S], unit: &Unit) -> Vec<Vector> {
    let float = |v: &Var| unit.plain(&v.ty) == Ty::of("f32");
    let mut slots: Vec<(i64, &Var)> = frame.iter().filter_map(|v| Some((offset(&v.name)?, v))).collect();
    slots.sort_by_key(|s| s.0);
    let mut out = vec![];
    let mut k = 0;
    while k < slots.len() {
        let (at, v) = slots[k];
        k += 1;
        if v.ty.dims == [3] && unit.plain(&Ty { dims: vec![], ..v.ty.clone() }) == Ty::of("f32") {
            // only elements by number, and the array itself as an argument
            let (mut all, mut known) = (0, 0);
            each_expr(body, &mut |e| match e {
                E::Id(n) if *n == v.name => all += 1,
                E::Index(a, i) if matches!(&**a, E::Id(n) if *n == v.name) && matches!(**i, E::Num(0..=2, _)) => known += 1,
                E::Call(f, args) if **f != id("sizeof") => known += args.iter().filter(|a| matches!(a, E::Id(n) if *n == v.name)).count(),
                _ => {}
            });
            if all == known {
                out.push(Vector { name: v.name.clone(), at, slots: vec![], array: true });
            }
            continue;
        }
        if !float(v) {
            continue;
        }
        let near: Vec<&(i64, &Var)> = slots[k..].iter().take_while(|s| s.0 < at + 0xC).collect();
        let slot = |d: i64| near.iter().find(|s| s.0 == at + d && float(s.1)).map(|s| s.1.name.clone());
        let Some(z) = slot(8) else { continue };
        let y = slot(4);
        if near.len() != 1 + usize::from(y.is_some()) {
            continue;
        }
        k += near.len();
        let mut parts = vec![(v.name.clone(), "x"), (z, "z")];
        parts.extend(y.map(|y| (y, "y")));
        out.push(Vector { name: v.name.clone(), at, slots: parts, array: false });
    }
    out
}

fn member(name: &str, m: &str) -> E {
    E::Mem(Box::new(id(name)), m.to_string(), false)
}

/// The slots read as members of their vectors.
fn as_members(e: E, all: &[Vector]) -> E {
    let e = match e {
        E::Index(a, i) if matches!((&*a, &*i), (E::Un("&", _), E::Num(0, _))) => {
            let E::Un(_, a) = *a else { unreachable!() };
            return as_members(*a, all);
        }
        E::Index(a, i) => match (&*a, &*i) {
            (E::Id(n), E::Num(k @ 0..=2, _)) if all.iter().any(|v| v.array && v.name == *n) => {
                return member(n, ["x", "y", "z"][*k as usize]);
            }
            _ => E::Index(a, i),
        },
        e => e,
    };
    match e {
        E::Id(n) => {
            for v in all {
                if v.array && v.name == n {
                    return un("&", member(&n, "x"));
                }
                if let Some((_, m)) = v.slots.iter().find(|s| s.0 == n) {
                    return member(&v.name, m);
                }
            }
            E::Id(n)
        }
        e => map_kids(e, &mut |k| as_members(k, all)),
    }
}

fn effects(e: &E) -> bool {
    let mut hit = false;
    walk(e, &mut |x| hit |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    hit
}

fn holds(e: &E, what: &E) -> bool {
    let mut hit = false;
    walk(e, &mut |x| hit |= x == what);
    hit
}

fn root(e: &E) -> Option<&str> {
    match e {
        // `sp10.v[2]`, a word of the record a function returns
        E::Index(a, i) if matches!(**i, E::Num(..)) => root(a),
        E::Mem(a, _, false) => match &**a {
            E::Id(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// `t = A; t += B;` as `t = A + B;`.
fn sums(list: &mut Vec<S>) {
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            sums(b);
        }
    }
    let mut k = 0;
    while k + 1 < list.len() {
        let made = match (&list[k], &list[k + 1]) {
            (S::Expr(E::Asg("=", t, a)), S::Expr(E::Asg(op @ ("+=" | "-="), u, b))) if t == u && matches!(**t, E::Id(_)) && !holds(b, t) && !effects(a) => {
                let sum = E::Bin(if *op == "+=" { "+" } else { "-" }, a.clone(), b.clone());
                Some(S::Expr(E::Asg("=", t.clone(), Box::new(sum))))
            }
            _ => None,
        };
        if let Some(s) = made {
            list.splice(k..k + 2, [s]);
        } else {
            k += 1;
        }
    }
}

/// Whether a statement can change `place`, a member of a frame record.
fn changes(s: &S, place: &E) -> bool {
    let mut hit = false;
    each_expr(std::slice::from_ref(s), &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => hit |= **a == *place || matches!(&**a, E::Id(n) if Some(n.as_str()) == root(place)),
        E::Un("&", a) => hit |= root(a).is_some() && root(a) == root(place) || matches!(&**a, E::Id(n) if Some(n.as_str()) == root(place)),
        _ => {}
    });
    hit
}

/// `t = E; ... v.x = t; ... t ...` as `v.x = E; ... v.x ...`, where `t` is set nowhere else and `v.x` still holds it at
/// every read.
fn carried(list: &mut Vec<S>, total: &BTreeMap<String, (usize, usize)>, frame: &dyn Fn(&str) -> bool) {
    let mut k = 0;
    while k < list.len() {
        for b in bodies_mut(&mut list[k]) {
            carried(b, total, frame);
        }
        k += 1;
    }
    let mut k = 0;
    while k < list.len() {
        if let Some(made) = one_carried(list, k, total, frame) {
            *list = made;
        }
        k += 1;
    }
}

fn one_carried(list: &[S], k: usize, total: &BTreeMap<String, (usize, usize)>, frame: &dyn Fn(&str) -> bool) -> Option<Vec<S>> {
    let S::Expr(E::Asg("=", t, value)) = &list[k] else { return None };
    let E::Id(name) = &**t else { return None };
    let (sets, reads) = *total.get(name)?;
    if sets != 1 {
        return None;
    }
    let kept = |s: &S| matches!(s, S::Expr(E::Asg("=", a, b)) if **b == **t && root(a).is_some_and(frame));
    let at = (k + 1..list.len()).find(|&j| kept(&list[j]))?;
    let S::Expr(E::Asg(_, place, _)) = &list[at] else { return None };
    let straight = |s: &S| matches!(s, S::Expr(_));
    // up to the store nothing may read or change the member
    if !list[k + 1..at].iter().all(|s| {
        let mut read = false;
        each_expr(std::slice::from_ref(s), &mut |e| read |= e == &**place);
        straight(s) && !changes(s, place) && !read
    }) {
        return None;
    }
    // after it the member holds the value until something changes it
    let mut out = list[..k].to_vec();
    out.push(asg((**place).clone(), (**value).clone()));
    let mut rest: Vec<S> = list[k + 1..].iter().enumerate().filter(|(j, _)| k + 1 + j != at).map(|(_, s)| s.clone()).collect();
    let mut seen = 1;
    reread(&mut rest, name, place, false, &mut seen)?;
    out.extend(rest);
    (seen == reads).then_some(out)
}

/// The reads of `name` in a list as `place`, in the order the statements run; none when `place` may have changed before
/// one. The answer says whether it may have changed by the end.
fn reread(list: &mut [S], name: &str, place: &E, mut stale: bool, seen: &mut usize) -> Option<bool> {
    let count = |list: &[S]| {
        let mut n = 0;
        each_expr(list, &mut |e| n += usize::from(matches!(e, E::Id(m) if m == name)));
        n
    };
    for s in list.iter_mut() {
        let here = count(std::slice::from_ref(s));
        let changed = changes(s, place);
        if here == 0 {
            stale |= changed;
            continue;
        }
        if let S::If(test, then, other) = s {
            let mut own = vec![S::Expr(test.clone())];
            stale = reread(&mut own, name, place, stale, seen)?;
            if let Some(S::Expr(e)) = own.pop() {
                *test = e;
            }
            let a = reread(then, name, place, stale, seen)?;
            let b = reread(other, name, place, stale, seen)?;
            stale = a || b;
            continue;
        }
        // a statement that reads the value and then replaces the member still reads the old one
        let own = matches!(s, S::Expr(E::Asg("=", a, _)) if **a == *place);
        if stale || changed && !own {
            return None;
        }
        stale |= changed;
        let mut one = vec![s.clone()];
        map_body(&mut one, &mut |e| subst(e, name, place));
        *s = one.remove(0);
        *seen += here;
    }
    Some(stale)
}

/// How often each name is set and read.
fn counts(body: &[S]) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Id(n) => out.entry(n.clone()).or_default().1 += 1,
        E::Asg("=", a, _) => {
            if let E::Id(n) = &**a {
                let c = out.entry(n.clone()).or_default();
                c.0 += 1;
                c.1 = c.1.wrapping_sub(1);
            }
        }
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => {
            if let E::Id(n) = &**a {
                out.entry(n.clone()).or_default().0 += 2;
            }
        }
        _ => {}
    });
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut strange = false;
    let mut nested = 0;
    each(&func.body, &mut |s| match s {
        S::Raw(_) => strange = true,
        S::Decl(v) => nested += v.iter().filter(|v| offset(&v.name).is_some()).count(),
        _ => {}
    });
    let frame: Vec<Var> = func.body.iter().filter_map(|s| if let S::Decl(v) = s { Some(v) } else { None }).flatten().filter(|v| offset(&v.name).is_some()).cloned().collect();
    if strange || nested != frame.len() || frame.iter().any(|v| v.init.is_some() || !v.storage.is_empty()) {
        return vec![];
    }
    let all = vectors(&frame, &func.body, &unit);
    if all.is_empty() || all.iter().all(|v| v.array) {
        return vec![];
    }
    let (kind, made) = match vector_type(&unit) {
        Some(n) => (n, false),
        None => ("FrameVector".to_string(), true),
    };
    if made && source.windows(kind.len()).any(|w| w.iter().copied().eq(kind.chars())) {
        return vec![];
    }
    let mut decls: Vec<(i64, Var)> = frame
        .iter()
        .filter(|v| !all.iter().any(|a| a.name == v.name || a.slots.iter().any(|s| s.0 == v.name)))
        .filter_map(|v| Some((offset(&v.name)?, v.clone())))
        .collect();
    decls.extend(all.iter().map(|a| (a.at, Var { ty: Ty::of(&kind), name: a.name.clone(), init: None, storage: String::new() })));
    decls.sort_by_key(|d| d.0);
    let mut body = func.body.clone();
    for s in body.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| offset(&v.name).is_none());
        }
    }
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    map_body(&mut body, &mut |e| as_members(e, &all));
    let mut folded = body.clone();
    sums(&mut folded);
    let total = counts(&folded);
    carried(&mut folded, &total, &|n| frame.iter().any(|v| v.name == n));
    let gone: Vec<String> = total.keys().filter(|n| !folded.iter().any(|s| {
        let mut hit = false;
        each_expr(std::slice::from_ref(s), &mut |e| hit |= uses(e, n));
        hit
    })).cloned().collect();
    each_decl(&mut folded, &gone);
    folded.retain(|s| !matches!(s, S::Expr(e) if pure(e)));
    let mut out: Vec<(Text, Text)> = vec![];
    for (list, down) in [(&folded, false), (&body, false), (&folded, true), (&body, true)] {
        let order: Vec<S> = if down { decls.iter().rev().map(|d| S::Decl(vec![d.1.clone()])).collect() } else { decls.iter().map(|d| S::Decl(vec![d.1.clone()])).collect() };
        let whole: Vec<S> = order.into_iter().chain(list.iter().cloned()).collect();
        let mut text = rewritten(source, &unit, &func, &whole);
        if made {
            let ty = format!("typedef struct {{ f32 x; f32 y; f32 z; }} {kind};\n");
            text.splice(func.start..func.start, ty.chars());
        }
        if !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

/// The declarations of `gone` removed.
fn each_decl(list: &mut Vec<S>, gone: &[String]) {
    for s in list.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| !gone.contains(&v.name) || v.ty.quals.contains("volatile"));
        }
        for b in bodies_mut(s) {
            each_decl(b, gone);
        }
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "frame_float_vectors.variants" {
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

    const PUSH: &str = "f32 sqrtf(f32);\nvoid f(f32 *p) {\n    f32 t;\n    f32 u;\n    f32 sp50[2];\n    f32 sp48;\n    s32 n;\n    f32 sp40;\n    f32 sp30[3];\n    f32 sp28;\n    f32 sp20;\n\n    t = p[0];\n    t += p[1];\n    u = p[2];\n    sp40 = t;\n    sp48 = u;\n    sp20 = t * 2.0f;\n    sp28 = u;\n    sp30[1] = 1.0f;\n    g(&sp40, &sp48, sp30, sp50);\n    n = h(sp40);\n    k(n);\n}\n";

    #[test]
    fn all_slots_at_once_in_the_order_of_the_frame() {
        let out = all(PUSH);
        assert!(out[0].contains("    FrameVector sp20;\n    FrameVector sp30;\n    FrameVector sp40;\n    f32 sp50[2];\n"), "{}", out[0]);
        assert!(out[0].contains("typedef struct { f32 x; f32 y; f32 z; } FrameVector;\nvoid f("));
        assert!(out[0].contains("    sp40.x = p[0] + p[1];\n    sp40.z = p[2];\n    sp20.x = sp40.x * 2.0f;\n    sp20.z = sp40.z;\n    sp30.y = 1.0f;\n    g(&sp40.x, &sp40.z, &sp30.x, sp50);\n"), "{}", out[0]);
        assert!(!out[0].contains("f32 t;") && out[1].contains("sp40.x = t;"), "{}", out[1]);
        assert!(out[2].contains("    f32 sp50[2];\n    FrameVector sp40;\n"), "{}", out[2]);
    }

    #[test]
    fn a_value_read_after_its_member_changed_keeps_its_local() {
        let out = all(&PUSH.replace("n = h(sp40);", "n = h(t);"));
        assert!(out[0].contains("t = p[0] + p[1];") && out[0].contains("h(t)"), "{}", out[0]);
    }

    #[test]
    fn slots_that_are_no_vector_give_nothing() {
        assert!(all("void f(void) {\n    f32 sp20;\n    f32 sp24;\n    f32 sp3C;\n\n    g(&sp20, &sp24, &sp3C);\n}\n").is_empty());
    }

    #[test]
    fn a_read_in_an_arm_before_the_arm_changes_the_member() {
        let out = all(&PUSH.replace("n = h(sp40);", "").replace("g(&sp40, &sp48, sp30, sp50);", "if (p[4] > 0.0f) {\n        n = h(t);\n        sp40 = 1.0f;\n    }"));
        assert!(out[0].contains("n = h(sp40.x);\n        sp40.x = 1.0f;"), "{}", out[0]);
        let out = all(&PUSH.replace("n = h(sp40);", "").replace("g(&sp40, &sp48, sp30, sp50);", "if (p[4] > 0.0f) {\n        sp40 = 1.0f;\n        n = h(t);\n    }"));
        assert!(out[0].contains("n = h(t);"), "{}", out[0]);
    }
}
