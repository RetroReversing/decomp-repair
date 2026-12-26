//! converted_product_at_call: a call's float result that is only ever converted, converted where the call returns.
//!
//! ```text
//! r = sqrt(d);                                     h = (s32) sqrt(d) * 5;
//! if (n->gen == gGen) {                            if (n->gen == gGen) {
//!     ..                                               ..
//! } else {                                 ->      } else {
//!     n->flags |= 1;                                   n->h = h;
//!     n->h = (u16) ((s32) r * 5);                      n->flags |= 1;
//!     n->flags &= ~2;                                  n->flags &= ~2;
//! }                                                }
//! ```
//!
//! m2c writes the conversion where the value is stored, which is in another arm, and keeps the float; the target has `trunc.w.d` and the
//! product's shifts right behind the call. `float_result_truncated_before_calls` does this for a value kept in a saved register over other
//! calls; here nothing is called in between, the constant's product goes with the conversion, and a value read in the very next
//! statement needs no local at all. A second family brings two updates of one member back together, `p->f |= 1; .. p->f &= ~2;`, which
//! the scheduler had moved apart between stores to the record's other members: GCC 2.7.2 then computes the second from the first's
//! register. One child does both, as the two are measured together: the integer's life ends at the store the update moves past.
//!
//! Why no rule: which read belongs to which call is a matter of the list the call stands in and of every other mention of the local; the
//! update passes only stores to other members of the same record.
use super::c_tree::{bodies_mut, each_expr, id, map_body, map_kids, Ty, Var, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "converted_product_at_call";
const UPDATES: &str = "member_updates_together";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, UPDATES],
    needs: &["source", "name", "header"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn mentions(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += matches!(e, E::Id(x) if x == name) as usize);
    n
}

/// `(s32) name`, or that times a number.
fn converted(e: &E, name: &str) -> bool {
    let bare = |e: &E| matches!(e, E::Cast(t, v) if t.ptr == 0 && t.base == "s32" && matches!(&**v, E::Id(n) if n == name));
    bare(e) || matches!(e, E::Bin("*", a, k) if bare(a) && matches!(&**k, E::Num(..)))
}

/// The largest converted read of `name` in the body, and how many such reads there are.
fn reads(body: &[S], name: &str) -> (Option<E>, usize) {
    let (mut found, mut bare) = (None, 0);
    each_expr(body, &mut |e| {
        if converted(e, name) {
            bare += matches!(e, E::Cast(..)) as usize;
            if found.is_none() || matches!(e, E::Bin(..)) {
                found = Some(e.clone());
            }
        }
    });
    (found, bare)
}

fn replace(body: &mut Vec<S>, from: &E, to: &E) {
    fn put(e: E, from: &E, to: &E) -> E {
        if e == *from {
            return to.clone();
        }
        map_kids(e, &mut |x| put(x, from, to))
    }
    map_body(body, &mut |e| put(e, from, to));
}

/// In one list: `r = f(..);` with its one read, converted, after it and before the next value of `r`.
fn at_call(list: &mut Vec<S>, d: &(Vec<String>, Vec<String>), new: &mut Vec<Var>) -> usize {
    let mut done = 0;
    let mut i = 0;
    while i < list.len() {
        let site = match &list[i] {
            S::Expr(E::Asg("=", r, c)) => match (&**r, &**c) {
                (E::Id(r), E::Call(..)) if d.0.contains(r) => Some((r.clone(), (**c).clone())),
                _ => None,
            },
            _ => None,
        };
        if let Some((r, call)) = site {
            let set = |s: &S| matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if *n == r));
            let end = list[i + 1..].iter().position(set).map_or(list.len(), |k| i + 1 + k);
            let tail = list[i + 1..end].to_vec();
            if let (Some(read), 1) = reads(&tail, &r) {
                if mentions(&tail, &r) == 1 {
                    let mut whole = vec![S::Expr(read.clone())];
                    replace(&mut whole, &id(&r), &call);
                    let S::Expr(value) = whole.remove(0) else { return done };
                    let next = matches!(&tail[..], [S::Expr(e), ..] if mentions(&[S::Expr(e.clone())], &r) == 1);
                    let mut tail = tail;
                    if next {
                        replace(&mut tail, &read, &value);
                        list.splice(i..end, tail);
                    } else {
                        let mut n = format!("{r}_int");
                        while d.1.contains(&n) || new.iter().any(|v| v.name == n) {
                            n.push('_');
                        }
                        replace(&mut tail, &read, &id(&n));
                        list[i] = S::Expr(E::Asg("=", Box::new(id(&n)), Box::new(value)));
                        list.splice(i + 1..end, tail);
                        new.push(Var { ty: Ty::of("s32"), name: n, init: None, storage: String::new() });
                    }
                    done += 1;
                }
            }
        }
        for b in bodies_mut(&mut list[i]) {
            done += at_call(b, d, new);
        }
        i += 1;
    }
    done
}

/// Converts every such result of the draft at its call.
fn products(d: &mut Draft) -> usize {
    let float = |v: &&Var| v.ty.ptr == 0 && v.ty.dims.is_empty() && matches!(v.ty.base.as_str(), "f32" | "f64" | "float" | "double");
    let names = d.locals.iter().filter(float).map(|v| v.name.clone()).collect();
    let mut taken: Vec<String> = d.cx.vars.keys().cloned().collect();
    taken.extend(d.cx.unit.globals.keys().cloned());
    let mut new = vec![];
    let n = at_call(&mut d.body, &(names, taken), &mut new);
    d.locals.extend(new);
    n
}

/// `p->f = p->f | 1`, in any spelling of it: the member's place.
fn update(s: &S) -> Option<&E> {
    let S::Expr(E::Asg(op, place, v)) = s else { return None };
    if !matches!(&**place, E::Mem(..)) {
        return None;
    }
    fn open(e: &E) -> &E {
        if let E::Cast(_, v) = e { open(v) } else { e }
    }
    let constant = |e: &E| matches!(open(e), E::Num(..)) || matches!(open(e), E::Un("~", k) if matches!(**k, E::Num(..)));
    let own = match (*op, open(v)) {
        ("|=" | "&=", k) => constant(k),
        ("=", E::Bin("|" | "&", a, k)) => a == place && constant(k),
        _ => false,
    };
    own.then_some(&**place)
}

/// Moves an update down to the next update of the same member, past stores to the record's other members.
fn updates(list: &mut Vec<S>) -> usize {
    let mut done = 0;
    for i in 0..list.len() {
        let Some(place) = update(&list[i]).cloned() else { continue };
        let E::Mem(base, member, _) = &place else { continue };
        let Some(next) = list[i + 1..].iter().position(|s| update(s) == Some(&place)).map(|k| i + 1 + k) else { continue };
        let other = |s: &S| {
            let S::Expr(E::Asg("=", to, v)) = s else { return false };
            let mut clean = matches!(&**to, E::Mem(b, m, _) if b == base && m != member);
            each_expr(&[S::Expr((**v).clone())], &mut |e| clean &= !matches!(e, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)) && !matches!(e, E::Mem(_, m, _) if m == member));
            clean
        };
        if next > i + 1 && list[i + 1..next].iter().all(other) {
            let s = list.remove(i);
            list.insert(next - 1, s);
            done += 1;
        }
    }
    done + list.iter_mut().map(|s| bodies_mut(s).into_iter().map(updates).sum::<usize>()).sum::<usize>()
}

/// A store of the converted number stands behind the stores to the record's other members that wait for a load: the scheduler takes the
/// one whose value is ready first, so the draft has it earlier than the source.
fn sunk(list: &mut Vec<S>, new: &[Var]) -> usize {
    let mut done = 0;
    let mut i = 0;
    while i + 1 < list.len() {
        let swap = match (&list[i], &list[i + 1]) {
            (S::Expr(E::Asg("=", a, v)), S::Expr(E::Asg("=", b, w))) => match (&**a, &**b) {
                (E::Mem(p, m, _), E::Mem(q, n, _)) => {
                    let ready = new.iter().any(|x| mentions(&[S::Expr((**v).clone())], &x.name) > 0);
                    let (mut waits, mut plain) = (false, true);
                    each_expr(&[S::Expr((**w).clone())], &mut |e| {
                        waits |= matches!(e, E::Mem(..) | E::Index(..) | E::Un("*", _));
                        plain &= !matches!(e, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)) && !matches!(e, E::Mem(_, x, _) if x == m);
                    });
                    p == q && m != n && ready && waits && plain && update(&list[i + 1]).is_none()
                }
                _ => false,
            },
            _ => false,
        };
        if swap {
            list.swap(i, i + 1);
            done += 1;
        }
        i += 1;
    }
    done + list.iter_mut().map(|s| bodies_mut(s).into_iter().map(|b| sunk(b, new)).sum::<usize>()).sum::<usize>()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (family, convert, join, sink) in [(FAMILY, true, false, false), (FAMILY, true, true, false), (FAMILY, true, true, true), (UPDATES, false, true, false)] {
        let Some(mut d) = load_plain(source, header, &name) else { return vec![] };
        let before = d.locals.len();
        if convert && products(&mut d) == 0 || join && updates(&mut d.body) == 0 {
            continue;
        }
        let new = d.locals[before..].to_vec();
        if sink && sunk(&mut d.body, &new) == 0 {
            continue;
        }
        out.push((cs(family), render(source, &d)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "converted_product_at_call.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "typedef struct { u8 flags; u8 gen; u16 h; u16 depth; } Node;\nextern Node *gNode;\nextern s32 gGen;\nf64 sqrt(f64);\nvoid f(f64 d) {\n    f64 r;\n    r = sqrt(d + 1.0);\n    gNode->h = (u16) ((s32) r * 5);\n    r = sqrt(d);\n    if (gNode->gen != gGen) {\n        gNode->flags = (u8) (gNode->flags | 1);\n        gNode->h = (u16) ((s32) r * 5);\n        gNode->depth = 2;\n        gNode->flags = (u8) (gNode->flags & 0xFD);\n    }\n}\n";

    fn all(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect()
    }

    #[test]
    fn a_result_is_converted_at_its_call() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 3, "{out:#?}");
        let one = &out[0].1;
        assert!(one.contains("gNode->h = (u16) ((s32) sqrt(d + 1.0) * 5);") && one.contains("r_int = (s32) sqrt(d) * 5;") && one.contains("gNode->h = (u16) r_int;") && !one.contains("f64 r;"), "{one}");
    }

    #[test]
    fn updates_of_one_member_stand_together() {
        let out = all(DRAFT);
        for (family, text) in &out[1..] {
            let (a, b, c) = (text.find("depth = 2").unwrap(), text.find("flags | 1").unwrap(), text.find("& 0xFD").unwrap());
            assert!(a < b && b < c, "{family}: {text}");
        }
        assert_eq!(out[2].0, UPDATES);
        assert!(out[2].1.contains("(s32) r * 5"));
    }

    #[test]
    fn the_converted_store_stands_behind_one_that_waits_for_a_load() {
        let out = all(&DRAFT.replace("gNode->depth = 2;", "gNode->depth = (u16) (gFrom->depth + 1);").replace("extern s32 gGen;", "extern s32 gGen;\nextern Node *gFrom;"));
        assert_eq!(out.len(), 4, "{out:#?}");
        let (a, b, c) = (out[2].1.find("gFrom->depth").unwrap(), out[2].1.find("(u16) r_int").unwrap(), out[2].1.find("flags | 1").unwrap());
        assert!(a < b && b < c, "{}", out[2].1);
    }

    #[test]
    fn a_result_read_as_a_float_stays_and_an_update_passes_no_other_record() {
        let float = DRAFT.replace("gNode->depth = 2;", "gNode->depth = r > 2.0;");
        assert!(all(&float).iter().all(|x| x.1.contains("r = sqrt(d);")));
        let call = DRAFT.replace("gNode->depth = 2;", "gGen = 2;");
        assert!(all(&call).iter().all(|x| x.0 == FAMILY));
    }
}
