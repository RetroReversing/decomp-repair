//! frame_struct_split_typed: a frame rebuilt as one struct of every local, taken apart, with its loops typed in the same child.
//!
//! ```text
//! struct { volatile Word shade; u8 pad[12]; Point points[4];           struct { u32 value; s32 pad[3]; } shade;
//!          Word r; Word * volatile rPtr; .. } frame;                    Point points[4];
//! frame.rPtr = &frame.r;                                         ->     s32 r;
//! rp = frame.rPtr;                                                      ..
//! frame.r.word = (s32) red;                                             r = (s32) red;
//! c[0].r = rp->bytes[3];                                                c[0].r = ((u8 *) &r)[3];
//! ```
//!
//! A search that wants values at fixed stack offsets puts them all in one struct, reaches some through `volatile` pointers to
//! themselves, and walks tables by bytes. Members are memory to the compiler where locals are registers, so every part of that has to
//! go at once; the loops of what is left are `typed_record_loops`' (it reads none of them while the struct is there).
//!
//! - each member is a local in the member's place, without `volatile`; padding is dropped, but a word with 8 bytes or more behind it
//!   keeps them, in a record of its own;
//! - a union of a word and its bytes is the word;
//! - a pointer only ever set to a member is that member's address;
//! - `if (!(2^31 <= f)) w = (s32) f; else w = (s32) (f - 2^31) | 0x80000000;` is `w = (u32) f`;
//! - a flag set to 0 right before its test goes, with the jump behind it.
//!
//! Why no rule: the struct's members are a list of any length, and what each becomes depends on every use of it.
use super::c_tree::{bodies, bodies_mut, cast, each, each_expr, id, map_body, map_kids, num, subst, uses, Ty, Var, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_tree::writes;
use super::{cs, typed_record_loops, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "frame_struct_split_typed";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 194,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn bare(mut e: &E) -> &E {
    while let E::Cast(_, a) = e {
        e = a;
    }
    e
}

/// `typedef struct { .. } T;` inside the function goes above it: the tree has no place for one.
fn hoisted(source: &str, name: &str) -> String {
    let Some(at) = source.find(&format!("{name}(")).and_then(|_| source.match_indices(&format!("{name}(")).map(|m| m.0).find(|&k| source[k..].find(['{', ';']).is_some_and(|j| source[k..].as_bytes()[j] == b'{'))) else {
        return source.to_string();
    };
    let line = source[..at].rfind('\n').map_or(0, |k| k + 1);
    let (mut above, mut rest) = (String::new(), source[line..].to_string());
    while let Some(k) = rest.find("    typedef struct {") {
        let Some(end) = rest[k..].find('}').and_then(|j| rest[k + j..].find(";\n").map(|m| k + j + m + 2)) else { break };
        above.push_str(rest[k..end].trim_start());
        rest.replace_range(k..end, "");
    }
    format!("{}{above}{rest}", &source[..line])
}

fn member(e: &E, frame: &str) -> Option<String> {
    match e {
        E::Mem(p, m, false) if **p == id(frame) => Some(m.clone()),
        _ => None,
    }
}

/// `(&a)->m` is `a.m`, `*&a` is `a`.
fn direct(e: E) -> E {
    match map_kids(e, &mut direct) {
        E::Mem(p, m, true) => match *p {
            E::Un("&", a) => E::Mem(a, m, false),
            p => E::Mem(Box::new(p), m, true),
        },
        E::Un("*", p) => match *p {
            E::Un("&", a) => *a,
            p => E::Un("*", Box::new(p)),
        },
        e => e,
    }
}

/// Every local that is set once, in some list, to what `fits`, and is only read behind that there.
fn fold(body: &mut Vec<S>, d: &Draft, fits: &dyn Fn(&str, &E) -> bool) {
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut reads: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if matches!(**a, E::Id(_)) => *sets.entry(super::c_tree::show(a)).or_default() += 1,
        E::Id(n) => *reads.entry(n.clone()).or_default() += 1,
        _ => {}
    });
    for v in &d.locals {
        if sets.get(&v.name) == Some(&1) {
            put(body, &v.name, reads[&v.name] - 1, fits);
        }
    }
}

fn count(s: &[S], x: &str) -> usize {
    let mut n = 0;
    each_expr(s, &mut |e| n += (*e == id(x)) as usize);
    n
}

fn put(list: &mut Vec<S>, x: &str, reads: usize, fits: &dyn Fn(&str, &E) -> bool) -> bool {
    let Some(k) = list.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(x))) else {
        return list.iter_mut().any(|s| bodies_mut(s).into_iter().any(|b| put(b, x, reads, fits)));
    };
    let S::Expr(E::Asg(_, _, v)) = list[k].clone() else { return false };
    if !fits(x, &v) || count(&list[k + 1..], x) != reads {
        return false;
    }
    let last = (k + 1..list.len()).rev().find(|&j| count(&list[j..=j], x) > 0).unwrap_or(k);
    // the address of a place stays what it is whatever is stored there
    let fixed = matches!(bare(&v), E::Un("&", _) | E::Num(..));
    if !fixed && writes(&list[k + 1..=last]).0.iter().any(|n| uses(&v, n)) {
        return false;
    }
    let mut rest = list.split_off(k + 1);
    list.pop();
    map_body(&mut rest, &mut |e| subst(e, x, &v));
    list.extend(rest);
    true
}

/// `if (!(two31 <= f)) { w = (s32) f; } else { w = (s32) (f - two31) | 0x80000000; }`
fn unsigned(list: &mut Vec<S>) {
    for s in list.iter_mut() {
        let made = match s {
            S::If(c, a, b) => match (&a[..], &b[..]) {
                ([S::Expr(E::Asg("=", w, x))], [S::Expr(E::Asg("=", z, y))]) if w == z => {
                    let small = |e: &E| match e {
                        E::Cast(t, v) if t.base == "s32" && t.ptr == 0 && matches!(**v, E::Id(_)) => Some((**v).clone()),
                        _ => None,
                    };
                    let large = |e: &E, v: &E| match bare(e) {
                        E::Bin("|", p, k) if matches!(**k, E::Num(0x8000_0000 | -0x8000_0000, _)) => matches!(bare(p), E::Bin("-", f, _) if **f == *v),
                        _ => false,
                    };
                    let one = small(x).filter(|v| large(y, v)).or_else(|| small(y).filter(|v| large(x, v)));
                    one.filter(|v| matches!(v, E::Id(n) if uses(c, n))).map(|v| S::Expr(E::Asg("=", w.clone(), Box::new(cast(Ty::of("u32"), v)))))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(new) = made {
            *s = new;
        }
        bodies_mut(s).into_iter().for_each(unsigned);
    }
}

/// `do { x; } while (0)` and plain blocks, opened: a search puts them there to keep statements apart.
fn opened(list: &mut Vec<S>) {
    let mut out = vec![];
    for mut s in std::mem::take(list) {
        bodies_mut(&mut s).into_iter().for_each(opened);
        match s {
            S::Do(b, E::Num(0, _)) if !leaves(&b) => out.extend(b),
            S::Block(b) if !b.iter().any(|s| matches!(s, S::Decl(_) | S::Raw(_))) => out.extend(b),
            s => out.push(s),
        }
    }
    *list = out;
}

/// Whether a `break` or `continue` in the list is the one of the loop around it.
fn leaves(list: &[S]) -> bool {
    list.iter().any(|s| match s {
        S::Break | S::Continue => true,
        S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => false,
        s => bodies(s).into_iter().any(|b| leaves(b)),
    })
}

/// Tests of a literal zero, and labels nothing jumps to.
fn settled(list: &mut Vec<S>, jumps: &BTreeSet<String>) {
    list.retain(|s| !matches!(s, S::If(E::Num(0, _), _, b) if b.is_empty()) && !matches!(s, S::Label(l) if !jumps.contains(l)));
    list.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| settled(b, jumps)));
}

fn targets(body: &[S]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each(body, &mut |s| if let S::Goto(l) = s {
        out.insert(l.clone());
    });
    out
}

/// `f(*s++, *t++);` steps its cursors behind the call.
fn steps(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(steps);
        let mut found = vec![];
        if let S::Expr(e @ E::Call(..)) = &list[k] {
            super::c_tree::walk(e, &mut |e| if let E::Un("*", p) = e {
                if let E::Post("++", n) = &**p {
                    if let E::Id(n) = &**n {
                        found.push(n.clone());
                    }
                }
            });
            found.retain(|n| count(&list[k..=k], n) == 1);
        }
        for n in &found {
            let was = E::Post("++", Box::new(id(n)));
            let mut one = vec![list[k].clone()];
            map_body(&mut one, &mut |e| swap(e, &was, &id(n)));
            list[k] = one.remove(0);
        }
        let steps: Vec<S> = found.iter().map(|n| S::Expr(E::Asg("+=", Box::new(id(n)), Box::new(num(1))))).collect();
        let n = steps.len();
        list.splice(k + 1..k + 1, steps);
        k += n + 1;
    }
}

fn swap(e: E, was: &E, by: &E) -> E {
    if e == *was {
        return by.clone();
    }
    map_kids(e, &mut |k| swap(k, was, by))
}

/// How a member is read once it is a local.
enum Now {
    Same,
    /// The word of a union with its bytes: the members' names.
    Word(String, String),
}

fn split(source: &[char], header: &[char], name: &str) -> Option<Text> {
    let mut d = load_plain(source, header, name)?;
    let mut body = std::mem::take(&mut d.body);
    opened(&mut body);
    let frame = d.locals.iter().find(|v| {
        let Some(r) = d.cx.unit.record(&v.ty) else { return false };
        let mut whole = 0;
        let mut parts = 0;
        each_expr(&body, &mut |e| {
            whole += (*e == id(&v.name)) as usize;
            parts += member(e, &v.name).is_some() as usize;
        });
        r.members.len() > 3 && parts > 3 && whole == parts
    })?.clone();
    let x = frame.name.clone();
    let members = d.cx.unit.record(&frame.ty)?.members.clone();
    let arrays: BTreeSet<String> = members.iter().filter(|m| !m.ty.dims.is_empty()).map(|m| m.name.clone()).collect();
    // pointers to members
    let mut to: BTreeMap<String, Vec<E>> = BTreeMap::new();
    each_expr(&body, &mut |e| if let E::Asg(_, a, v) = e {
        if let Some(m) = member(a, &x) {
            to.entry(m).or_default().push((**v).clone());
        }
    });
    let inside = |v: &E| match bare(v) {
        E::Un("&", a) => member(a, &x).is_some(),
        a => member(a, &x).is_some_and(|m| arrays.contains(&m)),
    };
    for m in members.iter().filter(|m| m.ty.ptr > 0) {
        let Some([v]) = to.get(&m.name).map(|v| &v[..]) else { continue };
        if inside(v) {
            let place = E::Mem(Box::new(id(&x)), m.name.clone(), false);
            clear(&mut body, &place);
            map_body(&mut body, &mut |e| swap(e, &place, v));
        }
    }
    let fixed = |n: &str, v: &E| inside(v) || matches!(v, E::Num(..)) && !d.cx.vars.get(n).is_some_and(|t| t.is_float()) || n.starts_with("__") && matches!(bare(v), E::Id(_));
    fold(&mut body, &d, &fixed);
    map_body(&mut body, &mut direct);
    unsigned(&mut body);
    for _ in 0..3 {
        let jumps = targets(&body);
        settled(&mut body, &jumps);
    }
    steps(&mut body);
    // the members as locals
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut large: BTreeSet<String> = BTreeSet::new();
    each_expr(&body, &mut |e| {
        used.extend(member(e, &x));
        if let E::Asg("=", a, v) = e {
            if let (E::Mem(p, _, false), E::Cast(t, _)) = (&**a, &**v) {
                if t.base == "u32" {
                    large.extend(member(p, &x));
                }
            }
        }
    });
    let mut taken: BTreeSet<String> = d.cx.vars.keys().cloned().collect();
    taken.extend(d.cx.unit.globals.keys().cloned());
    let mut new: Vec<Var> = vec![];
    let mut now: BTreeMap<String, (E, Now)> = BTreeMap::new();
    for (k, m) in members.iter().enumerate() {
        if !used.contains(&m.name) {
            continue;
        }
        let mut n = m.name.clone();
        while !taken.insert(n.clone()) {
            n = format!("frame_{n}");
        }
        let mut ty = Ty { quals: String::new(), ..m.ty.clone() };
        let mut how = Now::Same;
        if let Some(r) = d.cx.unit.record(&m.ty).filter(|r| r.size == 4 && r.members.len() == 2 && r.members.iter().all(|p| p.at == 0)) {
            let word = r.members.iter().find(|p| p.ty.dims.is_empty() && p.ty.ptr == 0 && d.cx.unit.size(&p.ty) == Some(4));
            let bytes = r.members.iter().find(|p| p.ty.dims == [4] && matches!(p.ty.base.as_str(), "u8" | "unsigned char"));
            if let (Some(w), Some(b)) = (word, bytes) {
                ty = Ty::of(if large.contains(&m.name) { "u32" } else { &w.ty.base });
                how = Now::Word(w.name.clone(), b.name.clone());
            }
        }
        let size = d.cx.unit.size(&m.ty)?;
        let behind = members.get(k + 1).filter(|p| !used.contains(&p.name)).map_or(0, |p| d.cx.unit.size(&p.ty).unwrap_or(0));
        let mut place = id(&n);
        if size == 4 && behind >= 8 && ty.ptr == 0 && ty.dims.is_empty() {
            let kind = format!("PaddedWord{}", new.len());
            d.above.push(format!("typedef struct {{\n    {};\n    s32 pad[{}];\n}} {kind};", ty.declare("value"), behind / 4));
            ty = Ty::of(&kind);
            place = E::Mem(Box::new(place), "value".into(), false);
        }
        now.insert(m.name.clone(), (place, how));
        new.push(Var { ty, name: n, init: None, storage: String::new() });
    }
    map_body(&mut body, &mut |e| taken_out(e, &x, &now));
    let mut left = 0;
    each_expr(&body, &mut |e| left += (*e == id(&x)) as usize);
    if left > 0 {
        return None;
    }
    let at = d.locals.iter().position(|v| v.name == x)?;
    d.locals.splice(at..=at, new);
    d.body = body;
    Some(render(source, &d))
}

fn clear(list: &mut Vec<S>, place: &E) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == *place));
    list.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| clear(b, place)));
}

fn taken_out(e: E, x: &str, now: &BTreeMap<String, (E, Now)>) -> E {
    if let E::Mem(p, part, false) = &e {
        if let Some((place, Now::Word(word, bytes))) = member(p, x).and_then(|m| now.get(&m)) {
            if part == word {
                return place.clone();
            }
            if part == bytes {
                return cast(Ty::to("u8"), E::Un("&", Box::new(place.clone())));
            }
        }
    }
    if let Some((place, _)) = member(&e, x).and_then(|m| now.get(&m)) {
        return place.clone();
    }
    map_kids(e, &mut |k| taken_out(k, x, now))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    let text: String = source.iter().collect();
    let Some(plain) = split(&cs(&hoisted(&text, &n)), header, &n) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, made) in typed_record_loops::variants(&plain, name, header, asm).into_iter().take(8).chain([(vec![], plain.clone())]) {
        if !out.iter().any(|o| o.1 == made) {
            out.push((cs(FAMILY), made));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "frame_struct_split_typed.variants" {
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

    const DRAFT: &str = "typedef union {\n    s32 word;\n    u8 bytes[4];\n} Shade;\ntypedef struct {\n    f32 x, y;\n} Pair;\nvoid put(Pair *, u8, u8);\nvoid draw(f32 a, f32 b) {\n    s32 once;\n    struct {\n        volatile Shade shade;\n        u8 pad[12];\n        Pair ends[2];\n        Shade r;\n        Shade * volatile rPtr;\n        s32 n;\n    } frame;\n    typedef struct { f32 v[2]; } Two;\n    Shade *rp;\n    f32 two31;\n\n    two31 = 2147483648.0f;\n    frame.rPtr = &frame.r;\n    frame.n = 0;\n    do {\nagain:\n        frame.r.word = (s32) a;\n        rp = frame.rPtr;\n        frame.ends[0].x = a;\n        frame.ends[1].y = a;\n        if (!(two31 <= b)) {\n            frame.shade.word = (s32) b;\n        } else {\n            frame.shade.word = (s32) (b - two31) | 0x80000000;\n        }\n        put(frame.ends, rp->bytes[3], frame.shade.bytes[3]);\n        do { once = 0; } while (0);\n        if (once) goto again;\n        frame.n++;\n    } while (frame.n < 4);\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &[], &cs("addiu $s0, $s0, 1\njr $ra\n")).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn every_member_is_a_local_and_the_scaffolding_goes() {
        let out = all(DRAFT);
        let one = out.last().unwrap();
        assert!(!one.contains("frame") && !one.contains("volatile") && !one.contains("goto") && !one.contains("once"), "{one}");
        assert!(one.contains("    u32 value;\n    s32 pad[3];\n} PaddedWord0;") && one.contains("    PaddedWord0 shade;\n    Pair ends[2];\n    s32 r;\n    s32 n;\n"), "{one}");
        assert!(one.contains("        r = (s32) a;\n") && one.contains("shade.value = (u32) b;"), "{one}");
        assert!(one.contains("put(ends, ((u8 *) &r)[3], ((u8 *) &shade.value)[3]);"), "{one}");
        assert!(one.find("Two;").unwrap() < one.find("void draw(").unwrap(), "{one}");
    }

    #[test]
    fn a_struct_handed_on_whole_stays() {
        assert!(all(&DRAFT.replace("put(frame.ends,", "put(&frame,")).is_empty());
    }
}
