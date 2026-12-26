//! Rust-only repair: display-list packets whose words arms of an `if` chain share, written whole in every arm as the
//! SDK's macros.
//!
//! ```text
//! if (flags & 2) { v = K1; op = 0xE5000000; }      if (flags & 2) {
//! else { if (flags & 4) { h = 0xF0000000;              gSPTextureRectangleFlip(cur++, x * 4, .., 0x1000, 0x400);
//!            goto L; }                             } else if (flags & 4) {
//!        h = 0x10000000;                               gSPTextureRectangle(cur++, x * 4, .., 0xF000, 0x400);
//!     L: v = h | 0x400;                        ->  } else {
//!        op = 0xE4000000; }                            gSPTextureRectangle(cur++, x * 4, .., 0x1000, 0x400);
//! cur += 8; FIELD(cur, 0) = A | op; ..             }
//! FIELD(cur, 0x14) = v; return;
//! ```
//!
//! GCC's jump2 merges the ends of arms that write the same words, so m2c shows one tail reached by gotos, with the
//! words that differ (the opcode, a pair of steps) in locals. Each path to the function's end is followed here: a jump
//! becomes the statements from its label on, what stands after an `if` whose arms leave, or that set such a local in
//! every arm, moves into them, and the locals' values are written into the words. `gbi_macro_commands` then reads each
//! arm's packets as macros.
//!
//! The second rewrite is the clipped twin of a rectangle: `if (inside the screen) { gSPTextureRectangle(..); } else {
//! words with x & (~(s16)x >> 31) & 0xFFC, and the texture's start moved by nested ifs }` is the SDK's
//! `gSPScisTextureRectangle` with the same arguments. That it has the same corners is checked on the first word.
//!
//! A JSON rule cannot say it: the paths go through labels inside sibling arms of any depth, and a word's value is put
//! together from locals set along them. Proposals; the byte judge decides.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "joined_packet_tails",
    families: &["joined_packet_tails", "clipped_rectangle_twin"],
    needs: &["source", "name", "header"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
const FAMILY: &str = "joined_packet_tails";
const CLIPPED: &str = "clipped_rectangle_twin";
/// Statements a function may grow to.
const MOST: usize = 9000;

const SCISSORED: &str = "#ifndef gSPScisTextureRectangle\n#define __CLIP_MAX(a, b) ((a) > (b) ? (a) : (b))\n#define __CLIP_MIN(a, b) ((a) < (b) ? (a) : (b))\n#define gSPScisTextureRectangle(pkt, xl, yl, xh, yh, tile, s, t, dsdx, dtdy) { Gfx *_g = (Gfx *)(pkt); \
_g->words.w0 = (_SHIFTL(0xE4, 24, 8) | _SHIFTL(__CLIP_MAX((s16)(xh), 0), 12, 12) | _SHIFTL(__CLIP_MAX((s16)(yh), 0), 0, 12)); \
_g->words.w1 = (_SHIFTL((tile), 24, 3) | _SHIFTL(__CLIP_MAX((s16)(xl), 0), 12, 12) | _SHIFTL(__CLIP_MAX((s16)(yl), 0), 0, 12)); \
gImmp1(pkt, 0xE1, (_SHIFTL(((s) - (((s16)(xl) < 0) ? (((s16)(dsdx) < 0) ? (__CLIP_MAX((((s16)(xl) * (s16)(dsdx)) >> 7), 0)) : (__CLIP_MIN((((s16)(xl) * (s16)(dsdx)) >> 7), 0))) : 0)), 16, 16) | \
_SHIFTL(((t) - (((yl) < 0) ? (((s16)(dtdy) < 0) ? (__CLIP_MAX((((s16)(yl) * (s16)(dtdy)) >> 7), 0)) : (__CLIP_MIN((((s16)(yl) * (s16)(dtdy)) >> 7), 0))) : 0)), 0, 16))); \
gImmp1(pkt, 0xF1, (_SHIFTL((dsdx), 16, 16) | _SHIFTL((dtdy), 0, 16))); }\n#endif\n";

fn is_id(e: &E, n: &str) -> bool {
    matches!(e, E::Id(x) if x == n)
}

/// The plain local an assignment statement sets, with its value.
fn sets(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// A store of a word through a pointer: the place's address and the word.
fn word_store(s: &S) -> Option<(&E, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Un("*", p) => Some((p, v)),
            E::Index(p, _) => Some((p, v)),
            _ => None,
        },
        _ => None,
    }
}

fn assigned(body: &[S]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) => {
            if let E::Id(n) = &**a {
                out.insert(n.clone());
            }
        }
        _ => {}
    });
    out
}

/// What every path through `body` sets.
fn always(body: &[S]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for s in body {
        if let Some((n, _)) = sets(s) {
            out.insert(n.to_string());
        }
        if let S::If(_, a, b) = s {
            out.extend(always(a).intersection(&always(b)).cloned());
        }
    }
    out
}

fn leaves(body: &[S]) -> bool {
    match body.last() {
        Some(S::Return(_) | S::Goto(_)) => true,
        Some(S::If(_, a, b)) => leaves(a) && leaves(b),
        _ => false,
    }
}

fn jumps(s: &S) -> bool {
    let mut any = false;
    each(std::slice::from_ref(s), &mut |x| any |= matches!(x, S::Goto(_) | S::Label(_) | S::Return(_)));
    any
}

/// An `if` whose every jump lands in it, and that nothing outside jumps into, with no way out of the function.
fn closed(s: &S) -> bool {
    closed_list(std::slice::from_ref(s))
}

fn closed_list(list: &[S]) -> bool {
    let (mut to, mut at, mut returns) = (BTreeSet::new(), BTreeSet::new(), false);
    each(list, &mut |x| match x {
        S::Goto(l) => {
            to.insert(l.clone());
        }
        S::Label(l) => {
            at.insert(l.clone());
        }
        S::Return(_) => returns = true,
        _ => {}
    });
    !returns && !to.is_empty() && to == at
}

/// Locals read where no assignment before in the lists around the read gives the value.
fn escaping(list: &[S], known: &BTreeSet<String>, out: &mut BTreeSet<String>) {
    let mut known = known.clone();
    for s in list {
        let set = sets(s).map(|(n, _)| n.to_string());
        for e in own(s) {
            let e = match (e, &set) {
                (E::Asg("=", _, v), Some(_)) => v,
                _ => e,
            };
            walk(e, &mut |x| {
                if let E::Id(n) = x {
                    if !known.contains(n) {
                        out.insert(n.clone());
                    }
                }
            });
        }
        let nested = bodies(s);
        let looped = !matches!(s, S::If(..) | S::Block(_));
        for b in &nested {
            let inner = if looped { BTreeSet::new() } else { known.clone() };
            escaping(b, &inner, out);
        }
        if !nested.is_empty() {
            let mut changed = BTreeSet::new();
            nested.iter().for_each(|b| changed.extend(assigned(b)));
            known.retain(|n| !changed.contains(n));
        }
        known.extend(set);
    }
}

fn size(body: &[S]) -> usize {
    let mut n = 0;
    each(body, &mut |_| n += 1);
    n
}

struct Paths<'a> {
    tails: BTreeMap<String, Vec<S>>,
    locals: &'a BTreeSet<String>,
    made: usize,
    depth: usize,
    /// `if (a) { ..; goto L; } if (b) { ..; L: .. }` is done with where the last of its jumps lands.
    grouped: bool,
}

/// What runs from each label to the function's end.
fn tails(list: &[S], after: &[S], out: &mut BTreeMap<String, Vec<S>>) {
    for (k, s) in list.iter().enumerate() {
        let rest = || [&list[k + 1..], after].concat();
        match s {
            S::Label(l) => {
                out.insert(l.clone(), rest());
            }
            S::If(_, a, b) => {
                if jumps(s) {
                    let rest = rest();
                    tails(a, &rest, out);
                    tails(b, &rest, out);
                }
            }
            S::Block(a) if jumps(s) => tails(a, &rest(), out),
            _ => {}
        }
    }
}

impl Paths<'_> {
    /// `list` and what runs after it, each path to its end.
    fn path(&mut self, list: &[S], before: &BTreeSet<String>) -> Option<Vec<S>> {
        self.depth += 1;
        if self.depth > 60 {
            return None;
        }
        let mut out: Vec<S> = vec![];
        let mut before = before.clone();
        let mut done = 0;
        for (k, s) in list.iter().enumerate() {
            if k < done {
                continue;
            }
            self.made += size(std::slice::from_ref(s));
            if self.made > MOST {
                return None;
            }
            let rest = &list[k + 1..];
            match s {
                S::Label(_) => continue,
                S::Goto(l) => {
                    let tail = self.tails.get(l)?.clone();
                    out.extend(self.path(&tail, &before)?);
                    self.depth -= 1;
                    return Some(out);
                }
                S::Return(_) => {
                    out.push(s.clone());
                    self.depth -= 1;
                    return Some(out);
                }
                S::If(c, a, b) => {
                    let carried = || {
                        let both: BTreeSet<String> = always(a).intersection(&always(b)).filter(|n| self.locals.contains(*n) && !before.contains(*n)).cloned().collect();
                        !both.is_empty() && rest.iter().take_while(|s| !matches!(s, S::If(..))).any(|s| word_store(s).is_some_and(|(_, v)| both.iter().any(|n| uses(v, n))))
                    };
                    let inside = assigned(std::slice::from_ref(s));
                    let words_need = rest.iter().take_while(|s| !matches!(s, S::If(..))).any(|s| word_store(s).is_some_and(|(_, v)| inside.iter().any(|n| !before.contains(n) && uses(v, n))));
                    if closed(s) && !words_need {
                        // its jumps meet again at its end: what follows stays one
                        let whole = std::mem::take(&mut self.tails);
                        tails(std::slice::from_ref(s), &[], &mut self.tails);
                        let a = self.path(a, &before);
                        let b = self.path(b, &before);
                        self.tails = whole;
                        out.push(S::If(c.clone(), a?, b?));
                        before.extend(assigned(std::slice::from_ref(s)));
                        continue;
                    }
                    let group = (k + 2..=list.len()).filter(|_| self.grouped && jumps(s)).find(|&m| m - k < list.len() && closed_list(&list[k..m]));
                    if let Some(m) = group {
                        let set = assigned(&list[k..m]);
                        let read = list[m..].iter().take_while(|s| !matches!(s, S::If(..))).any(|s| word_store(s).is_some_and(|(_, v)| set.iter().any(|n| !before.contains(n) && uses(v, n))));
                        if !read {
                            let whole = std::mem::take(&mut self.tails);
                            tails(&list[k..m], &[], &mut self.tails);
                            let once = self.path(&list[k..m], &before);
                            self.tails = whole;
                            out.extend(once?);
                            before.extend(set);
                            done = m;
                            continue;
                        }
                    }
                    if jumps(s) || !self.grouped && carried() {
                        let a = self.path(&[&a[..], rest].concat(), &before)?;
                        let b = self.path(&[&b[..], rest].concat(), &before)?;
                        out.push(S::If(c.clone(), a, b));
                        self.depth -= 1;
                        return Some(out);
                    }
                    out.push(s.clone());
                }
                // a loop whose jumps all land in its body
                S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) if jumps(s) && self.grouped && closed(s) => {
                    let mut whole = s.clone();
                    let inside: BTreeSet<String> = before.difference(&assigned(std::slice::from_ref(s))).cloned().collect();
                    for b in bodies_mut(&mut whole) {
                        let outer = std::mem::take(&mut self.tails);
                        tails(b, &[], &mut self.tails);
                        let once = self.path(b, &inside);
                        self.tails = outer;
                        *b = once?;
                    }
                    out.push(whole);
                }
                S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..) | S::Block(_) if jumps(s) => return None,
                _ => out.push(s.clone()),
            }
            before.extend(assigned(std::slice::from_ref(s)));
        }
        self.depth -= 1;
        Some(out)
    }
}

fn loads(e: &E) -> bool {
    let mut any = false;
    walk(e, &mut |x| any |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("*" | "++" | "--", _) | E::Index(..) | E::Mem(..)));
    any
}

/// The value of a constant expression of `|`, `<<`, `*` and signs, folded where it stands.
fn folded(e: E) -> E {
    let e = map_kids(e, &mut folded);
    match &e {
        E::Bin(op, a, b) => match (&**a, op, &**b) {
            (E::Num(a, _), &"|", E::Num(b, _)) => {
                let v = (a | b) & 0xFFFF_FFFF;
                E::Num(v, format!("0x{v:X}"))
            }
            _ => e,
        },
        _ => e,
    }
}

/// The locals of a list that ends the function whose value only packet words read, written into them.
fn carried_in(list: &mut Vec<S>, locals: &BTreeSet<String>, cursors: &BTreeSet<String>) {
    let mut k = 0;
    while k < list.len() {
        let found = sets(&list[k]).map(|(n, v)| (n.to_string(), v.clone()));
        if let Some((n, v)) = found {
            let after = &list[k + 1..];
            let own_cursor = cursors.iter().any(|c| uses(&v, c)) && word_places(after, &n);
            // up to where the local is set again
            let until = after.iter().position(|s| assigned(std::slice::from_ref(s)).contains(&n)).unwrap_or(after.len());
            let again = after.get(until).is_some_and(|s| sets(s).is_none());
            let live = &after[..(until + 1).min(after.len())];
            let mut all = 0;
            each_expr(live, &mut |e| all += is_id(e, &n) as usize);
            all -= (until < after.len()) as usize;
            let mut words = 0;
            for s in live {
                let v = match (word_store(s), sets(s)) {
                    (Some((_, v)), _) => v,
                    (_, Some((m, v))) if locals.contains(m) => v,
                    _ => continue,
                };
                walk(v, &mut |e| words += is_id(e, &n) as usize);
            }
            let mut changed = assigned(&after[..until]);
            changed.retain(|m| uses(&v, m));
            if locals.contains(&n) && !own_cursor && !again && all > 0 && words == all && all <= 2 && !loads(&v) && changed.is_empty() && !uses(&v, &n) {
                let end = (k + 1 + until + 1).min(list.len());
                for s in list[k + 1..end].iter_mut() {
                    if let S::Expr(E::Asg("=", _, w)) = s {
                        let old = std::mem::replace(&mut **w, num(0));
                        **w = folded(subst(old, &n, &v));
                    }
                }
                list.remove(k);
                k = 0;
                continue;
            }
        }
        k += 1;
    }
    for s in list.iter_mut() {
        if let S::If(_, a, b) = s {
            carried_in(a, locals, cursors);
            carried_in(b, locals, cursors);
        }
    }
}

/// Whether a word goes to an address made from `n`.
fn word_places(list: &[S], n: &str) -> bool {
    list.iter().any(|s| word_store(s).is_some_and(|(p, _)| uses(p, n)))
}

/// `X * -0x10000 | X` and `X << 16 | X` after an F1 word as the two 16-bit fields they are.
fn step_words(body: &mut [S]) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            step_words(b);
        }
    }
    if !body.iter().any(|s| word_store(s).is_some_and(|(_, v)| matches!(v, E::Num(v, _) if *v as u32 == 0xF100_0000))) {
        return;
    }
    fn bare(e: &E) -> &E {
        match e {
            E::Cast(t, a) if ["s32", "u32"].iter().any(|n| *t == Ty::of(n)) => bare(a),
            _ => e,
        }
    }
    let low = |e: &E| matches!(e, E::Bin("&", _, m) if matches!(**m, E::Num(0xFFFF, _)));
    for s in body.iter_mut() {
        let S::Expr(E::Asg("=", a, w)) = s else { continue };
        if !matches!(**a, E::Un("*", _) | E::Index(..)) {
            continue;
        }
        let E::Bin("|", h, l) = bare(w) else { continue };
        let high = match bare(h) {
            E::Bin("<<", x, k) if matches!(**k, E::Num(16, _)) => (**x).clone(),
            E::Bin("*", x, k) if matches!(&**k, E::Num(-0x10000, _)) || matches!(&**k, E::Un("-", k) if matches!(**k, E::Num(0x10000, _))) => un("-", (**x).clone()),
            _ => continue,
        };
        let high = if low(&high) { let E::Bin("&", x, _) = high else { continue }; *x } else { high };
        let fields = |e: &E| matches!(e, E::Bin("<<" | "|", ..));
        if fields(bare(l)) || low(l) && !matches!(high, E::Un("-", _)) {
            continue;
        }
        let l = if low(l) { (**l).clone() } else { bin("&", (**l).clone(), E::Num(0xFFFF, "0xFFFF".into())) };
        **w = bin("|", bin("<<", high, E::Num(16, "0x10".into())), l);
    }
}

fn tidy(body: &mut Vec<S>, last: bool) {
    let n = body.len();
    for (k, s) in body.iter_mut().enumerate() {
        for b in bodies_mut(s) {
            tidy(b, last && k + 1 == n);
        }
        // the arm that only jumped to what follows
        if let S::If(c, a, b) = s {
            if a.is_empty() && !b.is_empty() {
                *c = not(c);
                std::mem::swap(a, b);
            }
        }
    }
    if last && body.last() == Some(&S::Return(None)) {
        body.pop();
    }
}

fn written(source: &[char], opening: usize, end: usize, body: &[S]) -> Text {
    let mut t: String = source[..opening].iter().collect();
    t.push_str("{\n");
    let decls = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    print(&body[..decls], 1, &mut t);
    if decls > 0 {
        t.push('\n');
    }
    print(&body[decls..], 1, &mut t);
    t.push('}');
    t.extend(&source[end..]);
    cs(&t)
}

/// Declarations of locals nothing mentions any more, and settings of ones nothing reads, dropped.
fn unread(body: &mut Vec<S>, locals: &BTreeSet<String>) {
    loop {
        let mut gone = BTreeSet::new();
        for n in locals {
            let (mut all, mut set) = (0, 0);
            each_expr(body, &mut |e| all += is_id(e, n) as usize);
            each(body, &mut |s| set += sets(s).is_some_and(|(m, v)| m == n && !has_call(v)) as usize);
            if all == set {
                gone.insert(n.clone());
            }
        }
        fn drop_sets(body: &mut Vec<S>, gone: &BTreeSet<String>) {
            body.retain(|s| !sets(s).is_some_and(|(n, _)| gone.contains(n)));
            for s in body.iter_mut() {
                for b in bodies_mut(s) {
                    drop_sets(b, gone);
                }
            }
        }
        let before = body.clone();
        drop_sets(body, &gone);
        for s in body.iter_mut() {
            if let S::Decl(v) = s {
                v.retain(|v| !gone.contains(&v.name) || v.init.is_some());
            }
        }
        body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
        if *body == before {
            return;
        }
    }
}

/// `if (v >= K) { v = K2; }` on a local nothing else reads any more.
fn unread_clamps(body: &mut Vec<S>, locals: &BTreeSet<String>) {
    for n in locals {
        let (mut all, mut own) = (0, 0);
        each_expr(body, &mut |e| all += is_id(e, n) as usize);
        let clamp = |s: &S| matches!(s, S::If(E::Bin(_, a, k), t, e) if is_id(a, n) && matches!(**k, E::Num(..)) && e.is_empty() && t.len() == 1 && sets(&t[0]).is_some_and(|(m, v)| m == n && matches!(v, E::Num(..))));
        for s in body.iter() {
            own += if clamp(s) { 2 } else { sets(s).is_some_and(|(m, v)| m == n && !loads(v) && !uses(v, n)) as usize };
        }
        if all == own && body.iter().any(clamp) {
            body.retain(|s| !clamp(s));
        }
    }
}

fn has_call(e: &E) -> bool {
    let mut any = false;
    walk(e, &mut |x| any |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    any
}

fn locals_of(func: &Func) -> BTreeSet<String> {
    let (mut out, mut taken) = (BTreeSet::new(), BTreeSet::new());
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            out.extend(v.iter().filter(|v| v.ty.dims.is_empty() && v.storage != "static").map(|v| v.name.clone()));
        }
    });
    each_expr(&func.body, &mut |e| {
        if let E::Un("&", a) = e {
            if let E::Id(n) = &**a {
                taken.insert(n.clone());
            }
        }
    });
    out.retain(|n| !taken.contains(n));
    out
}

/// The globals a display list is written through: pointers this function steps.
fn cursors_of(unit: &Unit, body: &[S], locals: &BTreeSet<String>) -> BTreeSet<String> {
    let set = assigned(body);
    let mut out = BTreeSet::new();
    for t in unit.tops.iter().filter(|t| t.is_extern) {
        out.extend(t.vars.iter().filter(|v| v.ty.ptr > 0 && v.ty.dims.is_empty() && set.contains(&v.name) && !locals.contains(&v.name)).map(|v| v.name.clone()));
    }
    out
}

/// A display-list pointer in the frame, whose address is passed on, as m2c steps it: `cur += 8; cur += 0x10;`.
fn slots_of(func: &Func, locals: &BTreeSet<String>) -> BTreeMap<String, Ty> {
    let mut stepped = BTreeSet::new();
    each_expr(&func.body, &mut |e| {
        if let E::Asg("+=", a, k) = e {
            if let (E::Id(n), E::Num(8, _)) = (&**a, &**k) {
                stepped.insert(n.clone());
            }
        }
    });
    let mut out = BTreeMap::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            out.extend(v.iter().filter(|v| v.ty.ptr > 0 && v.ty.dims.is_empty() && stepped.contains(&v.name) && !locals.contains(&v.name)).map(|v| (v.name.clone(), v.ty.clone())));
        }
    });
    out
}

/// The clipped arm's `gSPScisTextureRectangle`, from the plain arm's macro.
fn clipped(body: &mut Vec<S>, locals: &BTreeSet<String>) -> bool {
    let mut any = false;
    for s in body.iter_mut() {
        if let S::If(c, a, b) = s {
            any |= twin(c, a, b, locals);
        }
        for b in bodies_mut(s) {
            any |= clipped(b, locals);
        }
    }
    any
}

fn rectangle(s: &S) -> Option<&Vec<E>> {
    match s {
        S::Expr(E::Call(f, args)) if is_id(f, "gSPTextureRectangle") && args.len() == 10 => Some(args),
        _ => None,
    }
}

/// `x` of `x & (~(s16) x >> 31) & 0xFFC`.
fn clamp_operand(e: &E) -> Option<&E> {
    let E::Bin("&", a, m) = e else { return None };
    if !matches!(**m, E::Num(0xFFC | 0xFFF, _)) {
        return None;
    }
    let E::Bin("&", x, k) = &**a else { return None };
    let E::Bin(">>", _, by) = &**k else { return None };
    matches!(**by, E::Num(31, _)).then_some(&**x)
}

/// The words a statement writes: a store through a pointer, or a packet the reader left as raw words.
fn words_of(s: &S) -> Vec<&E> {
    match s {
        S::Expr(E::Call(f, args)) if is_id(f, "gRawWords") && args.len() == 3 => args[1..].iter().collect(),
        _ => word_store(s).map(|(_, v)| v).into_iter().collect(),
    }
}

fn twin(c: &mut E, a: &mut [S], b: &mut Vec<S>, locals: &BTreeSet<String>) -> bool {
    let Some(at) = a.iter().position(|s| rectangle(s).is_some()) else { return false };
    let args = rectangle(&a[at]).unwrap().clone();
    let E::Post("++", cursor) = &args[0] else { return false };
    let E::Id(cursor) = &**cursor else { return false };
    let cursor = &cursor.clone();
    // corners the condition works out on its way: only the arm where it holds has them
    let mut on_the_way: Vec<(String, E)> = vec![];
    walk(c, &mut |e| {
        if let E::Asg("=", n, v) = e {
            if let E::Id(n) = &**n {
                if locals.contains(n) {
                    on_the_way.push((n.clone(), (**v).clone()));
                }
            }
        }
    });
    let plain = |e: E| on_the_way.iter().rev().fold(e, |e, (n, v)| subst(e, n, v));
    let args: Vec<E> = args.into_iter().map(plain).collect();
    // the arm: its first cursor read, the word with the opcode, and the last F1 packet's second word
    let raw = |s: &S| matches!(s, S::Expr(E::Call(f, _)) if is_id(f, "gRawWords"));
    let Some(first) = b.iter().position(|s| raw(s) || sets(s).is_some_and(|(n, v)| locals.contains(n) && is_id(v, cursor))) else { return false };
    let opcode = |e: &E, k: i64| {
        let mut any = false;
        walk(e, &mut |x| any |= matches!(x, E::Num(v, _) if *v & 0xFFFF_FFFF == k));
        any
    };
    let mut known: Vec<(String, E)> = vec![];
    let mut corners = vec![];
    for s in b.iter() {
        if let Some((n, v)) = sets(s) {
            known.push((n.to_string(), known.iter().rev().fold(v.clone(), |e, (n, v)| subst(e, n, v))));
        }
        if let Some(v) = words_of(s).into_iter().find(|v| opcode(v, 0xE400_0000)) {
            walk(v, &mut |e| corners.extend(clamp_operand(e).cloned()));
            break;
        }
    }
    let full = |e: &E| show(&known.iter().rev().fold(e.clone(), |e, (n, v)| subst(e, n, v))).replace(['(', ')', ' '], "");
    if corners.len() != 2 || full(&corners[0]) != full(&args[3]) || full(&corners[1]) != full(&args[4]) {
        return false;
    }
    let Some(f1) = b.iter().rposition(|s| words_of(s).iter().any(|v| opcode(v, 0xF100_0000))) else { return false };
    let Some(last) = b.iter().rposition(|s| !words_of(s).is_empty()).filter(|&l| l >= f1) else { return false };
    let mut free = true;
    each(&b[first..=last], &mut |s| free &= !matches!(s, S::Goto(_) | S::Label(_) | S::Return(_) | S::Loop(_) | S::While(..)));
    each_expr(&b[first..=last], &mut |e| free &= !matches!(e, E::Call(f, _) if !is_id(f, "gRawWords")));
    if !free {
        return false;
    }
    let call = S::Expr(E::Call(Box::new(id("gSPScisTextureRectangle")), args.clone()));
    b.splice(first..=last, [call]);
    a[at] = S::Expr(E::Call(Box::new(id("gSPTextureRectangle")), args));
    // and the condition without them
    fn without(e: E, gone: &[(String, E)]) -> E {
        let e = map_kids(e, &mut |x| without(x, gone));
        match e {
            E::Comma(a, b) if matches!(&*a, E::Asg("=", n, _) if gone.iter().any(|(m, _)| is_id(n, m))) => *b,
            E::Comma(a, b) => match (*a, *b) {
                (E::Comma(x, y), b) => without(E::Comma(x, Box::new(E::Comma(y, Box::new(b)))), gone),
                (a, b) => E::Comma(Box::new(a), Box::new(b)),
            },
            e => e,
        }
    }
    let old = std::mem::replace(c, num(0));
    let old = without(old, &on_the_way);
    *c = on_the_way.iter().rev().fold(old, |e, (n, v)| subst(e, n, v));
    true
}

fn with_scissored(source: &[char], text: Text) -> Text {
    let text: String = text.into_iter().collect();
    if source.iter().collect::<String>().contains("define gSPScisTextureRectangle") {
        return cs(&text);
    }
    // after the macros it uses
    let at = ["#define gSPTextureRectangle(", "#define gImmp1("].iter().filter_map(|m| text.find(m)).max().and_then(|k| text[k..].find("#endif\n").map(|e| k + e + 7));
    match at {
        Some(at) => cs(&format!("{}{SCISSORED}{}", &text[..at], &text[at..])),
        None => cs(&text),
    }
}

fn twins(source: &[char], name: &str, header: &[char]) -> Option<Text> {
    let text: String = source.iter().collect();
    if !text.contains("gSPTextureRectangle(") || !text.contains(">> 0x1F") {
        return None;
    }
    let part = super::integer_repair_support::view(source, &cs(name))?;
    let (unit, func) = read(source, header, name)?;
    let locals = locals_of(&func);
    let mut body = func.body.clone();
    if !clipped(&mut body, &locals) {
        return None;
    }
    unread(&mut body, &locals);
    copied_cursors(&mut body, &cursors_of(&unit, &func.body, &locals), &locals);
    as_fields(&mut body, &text);
    Some(with_scissored(source, written(source, part.opening, func.end, &body)))
}

/// `n = t + K; cursor = n; .. *param = n;`: the last step through the cursor itself, as the other steps are.
fn copied_cursors(list: &mut Vec<S>, cursors: &BTreeSet<String>, locals: &BTreeSet<String>) {
    for k in 0..list.len() {
        let Some((n, v)) = sets(&list[k]).map(|(n, v)| (n.to_string(), v.clone())) else { continue };
        if !locals.contains(&n) || loads(&v) {
            continue;
        }
        let Some(to) = list[k + 1..].iter().position(|s| sets(s).is_some_and(|(c, v)| cursors.contains(c) && is_id(v, &n))).map(|p| k + 1 + p) else { continue };
        let cursor = sets(&list[to]).unwrap().0.to_string();
        let after = &list[to + 1..];
        let stored = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if is_id(v, &n) && matches!(**a, E::Un("*", _)));
        let mut uses_after = 0;
        each_expr(after, &mut |e| uses_after += is_id(e, &n) as usize);
        if uses_after != after.iter().filter(|s| stored(s)).count() || assigned(after).contains(&cursor) {
            continue;
        }
        for s in list[to + 1..].iter_mut() {
            if stored(s) {
                if let S::Expr(E::Asg(_, _, v)) = s {
                    **v = id(&cursor);
                }
            }
        }
        list[to] = asg(id(&cursor), v);
        list.remove(k);
        return copied_cursors(list, cursors, locals);
    }
}

/// `*(T *) ((s8 *) p + K)` in m2c's spelling, which the packet reader knows.
fn as_fields(body: &mut Vec<S>, text: &str) {
    if !text.contains("define M2C_FIELD") {
        return;
    }
    fn one(e: E) -> E {
        let e = map_kids(e, &mut one);
        if let E::Un("*", p) = &e {
            if let E::Cast(t, a) = &**p {
                if let E::Bin("+", b, k) = &**a {
                    if let E::Cast(c, b) = &**b {
                        if *c == Ty::to("s8") {
                            return E::Id(format!("M2C_FIELD({}, {}, {})", show(b), t.declare("").trim(), show(k)));
                        }
                    }
                }
            }
        }
        e
    }
    map_body(body, &mut one);
}

/// `n = x & 0xFFFF;` that only an F1 packet's word reads, written into it.
fn masked_steps(list: &mut Vec<S>, body: &[S]) -> bool {
    let mut any = false;
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            any |= masked_steps(b, body);
        }
    }
    let mut k = 0;
    while k < list.len() {
        let found = sets(&list[k]).filter(|(_, v)| matches!(v, E::Bin("&", x, m) if matches!(**x, E::Id(_)) && matches!(**m, E::Num(0xFFFF, _)))).map(|(n, v)| (n.to_string(), v.clone()));
        if let Some((n, v)) = found {
            let count = |b: &[S]| {
                let mut c = 0;
                each_expr(b, &mut |e| c += is_id(e, &n) as usize);
                c
            };
            let word = list[k + 1..].iter().position(|s| word_store(s).is_some_and(|(_, w)| matches!(w, E::Cast(..) | E::Bin("|", ..)) && uses(w, &n))).map(|p| k + 1 + p);
            if let Some(at) = word {
                if count(&list[at..at + 1]) + 1 == count(body) {
                    if let S::Expr(E::Asg(_, _, w)) = &mut list[at] {
                        let old = std::mem::replace(&mut **w, num(0));
                        **w = subst(old, &n, &v);
                    }
                    list.remove(k);
                    any = true;
                    continue;
                }
            }
        }
        k += 1;
    }
    any
}

/// `cur += 8; .. [0], [4]; cur += 0x10; .. [8]; cur += 0x18; .. [0xC]`: the draft of `t = cur; cur = t + 8;` and so on,
/// where the register of `t` and the global were taken for one: every step is from the first value.
fn steps_from_one_base(list: &mut Vec<S>, cursors: &BTreeSet<String>, made: &mut usize) {
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            steps_from_one_base(b, cursors, made);
        }
    }
    let step = |s: &S| match s {
        S::Expr(E::Asg("+=", a, v)) => match (&**a, &**v) {
            (E::Id(n), E::Num(v, _)) if cursors.contains(n) => Some((n.clone(), *v)),
            _ => None,
        },
        _ => None,
    };
    let Some(first) = list.iter().position(|s| step(s).is_some_and(|(_, k)| k == 8)) else { return };
    let (cursor, _) = step(&list[first]).unwrap();
    let steps: Vec<(usize, i64)> = list.iter().enumerate().filter_map(|(i, s)| step(s).filter(|(n, _)| *n == cursor).map(|(_, k)| (i, k))).collect();
    if steps.len() < 2 || steps.iter().enumerate().any(|(i, (_, k))| *k != 8 * (i as i64 + 1)) {
        return;
    }
    let mut plain = true;
    let mut others = 0;
    for s in &list[first..] {
        plain &= !matches!(s, S::If(..) | S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..));
        if step(s).is_none() {
            each_expr(std::slice::from_ref(s), &mut |e| others += matches!(e, E::Id(n) if *n == cursor) as usize);
            plain &= word_store(s).map_or(true, |(_, v)| !uses(v, &cursor)) && !assigned(std::slice::from_ref(s)).contains(&cursor);
        }
    }
    if !plain || others == 0 {
        return;
    }
    let base = "_pkt".to_string();
    *made += 1;
    for i in first..list.len() {
        list[i] = match step(&list[i]) {
            Some((_, k)) => asg(id(&cursor), bin("+", id(&base), E::Num(k, format!("0x{k:X}")))),
            None => {
                let mut one = vec![list[i].clone()];
                map_body(&mut one, &mut |e| subst(e, &cursor, &id(&base)));
                one.remove(0)
            }
        };
    }
    list.insert(first, asg(id(&base), id(&cursor)));
}

/// `cur += 8; .. [0] = a; .. [4] = b; .. t = cur;`: the same with one step. A packet written at the cursor and left
/// there would be written over through `t`, so the words go before the step.
fn lone_steps(list: &mut Vec<S>, cursors: &BTreeSet<String>, made: &mut usize) {
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            lone_steps(b, cursors, made);
        }
    }
    for k in 0..list.len() {
        let cursor = match &list[k] {
            S::Expr(E::Asg("+=", a, v)) => match (&**a, &**v) {
                (E::Id(n), E::Num(8, _)) if cursors.contains(n) => n.clone(),
                _ => continue,
            },
            _ => continue,
        };
        let mut named = (k + 1..list.len()).filter(|&i| {
            let mut any = false;
            each_expr(&list[i..i + 1], &mut |e| any |= is_id(e, &cursor));
            any
        });
        let (Some(a), Some(b), Some(copy)) = (named.next(), named.next(), named.next()) else { continue };
        let at = |i: usize| match word_store(&list[i]) {
            Some((E::Cast(_, p), v)) if !uses(v, &cursor) => match &**p {
                E::Bin("+", _, k) => match **k {
                    E::Num(k, _) => Some(k),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let packet = matches!((at(a), at(b)), (Some(0), Some(4)) | (Some(4), Some(0)));
        if packet && sets(&list[copy]).is_some_and(|(_, v)| is_id(v, &cursor)) {
            let step = list.remove(k);
            list.insert(b, step);
            *made += 1;
        }
    }
}

/// The source with the words as the packet reader takes them.
fn plain_words(source: &[char], name: &str, header: &[char]) -> Option<Text> {
    let part = super::integer_repair_support::view(source, &cs(name))?;
    let (_, func) = read(source, header, name)?;
    let mut body = func.body.clone();
    if !masked_steps(&mut body, &func.body) {
        return None;
    }
    step_words(&mut body);
    as_fields(&mut body, &source.iter().collect::<String>());
    Some(written(source, part.opening, func.end, &body))
}

/// The name and the arguments after the cursor of a statement that writes one packet through `cursor++`.
fn packet_call(s: &S) -> Option<(&str, &str, &[E])> {
    let S::Expr(E::Call(f, args)) = s else { return None };
    let (E::Id(f), Some(E::Post("++", c))) = (&**f, args.first()) else { return None };
    let E::Id(c) = &**c else { return None };
    Some((f, c, &args[1..]))
}

const BLOCK_LOAD: &str = "#ifndef __LOAD_BLOCK_8B\n#define __LOAD_BLOCK_8B(pkt, timg, fmt, width, height, pal, cms, cmt, masks, maskt, shifts, shiftt) { gDPSetTextureImage(pkt, fmt, 2, 1, timg); gDPSetTile(pkt, fmt, 2, 0, 0, 7, 0, cmt, maskt, shiftt, cms, masks, shifts); gDPLoadSync(pkt); \
{ Gfx *_g = (Gfx *)(pkt); _g->words.w0 = _SHIFTL(0xF3, 24, 8); _g->words.w1 = (_SHIFTL(7, 24, 3) | _SHIFTL(((((width) * (height) + 1) >> 1) - 1) < 0x7FF ? (((width) * (height) + 1) >> 1) - 1 : 0x7FF, 12, 12)); } \
gDPPipeSync(pkt); gDPSetTile(pkt, fmt, 1, (((width) + 7) >> 3), 0, 0, pal, cmt, maskt, shiftt, cms, masks, shifts); gDPSetTileSize(pkt, 0, 0, 0, ((width) - 1) << 2, ((height) - 1) << 2); }\n#endif\n";

/// Seven packets that load an 8-bit texture as one block (`gDPLoadTextureBlockS`), its texel count held to 0x7FF.
fn block_load(calls: &[(String, Vec<String>)], full: &dyn Fn(&str) -> String) -> Option<(String, Vec<String>)> {
    let names = ["gDPSetTextureImage", "gDPSetTile", "gDPLoadSync", "gRawWords", "gDPPipeSync", "gDPSetTile", "gDPSetTileSize"];
    if calls.iter().map(|c| c.0.as_str()).ne(names) {
        return None;
    }
    let (image, load, raw, render, size) = (&calls[0].1, &calls[1].1, &calls[3].1, &calls[5].1, &calls[6].1);
    let flat = |t: &str| t.replace(['(', ')', ' '], "").replace("s32", "").replace("0x", "");
    if image[1] != "2" || image[2] != "1" || load[1] != "2" || render[1] != "1" || image[0] != load[0] || load[0] != render[0] || load[6..] != render[6..] {
        return None;
    }
    if flat(&raw[0]) != "F3000000" || size[..3].iter().any(|a| a != "0") {
        return None;
    }
    let side = |t: &str| t.strip_suffix(" * 4").and_then(|t| t.strip_prefix('(')).and_then(|t| t.strip_suffix(" - 1)")).map(|t| t.to_string());
    let (w, h) = (side(&size[3])?, side(&size[4])?);
    if flat(&render[2]) != format!("{}+7>>3", flat(&w)) || flat(&full(&raw[1])) != format!("{}*{}+1>>1-1&FFF<<C|07000000", flat(&w), flat(&h)) {
        return None;
    }
    let mut args = vec![image[3].clone(), image[0].clone(), w, h];
    args.extend([5, 9, 6, 10, 7, 11, 8].iter().map(|&i| render[i].clone()));
    Some(("__LOAD_BLOCK_8B".into(), args))
}

/// Runs of single packets as the SDK's composite macros.
fn composites(list: &mut Vec<S>, body: &[S], locals: &BTreeSet<String>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < list.len() {
        for n in [7usize, 6] {
            if k + n > list.len() || packet_call(&list[k]).is_none() {
                continue;
            }
            let Some(calls) = list[k..k + n].iter().map(packet_call).collect::<Option<Vec<_>>>() else { continue };
            if calls.iter().any(|c| c.1 != calls[0].1) {
                continue;
            }
            let known: Vec<(String, E)> = list[..k].iter().filter_map(sets).filter(|(m, v)| locals.contains(*m) && !loads(v)).map(|(m, v)| (m.to_string(), v.clone())).collect();
            let count = |b: &[S], m: &str| {
                let mut c = 0;
                each_expr(b, &mut |e| c += is_id(e, m) as usize);
                c
            };
            // corners in locals that only these packets read
            let own: Vec<&(String, E)> = known.iter().filter(|(m, _)| count(&list[k..k + n], m) + 1 == count(body, m)).collect();
            let texts: Vec<(String, Vec<String>)> = calls.iter().map(|c| (c.0.to_string(), c.2.iter().map(|e| show(&own.iter().rev().fold(e.clone(), |e, (m, v)| subst(e, m, v)))).collect())).collect();
            let full = |t: &str| known.iter().rev().fold(t.to_string(), |t, (m, v)| if t.contains(m.as_str()) { t.replace(m.as_str(), &format!("({})", show(v))) } else { t });
            let found = super::block_packets_as_gbi_macros::composite(&texts).or_else(|| if n == 7 { block_load(&texts, &full) } else { None });
            if let Some((name, args)) = found {
                let cursor = calls[0].1.to_string();
                list.splice(k..k + n, [S::Expr(E::Call(Box::new(id(&name)), std::iter::once(E::Post("++", Box::new(id(&cursor)))).chain(args.iter().map(|a| id(a))).collect()))]);
                any = true;
                break;
            }
        }
        k += 1;
    }
    any
}

fn floating(e: &E, floats: &BTreeSet<String>) -> bool {
    let mut any = false;
    walk(e, &mut |x| any |= matches!(x, E::Flt(_)) || matches!(x, E::Id(n) if floats.contains(n)) || matches!(x, E::Cast(t, _) if ["f32", "f64"].iter().any(|n| *t == Ty::of(n))));
    any
}

/// The float work of a drawer above the cursor read, where C has it before the first macro.
fn conversions_first(list: &mut Vec<S>, params: &BTreeSet<String>, floats: &BTreeSet<String>, locals: &BTreeSet<String>) -> bool {
    let Some(read) = list.iter().position(|s| sets(s).is_some_and(|(c, v)| !locals.contains(c) && matches!(v, E::Un("*", _)) && params.iter().any(|q| uses(v, q)))) else { return false };
    let mut at = read;
    let mut late: BTreeSet<String> = BTreeSet::new();
    let mut k = read + 1;
    let mut any = false;
    while k < list.len() {
        let moves = sets(&list[k]).is_some_and(|(n, v)| locals.contains(n) && floating(v, floats) && !has_call(v) && !late.iter().any(|l| uses(v, l)));
        if moves {
            let s = list.remove(k);
            list.insert(at, s);
            at += 1;
            any = true;
        } else {
            if matches!(list[k], S::If(..)) {
                break;
            }
            late.extend(assigned(std::slice::from_ref(&list[k])));
        }
        k += 1;
    }
    any
}

/// `t = argN + E;`, the parameter not read again: `argN += E;`, and `(d + (d >> 31)) >> 1` as `d / 2`.
fn stepped_parameters(list: &mut Vec<S>, params: &BTreeSet<String>, locals: &BTreeSet<String>) {
    fn halves(e: E, list: &[S]) -> E {
        let e = map_kids(e, &mut |x| halves(x, list));
        if let E::Bin(">>", a, one) = &e {
            let mut a = &**a;
            while let E::Cast(_, x) = a {
                a = x;
            }
            if let (E::Bin("+", d, s), E::Num(1, _)) = (a, &**one) {
                if matches!(&**s, E::Bin(">>", x, k) if x == d && matches!(**k, E::Num(31, _))) {
                    let whole = match &**d {
                        E::Id(n) => list.iter().filter_map(sets).filter(|(m, _)| m == n).map(|(_, v)| v.clone()).last().unwrap_or((**d).clone()),
                        d => d.clone(),
                    };
                    return bin("/", whole, num(2));
                }
            }
        }
        e
    }
    for k in 0..list.len() {
        let Some((t, v)) = sets(&list[k]).map(|(t, v)| (t.to_string(), v.clone())) else { continue };
        let E::Bin("+", p, step) = &v else { continue };
        let E::Id(p) = &**p else { continue };
        let rest = &list[k + 1..];
        let mut again = false;
        each_expr(rest, &mut |e| again |= is_id(e, p));
        if !params.contains(p) || !locals.contains(&t) || again || uses(step, p) || assigned(rest).contains(&t) || list[..k].iter().any(|s| assigned(std::slice::from_ref(s)).contains(&t)) {
            continue;
        }
        let step = halves((**step).clone(), &list[..k]);
        let p = p.clone();
        list[k] = S::Expr(E::Asg("+=", Box::new(id(&p)), Box::new(step)));
        let mut tail = list.split_off(k + 1);
        map_body(&mut tail, &mut |e| subst(e, &t, &id(&p)));
        list.extend(tail);
    }
}

/// `v = argN;` at the top, the parameter not read again: the parameter itself.
fn copied_parameters(body: &mut Vec<S>, params: &BTreeMap<String, Ty>, types: &BTreeMap<String, Ty>) {
    let mut k = 0;
    while k < body.len() {
        match &body[k] {
            S::Decl(_) => k += 1,
            s => {
                let Some((v, E::Id(p))) = sets(s) else { return };
                let (v, p) = (v.to_string(), p.clone());
                let mut reads = 0;
                each_expr(body, &mut |e| reads += is_id(e, &p) as usize);
                if reads == 1 && params.get(&p).is_some_and(|t| types.get(&v) == Some(t)) {
                    body.remove(k);
                    map_body(body, &mut |e| subst(e, &v, &id(&p)));
                    for s in body.iter_mut() {
                        if let S::Decl(d) = s {
                            d.retain(|d| d.name != v);
                        }
                    }
                    let n = body.len();
                    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
                    k -= n - body.len();
                } else {
                    k += 1;
                }
            }
        }
    }
}

/// On a path's last list: `t = p + E;`, `p` not read again, as `p += E;` with `t` its new value.
fn stepped_in_place(list: &mut Vec<S>, body: &[S], names: &BTreeSet<String>) {
    let count = |b: &[S], n: &str| {
        let mut c = 0;
        each_expr(b, &mut |e| c += is_id(e, n) as usize);
        c
    };
    for k in 0..list.len() {
        let Some((t, E::Bin("+", p, step))) = sets(&list[k]) else { continue };
        let E::Id(p) = &**p else { continue };
        let (t, p, step) = (t.to_string(), p.clone(), step.clone());
        // every mention of the new local is here, and none of the old one below
        if t == p || !names.contains(&t) || !names.contains(&p) || uses(&step, &p) || count(&list[k + 1..], &p) > 0 || count(&list[k..], &t) != count(body, &t) {
            continue;
        }
        list[k] = S::Expr(E::Asg("+=", Box::new(id(&p)), step));
        let mut tail = list.split_off(k + 1);
        map_body(&mut tail, &mut |e| subst(e, &t, &id(&p)));
        list.extend(tail);
    }
}

/// A path's last macro with `(p + (E)) << 5` in it: `p += E;` before it, as the other arms have it.
fn stepped_corners(list: &mut Vec<S>, names: &BTreeSet<String>) {
    let Some(S::Expr(E::Call(f, args))) = list.last_mut() else { return };
    if !matches!(&**f, E::Id(f) if f.starts_with("gSPTextureRectangle")) || args.len() != 10 {
        return;
    }
    let mut steps = vec![];
    for k in [6, 7] {
        let E::Bin("<<", a, by) = &args[k] else { continue };
        let E::Bin("+", p, step) = &**a else { continue };
        let E::Id(n) = &**p else { continue };
        if !names.contains(n) || args.iter().enumerate().any(|(j, e)| j != k && uses(e, n)) || uses(step, n) || loads(step) || matches!(**step, E::Num(..)) {
            continue;
        }
        steps.push(S::Expr(E::Asg("+=", p.clone(), step.clone())));
        args[k] = bin("<<", (**p).clone(), (**by).clone());
    }
    let at = list.len() - 1;
    list.splice(at..at, steps);
}

fn last_lists(list: &mut Vec<S>, f: &mut dyn FnMut(&mut Vec<S>)) {
    f(list);
    if let Some(S::If(_, a, b)) = list.last_mut() {
        last_lists(a, f);
        last_lists(b, f);
    }
}

/// `v = C; if (..) { x = ..; v = C; } if (v | D)`: a test GCC works out early, where it is read.
fn early_tests(body: &mut Vec<S>, locals: &BTreeSet<String>) {
    for n in locals {
        let mut values: Vec<E> = vec![];
        let mut all = 0;
        each(body, &mut |s| {
            if let Some((_, v)) = sets(s).filter(|(m, _)| m == n) {
                values.push(v.clone());
            }
        });
        each_expr(body, &mut |e| all += is_id(e, n) as usize);
        if values.len() < 2 || all != values.len() + 1 || values.iter().any(|v| *v != values[0]) || loads(&values[0]) || !matches!(values[0], E::Bin("<" | ">" | "<=" | ">=" | "==" | "!=", ..)) {
            continue;
        }
        let value = values[0].clone();
        // whatever changes an operand works it out again
        let Some(first) = body.iter().position(|s| sets(s).is_some_and(|(m, _)| m == n)) else { continue };
        let Some(read) = body[first..].iter().position(|s| own(s).iter().any(|e| uses(e, n)) && sets(s).map_or(true, |(m, _)| m != n)).map(|k| first + k) else { continue };
        fn again(list: &[S], n: &str, value: &E) -> bool {
            let last = list.iter().rposition(|s| sets(s).is_some_and(|(m, _)| m == n));
            list.iter().enumerate().all(|(k, s)| {
                let touched = assigned(std::slice::from_ref(s)).iter().any(|m| uses(value, m));
                !touched || last.is_some_and(|l| l > k) || matches!(s, S::If(_, a, b) if again(a, n, value) && again(b, n, value))
            })
        }
        if !again(&body[first + 1..read], n, &value) {
            continue;
        }
        map_body(body, &mut |e| subst(e, n, &value));
        // the sets became `C = C;`
        fn drop_sets(list: &mut Vec<S>, value: &E) {
            list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, v)) if **a == *value && **v == *value));
            for s in list.iter_mut() {
                for b in bodies_mut(s) {
                    drop_sets(b, value);
                }
            }
        }
        drop_sets(body, &value);
    }
}

/// `if (x != K) { A } else { B }` with a chain in `A`: the equal case first.
fn equal_first(body: &mut [S]) {
    for s in body.iter_mut() {
        if let S::If(c, a, b) = s {
            if matches!(c, E::Bin("!=", _, k) if matches!(**k, E::Num(..))) && !b.is_empty() && matches!(a[..], [S::If(..)]) && !matches!(b[..], [S::If(..)]) {
                *c = not(c);
                std::mem::swap(a, b);
            }
        }
        for b in bodies_mut(s) {
            equal_first(b);
        }
    }
}

/// `(x & 0xC) == 0xC` as its two bits, each tested alone in the same chain.
fn two_bits(body: &mut Vec<S>) -> bool {
    fn one(e: E, any: &mut bool) -> E {
      let e = map_kids(e, &mut |x| one(x, any));
      match &e {
        E::Bin("==", a, k) => match (&**a, &**k) {
            (E::Bin("&", x, m), E::Num(k, _)) if matches!(**m, E::Num(m, _) if m == *k) && k.count_ones() == 2 => {
                *any = true;
                let low = k & -k;
                let bit = |b: i64| bin("&", (**x).clone(), E::Num(b, if b < 10 { b.to_string() } else { format!("0x{b:X}") }));
                bin("&&", bit(low), bit(k ^ low))
            }
            _ => e,
        },
        _ => e,
      }
    }
    let mut any = false;
    map_body(body, &mut |e| one(e, &mut any));
    any
}

/// `f(s32 arg0, s32 arg2)` as m2c writes a parameter the function never reads: with it.
fn all_parameters(text: &str, func: &Func) -> String {
    let numbers: Option<Vec<usize>> = func.params.iter().map(|v| v.name.strip_prefix("arg").and_then(|n| n.parse().ok())).collect();
    let Some(numbers) = numbers else { return text.to_string() };
    if func.params.iter().any(|v| v.ty == Ty::of("f64")) || numbers.last().map_or(true, |&n| n + 1 == numbers.len() || n > 16) || numbers.windows(2).any(|w| w[0] >= w[1]) {
        return text.to_string();
    }
    let mut list = vec![];
    for (k, v) in func.params.iter().enumerate() {
        let from = if k == 0 { 0 } else { numbers[k - 1] + 1 };
        list.extend((from..numbers[k]).map(|n| format!("s32 arg{n}")));
        list.push(v.ty.declare(&v.name));
    }
    let Some(open) = text.rfind(&format!("{}(", func.name)) else { return text.to_string() };
    let Some(close) = text[open..].find(") {").map(|e| open + e) else { return text.to_string() };
    format!("{}{}({}{}", &text[..open], func.name, list.join(", "), &text[close..])
}

/// A drawer whose packets are macros now, the rest of it as C has it: composite loads, the float work before the
/// cursor read, the parameters stepped in place and all there.
fn finished(source: &[char], name: &str, header: &[char], bits: bool) -> Option<Text> {
    let part = super::integer_repair_support::view(source, &cs(name))?;
    let (_, func) = read(source, header, name)?;
    let locals = locals_of(&func);
    let mut body = func.body.clone();
    let loaded = composites(&mut body, &func.body, &locals);
    let mut t: String = written(source, part.opening, func.end, &body).into_iter().collect();
    if loaded {
        // behind the single packets' macros
        let at = t.find("#ifndef gSPScisTextureRectangle").or_else(|| t.rfind("\n#endif\n").map(|k| k + 8))?;
        t = format!("{}{}{BLOCK_LOAD}{}", &t[..at], super::block_packets_as_gbi_macros::COMPOSITES, &t[at..]);
    }
    let source = cs(&t);
    let part = super::integer_repair_support::view(&source, &cs(name))?;
    let (_, func) = read(&source, header, name)?;
    let mut body = func.body.clone();
    unread(&mut body, &locals);
    let params: BTreeSet<String> = func.params.iter().map(|v| v.name.clone()).collect();
    let mut floats: BTreeSet<String> = func.params.iter().filter(|v| v.ty == Ty::of("f32")).map(|v| v.name.clone()).collect();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            floats.extend(v.iter().filter(|v| v.ty == Ty::of("f32") || v.ty == Ty::of("f64")).map(|v| v.name.clone()));
        }
    });
    unread_clamps(&mut body, &locals);
    conversions_first(&mut body, &params, &floats, &locals);
    stepped_parameters(&mut body, &params, &locals);
    if func.ret == Ty::of("void") {
        let kinds: BTreeMap<String, Ty> = func.params.iter().map(|v| (v.name.clone(), v.ty.clone())).collect();
        let mut types = BTreeMap::new();
        each(&func.body, &mut |s| {
            if let S::Decl(v) = s {
                types.extend(v.iter().filter(|v| locals.contains(&v.name)).map(|v| (v.name.clone(), v.ty.clone())));
            }
        });
        copied_parameters(&mut body, &kinds, &types);
        let words: BTreeSet<String> = types.iter().chain(&kinds).filter(|(_, t)| **t == Ty::of("s32")).map(|(n, _)| n.clone()).collect();
        let mut now = body.clone();
        last_lists(&mut now, &mut |l| {
            let whole = body.clone();
            stepped_in_place(l, &whole, &words);
        });
        body = now;
        last_lists(&mut body, &mut |l| stepped_corners(l, &words));
        early_tests(&mut body, &locals);
    }
    equal_first(&mut body);
    if bits && !two_bits(&mut body) {
        return None;
    }
    unread(&mut body, &locals);
    let t: String = written(&source, part.opening, func.end, &body).into_iter().collect();
    Some(cs(&all_parameters(&t, &func)))
}

/// What every arm of an `if` ends with, other than its packets' words, behind the `if`.
fn ends_once(body: &mut Vec<S>, pointers: &BTreeSet<String>, moved: &mut usize) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            ends_once(b, pointers, moved);
        }
    }
    for k in (0..body.len()).rev() {
        let mut end = vec![];
        if let S::If(_, a, b) = &mut body[k] {
            while a.last().is_some_and(|s| Some(s) == b.last() && word_store(s).is_none_or(|(p, _)| !pointers.iter().any(|n| uses(p, n))) && !leaves(std::slice::from_ref(s))) {
                end.extend(a.pop());
                b.pop();
            }
        }
        *moved += end.len();
        body.splice(k + 1..k + 1, end.into_iter().rev());
    }
}

/// The source with each path's packets written in its own arm; and with the arms' other ends written once.
fn arms(source: &[char], name: &str, header: &[char], grouped: bool) -> Option<(Text, Option<Text>)> {
    let part = super::integer_repair_support::view(source, &cs(name))?;
    let clean: String = part.clean[part.opening..part.end].iter().collect();
    if !clean.contains("goto ") {
        return None;
    }
    let (unit, func) = read(source, header, name)?;
    if func.ret != Ty::of("void") {
        return None;
    }
    let locals = locals_of(&func);
    let mut cursors = cursors_of(&unit, &func.body, &locals);
    let slots = slots_of(&func, &locals);
    cursors.extend(slots.keys().cloned());
    if cursors.is_empty() {
        return None;
    }
    let mut p = Paths { tails: BTreeMap::new(), locals: &locals, made: 0, depth: 0, grouped };
    tails(&func.body, &[], &mut p.tails);
    // a label in a loop or a switch has no tail here, so its jumps decline
    let params: BTreeSet<String> = func.params.iter().map(|v| v.name.clone()).collect();
    let mut body = p.path(&func.body, &params)?;
    let mut read_elsewhere = BTreeSet::new();
    escaping(&body, &BTreeSet::new(), &mut read_elsewhere);
    let carriers: BTreeSet<String> = locals.difference(&read_elsewhere).cloned().collect();
    carried_in(&mut body, &carriers, &cursors);
    step_words(&mut body);
    if grouped {
        lone_steps(&mut body, &cursors, &mut 0);
    }
    let mut based = 0;
    steps_from_one_base(&mut body, &cursors, &mut based);
    if based > 0 {
        if func.body.iter().any(|s| matches!(s, S::Decl(v) if v.iter().any(|v| v.name == "_pkt"))) {
            return None;
        }
        let at = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
        let slot = slots.values().next().cloned();
        let ty = slot.unwrap_or_else(|| unit.tops.iter().flat_map(|t| &t.vars).find(|v| cursors.contains(&v.name)).map_or(Ty::to("void"), |v| v.ty.clone()));
        body.insert(at, S::Decl(vec![Var { name: "_pkt".into(), ty, init: None, storage: String::new() }]));
    }
    tidy(&mut body, true);
    let (mut once, mut moved) = (body.clone(), 0);
    let pointers = locals.iter().chain(&cursors).cloned().chain(["_pkt".to_string()]).collect();
    ends_once(&mut once, &pointers, &mut moved);
    for b in [&mut body, &mut once] {
        unread(b, &locals);
        as_fields(b, &source.iter().collect::<String>());
    }
    if body == func.body || leaves(&func.body) && size(&body) > MOST {
        return None;
    }
    let text = |b: &[S]| written(source, part.opening, func.end, b);
    Some((text(&body), (moved > 0).then(|| text(&once))))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Out {
    let n: String = name.iter().collect();
    let text: String = source.iter().collect();
    let word = |w: &str| text.contains(w) || text.contains(&w.to_lowercase());
    if !["0xE4000000", "0xE5000000", "0xF5", "0xFD", "0xE1000000"].iter().any(|w| word(w)) {
        return vec![];
    }
    let mut out: Out = vec![];
    let mut add = |family: &str, t: Text| {
        if t != source && !out.iter().any(|x| x.1 == t) && out.len() < 10 {
            out.push((family.to_string(), t));
        }
    };
    let macros = |t: &[char]| -> Vec<Text> {
        // a cursor parameter's cast it cannot declare is no C
        super::gbi_macro_commands::variants(t, name, header).unwrap_or_default().into_iter().map(|v| v.1).filter(|t| !t.iter().collect::<String>().contains("extern void *(*(")).take(1).collect()
    };
    let (mut armed, once) = arms(source, &n, header, false).map_or((None, None), |(a, o)| (Some(a), o));
    let grouped = arms(source, &n, header, true).map(|a| a.0);
    armed = armed.or_else(|| grouped.clone());
    let plain = if armed.is_none() { plain_words(source, &n, header) } else { None };
    let start = armed.clone().or_else(|| plain.clone()).unwrap_or(source.to_vec());
    let mut made = macros(&start);
    if made.is_empty() {
        made.push(start);
    }
    for t in made {
        match twins(&t, &n, header) {
            Some(t) => {
                let t = macros(&t).into_iter().next().unwrap_or(t);
                if let Some(t) = finished(&t, &n, header, false) {
                    add(CLIPPED, t);
                }
                add(CLIPPED, t);
            }
            None if armed.is_some() => {
                for bits in [false, true] {
                    if let Some(t) = finished(&t, &n, header, bits) {
                        add(FAMILY, t);
                    }
                }
                add(FAMILY, t);
            }
            None => {}
        }
    }
    for t in armed.into_iter().chain(once).chain(grouped) {
        add(FAMILY, t);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "joined_packet_tails.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(f, t)| (f, t.into_iter().collect())).collect()
    }

    const HEAD: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\nextern void *cur;\nextern s32 flags;\n";

    const ARMS: &str = "void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3, s32 arg4, s32 arg5) {
    s32 v;
    s32 h;
    s32 op;
    s32 s;
    s32 off;

    s = arg4;
    off = arg2 < arg0;
    if (flags & 0x10) {
        arg0 = 3;
        off = arg2 < arg0;
    }
    if ((off | (arg3 < arg1)) == 0) {
        if (flags & 2) {
            v = 0x10000400;
            op = 0xE5000000;
        } else {
            if ((flags & 0xC) == 0xC) {
                s += arg2 - arg0;
                v = 0xF000FC00;
            } else {
                if (flags & 4) {
                    h = 0xF0000000;
                    goto block_7;
                }
                h = 0x10000000;
block_7:
                v = h | 0x400;
            }
            op = 0xE4000000;
        }
        cur += 8;
        M2C_FIELD(cur, s32 *, 0) = (s32) ((((arg2 * 4) & 0xFFF) << 0xC) | (((arg3 * 4) & 0xFFF) | op));
        M2C_FIELD(cur, s32 *, 4) = (s32) ((((arg0 * 4) & 0xFFF) << 0xC) | ((arg1 * 4) & 0xFFF));
        cur += 0x10;
        M2C_FIELD(cur, s32 *, 8) = 0xE1000000;
        cur += 0x18;
        M2C_FIELD(cur, s32 *, 0xC) = (s32) ((s << 0x15) | ((arg5 << 5) & 0xFFFF));
        M2C_FIELD(cur, s32 *, 0x10) = 0xF1000000;
        M2C_FIELD(cur, s32 *, 0x14) = v;
    }
}
";

    #[test]
    fn each_arm_writes_its_own_rectangle() {
        let out = run(&format!("{HEAD}{ARMS}"));
        let (family, t) = &out[0];
        assert_eq!(family, FAMILY);
        assert!(!t.contains("goto") && !t.contains("s32 op;") && !t.contains("s32 off;"), "{t}");
        assert!(t.contains("if (((arg2 < arg0) | (arg3 < arg1)) == 0) {"), "{t}");
        assert!(t.contains("gSPTextureRectangleFlip(cur++, arg0 * 4, arg1 * 4, arg2 * 4, arg3 * 4, 0, arg4 << 5, arg5 << 5, 0x1000, 0x400);"), "{t}");
        assert!(t.contains("arg4 += arg2 - arg0;\n            gSPTextureRectangle(cur++, arg0 * 4,") && t.contains("arg5 << 5, 0xf000, 0xfc00);"), "{t}");
        assert!(t.contains("} else if (flags & 4) {\n") && t.contains("0xf000, 0x400);") && t.contains("} else {\n            gSPTextureRectangle("), "{t}");
        // and with the two bits tested apart
        assert!(out.iter().any(|v| v.1.contains("} else if ((flags & 4) && (flags & 8)) {")), "{out:?}");
    }

    #[test]
    fn a_cursor_in_the_frame_is_one_too_and_the_arms_other_ends_stand_once() {
        let source = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void g(void **);
void f(void **arg0, s32 arg1, s32 arg2) {
    void *sp10;
    s32 v;

    sp10 = *arg0;
    if (arg1 != 0) {
        if (arg1 == 2) {
            v = 0xF5100000;
            goto tail;
        }
        v = 0xF5080000;
tail:
        M2C_FIELD(sp10, s32 *, 0) = v;
        M2C_FIELD(sp10, s32 *, 4) = 0;
        sp10 += 8;
        sp10 += 0x10;
        M2C_FIELD(sp10, s32 *, 8) = 0xE7000000;
        M2C_FIELD(sp10, s32 *, 0xC) = 0;
    }
    if (arg2 != 0) {
        g(&sp10);
        goto done;
    }
    arg1 = 0;
done:
    *arg0 = sp10;
}
";
        let out = run(source);
        let squeezed: Vec<String> = out.iter().map(|v| v.1.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        let arm = |z: &str| format!("M2C_FIELD(sp10, s32 *, 0) = 0xF5{z}0000; M2C_FIELD(sp10, s32 *, 4) = 0; _pkt = sp10; sp10 = _pkt + 0x8; sp10 = _pkt + 0x10; M2C_FIELD(_pkt, s32 *, 8) = 0xE7000000; M2C_FIELD(_pkt, s32 *, 0xC) = 0; }}");
        assert!(squeezed.iter().any(|t| t.contains(&format!("void *sp10; void *_pkt; sp10 = *arg0; if (arg1 != 0) {{ if (arg1 == 2) {{ {} else {{ {} }}", arm("10"), arm("08")))), "{squeezed:?}");
        // every way ends with the store: once behind the `if` in a child of its own
        assert!(squeezed.iter().any(|t| t.ends_with("g(&sp10); *arg0 = sp10; } else { arg1 = 0; *arg0 = sp10; } }")), "{squeezed:?}");
        assert!(squeezed.iter().any(|t| t.ends_with("g(&sp10); } else { arg1 = 0; } *arg0 = sp10; }")), "{squeezed:?}");
    }

    #[test]
    fn jumps_that_land_in_the_next_if_or_in_their_own_loop_are_done_with_there() {
        let source = format!("{HEAD}void g(s32);
void f(s32 arg0, s32 arg1, s32 arg2) {{
    s32 v;
    s32 w;
    void *t;

    if (arg0 == 1) {{
        v = 0xF5100000;
        goto tail;
    }}
    if (arg0 == 2) {{
        v = 0xF5080000;
tail:
        M2C_FIELD(cur, s32 *, 0) = v;
        M2C_FIELD(cur, s32 *, 4) = 0;
        cur += 8;
    }}
    if (arg1 == 0xFF) {{
        w = 1;
    }} else {{
        w = 2;
    }}
    cur += 8;
    M2C_FIELD(cur, s32 *, 0) = 0xE200001C;
    M2C_FIELD(cur, s32 *, 4) = w;
    t = cur;
    cur = t + 8;
    M2C_FIELD(t, s32 *, 0) = 0xE7000000;
    M2C_FIELD(t, s32 *, 4) = 0;
    do {{
        if (arg2 == 3) {{
            goto next;
        }}
        g(arg2);
next:
        arg2 -= 1;
    }} while (arg2 != 0);
}}
");
        let out = run(&source);
        let squeezed: Vec<String> = out.iter().map(|v| v.1.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
        let arm = |z: &str| format!("M2C_FIELD(cur, s32 *, 0) = 0xF5{z}0000; M2C_FIELD(cur, s32 *, 4) = 0; cur += 8; }}");
        // the tail in both arms, everything behind them once, and the words before the step they were written from
        let whole = format!("if (arg0 == 1) {{ {} else if (arg0 == 2) {{ {} if (arg1 == 0xFF) {{ w = 1; }} else {{ w = 2; }} M2C_FIELD(cur, s32 *, 0) = 0xE200001C; M2C_FIELD(cur, s32 *, 4) = w; cur += 8; t = cur;", arm("10"), arm("08"));
        assert!(squeezed.iter().any(|t| t.contains(&whole) && t.contains("do { if (arg2 != 3) { g(arg2); } arg2 -= 1; } while (arg2 != 0);")), "{squeezed:?}");
        // without a copy of the cursor behind them the words may stand at the new place
        let other = run(&source.replace("    t = cur;\n    cur = t + 8;", "    t = arg0;\n    cur = t + 8;"));
        assert!(other.iter().all(|v| !v.1.split_whitespace().collect::<Vec<_>>().join(" ").contains("= w; cur += 8;")), "{other:?}");
    }

    #[test]
    fn a_clipped_twin_takes_the_plain_arms_arguments() {
        let clip = |x: &str| format!("(({x} * 4) & ((s32) ~(s16) ({x} * 4) >> 0x1F) & 0xFFC)");
        let source = format!(
            "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\nextern void *cur;\nextern s32 wide;\nvoid f(void **arg0, s32 arg1, s32 arg3, f32 arg4) {{\n    void *t;\n    void *u;\n    void *p;\n    s32 w;\n    s32 a;\n    s32 b;\n    s32 x;\n    s32 m;\n    s32 q;\n\n    t = *arg0;\n    cur = t + 8;\n    M2C_FIELD(t, s32 *, 0) = 0xE7000000;\n    M2C_FIELD(t, s32 *, 4) = 0;\n    w = (s32) ((f32) arg3 * arg4);\n    x = arg1 + 5;\n    if ((x >= 0xC) && (a = x + w, ((a < wide) != 0))) {{\n        cur = t + 0x10;\n        M2C_FIELD(t, s32 *, 8) = (s32) ((((a * 4) & 0xFFF) << 0xC) | (((arg3 * 4) & 0xFFF) | 0xE4000000));\n        M2C_FIELD(t, s32 *, 0xC) = (s32) ((((x * 4) & 0xFFF) << 0xC) | ((arg3 * 4) & 0xFFF));\n        cur = t + 0x18;\n        M2C_FIELD(t, s32 *, 0x10) = 0xE1000000;\n        M2C_FIELD(t, s32 *, 0x14) = 0;\n        m = w & 0xFFFF;\n        cur = t + 0x20;\n        M2C_FIELD(t, s32 *, 0x18) = 0xF1000000;\n        M2C_FIELD(t, s32 *, 0x1C) = (s32) ((m << 0x10) | m);\n    }} else {{\n        u = cur;\n        b = x + w;\n        M2C_FIELD(u, s32 *, 0) = ({} << 0xC) | ({} | 0xE4000000);\n        cur = u + 8;\n        cur = u + 0x10;\n        M2C_FIELD(u, s32 *, 4) = (s32) (({} << 0xC) | {});\n        M2C_FIELD(u, s32 *, 8) = 0xE1000000;\n        if (x < 0) {{\n            q = (s32) (x * w) >> 7;\n            q = (q & -(q < 1)) << 0x10;\n        }} else {{\n            q = 0;\n        }}\n        if (!(arg3 & 0x20000000)) {{\n            M2C_FIELD(u, s32 *, 0xC) = q;\n        }} else {{\n            M2C_FIELD(u, s32 *, 0xC) = q | 5;\n        }}\n        p = cur;\n        cur = p + 8;\n        M2C_FIELD(p, s32 *, 0) = 0xF1000000;\n        M2C_FIELD(p, s32 *, 4) = (s32) ((w << 0x10) | (w & 0xFFFF));\n    }}\n    *arg0 = cur;\n}}\n",
            clip("b"), clip("arg3"), clip("x"), clip("arg3")
        );
        let out = run(&source);
        let (family, t) = &out[0];
        assert_eq!(family, CLIPPED);
        assert!(t.contains("gSPScisTextureRectangle(cur++, arg1 * 4, arg3 * 4, (arg1 + w) * 4, arg3 * 4, 0, 0, 0, w, w);"), "{t}");
        assert!(t.contains("void f(void **arg0, s32 arg1, s32 arg2, s32 arg3, f32 arg4) {") && t.contains("arg1 += 5;"), "{t}");
        assert!(t.find("w = (s32)").unwrap() < t.find("cur = *arg0;").unwrap(), "{t}");
        // other corners are another rectangle
        assert!(!run(&source.replace("b = x + w;", "b = x + 1;")).iter().any(|v| v.0 == CLIPPED));
    }
}
