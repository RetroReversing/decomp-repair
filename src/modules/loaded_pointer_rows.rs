//! loaded_pointer_rows: records behind a pointer that is itself a member, read as rows with the row before.
//!
//! ```text
//! i = 1;                                                       for (i = 1; i < s->count; i++) {
//! if (one < (s16) s->count) {                                      d = ((Row *) s->points)[i].unk0
//!     do {                                                             - ((Row *) s->points)[i - 1].unk0;
//!         k = (s16) i * 6;                                  ->      ..
//!         a = k + *(s32 **) s;                                 }
//!         d = *(s16 *) ((s8 *) a + 0) - *(s16 *) ((s8 *) a - 6);
//!         i += 1;
//!     } while (i < (s16) s->count);
//! }
//! ```
//!
//! `typed_record_loops` gives a record to what a local or a symbol points at. A pointer loaded again for each access has
//! no local, so its rows stay byte sums there, and a negative offset has no member at all: it is a member of the row before.
//! m2c also adds a byte offset to a pointer it calls `s32 *` as if it were a number; the target's own steps say those are bytes.
//!
//! The function goes through `typed_record_loops::forms` first (the sums are only over one counter afterwards), then every
//! access over one loaded pointer with one stride gets a record of that stride. A start that the forms moved into an arm goes
//! back where the draft had it, as a second child: GCC gives the local another register for it.
//!
//! Why no rule: the record is made of all the accesses together, by their offsets modulo a stride found in sums over locals.
use super::c_tree::{bin, bodies_mut, cast, each, each_expr, id, map_body, map_kids, num, own, subst, un, Ty, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_inductions::{assigned, grain, immediates};
use super::loop_tree::writes;
use super::loop_types::{Cx, Lin};
use super::typed_record_loops::{forms, Checked, Options};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "loaded_pointer_rows";
const MOST: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// `k + *(s32 **) p` as the bytes it is, where `k` can't count words or the target adds that very number.
fn bytes(e: E, cx: &Cx, set: &BTreeMap<String, Vec<(bool, E)>>, adds: &BTreeSet<i64>) -> E {
    let e = map_kids(e, &mut |k| bytes(k, cx, set, adds));
    let E::Bin("+", a, b) = &e else { return e };
    let pointer = |e: &E| cx.ty(e).is_some_and(|t| t.ptr > 0 && t.dims.is_empty());
    let (p, n) = if pointer(a) { (a, b) } else { (b, a) };
    if !matches!(**p, E::Un("*", _) | E::Mem(..)) || !pointer(p) || pointer(n) {
        return e;
    }
    let z = cx.unit_of(p).unwrap_or(1);
    let l = cx.lin(n);
    let own = match l.constant() {
        Some(k) => adds.contains(&k) && !adds.contains(&(k * z)),
        None => grain(&l, cx, set, 3) % z.max(1) != 0,
    };
    if z < 2 || !own {
        return e;
    }
    cast(Ty::to("void"), bin("+", cast(Ty::to("s8"), (**p).clone()), (**n).clone()))
}

/// In `if (x == 1) { .. }` a local nothing there sets is 1.
fn known(body: &mut Vec<S>, cx: &Cx) {
    for s in body.iter_mut() {
        if let S::If(c, then, other) = s {
            for (op, arm) in [("==", then), ("!=", other)] {
                let E::Bin(o, x, v) = &*c else { continue };
                if let (true, E::Id(n), E::Num(..)) = (*o == op, &**x, &**v) {
                    if cx.vars.get(n).is_some_and(|t| t.ptr == 0 && t.dims.is_empty()) && !writes(arm).0.contains(n) {
                        map_body(arm, &mut |e| subst(e, n, v));
                    }
                }
            }
        }
        bodies_mut(s).into_iter().for_each(|b| known(b, cx));
    }
}

/// An address as a loaded pointer, the one index it is counted by with its stride, and what is left.
struct At {
    base: E,
    index: Option<(E, i64)>,
    rest: i64,
}

fn split(l: &Lin, cx: &Cx) -> Option<At> {
    let loaded = |e: &E| matches!(e, E::Un("*", _) | E::Mem(..)) && cx.ty(e).is_some_and(|t| t.ptr > 0 && t.dims.is_empty());
    let mut bases = l.t.iter().filter(|(a, k)| *k == 1 && loaded(a));
    let (base, None) = (bases.next()?.0.clone(), bases.next()) else { return None };
    let others: Vec<&(E, i64)> = l.t.iter().filter(|(a, _)| *a != base).collect();
    let index = match others[..] {
        [] => None,
        [(a, k)] if *k > 1 => Some((a.clone(), *k)),
        _ => return None,
    };
    Some(At { base, index, rest: l.c })
}

struct Row {
    size: i64,
    members: BTreeMap<i64, Ty>,
    name: String,
}

/// The rows behind each loaded pointer, by its text.
fn rows(d: &Draft) -> BTreeMap<String, Row> {
    let cx = &d.cx;
    let mut found: BTreeMap<String, (BTreeSet<i64>, Vec<(i64, Ty)>)> = BTreeMap::new();
    let mut bad: BTreeSet<String> = BTreeSet::new();
    each_expr(&d.body, &mut |e| {
        if !matches!(e, E::Un("*", _) | E::Index(..)) {
            return;
        }
        let Some((l, ty)) = cx.address(e) else { return };
        let Some(at) = split(&l, cx) else { return };
        let one = found.entry(super::c_tree::show(&at.base)).or_default();
        if let Some((_, k)) = at.index {
            one.0.insert(k);
        }
        if !ty.dims.is_empty() || cx.unit.record(&ty).is_some() {
            bad.insert(super::c_tree::show(&at.base));
        } else {
            one.1.push((at.rest, cx.unit.plain(&ty)));
        }
    });
    let mut out: BTreeMap<String, Row> = BTreeMap::new();
    let mut kinds: Vec<(i64, BTreeMap<i64, Ty>)> = vec![];
    for (base, (strides, all)) in found {
        let ([size], false) = (&strides.into_iter().collect::<Vec<_>>()[..], bad.contains(&base)) else { continue };
        let mut members: BTreeMap<i64, Ty> = BTreeMap::new();
        let mut good = *size >= 4 && *size <= 0x1000;
        for (at, ty) in all {
            let at = at.rem_euclid(*size);
            good &= members.insert(at, ty.clone()).map_or(true, |was| was == ty);
        }
        let ends: Vec<(i64, i64)> = members.iter().map(|(k, t)| (*k, k + cx.unit.size(t).unwrap_or(0))).collect();
        good &= ends.iter().all(|(a, b)| b > a && b <= size && a % (b - a) == 0) && ends.windows(2).all(|w| w[0].1 <= w[1].0);
        // one member is an array of numbers, not of records
        if !good || members.len() < 2 || members.values().map(|t| cx.unit.align_of(t)).max().is_some_and(|a| size % a != 0) {
            continue;
        }
        let same = kinds.iter().position(|k| *k == (*size, members.clone()));
        let n = same.unwrap_or(kinds.len());
        if same.is_none() {
            kinds.push((*size, members.clone()));
        }
        out.insert(base, Row { size: *size, members, name: format!("LoadedRow{n}") });
    }
    out
}

trait Align {
    fn align_of(&self, t: &Ty) -> i64;
}
impl Align for super::c_tree::Unit {
    fn align_of(&self, t: &Ty) -> i64 {
        self.size(t).unwrap_or(1).max(1)
    }
}

impl Row {
    fn declared(&self, cx: &Cx) -> String {
        let mut out = "typedef struct {\n".to_string();
        let mut at = 0;
        for (k, t) in &self.members {
            if *k > at {
                out.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", k - at));
            }
            out.push_str(&format!("    {};\n", t.declare(&format!("unk{k:X}"))));
            at = k + cx.unit.size(t).unwrap_or(0);
        }
        if at < self.size {
            out.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", self.size - at));
        }
        out + &format!("}} {};", self.name)
    }
    /// The row an address is in, and the place inside it.
    fn place(&self, at: &At, base: E, cx: &Cx) -> (E, i64) {
        let n = at.rest.div_euclid(self.size);
        let index = Lin { t: at.index.iter().map(|(a, _)| (plain(a, cx), 1)).collect(), c: n };
        (E::Index(Box::new(cast(Ty::to(&self.name), base)), Box::new(index.show())), at.rest.rem_euclid(self.size))
    }
}

/// `(s16) i` of an `s16` is `i`.
fn plain(e: &E, cx: &Cx) -> E {
    match e {
        E::Cast(t, a) if matches!(&**a, E::Id(n) if cx.name_type(n).as_ref() == Some(&cx.unit.plain(t))) => (**a).clone(),
        e => e.clone(),
    }
}

fn typed(e: E, cx: &Cx, all: &BTreeMap<String, Row>) -> E {
    if matches!(e, E::Un("*", _) | E::Index(..)) {
        if let Some(at) = cx.address(&e).and_then(|(l, _)| split(&l, cx)) {
            if let Some(row) = all.get(&super::c_tree::show(&at.base)) {
                let (place, k) = row.place(&at, map_kids(at.base.clone(), &mut |x| typed(x, cx, all)), cx);
                return E::Mem(Box::new(place), format!("unk{k:X}"), false);
            }
        }
    }
    // the address of a whole row, handed to a call
    if let E::Cast(t, a) = &e {
        if let (true, E::Bin("+", ..)) = (t.ptr > 0, &**a) {
            if let Some(at) = split(&cx.lin(a), cx) {
                if let Some(row) = all.get(&super::c_tree::show(&at.base)) {
                    let (place, 0) = row.place(&at, at.base.clone(), cx) else { return map_kids(e, &mut |k| typed(k, cx, all)) };
                    return cast(t.clone(), un("&", place));
                }
            }
        }
    }
    // (`p + 6` with `(s8 *)` on the pointer alone)
    if let E::Bin("+", ..) = &e {
        if let (Some(t), Some(at)) = (cx.promoted(&e).filter(|t| t.ptr > 0), split(&cx.lin(&e), cx)) {
            if let Some(row) = all.get(&super::c_tree::show(&at.base)) {
                if let (place, 0) = row.place(&at, at.base.clone(), cx) {
                    return cast(t, un("&", place));
                }
            }
        }
    }
    map_kids(e, &mut |k| typed(k, cx, all))
}

/// Locals that hold the address of a row, each set once: `a = (s8 *) s->points + i * 6;` is read where it is used.
fn held(d: &mut Draft) {
    for _ in 0..8 {
        let cx = &d.cx;
        let mut sets: BTreeMap<String, Vec<E>> = BTreeMap::new();
        each_expr(&d.body, &mut |e| match e {
            E::Asg(op, a, v) => if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().push(if *op == "=" { (**v).clone() } else { num(0) });
            },
            E::Un("&" | "++" | "--", a) | E::Post(_, a) => if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().extend([num(0), num(0)]);
            },
            _ => {}
        });
        let one = sets.into_iter().filter(|(n, v)| v.len() == 1 && d.locals.iter().any(|l| l.name == *n)).find(|(n, v)| {
            split(&cx.lin(&v[0]), cx).is_some_and(|at| at.index.is_some()) && !super::c_tree::uses(&v[0], n) && together(&d.body, n, &v[0]) == Some(true)
        });
        let Some((n, v)) = one else { return };
        drop_set(&mut d.body, &n);
        map_body(&mut d.body, &mut |e| subst(e, &n, &v[0]));
    }
}

/// Whether `n`, set in some list, is only read in the statements right after it that change nothing in its value.
fn together(body: &[S], n: &str, value: &E) -> Option<bool> {
    if let Some(k) = body.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n))) {
        let reads = |s: &S| {
            let mut any = false;
            each(std::slice::from_ref(s), &mut |s| own(s).into_iter().for_each(|e| any |= super::c_tree::uses(e, n)));
            any
        };
        let last = (k + 1..body.len()).rev().find(|&j| reads(&body[j])).unwrap_or(k);
        let mut names = BTreeSet::new();
        super::c_tree::walk(value, &mut |e| if let E::Id(x) = e {
            names.insert(x.clone());
        });
        let clear = body[k + 1..last.max(k + 1)].iter().all(|s| {
            let (w, memory) = writes(std::slice::from_ref(s));
            !memory && names.iter().all(|x| !w.contains(x)) && matches!(s, S::Expr(_))
        });
        return Some(clear);
    }
    body.iter().find_map(|s| super::c_tree::bodies(s).into_iter().find_map(|b| together(b, n, value)))
}

fn drop_set(body: &mut Vec<S>, n: &str) {
    body.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n)));
    body.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| drop_set(b, n)));
}

/// `v = 0;` that stood before an `if` in the draft and in its arm in the form, back before it.
fn starts_back(list: &mut Vec<S>, was: &[S]) -> bool {
    let start = |s: &S| match s {
        S::Expr(E::Asg("=", a, v)) if matches!((&**a, &**v), (E::Id(_), E::Num(..))) => Some(s.clone()),
        _ => None,
    };
    let first: Vec<S> = was.iter().filter_map(start).collect();
    let mut any = false;
    let mut k = 0;
    while k < list.len() {
        let mut out = vec![];
        if let S::If(c, then, other) = &mut list[k] {
            for arm in [then, other] {
                while let Some(s) = arm.first().and_then(start).filter(|s| first.contains(s)) {
                    let S::Expr(E::Asg(_, a, _)) = &s else { break };
                    if super::c_tree::uses(c, &super::c_tree::show(a)) {
                        break;
                    }
                    arm.remove(0);
                    out.push(s);
                }
            }
        }
        any |= !out.is_empty();
        let n = out.len();
        list.splice(k..k, out);
        k += n + 1;
    }
    any
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let set = assigned(&d.body, &d.cx);
    let adds = immediates(&listing);
    {
        let cx = &d.cx;
        map_body(&mut d.body, &mut |e| bytes(e, cx, &set, &adds));
        known(&mut d.body, cx);
    }
    let was = d.body.clone();
    let start = render(source, &d);
    let Some(on) = Checked::new(&start, header, &n, &listing) else { return vec![] };
    let options = [Options { shared: true, inlined: true, ..Options::default() }, Options { shared: true, ..Options::default() }, Options { shared: true, inlined: true, flat: true, ..Options::default() }];
    let mut bases = forms(&start, &n, header, &listing, &options);
    bases.push(start);
    let mut out: Vec<Text> = vec![];
    for base in bases {
        for back in [true, false] {
            let Some(mut d) = load_plain(&base, header, &n) else { continue };
            held(&mut d);
            let all = rows(&d);
            if all.is_empty() {
                continue;
            }
            let mut names = BTreeSet::new();
            for r in all.values().filter(|r| names.insert(r.name.clone())) {
                d.above.push(r.declared(&d.cx));
            }
            {
                let cx = &d.cx;
                map_body(&mut d.body, &mut |e| typed(e, cx, &all));
            }
            if back && !starts_back(&mut d.body, &was) {
                continue;
            }
            let made = render(&base, &d);
            if out.len() < MOST && !out.contains(&made) && on.agrees(&made, header, &listing) {
                out.push(made);
            }
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "loaded_pointer_rows.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void put(s32, s32, void *);\n\nvoid f(void *arg0) {\n    s32 off;\n    s16 i;\n    void *a;\n\n    i = 1;\n    if (1 < *(s16 *) ((s8 *) arg0 + 4)) {\n        do {\n            off = (s16) i * 6;\n            a = off + *(s32 **) ((s8 *) arg0 + 8);\n            put(*(s16 *) ((s8 *) a + 0) - *(s16 *) ((s8 *) a - 6), *(s16 *) ((s8 *) a + 4) - *(s16 *) ((s8 *) a - 2), arg0);\n            i += 1;\n        } while (i < *(s16 *) ((s8 *) arg0 + 4));\n    }\n    put(0, 0, *(s32 **) ((s8 *) arg0 + 8) + 6);\n}\n";
    const ASM: &str = "lw $v1, 0x8($s0)\nsll $a0, $s1, 1\naddu $a0, $a0, $s1\nsll $a0, $a0, 1\naddu $v1, $a0, $v1\nlh $v0, 0x0($v1)\nlh $v1, -0x6($v1)\naddiu $a2, $v0, 0x6\njr $ra\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(ASM)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn rows_behind_a_member_are_read_by_their_index_and_the_one_before() {
        let out = all(DRAFT);
        assert!(!out.is_empty());
        let one = &out[0];
        assert!(one.contains("s16 unk0;\n    u8 pad2[0x2];\n    s16 unk4;\n} LoadedRow0;"), "{one}");
        assert!(one.contains("[i].unk0") && one.contains("[i - 1].unk0") && one.contains("[i].unk4") && one.contains("[i - 1].unk4"), "{one}");
        assert!(one.contains("for (i = 1;") && !one.contains("off"), "{one}");
    }

    #[test]
    fn a_pointer_with_two_strides_or_one_kind_of_access_has_no_rows() {
        assert!(all(&DRAFT.replace("put(0, 0,", "put(*(s16 *) ((s8 *) *(s32 **) ((s8 *) arg0 + 8) + arg1 * 8), 0,").replace("(void *arg0)", "(void *arg0, s32 arg1)")).is_empty());
        assert!(all("s32 f(s32 *arg0) {\n    return arg0[1];\n}\n").is_empty());
    }
}
