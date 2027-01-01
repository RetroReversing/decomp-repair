//! Rust-only repair: a function's loops and the records they walk, written as one typed form in one child:
//!
//! ```c
//! off = 0; p = &D_80010000; i = 0;               for (i = 0; i < gCount; i++) {
//! if (gCount > 0) {                                  if (D_80010000[i].unk4 != 0) {
//! loop_1:                                                D_80010000[i].unk0 = i;
//!     if (*(&D_80010004 + off) != 0) *p = i;  ->     }
//!     p += 0xC; off += 0xC; i += 1;              }
//!     if (i < gCount) goto loop_1;
//! }
//! ```
//!
//! GCC's and IDO's loop optimisers make the target's byte offsets and cursors from indexed records; from m2c's own
//! offsets they make others, and either half of the rewrite alone scores no better. The function is read into a tree
//! (`c_tree`), its gotos become loops (`loop_tree`), each local that steps by a constant becomes a sum over one counter
//! (`loop_inductions`), the ways out become early returns (`loop_returns`), and every access's strides and offsets give the record types (`record_layout`). A child is only
//! returned when an interpreter finds no difference from the source on made-up memories (`tree_run`).
use super::c_tree::*;
use super::draft_callees::listed;
use super::loop_inductions::*;
use super::loop_lockstep::*;
use super::loop_offsets::*;
use super::loop_returns::*;
use super::loop_formulas::*;
use super::loop_row_bases::*;
use super::loop_search::*;
use super::loop_spelling::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::*;
use super::tree_run;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "typed_record_loops";
type Text = Vec<char>;

/// What a child does beyond the loops and records.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Options {
    /// Loops one after the other share a counter.
    pub shared: bool,
    /// Values read once are read where they are used.
    pub inlined: bool,
    /// Pointers with constant offsets only get a record too.
    pub flat: bool,
    /// Stores to one record's members in a row stand in the members' order.
    pub ordered: bool,
    /// A loop tested at its top is `while (1)` with a way out: the target jumps back to the test.
    pub open: bool,
    /// Pointers that walk stay pointers.
    pub cursors: bool,
    /// Pointers to one element stay pointers.
    pub held: bool,
    /// Pointers that walk are set in each pass: `p = &t[i];`.
    pub elements: bool,
    /// Compare trees are the `switch` they came from.
    pub switches: bool,
    /// What a local holds is read from memory again.
    pub reread: bool,
    /// A symbol read at several constant offsets gets a record too.
    pub whole: bool,
    /// A local that is only a parameter's copy stays.
    pub param_copies: bool,
    /// A cursor m2c split at each step is one local again.
    pub joined: bool,
    /// The function returns where m2c jumped to its one return, and what follows a counted loop follows it.
    pub returns: bool,
    /// A pointer just stored in a global is read from there.
    pub stored: bool,
    /// Rows of halfwords are one flat table.
    pub table: bool,
    /// The row an outer loop is at has a pointer, `row = &t[i];`, when a loop inside reads it too.
    pub rows: bool,
    /// A loop reads a pointer through the copy of it the draft made.
    pub copies: bool,
    /// Pointers that walk step where the loop counts: `for (..; i++, p++)`.
    pub header: bool,
    /// A list is walked by a `for`.
    pub lists: bool,
    /// Float arithmetic is written where it is used.
    pub formulas: bool,
}

struct Emit<'a> {
    cx: &'a Cx,
    layout: &'a Layout,
    counters: &'a BTreeSet<String>,
    failed: std::cell::Cell<bool>,
}

impl Emit<'_> {
    fn find(&self, l: &Lin) -> Option<(&Typed, Lin, E)> {
        let (base, mut rest) = split(l, self.cx, self.counters)?;
        let t = self.layout.typed.get(&key(&base, self.cx))?;
        rest.c += t.shift;
        let on = if t.loaded { cast(t.ty.clone(), self.pointer(base)) } else { id(&t.name) };
        Some((t, rest, on))
    }
    /// A base read from memory, written inside the cast to its record. One that the linear form cannot take apart,
    /// `(s32 *) a` of a float, is its own base: asked again as an address it finds itself without end, and the stack
    /// overflow ends the process. Only what it is made of is rewritten.
    fn pointer(&self, base: E) -> E {
        let sum = matches!(&base, E::Cast(..) | E::Bin("+" | "-", ..) | E::Un("&", _));
        if sum && self.cx.lin(&base) == Lin::atom(base.clone()) {
            map_kids(base, &mut |k| self.expr(k, Use::Read))
        } else {
            self.expr(base, Use::Read)
        }
    }
    /// `p = (T *) ((s8 *) p + 8)` for a pointer to 8-byte records: `p++`.
    fn stepped(&self, e: &E) -> Option<E> {
        let (n, by) = step_of(&S::Expr(e.clone()), self.cx)?;
        let size = self.cx.unit.size(&self.layout.typed.get(&n)?.ty.inner()?)?;
        Some(match by / size {
            _ if by % size != 0 => return None,
            1 => E::Post("++", Box::new(id(&n))),
            -1 => E::Post("--", Box::new(id(&n))),
            c if c < 0 => E::Asg("-=", Box::new(id(&n)), Box::new(num(-c))),
            c => E::Asg("+=", Box::new(id(&n)), Box::new(num(c))),
        })
    }
    /// The address as bytes from the typed base: when no member fits.
    fn raw(&self, on: &E, rest: &Lin, ty: &Ty) -> E {
        let rest = Lin { t: rest.t.iter().map(|(a, k)| (self.expr(a.clone(), Use::Read), *k)).collect(), c: rest.c };
        // (a symbol that became one record is no address by itself)
        let whole = matches!(on, E::Id(n) if self.layout.typed.values().any(|t| t.name == *n && !t.loaded && t.ty.ptr == 0 && t.ty.dims.is_empty()));
        let base = cast(Ty::to("u8"), if whole { un("&", on.clone()) } else { on.clone() });
        let sum = if rest == Lin::default() { base } else { bin("+", base, rest.show()) };
        cast(ty.pointer(), sum)
    }
    fn place(&self, t: &Typed, on: &E, rest: &Lin, want: Option<(&Ty, Use)>) -> Option<E> {
        let index = |e: &E| self.expr(e.clone(), Use::Read);
        if !t.ty.dims.is_empty() || t.ty.ptr == 0 {
            return navigate(self.cx, on.clone(), &t.ty, rest, want, &index);
        }
        // a pointer: p->m, or p[i].m
        let inner = t.ty.inner()?;
        let z = self.cx.unit.size(&inner)?;
        if rest.t.iter().any(|x| x.1 % z == 0) || !(0..z).contains(&rest.c) {
            let rows = Ty { dims: vec![-1], ..inner };
            return navigate(self.cx, on.clone(), &rows, rest, want, &index);
        }
        navigate(self.cx, un("*", on.clone()), &inner, rest, want, &index)
    }
    fn expr(&self, e: E, how: Use) -> E {
        // an address inside a typed record
        if let E::Id(n) = &e {
            if let (true, Some(t), Some(old)) = (how == Use::Read, self.layout.typed.get(n), self.cx.name_type(n)) {
                return if t.ty.base == old.base && t.ty.ptr == old.ptr { e } else { cast(old, e) };
            }
            let array = self.cx.name_type(n).map_or(false, |t| !t.dims.is_empty());
            if !(array && self.layout.typed.contains_key(&format!("&{n}"))) && !self.layout.merged.contains(n) {
                return e;
            }
        }
        let pointer = self.cx.ty(&e).map_or(false, |t| t.ptr > 0 || !t.dims.is_empty());
        let sum = matches!(&e, E::Bin("+" | "-", ..) | E::Un("&", _) | E::Id(_)) || matches!(&e, E::Cast(t, x) if t.ptr > 0 && matches!(**x, E::Bin("+" | "-", ..) | E::Un("&", _) | E::Id(_) | E::Cast(..)));
        // (`arg3 + i * 12 + 12 - 12` from a parameter m2c took for a number)
        let less = matches!(&e, E::Bin("-", ..)) && self.find(&self.cx.lin(&e)).map_or(false, |(t, ..)| t.ty.ptr > 0 && self.cx.vars.get(&t.name).map_or(false, |o| o.ptr == 0 && o.dims.is_empty()));
        if sum && (pointer || less || matches!(&e, E::Bin("+", ..) | E::Un("&", _))) && !matches!(&e, E::Id(n) if self.cx.is_local(n)) {
            if let Some((t, rest, on)) = Some(self.cx.lin(&e)).filter(|l| !distance(l, self.cx)).and_then(|l| self.find(&l)) {
                let ty = self.cx.promoted(&e);
                if !(rest == Lin::default() && t.ty.ptr > 0 && t.ty.dims.is_empty()) {
                    let place = self.place(t, &on, &rest, None);
                    let near = || {
                        // a byte inside a member: that member's address and what is left
                        (1..8).find_map(|d| {
                            let less = Lin { t: rest.t.clone(), c: rest.c - d };
                            let p = self.place(t, &on, &less, None).filter(|_| less.c >= 0)?;
                            Some(match &ty {
                                Some(ty) if ty.ptr == 0 => bin("+", cast(ty.clone(), un("&", p)), num(d)),
                                _ => bin("+", cast(Ty::to("u8"), un("&", p)), num(d)),
                            })
                        })
                    };
                    let at = match place {
                        Some(E::Index(a, k)) if *k == num(0) => *a,
                        Some(p) if self.layout.typed.values().any(|t| p == id(&t.name) && !t.ty.dims.is_empty()) => p,
                        Some(p) => un("&", p),
                        None => near().unwrap_or_else(|| self.raw(&on, &rest, &Ty::of("u8"))),
                    };
                    return match ty {
                        Some(ty) if ty.ptr > 0 => cast(ty, at),
                        Some(ty) => cast(ty, at),
                        None => at,
                    };
                }
            }
        }
        // a read or write in one
        if matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..) | E::Id(_)) {
            if let Some((l, ty)) = self.cx.address(&e) {
                if let Some((t, rest, on)) = self.find(&l) {
                    if !ty.dims.is_empty() {
                        return match self.place(t, &on, &rest, None) {
                            Some(p) => cast(ty.pointer_to_row(), un("&", p)),
                            None => self.raw(&on, &rest, &ty.inner().unwrap()),
                        };
                    }
                    if let Some(p) = self.place(t, &on, &rest, Some((&ty, how))) {
                        return p;
                    }
                    return un("*", self.raw(&on, &rest, &ty));
                }
                // `*(f32 *) ((s8 *) sp10 + i * 4)` with `f32 sp10[3]`
                if let (true, Some((E::Un("&", x), rest))) = (matches!(e, E::Un("*", _)), split(&l, self.cx, self.counters)) {
                    if let E::Id(n) = &*x {
                        let own = self.cx.vars.get(n).filter(|t| t.dims.len() == 1 && t.inner().as_ref() == Some(&ty) && !rest.t.is_empty());
                        let index = |e: &E| self.expr(e.clone(), Use::Read);
                        if let Some(p) = own.and_then(|t| navigate(self.cx, id(n), t, &rest, Some((&ty, how)), &index)) {
                            return p;
                        }
                    }
                }
            }
        }
        match e {
            E::Asg(..) if self.stepped(&e).is_some() => self.stepped(&e).unwrap(),
            E::Asg("=", a, b) if matches!(&*a, E::Id(n) if self.cx.is_local(n) && self.layout.typed.contains_key(n)) => {
                let E::Id(n) = &*a else { unreachable!() };
                let b = self.expr(*b, Use::Read);
                E::Asg("=", a.clone(), Box::new(cast(self.layout.typed[n].ty.clone(), b)))
            }
            E::Asg("=", a, b) => E::Asg("=", Box::new(self.expr(*a, Use::Write)), Box::new(self.expr(*b, Use::Read))),
            E::Asg(op, a, b) => E::Asg(op, Box::new(self.expr(*a, Use::Both)), Box::new(self.expr(*b, Use::Read))),
            E::Post(op, a) => E::Post(op, Box::new(self.expr(*a, Use::Both))),
            E::Un(op @ ("++" | "--"), a) => E::Un(op, Box::new(self.expr(*a, Use::Both))),
            E::Un("&", a) => {
                let a = self.expr(*a, Use::Both);
                if !matches!(a, E::Id(_) | E::Un("*", _) | E::Index(..) | E::Mem(..)) {
                    self.failed.set(true);
                }
                un("&", a)
            }
            e => map_kids(e, &mut |k| self.expr(k, Use::Read)),
        }
    }
}

/// Every access of the function, as base and offsets, with the ranges of the counters around it.
/// The least value a `for` counts, when that is above zero: 1 for `i = 9; i != 0; i--`, 2 for `i = 2; i < 5; i++`.
fn least(s: &S) -> Option<(String, i64)> {
    let S::For(Some(E::Asg("=", i, from)), Some(E::Bin(op, a, to)), Some(E::Post(step, c)), _) = s else { return None };
    let (E::Id(n), E::Num(from, _), true) = (&**i, &**from, i == a && i == c) else { return None };
    let v = match (*step, *op, &**to) {
        ("--", "!=" | ">", E::Num(k, _)) if from > k => k + 1,
        ("--", ">=", E::Num(k, _)) => *k,
        ("++", ..) => *from,
        _ => return None,
    };
    (v > 0).then(|| (n.clone(), v))
}

struct Finder<'a> {
    cx: &'a Cx,
    counters: &'a BTreeSet<String>,
    trips: BTreeMap<String, i64>,
    /// The least value of each counter that never is zero.
    first: BTreeMap<String, i64>,
    out: Vec<Access>,
    /// The expression looked at is what `=` stores to.
    stored: bool,
    /// Parameters m2c typed as numbers that rows are counted from.
    rows: Names,
}

/// The words `extern s32 G;` that hold an address: m2c gives a global no type, and all the function does with this one is
/// `*(s16 *) ((s8 *) (i * 6 + G) + 2)`. Not one a header declares.
fn held_addresses(body: &[S], cx: &Cx) -> Names {
    let word = |n: &str| !cx.vars.contains_key(n) && !cx.unit.given.contains_key(n) && cx.unit.globals.get(n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && t.quals.is_empty() && matches!(&t.base[..], "s32" | "u32"));
    fn walk(e: &E, cx: &Cx, word: &dyn Fn(&str) -> bool, rows: &mut Names, bad: &mut Names) {
        if matches!(e, E::Bin("+" | "-", ..)) {
            let l = cx.lin(e);
            let base = l.t.iter().position(|t| t.1 == 1 && matches!(&t.0, E::Id(n) if word(n)));
            if let (Some(k), true) = (base, l.t.iter().any(|t| t.1.abs() > 1)) {
                let E::Id(n) = &l.t[k].0 else { unreachable!() };
                rows.insert(n.clone());
                l.t.iter().enumerate().filter(|x| x.0 != k).for_each(|x| walk(&x.1 .0, cx, word, rows, bad));
                return;
            }
        }
        if let E::Id(n) = e {
            if word(n) {
                bad.insert(n.clone());
            }
        }
        kids(e).into_iter().for_each(|k| walk(k, cx, word, rows, bad));
    }
    let (mut rows, mut bad) = (Names::new(), Names::new());
    each(body, &mut |s| own(s).into_iter().for_each(|e| walk(e, cx, &word, &mut rows, &mut bad)));
    rows.difference(&bad).cloned().collect()
}

/// The `s32` parameters that are only ever `arg3 + i * 12 + 24`, handed to calls: pointers to records of 12 bytes nothing
/// here reads. `arg3 + i * 4 + 4` could be a number as well.
fn row_params(body: &[S], cx: &Cx) -> Names {
    fn walk(e: &E, p: &str, cx: &Cx, sums: &mut Vec<Lin>, bad: &mut bool) {
        if !uses(e, p) {
            return;
        }
        if matches!(e, E::Bin("+" | "-", ..) | E::Id(_)) {
            let mut l = cx.lin(e);
            if let Some(k) = l.t.iter().position(|t| t.0 == id(p) && t.1 == 1) {
                l.t.remove(k);
                *bad |= l.t.iter().any(|t| uses(&t.0, p));
                sums.push(l);
                return;
            }
        }
        match e {
            E::Call(..) | E::Cast(..) | E::Asg("=", ..) => {}
            _ => *bad = true,
        }
        for k in kids(e) {
            *bad |= matches!(e, E::Asg(..)) && *k == id(p);
            walk(k, p, cx, sums, bad);
        }
    }
    let number = |n: &&String| cx.vars.get(*n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(&t.base[..], "s32" | "u32"));
    let mut out = Names::new();
    for p in cx.func_params.iter().filter(number) {
        let (mut sums, mut bad) = (vec![], writes(body).0.contains(p));
        each(body, &mut |s| own(s).into_iter().for_each(|e| walk(e, p, cx, &mut sums, &mut bad)));
        let one = sums.iter().flat_map(|l| l.t.iter().map(|t| t.1.abs())).min().unwrap_or(0);
        if !bad && one >= 12 && one % 4 == 0 && sums.iter().all(|l| l.c % one == 0 && l.t.iter().all(|t| t.1 % one == 0)) {
            out.insert(p.clone());
        }
    }
    out
}

impl Finder<'_> {
    fn expr(&mut self, e: &E) {
        let stored = std::mem::take(&mut self.stored);
        // a constant only one of the signed and unsigned types holds says which the member is
        if let E::Asg("=", a, v) = e {
            if let (Some((l, ty)), E::Num(v, _)) = (self.cx.address(a), &**v) {
                let to = match (ty.base.as_str(), *v) {
                    ("s16" | "u16", 0x8000..=0xFFFF) => "u16",
                    ("s8" | "u8", 0x80..=0xFF) => "u8",
                    ("s16" | "u16", -0x8000..=-1) => "s16",
                    ("s8" | "u8", -0x80..=-1) => "s8",
                    _ => "",
                };
                if let (Some((base, rest)), true) = (split(&l, self.cx, self.counters), !to.is_empty() && ty.ptr == 0) {
                    let trips = rest.t.iter().map(|_| None).collect::<Vec<_>>();
                    for _ in 0..6 {
                        self.out.push(Access { base: base.clone(), rest: rest.clone(), ty: Some(Ty::of(to)), trips: trips.clone(), stored: false, first: 0 });
                    }
                }
            }
        }
        let place = matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..) | E::Id(_));
        let found = if place {
            self.cx.address(e).map(|(l, ty)| (l, ty.dims.is_empty().then_some(ty)))
        } else if matches!(e, E::Bin("+" | "-", ..) | E::Un("&", _)) {
            Some(self.cx.lin(e)).filter(|l| *l != Lin::atom(e.clone()) && !distance(l, self.cx)).map(|l| (l, None))
        } else {
            None
        };
        if let Some((l, ty)) = found {
            if let Some((base, rest)) = split(&l, self.cx, self.counters) {
                let symbol = matches!(base, E::Un("&", _));
                let loaded = matches!(base, E::Un("*", _) | E::Index(..) | E::Mem(..));
                let row = matches!(&base, E::Id(n) if self.rows.contains(n));
                if place || symbol || loaded || row || self.cx.ty(&base).map_or(false, |t| t.ptr > 0) {
                    for (a, _) in &rest.t {
                        self.expr(a);
                    }
                    if !symbol {
                        self.expr(&base);
                    }
                    let trips = rest.t.iter().map(|(a, _)| if let E::Id(n) = a { self.trips.get(n).copied() } else { None }).collect();
                    let first = rest.t.iter().map(|(a, k)| if let E::Id(n) = a { (*k).max(0) * self.first.get(n).copied().unwrap_or(0) } else { 0 }).sum();
                    self.out.push(Access { base, rest, ty, trips, stored, first });
                    return;
                }
            }
        }
        for (n, k) in kids(e).into_iter().enumerate() {
            self.stored = n == 0 && matches!(e, E::Asg("=", ..));
            self.expr(k);
        }
        self.stored = false;
    }
    fn list(&mut self, body: &[S]) {
        for s in body {
            for e in own(s) {
                self.expr(e);
            }
            let range = range(s, self.cx);
            let was = range.as_ref().and_then(|(n, t)| self.trips.insert(n.clone(), *t));
            let least = least(s);
            if let Some((n, v)) = &least {
                self.first.insert(n.clone(), *v);
            }
            for b in bodies(s) {
                self.list(b);
            }
            if let Some((n, _)) = least {
                self.first.remove(&n);
            }
            if let Some((n, _)) = range {
                self.trips.remove(&n);
                if let Some(t) = was {
                    self.trips.insert(n, t);
                }
            }
        }
    }
}

/// `for (i ..) { if (t[i].n) { for (j ..) { .. t[i].slot[j] .. } } }`: the row in a pointer of its own, `row = &t[i];`,
/// first in the outer loop. GCC then steps one register for the row and starts the inner loop's from it; with `t[i]`
/// written out it adds the row's offset to the table's address in the inner loop. Returns the pointers it made.
fn hold_rows(body: &mut Vec<S>, p: &mut Prepared, layout: &mut Layout) -> Vec<String> {
    let mut made = vec![];
    // the outer loops first: an inner one's rows may be of what this one holds
    fn go(body: &mut Vec<S>, p: &mut Prepared, layout: &mut Layout, made: &mut Vec<String>) {
        for s in body.iter_mut() {
            if let S::For(_, _, Some(E::Post(_, i) | E::Asg(_, i, _)), b) = s {
                let sets = assigned(b, &p.cx);
                if let E::Id(i) = &**i {
                    let i = i.clone();
                    let row = |e: &E| match e {
                        E::Index(t, k) if **k == id(&i) => match &**t {
                            E::Id(n) if !sets.contains_key(n) => Some((**t).clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                    let mut inner = Names::new();
                    each(b, &mut |s| {
                        if let S::For(.., b) | S::While(_, b) | S::Do(b, _) | S::Loop(b) = s {
                            each_expr(b, &mut |e| inner.extend(row(e).map(|t| show(&t))));
                        }
                    });
                    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
                    each_expr(b, &mut |e| if let Some(t) = row(e) { *uses.entry(show(&t)).or_default() += 1 });
                    for (n, _) in uses.iter().filter(|u| *u.1 > 1 && inner.contains(u.0) && !sets.contains_key(&i)).collect::<Vec<_>>().into_iter().rev() {
                        let Some(t) = layout.typed.get(n).or_else(|| layout.typed.get(&format!("&{n}"))).filter(|t| t.name == *n).map(|t| t.ty.clone()) else { continue };
                        let one = if t.dims.is_empty() { t.inner().unwrap_or(Ty::of("void")) } else { Ty { dims: t.dims[1..].to_vec(), ..t } };
                        if !one.dims.is_empty() || one.ptr > 0 || !layout.records.iter().any(|r| r.0 == one.base) {
                            continue;
                        }
                        let Some(new) = ["row", "rec", "item", "row2", "row3", "row4"].into_iter().find(|x| !p.taken.contains(*x) && !made.iter().any(|m| m == x)) else { continue };
                        let whole = E::Index(Box::new(id(n)), Box::new(id(&i)));
                        map_body(b, &mut |e| through(e, &whole, new));
                        b.insert(0, S::Expr(E::Asg("=", Box::new(id(new)), Box::new(un("&", whole)))));
                        p.cx.vars.insert(new.into(), one.pointer());
                        layout.typed.insert(new.into(), Typed { name: new.into(), ty: one.pointer(), shift: 0, loaded: false });
                        made.push(new.into());
                    }
                }
            }
            for b in bodies_mut(s) {
                go(b, p, layout, made);
            }
        }
    }
    /// `whole.x` is `name->x`, `whole` itself `*name`.
    fn through(e: E, whole: &E, name: &str) -> E {
        match e {
            E::Mem(a, m, false) if *a == *whole => E::Mem(Box::new(id(name)), m, true),
            E::Un("&", a) if *a == *whole => id(name),
            e if e == *whole => un("*", id(name)),
            e => map_kids(e, &mut |k| through(k, whole, name)),
        }
    }
    go(body, p, layout, &mut made);
    made
}

/// `base = r; for (..) { base->n[i] .. } .. r->next`: the draft's copies of a pointer were folded into it; where the function
/// reads the pointer outside the loop too, the loop has the first of them back. One register holds each then.
fn own_copies(body: &mut Vec<S>, p: &Prepared, layout: &mut Layout) -> bool {
    let mut copied: Vec<(String, String)> = vec![];
    each_expr(&p.original, &mut |e| {
        let E::Asg("=", x, v) = e else { return };
        let mut v = &**v;
        while let E::Cast(_, y) = v {
            v = y;
        }
        if let (E::Id(x), E::Id(y)) = (&**x, v) {
            if x != y && p.cx.is_local(x) && !p.cx.func_params.contains(x) && !copied.iter().any(|c| c.1 == *y) {
                copied.push((x.clone(), y.clone()));
            }
        }
    });
    let mut any = false;
    for (x, y) in copied {
        let Some(t) = layout.typed.get(&y).filter(|t| t.name == y && t.ty.ptr == 1 && t.ty.dims.is_empty() && !t.loaded).cloned() else { continue };
        let mut used = false;
        each_expr(body, &mut |e| used |= *e == id(&x));
        if used || !p.cx.vars.contains_key(&x) {
            continue;
        }
        let reads = |s: &S| {
            let mut n = 0;
            each_expr(std::slice::from_ref(s), &mut |e| n += (*e == id(&y)) as usize);
            n
        };
        let looped = |s: &S| matches!(s, S::For(..) | S::While(..) | S::Do(..) | S::Loop(_));
        let Some(k) = body.iter().position(|s| looped(s) && reads(s) > 1) else { continue };
        // read again later, in no other loop, and not changed in this one
        if !body[k + 1..].iter().any(|s| reads(s) > 0) || assigned(&body[k..=k], &p.cx).contains_key(&y) {
            continue;
        }
        let mut one = vec![body.remove(k)];
        map_body(&mut one, &mut |e| subst(e, &y, &id(&x)));
        body.splice(k..k, [S::Expr(E::Asg("=", Box::new(id(&x)), Box::new(id(&y))))].into_iter().chain(one));
        layout.typed.insert(x.clone(), Typed { name: x, ..t });
        any = true;
    }
    any
}

/// The held locals whose every value is an element of one table: the table and where in it.
fn elements(body: &[S], cx: &Cx, held: &Names) -> BTreeMap<String, (E, Lin)> {
    let mut out: BTreeMap<String, Option<(E, Lin)>> = BTreeMap::new();
    let none = Names::new();
    each_expr(body, &mut |e| {
        let E::Asg(_, a, v) = e else { return };
        let E::Id(n) = &**a else { return };
        if !held.contains(n) {
            return;
        }
        let at = split(&cx.lin(v), cx, &none).filter(|s| s.1.t.iter().any(|t| t.1 > 1));
        out.entry(n.clone())
            .and_modify(|x| {
                let same = matches!((&*x, &at), (Some(p), Some(q)) if p.0 == q.0 && p.1.t.iter().map(|t| t.1).eq(q.1.t.iter().map(|t| t.1)));
                if !same {
                    *x = None;
                }
            })
            .or_insert(at);
    });
    out.into_iter().filter_map(|(n, x)| Some((n, x?))).collect()
}

/// The locals each `for` counts.
fn counters(body: &[S], cx: &Cx, cursors: bool) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each(body, &mut |s| {
        let step = match s {
            S::For(_, _, Some(e), _) => Some(e),
            S::Do(b, _) | S::While(_, b) | S::Loop(b) => match b.last() {
                Some(S::Expr(e)) => Some(e),
                _ => None,
            },
            _ => None,
        };
        // (`p = p->next` counts nothing)
        if let Some(E::Post(_, a) | E::Asg(_, a, _)) = step.filter(|e| !matches!(e, E::Asg("=", _, v) if cx.loads(v))) {
            if let E::Id(n) = &**a {
                let far = step.and_then(|e| step_of(&S::Expr(e.clone()), cx)).map_or(false, |s| s.1.abs() >= 4);
                if !(cursors && far) {
                    out.insert(n.clone());
                }
            }
        }
    });
    out
}

/// Loops that aren't inside one another count with one variable, where the values don't meet.
fn share_counters(body: &mut Vec<S>, cx: &Cx, params: &[Var], keep: &Names) {
    let mut depth: Vec<(String, usize)> = vec![];
    fn find(b: &[S], d: usize, out: &mut Vec<(String, usize)>) {
        for s in b {
            let step = match s {
                S::For(_, _, Some(e), _) => Some(e),
                S::Do(b, _) => b.last().and_then(|s| if let S::Expr(e) = s { Some(e) } else { None }),
                _ => None,
            };
            let mut inner = d;
            if let Some(E::Post(_, a)) = step {
                if let E::Id(n) = &**a {
                    out.push((n.clone(), d));
                    inner += 1;
                }
            }
            for x in bodies(s) {
                find(x, inner, out);
            }
        }
    }
    find(body, 0, &mut depth);
    // an unsigned counter with a constant bound can be the signed one: the bound says how to compare
    let mut loose = Names::new();
    for (n, _) in &depth {
        if cx.vars.get(n).map_or(false, |t| *t == Ty::of("u32")) && !keep.contains(n) {
            let (mut all, mut bounded) = (0, 0);
            each_expr(body, &mut |e| {
                all += matches!(e, E::Bin("<" | ">" | "<=" | ">=" | "/" | "%" | ">>", a, b) if uses(a, n) || uses(b, n)) as usize;
                bounded += matches!(e, E::Bin("<", a, b) if **a == id(n) && matches!(**b, E::Num(..))) as usize;
            });
            if all == bounded {
                loose.insert(n.clone());
            }
        }
    }
    if depth.iter().any(|(n, _)| cx.vars.get(n).map_or(false, |t| *t == Ty::of("u32")) && !loose.contains(n)) {
        loose.clear();
    }
    let mut lead: BTreeMap<(usize, String), String> = BTreeMap::new();
    for (n, d) in &depth {
        let Some(t) = cx.vars.get(n) else { continue };
        if keep.contains(n) || params.iter().any(|p| p.name == *n) {
            continue;
        }
        let ty = if loose.contains(n) { "s32 ".to_string() } else { t.declare("") };
        let to = lead.entry((*d, ty.trim().to_string())).or_insert_with(|| n.clone()).clone();
        if to == *n {
            continue;
        }
        let live = Live::with(&plain_loops(body.clone()), true);
        if live.clash.contains(&(n.clone(), to.clone())) || live.clash.contains(&(to.clone(), n.clone())) {
            continue;
        }
        if loose.contains(n) {
            map_body(body, &mut |e| match e {
                E::Bin("<", a, b) if *a == id(n) => match *b {
                    E::Num(v, t) if !t.ends_with('U') => bin("<", *a, E::Num(v, format!("{t}U"))),
                    b => bin("<", *a, b),
                },
                e => e,
            });
        }
        map_body(body, &mut |e| subst(e, n, &id(&to)));
    }
}

/// `x = value;` read once, in the next statements, with nothing between that could change the value: read in place.
fn inline_single(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut count: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg("=", a, _) => {
            if let E::Id(n) = &**a {
                let c = count.entry(n.clone()).or_default();
                c.0 += 1;
                c.1 = c.1.wrapping_sub(1);
            }
        }
        _ => {}
    });
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            let c = count.entry(n.clone()).or_default();
            c.1 = c.1.wrapping_add(1);
        }
    });
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, count: &BTreeMap<String, (usize, usize)>) {
        let mut k = 0;
        while k < b.len() {
            for x in bodies_mut(&mut b[k]) {
                go(x, cx, keep, count);
            }
            let mut done = false;
            if let S::Expr(E::Asg("=", a, v)) = &b[k] {
                if let E::Id(n) = &**a {
                    if cx.is_local(n) && !keep.contains(n) && count.get(n).map_or(false, |c| c.0 == 1 && (c.1 == 1 || c.1 > 1 && c.1 < 5 && cx.lin(v).t.len() > 1 && cx.promoted(v).map_or(false, |t| t.ptr > 0 || t.base == "s32"))) {
                        let all = count[n].1;
                        let v = (**v).clone();
                        let n = n.clone();
                        let call = !pure(&v);
                        // the read must be in the next statement, or after ones that change nothing the value reads
                        let mut j = k + 1;
                        while j < b.len() {
                            let mut own_reads = 0;
                            for e in own(&b[j]) {
                                walk(e, &mut |e| own_reads += (*e == id(&n)) as usize);
                            }
                            if own_reads == all && !matches!(b[j], S::For(..) | S::Loop(_) | S::While(..) | S::Do(..) | S::Decl(_)) {
                                let others: Vec<bool> = own(&b[j]).iter().map(|e| pure_but_last(e, &n)).collect();
                                let word = |t: Option<Ty>| t.map_or(false, |t| t.ptr > 0 || t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "u32"));
                                let masked = matches!(&v, E::Bin("&", ..)) && !matches!(b[j], S::If(..));
                                // a byte read as the local's own type
                                let retyped = match (&v, cx.ty(&v), cx.name_type(&n)) {
                                    (E::Un("*", _) | E::Index(..) | E::Mem(..), Some(a), Some(t)) if !narrow_kept(&v, &n, cx) && !a.is_float() && !t.is_float() && a.ptr == 0 && t.ptr == 0 && a.dims.is_empty() && cx.unit.size(&a) == cx.unit.size(&t) && cx.unit.record(&a).is_none() => {
                                        Some(un("*", cast(t.pointer(), un("&", v.clone()))))
                                    }
                                    _ => None,
                                };
                                let same = !masked && (narrow_kept(&v, &n, cx) || retyped.is_some() || cx.lin(&v).t.len() > 1 && word(cx.promoted(&v)) && word(cx.name_type(&n)));
                                if (!call || others.iter().all(|x| *x)) && same && (pure_own(&b[j]) || all > 1 && step_pure(&b[j]) || !cx.loads(&v) || others.iter().all(|x| *x)) {
                                    let mut one = vec![shallow(&b[j])];
                                    let by = if let Some(r) = retyped { r } else if narrow_kept(&v, &n, cx) { v.clone() } else { as_type(cx, &n, &v) };
                                    map_body(&mut one, &mut |e| subst(e, &n, &by));
                                    put_shallow(&mut b[j], one.remove(0));
                                    done = true;
                                }
                                break;
                            }
                            let (w, memory) = writes(std::slice::from_ref(&b[j]));
                            let mut touched = memory && cx.loads(&v) && !apart(&b[j], &v, cx);
                            walk(&v, &mut |e| touched |= matches!(e, E::Id(x) if w.contains(x)));
                            let mut reads = false;
                            each_expr(std::slice::from_ref(&b[j]), &mut |e| reads |= *e == id(&n));
                            if touched || call || reads || !bodies(&b[j]).is_empty() || matches!(b[j], S::Label(_) | S::Case(_) | S::Default | S::Break | S::Continue | S::Return(_) | S::Goto(_)) {
                                break;
                            }
                            j += 1;
                        }
                    }
                }
            }
            if done {
                b.remove(k);
                k = k.saturating_sub(1);
            } else {
                k += 1;
            }
        }
    }
    go(body, cx, keep, &count);
}

/// `t = x; if (y < t) y = t;` as `if (y < x) y = x;`
fn read_again(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *seen.entry(n.clone()).or_default() += 1;
        }
    });
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, seen: &BTreeMap<String, usize>) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| go(x, cx, keep, seen));
        }
        let mut k = 0;
        while k + 1 < b.len() {
            let found = (|| {
                let (S::Expr(E::Asg("=", t, v)), S::If(c, a, e)) = (&b[k], &b[k + 1]) else { return None };
                let E::Id(n) = &**t else { return None };
                let ([S::Expr(E::Asg("=", y, w))], true) = (&a[..], e.is_empty()) else { return None };
                let all = pure(v) && pure(c) && pure(y) && **w == **t && uses(c, n) && !uses(y, n);
                let mut reads = 0;
                walk(c, &mut |e| reads += (*e == **t) as usize);
                (all && cx.is_local(n) && !keep.contains(n) && seen.get(n) == Some(&(2 + reads)) && narrow_kept(v, n, cx)).then(|| (n.clone(), (**v).clone()))
            })();
            if let Some((n, v)) = found {
                let mut one = vec![b.remove(k + 1)];
                map_body(&mut one, &mut |e| subst(e, &n, &v));
                b[k] = one.remove(0);
            }
            k += 1;
        }
    }
    go(body, cx, keep, &seen);
}

/// `t = g; g = t + 1; use(t);` is `use(g++);`
fn count_in_place(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *seen.entry(n.clone()).or_default() += 1;
        }
    });
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, seen: &BTreeMap<String, usize>) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| go(x, cx, keep, seen));
        }
        let mut k = 0;
        while k + 2 < b.len() {
            let found = (|| {
                let (S::Expr(E::Asg("=", t, g)), S::Expr(E::Asg("=", g2, v))) = (&b[k], &b[k + 1]) else { return None };
                let E::Id(n) = &**t else { return None };
                if g != g2 || !cx.is_local(n) || keep.contains(n) || seen.get(n) != Some(&3) || matches!(**g, E::Id(ref x) if cx.is_local(x)) || !pure(g) {
                    return None;
                }
                let mut v = &**v;
                while let E::Cast(_, a) = v {
                    v = a;
                }
                let by = cx.lin(v).add(&cx.lin(t), -1).constant()?;
                let op = match by {
                    1 => "++",
                    -1 => "--",
                    _ => return None,
                };
                let used = own(&b[k + 2]).iter().filter(|e| uses(e, n)).count();
                let other = own(&b[k + 2]).iter().any(|e| {
                    let mut y = !pure_but_last(e, n);
                    walk(e, &mut |x| y |= x == &**g);
                    y
                });
                (used == 1 && !other && !matches!(b[k + 2], S::For(..) | S::Do(..) | S::While(..) | S::Loop(_))).then(|| (n.clone(), E::Post(op, g.clone())))
            })();
            if let Some((n, by)) = found {
                let mut one = vec![shallow(&b[k + 2])];
                map_body(&mut one, &mut |e| subst(e, &n, &by));
                put_shallow(&mut b[k + 2], one.remove(0));
                b.drain(k..k + 2);
            }
            k += 1;
        }
    }
    go(body, cx, keep, &seen);
}

/// `a[i].x = a[i].x + y` as `a[i].x += y`.
fn compound(e: E) -> E {
    if let E::Asg("=", a, b) = &e {
        // m2c's `x = (s32) (x - 1)`
        let b = match &**b {
            E::Cast(t, s) if t.ptr == 0 && t.base == "s32" && matches!(&**s, E::Bin("+" | "-", _, k) if matches!(**k, E::Num(..))) => s,
            _ => b,
        };
        if let (false, E::Bin(op @ ("+" | "-" | "|" | "&" | "^"), x, y)) = (matches!(**a, E::Id(_)), &**b) {
            if x == a && pure(a) {
                let op = match *op {
                    "+" => "+=",
                    "-" => "-=",
                    "|" => "|=",
                    "&" => "&=",
                    _ => "^=",
                };
                return E::Asg(op, a.clone(), y.clone());
            }
        }
    }
    e
}

/// The type of a place in the code as written with the layout's own declarations.
fn new_type(e: &E, cx: &Cx, layout: &Layout) -> Option<Ty> {
    match e {
        E::Id(n) => layout.externs.iter().find(|x| x.0 == *n).map(|x| x.1.clone()).or_else(|| layout.typed.get(n).filter(|t| t.name == *n && !t.loaded).map(|t| t.ty.clone())).or_else(|| cx.ty(e)),
        E::Index(a, _) => new_type(a, cx, layout)?.inner(),
        E::Un("*", a) => new_type(a, cx, layout)?.inner(),
        E::Mem(a, m, arrow) => {
            let t = new_type(a, cx, layout)?;
            let t = cx.unit.plain(&if *arrow { t.inner()? } else { t });
            Some(cx.unit.record(&t)?.members.iter().find(|x| x.name == *m)?.ty.clone())
        }
        e => cx.ty(e),
    }
}

/// The records that record `k` names in its members, and those that they name.
fn made_of(records: &[(String, String)], k: usize) -> BTreeSet<usize> {
    let mut all = BTreeSet::new();
    let mut next = vec![k];
    while let Some(k) = next.pop() {
        let words: BTreeSet<&str> = records[k].1.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
        for (j, r) in records.iter().enumerate() {
            if j != k && words.contains(r.0.as_str()) && all.insert(j) {
                next.push(j);
            }
        }
    }
    all
}

/// `((Rec_item1 *) t[i].unk10)[k].unk2`, a word of a record made here that is only ever such a pointer: the member is one,
/// `t[i].unk10[k].unk2`.
fn pointer_members(body: &mut Vec<S>, cx: &mut Cx, layout: &mut Layout) {
    // (`(Rec_item1 *) (s16 *) t[i].unk10`: the draft's own cast says nothing now)
    fn once(e: E, layout: &Layout) -> E {
        match map_kids(e, &mut |k| once(k, layout)) {
            E::Cast(t, x) if t.ptr == 1 && layout.records.iter().any(|r| r.0 == t.base) => match *x {
                E::Cast(old, x) if old.ptr > 0 && matches!(*x, E::Mem(..)) => E::Cast(t, x),
                x => E::Cast(t, Box::new(x)),
            },
            e => e,
        }
    }
    map_body(body, &mut |e| once(e, layout));
    for _ in 0..8 {
        // each word member: the pointers it is cast to, and how often it is named at all
        let mut seen: BTreeMap<(String, String), (BTreeSet<String>, usize, usize)> = BTreeMap::new();
        let of = |e: &E, cx: &Cx| match e {
            E::Mem(a, m, arrow) => {
                let t = new_type(a, cx, layout)?;
                let r = if *arrow || !t.dims.is_empty() { t.inner()? } else { t };
                let r = cx.unit.plain(&r);
                (r.ptr == 0 && r.dims.is_empty() && layout.records.iter().any(|x| x.0 == r.base)).then(|| (r.base, m.clone()))
            }
            _ => None,
        };
        each_expr(body, &mut |e| {
            if let Some(k) = of(e, cx) {
                seen.entry(k).or_default().2 += 1;
            }
            if let E::Cast(t, x) = e {
                if let (true, Some(k)) = (t.ptr == 1 && t.dims.is_empty() && layout.records.iter().any(|r| r.0 == t.base), of(x, cx)) {
                    let s = seen.entry(k).or_default();
                    s.0.insert(t.base.clone());
                    s.1 += 1;
                }
            }
        });
        let at = |n: &str| layout.records.iter().position(|r| r.0 == n);
        let word = |r: &str, m: &str| cx.unit.records.get(r).and_then(|r| r.members.iter().find(|x| x.name == m)).map_or(false, |m| m.ty == Ty::of("s32") || m.ty == Ty::of("u32"));
        let found = seen.into_iter().find_map(|((r, m), (to, cast, all))| {
            let to = to.into_iter().next().filter(|_| cast == all)?;
            let (own, other) = (at(&r)?, at(&to)?);
            // the record pointed to is declared first, which it can't be when it is made of this one
            let apart = own != other && !made_of(&layout.records, other).contains(&own);
            let line = ["s32", "u32"].iter().map(|t| format!("    {t} {m};\n")).find(|l| layout.records[own].1.contains(l.as_str()));
            (word(&r, &m) && apart).then_some((r, m, to, own, other, line?))
        });
        let Some((r, m, to, own, other, line)) = found else { return };
        layout.records[own].1 = layout.records[own].1.replacen(&line, &format!("    {to} *{m};\n"), 1);
        if other > own {
            // with the records it is made of, in the order they have
            let mut first = made_of(&layout.records, other);
            first.insert(other);
            first.retain(|k| *k > own);
            let (mut k, mut moved) = (0, vec![]);
            layout.records.retain(|x| {
                let goes = first.contains(&k);
                if goes {
                    moved.push(x.clone());
                }
                k += 1;
                !goes
            });
            layout.records.splice(own..own, moved);
        }
        if let Some(x) = cx.unit.records.get_mut(&r).and_then(|r| r.members.iter_mut().find(|x| x.name == m)) {
            x.ty = Ty::to(&to);
        }
        let pointer = Ty::to(&to);
        fn go(e: E, is: &dyn Fn(&E) -> bool, pointer: &Ty) -> E {
            match map_kids(e, &mut |k| go(k, is, pointer)) {
                E::Cast(t, x) if t == *pointer && is(&x) => *x,
                e => e,
            }
        }
        let (cx, layout) = (&*cx, &*layout);
        let is = |x: &E| matches!(x, E::Mem(_, n, _) if *n == m) && new_type(x, cx, layout).as_ref() == Some(&pointer);
        map_body(body, &mut |e| go(e, &is, &pointer));
    }
}

/// `r->b = (s8) (r->b | 1);` with a byte for `b`: the store cuts the value anyway.
fn cut_by_the_store(e: E, cx: &Cx) -> E {
    if let E::Asg("=", a, b) = &e {
        if let E::Cast(t, v) = &**b {
            let whole = |t: &Ty| (t.ptr == 0 && t.dims.is_empty() && !t.is_float()).then(|| cx.unit.size(t)).flatten();
            let same = matches!(&**v, E::Bin("+" | "-" | "|" | "&" | "^", x, _) if x == a);
            if let (true, Some(to), Some(by), Some(_)) = (same, cx.ty(a).and_then(|t| whole(&t)), whole(t), cx.ty(v).and_then(|t| whole(&t))) {
                if to <= by {
                    return E::Asg("=", a.clone(), v.clone());
                }
            }
        }
    }
    e
}

/// The statement with its inner bodies emptied, for a rewrite of its own expressions.
fn shallow(s: &S) -> S {
    match s {
        S::If(c, ..) => S::If(c.clone(), vec![], vec![]),
        S::Switch(e, _) => S::Switch(e.clone(), vec![]),
        s => s.clone(),
    }
}
fn put_shallow(s: &mut S, by: S) {
    match (s, by) {
        (S::If(c, ..), S::If(d, ..)) => *c = d,
        (S::Switch(e, _), S::Switch(d, _)) => *e = d,
        (s, by) => *s = by,
    }
}
/// `a = b` or `a += b` without a call.
fn step_pure(s: &S) -> bool {
    own(s).iter().all(|e| match e {
        E::Asg(_, a, b) => pure(a) && pure(b),
        e => pure(e),
    })
}
/// Whether what the statement stores to and what `v` reads are different globals.
fn apart(s: &S, v: &E, cx: &Cx) -> bool {
    let none = BTreeSet::new();
    let root = |e: &E| match split(&cx.address(e)?.0, cx, &none)?.0 {
        E::Un("&", a) => match *a {
            E::Id(n) if !cx.is_local(&n) => Some(n),
            _ => None,
        },
        _ => None,
    };
    let mut good = true;
    let mut stored = Names::new();
    each_expr(std::slice::from_ref(s), &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if !matches!(&**a, E::Id(n) if cx.is_local(n)) => match root(a) {
            Some(n) => {
                stored.insert(n);
            }
            None => good = false,
        },
        E::Call(..) => good = false,
        _ => {}
    });
    fn seen(e: &E, cx: &Cx, root: &dyn Fn(&E) -> Option<String>, f: &mut dyn FnMut(Option<String>)) {
        if matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..)) || matches!(e, E::Id(n) if !cx.is_local(n)) {
            f(root(e));
            if let Some((l, _)) = cx.address(e) {
                l.t.iter().filter(|t| !matches!(t.0, E::Un("&", _))).for_each(|t| seen(&t.0, cx, root, f));
            }
            return;
        }
        kids(e).into_iter().for_each(|k| seen(k, cx, root, f));
    }
    seen(v, cx, &root, &mut |n| good &= n.map_or(false, |n| !stored.contains(&n)));
    good
}
fn pure_own(s: &S) -> bool {
    own(s).iter().all(|e| match e {
        E::Asg("=", a, b) => pure(a) && pure(b),
        e => pure(e),
    })
}
/// Whether nothing with an effect in `e` runs before `n` is read (its own store and the call it is an argument of run after).
fn pure_but_last(e: &E, n: &str) -> bool {
    match e {
        E::Asg("=", a, b) => pure(a) && pure_but_last(b, n),
        E::Call(f, args) => pure(f) && args.iter().all(|a| if uses(a, n) { pure_but_last(a, n) } else { pure(a) }),
        e if pure(e) => true,
        e => kids(e).iter().all(|k| if uses(k, n) { pure_but_last(k, n) } else { pure(k) }),
    }
}
/// Whether the local's type keeps the value as it is.
fn narrow_kept(v: &E, n: &str, cx: &Cx) -> bool {
    let (Some(a), Some(b)) = (cx.ty(v), cx.name_type(n)) else { return false };
    if a.ptr > 0 && b.ptr > 0 {
        return a.base == b.base && a.ptr == b.ptr;
    }
    a.base == b.base && a.ptr == b.ptr || (a.ptr == 0 && b.ptr == 0 && b.base == "s32" && matches!(a.base.as_str(), "s8" | "u8" | "s16" | "u16" | "s32"))
}

/// The addresses of the globals the source names: from the name itself, or from the words of the target's `lui` and the
/// instruction with the `%lo` of a renamed one.
fn addresses(cx: &Cx, asm: &str) -> BTreeMap<String, i64> {
    let mut out: BTreeMap<String, i64> = cx.unit.globals.keys().filter_map(|n| Some((n.clone(), address_of_name(n)?))).collect();
    let mut high: BTreeMap<String, i64> = BTreeMap::new();
    for line in asm.lines() {
        // /* offset address word */  lw $v0, %lo(name + 0x4)($v0)
        let part = |tag: &str| {
            let at = line.find(tag)? + tag.len();
            let inside = &line[at..at + line[at..].find(')')?];
            let (name, plus) = inside.split_once('+').map_or((inside, 0), |(n, k)| (n, number(k.trim()).unwrap_or(0)));
            let word = line.strip_prefix("/*")?.split("*/").next()?.split_whitespace().last()?;
            Some((inside.to_string(), name.trim().to_string(), plus, i64::from_str_radix(word, 16).ok()? & 0xFFFF))
        };
        if let Some((inside, _, _, hi)) = part("%hi(") {
            high.insert(inside, hi);
        } else if let Some((inside, name, plus, lo)) = part("%lo(") {
            if let Some(hi) = high.get(&inside) {
                out.entry(name).or_insert((hi << 16) + (lo as u16 as i16 as i64) - plus);
            }
        }
    }
    out
}

/// `static __inline__ int __repair_inline(s32 a, s32 b) { return a > b; }`, an earlier search's way to write a test: the
/// test itself.
fn say_inline_tests(body: &mut Vec<S>, source: &str) {
    const NAME: &str = "__repair_inline";
    let Some(k) = source.find(&format!("int {NAME}(s32 a, s32 b) {{ return a ")) else { return };
    let mut rest = source[k..].split("return a ").nth(1).unwrap_or("").split_whitespace();
    let (op, true) = (rest.next().unwrap_or(""), rest.next() == Some("b;")) else { return };
    let Some(op) = ["==", "!=", "<", ">", "<=", ">="].into_iter().find(|o| *o == op) else { return };
    fn go(e: E, op: &'static str) -> E {
        match map_kids(e, &mut |k| go(k, op)) {
            E::Call(f, a) if *f == id(NAME) && a.len() == 2 => {
                let word = |e: &E| if matches!(e, E::Num(..)) { e.clone() } else { cast(Ty::of("s32"), e.clone()) };
                // the constant second, as it is written
                let turned = match op {
                    "<" => ">",
                    ">" => "<",
                    "<=" => ">=",
                    ">=" => "<=",
                    o => o,
                };
                if matches!(a[0], E::Num(..)) { bin(turned, word(&a[1]), word(&a[0])) } else { bin(op, word(&a[0]), word(&a[1])) }
            }
            e => e,
        }
    }
    map_body(body, &mut |e| go(e, op));
}

/// The type of the one load or store width the target uses at `%lo(symbol + distance)`.
fn widths(asm: &str) -> BTreeMap<(String, i64), Ty> {
    let mut all: BTreeMap<(String, i64), BTreeSet<&str>> = BTreeMap::new();
    let lines: Vec<&str> = asm.lines().map(|l| l.rsplit("*/").next().unwrap_or(l).trim()).collect();
    // a plain copy of a signed halfword is `lhu` and `sh`, which don't say the sign
    let copied = |at: usize, r: &str| {
        let next = lines[at + 1..].iter().take(8).find(|l| l.split([',', ' ', '\t', '(', ')']).any(|w| w == r));
        next.map_or(false, |l| l.split_once(char::is_whitespace).map_or(false, |(op, x)| matches!(op, "sh" | "sb") && x.trim().split(',').next() == Some(r)))
    };
    for (at_line, t) in lines.iter().copied().enumerate() {
        let (Some((op, rest)), Some(at)) = (t.split_once(char::is_whitespace), t.find("%lo(")) else { continue };
        let inside = t[at + 4..].split(')').next().unwrap_or("");
        let (name, plus) = inside.split_once('+').map_or((inside, 0), |(n, k)| (n, number(k.trim()).unwrap_or(0)));
        let ty = match op {
            "lhu" if copied(at_line, rest.split(',').next().unwrap_or("").trim()) => "?16",
            "lbu" if copied(at_line, rest.split(',').next().unwrap_or("").trim()) => "?8",
            "lh" => "s16",
            "lhu" => "u16",
            "lb" => "s8",
            "lbu" => "u8",
            "lwc1" | "swc1" => "f32",
            // a store doesn't say the sign
            "sh" => "?16",
            "sb" => "?8",
            "lw" | "sw" => "s32",
            _ if rest.contains(")(") => "",
            _ => continue,
        };
        all.entry((name.trim().to_string(), plus)).or_default().insert(ty);
    }
    fn one<'a>(v: &BTreeSet<&'a str>) -> Option<&'a str> {
        match v.iter().copied().collect::<Vec<_>>()[..] {
            ["?16"] => Some("s16"),
            ["?8"] => Some("u8"),
            ["?16", t @ ("s16" | "u16")] | ["?8", t @ ("s8" | "u8")] => Some(t),
            [t @ ("s16" | "u16" | "s8" | "u8" | "f32" | "s32")] => Some(t),
            _ => None,
        }
    }
    all.into_iter().filter_map(|(n, v)| Some((n, Ty::of(one(&v)?)))).collect()
}

/// The same for a symbol whose address stays in a register: `addiu $s0, $v0, %lo(T)`, `addu $v1, $s1, $s0`,
/// `lhu $v0, 0x0($v1)` reads a halfword at `T` plus an offset.
fn walked_widths(asm: &str) -> BTreeMap<(String, i64), Ty> {
    let mut held: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
    let mut all: BTreeMap<(String, i64), BTreeSet<&str>> = BTreeMap::new();
    for l in asm.lines() {
        let l = l.rsplit("*/").next().unwrap_or(l).trim();
        let Some((op, rest)) = l.split_once(char::is_whitespace) else { continue };
        let o: Vec<&str> = rest.split(',').map(|x| x.trim()).collect();
        if let (Some((k, r)), 2) = (o.last().and_then(|x| x.strip_suffix(')')).and_then(|x| x.split_once('(')), o.len()) {
            if let (Some((n, true)), Some(k)) = (held.get(r), number(k.trim())) {
                all.entry((n.to_string(), k)).or_default().insert(match op {
                    "lh" => "s16",
                    "lhu" => "u16",
                    "lb" => "s8",
                    "lbu" => "u8",
                    // a store says no sign, and a word may be anything
                    _ => "",
                });
            }
        }
        if op.starts_with(['b', 'j']) || matches!(op, "sw" | "sh" | "sb" | "swc1" | "sdc1" | "nop" | "sd") {
            if op.starts_with("jal") {
                held.retain(|r, _| r.starts_with("$s") || *r == "$fp");
            }
            continue;
        }
        let symbol = o.get(2).filter(|_| op == "addiu").and_then(|x| x.strip_prefix("%lo(")).and_then(|x| x.strip_suffix(')')).filter(|x| !x.contains('+'));
        let sum = if op == "addu" && o.len() == 3 {
            let one: Vec<&(&str, bool)> = o[1..].iter().filter_map(|r| held.get(r)).collect();
            if let [(n, false)] = one[..] { Some((*n, true)) } else { None }
        } else {
            None
        };
        held.remove(o[0]);
        held.extend(symbol.map(|n| (n, false)).or(sum).map(|x| (o[0], x)));
    }
    all.into_iter().filter_map(|(k, v)| if let [t @ ("s16" | "u16" | "s8" | "u8")] = v.into_iter().collect::<Vec<_>>()[..] { Some((k, Ty::of(t))) } else { None }).collect()
}

/// `*(&D_80010002 + off)` with `extern M2C_UNK D_80010002;`: m2c left the type out, and the target's instruction says it.
/// With `extern char D_80010002[];` every access has a cast, `*(s32 *) (D_80010002 + off)`, whose type is as much a guess,
/// and so is a word where the target loads a halfword.
fn say_widths(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let mut by = widths(asm);
    for (k, ty) in walked_widths(asm) {
        by.entry(k).or_insert(ty);
    }
    if by.is_empty() {
        return;
    }
    fn uncast(mut e: &E) -> &E {
        while let E::Cast(t, a) = e {
            if t.ptr == 0 {
                break;
            }
            e = a;
        }
        e
    }
    // a local that only ever holds the symbol's address: `base = D_80010002;`
    let same: BTreeMap<String, String> = assigned(body, cx)
        .into_iter()
        .filter_map(|(n, v)| {
            let one = |e: &E| match &cx.lin(e) {
                Lin { t, c: 0 } => match &t[..] {
                    [(E::Un("&", x), 1)] => if let E::Id(g) = &**x { Some(g.clone()).filter(|g| !cx.is_local(g)) } else { None },
                    _ => None,
                },
                _ => None,
            };
            let g = one(&v.first()?.1)?;
            v.iter().all(|x| one(&x.1).as_ref() == Some(&g)).then_some((n, g))
        })
        .collect();
    fn go(e: E, cx: &Cx, by: &BTreeMap<(String, i64), Ty>, same: &BTreeMap<String, String>) -> E {
        let to = match &e {
            E::Un("*", p) if matches!(uncast(p), E::Bin("+", ..)) => (|| {
                let l = cx.lin(p);
                let name = l.t.iter().find_map(|(a, k)| match a {
                    E::Un("&", x) if *k == 1 => if let E::Id(n) = &**x { Some(n) } else { None },
                    E::Id(n) if *k == 1 => same.get(n),
                    _ => None,
                })?;
                let new = by.get(&(name.clone(), l.c))?;
                let (old, own) = (cx.ty(&e)?, cx.unit.globals.get(name)?);
                if own.ptr > 0 || own.func.is_some() || !old.dims.is_empty() || cx.unit.record(&old).is_some() {
                    return None;
                }
                let untyped = own.base == "M2C_UNK";
                let bytes = matches!(own.base.as_str(), "char" | "s8" | "u8") && own.dims.len() == 1;
                let (z, n) = (cx.unit.size(&old), cx.unit.size(new));
                let word = *new == Ty::of("s32");
                // a word may be anything of its size
                let differs = z != n || !word && old != *new && (untyped || bytes || old.is_float() != new.is_float());
                (differs && (untyped || !cx.unit.given.contains_key(name))).then(|| new.clone())
            })(),
            _ => None,
        };
        match (to, map_kids(e, &mut |k| go(k, cx, by, same))) {
            (Some(t), E::Un(op, p)) => un(op, cast(t.pointer(), uncast(&p).clone())),
            (_, e) => e,
        }
    }
    map_body(body, &mut |e| go(e, cx, &by, &same));
}

/// `*(s32 *) (i * 4 + t[k].f0)` with a two-byte `f0`, m2c's guess: nothing else there is an address, so the member is a
/// pointer. It is read as a word.
fn say_pointers(body: &mut Vec<S>, cx: &Cx) {
    let set = assigned(body, cx);
    fn go(e: E, cx: &Cx, set: &BTreeMap<String, Vec<(bool, E)>>) -> E {
        let mut to = None;
        if let E::Un("*", p) = &e {
            let l = cx.lin(p);
            // (a local that is always a multiple of four is an offset)
            let offset = |e: &E| matches!(e, E::Id(n) if cx.is_local(n)) && grain(&Lin::atom(e.clone()), cx, set, 3) % 4 == 0;
            let once: Vec<&E> = l.t.iter().filter(|t| t.1 == 1 && !offset(&t.0)).map(|t| &t.0).collect();
            let half = |e: &E| matches!(e, E::Mem(..)) && cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s16" | "u16"));
            let base = |e: &E| matches!(e, E::Un("&", _)) || cx.ty(e).map_or(true, |t| t.ptr > 0);
            if let ([m], false) = (&once[..], l.t.iter().any(|t| base(&t.0))) {
                if half(m) {
                    to = Some((*m).clone());
                }
            }
        }
        let e = map_kids(e, &mut |k| go(k, cx, set));
        let Some(m) = to else { return e };
        fn put(e: E, m: &E) -> E {
            if e == *m {
                return un("*", cast(Ty::to("s32"), un("&", e)));
            }
            map_kids(e, &mut |k| put(k, m))
        }
        put(e, &m)
    }
    map_body(body, &mut |e| go(e, cx, &set));
}

/// `f = *(s32 *) (..)` in a function whose target converts no integer to a float: m2c didn't know the word is a float.
fn say_floats(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let has = |ops: &[&str]| asm.lines().any(|l| l.split_whitespace().any(|w| ops.contains(&w)));
    let (load, store) = (!has(&["cvt.s.w", "cvt.d.w"]), !has(&["cvt.w.s", "cvt.w.d", "trunc.w.s", "trunc.w.d", "cfc1"]));
    if !has(&["lwc1", "swc1"]) || !(load || store) {
        return;
    }
    let float = |e: &E| cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && t.base == "f32");
    let word = |e: &E| matches!(e, E::Un("*", _)) && cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "u32" | "M2C_UNK"));
    let say = |e: E| match e {
        E::Un(op, p) => un(op, cast(Ty::to("f32"), *p)),
        e => e,
    };
    fn go(e: E, f: &dyn Fn(E) -> E) -> E {
        f(map_kids(e, &mut |k| go(k, f)))
    }
    map_body(body, &mut |e| {
        go(e, &|e| match e {
            E::Asg("=", a, b) if load && float(&a) && word(&b) => E::Asg("=", a, Box::new(say(*b))),
            E::Asg("=", a, b) if store && float(&b) && word(&a) => E::Asg("=", Box::new(say(*a)), b),
            E::Bin(op @ ("+" | "-" | "*" | "/" | "<" | ">" | "<=" | ">=" | "==" | "!="), a, b) if load && float(&a) && word(&b) => bin(op, *a, say(*b)),
            E::Bin(op @ ("+" | "-" | "*" | "/" | "<" | ">" | "<=" | ">=" | "==" | "!="), a, b) if load && float(&b) && word(&a) => bin(op, say(*a), *b),
            e => e,
        })
    });
}

/// `s32 *p = &D; ... p += 0x15;` where the target adds 0x15: `p` walks bytes, and m2c only guessed at words. So do its copies.
fn byte_cursors(body: &[S], cx: &mut Cx, asm: &str) {
    // `addiu $t0, $t0, 0x15`
    let mut steps = BTreeSet::new();
    for line in asm.lines() {
        let Some(at) = line.find("addiu ") else { continue };
        if let [d, a, k] = line[at + 6..].split(',').map(|x| x.trim()).collect::<Vec<_>>()[..] {
            if d == a && d != "$sp" {
                steps.extend(number(k));
            }
        }
    }
    let word = |cx: &Cx, n: &str| cx.vars.get(n).map_or(false, |t| t.ptr == 1 && t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "M2C_UNK"));
    let mut found = Names::new();
    each_expr(body, &mut |e| {
        let E::Asg("+=", p, k) = e else { return };
        if let (E::Id(p), E::Num(k, _)) = (&**p, &**k) {
            if word(cx, p) && k % 4 != 0 && steps.contains(k) && !steps.contains(&(k * 4)) {
                found.insert(p.clone());
            }
        }
    });
    if found.is_empty() {
        return;
    }
    each_expr(body, &mut |e| {
        if let E::Asg("=", a, b) = e {
            if let (E::Id(a), E::Id(b)) = (&**a, &**b) {
                if found.contains(b) && word(cx, a) && !cx.func_params.contains(a) {
                    found.insert(a.clone());
                }
            }
        }
    });
    for n in found {
        cx.vars.insert(n, Ty::to("s8"));
    }
}

/// The shifts the target adds to something as they come out: `sra $v0, $v0, 14; lui ..; addiu ..; addu $v0, $v0, $t0`.
fn added_shifts(asm: &str) -> BTreeSet<i64> {
    let lines: Vec<(&str, Vec<&str>)> = asm
        .lines()
        .filter_map(|l| l.rsplit("*/").next().unwrap_or(l).trim().split_once(char::is_whitespace))
        .map(|(op, rest)| (op, rest.split(',').map(|x| x.trim()).collect()))
        .collect();
    let mut out = BTreeSet::new();
    for (at, (op, o)) in lines.iter().enumerate() {
        let (true, [d, _, k]) = (*op == "sra", &o[..]) else { continue };
        let next = lines[at + 1..].iter().take(8).find(|(_, o)| o.contains(d));
        if let (Some(("addu", _)), Some(k)) = (next.map(|(op, o)| (*op, o)), number(k)) {
            out.insert(k);
        }
    }
    out
}

/// `*(s32 *) ((v >> 0xE) + &D)` with `extern s32 D;`: `v >> 0xE` of a `v = i << 0x10` is `i * 4`, a distance in bytes, and
/// the target adds it as it is. As m2c wrote it C scales it by 4 again and reads every fourth word, which families then
/// wrote as a table of 16-byte records: another program that scored better.
fn byte_sums(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let added = added_shifts(asm);
    if added.is_empty() {
        return;
    }
    fn go(e: E, cx: &Cx, added: &BTreeSet<i64>) -> E {
        let e = map_kids(e, &mut |k| go(k, cx, added));
        let E::Bin("+", a, b) = e else { return e };
        // the symbol's size, when `n` is a byte offset already for elements of that size
        let fits = |x: &E, n: &E| {
            let E::Un("&", g) = x else { return false };
            let (E::Id(g), E::Bin(">>", _, k)) = (&**g, n) else { return false };
            let E::Num(k, _) = &**k else { return false };
            let size = cx.unit.globals.get(g).filter(|t| !cx.is_local(g) && t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && cx.unit.record(t).is_none()).and_then(|t| cx.unit.size(t));
            size.map_or(false, |z| matches!(z, 2 | 4 | 8) && added.contains(k) && [16, 24].contains(&(k + z.trailing_zeros() as i64)))
        };
        if fits(&a, &b) {
            bin("+", cast(Ty::to("s8"), *a), *b)
        } else if fits(&b, &a) {
            bin("+", *a, cast(Ty::to("s8"), *b))
        } else {
            E::Bin("+", a, b)
        }
    }
    map_body(body, &mut |e| go(e, cx, &added));
}

/// The symbols whose address the target adds something to: `lui $at, %hi(X); addu $at, $at, $s0; lw $v0, %lo(X)($at)`.
fn indexed(asm: &str) -> Names {
    let mut out = Names::new();
    // the register with the high half, its symbol, and whether something was added
    let mut high: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for line in asm.lines() {
        let t = line.rsplit("*/").next().unwrap_or(line).trim();
        let Some((op, rest)) = t.split_once(char::is_whitespace) else { continue };
        let parts: Vec<&str> = rest.split(',').map(|x| x.trim()).collect();
        let named = |tag: &str| rest.split(tag).nth(1).and_then(|x| x.split([')', '+']).next()).map(|x| x.trim().to_string());
        if let (Some(n), false) = (named("%lo("), op == "addiu") {
            let base = rest.rsplit('(').next().unwrap_or("").trim_end_matches(')');
            if high.get(base).map_or(false, |h| h.0 == n && h.1) {
                out.insert(n);
            }
        }
        if let ("lui", Some(n)) = (op, named("%hi(")) {
            high.insert(parts[0].to_string(), (n, false));
        } else if let ("addu", [d, a, b]) = (op, &parts[..]) {
            let from = high.get(*a).or(high.get(*b)).map(|h| h.0.clone());
            match from {
                Some(n) => high.insert(d.to_string(), (n, true)),
                None => high.remove(*d),
            };
        } else if !op.starts_with('s') && !op.starts_with('b') {
            high.remove(parts[0]);
        }
    }
    out
}

/// `*(s32 *) (D_80010004 + off)` with `extern s32 D_80010004;`: m2c left the `&` out, for the target adds to the address.
fn say_addresses(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let mut by = indexed(asm);
    by.retain(|n| !cx.is_local(n) && cx.unit.globals.get(n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && !cx.unit.plain(t).is_float() && cx.unit.record(t).is_none()));
    if by.is_empty() {
        return;
    }
    fn sum(e: E, by: &Names) -> E {
        match e {
            E::Id(n) if by.contains(&n) => cast(Ty::to("s8"), un("&", id(&n))),
            E::Bin("+", a, b) => bin("+", sum(*a, by), sum(*b, by)),
            E::Cast(t, a) if t.ptr > 0 => cast(t, sum(*a, by)),
            e => e,
        }
    }
    fn go(e: E, by: &Names) -> E {
        let e = map_kids(e, &mut |k| go(k, by));
        match e {
            E::Un("*", p) if matches!(&*p, E::Cast(t, x) if t.ptr > 0 && matches!(**x, E::Bin("+", ..))) => un("*", sum(*p, by)),
            e => e,
        }
    }
    map_body(body, &mut |e| go(e, &by));
}

/// Steps by the function called: those the target takes in the call's delay slot, or in the slot of the branch on its
/// result, and never ahead of a call of that function. The call's arguments were read before them.
fn slot_steps(asm: &str) -> BTreeSet<(String, i64)> {
    let (mut slot, mut other) = (BTreeSet::new(), BTreeSet::new());
    let mut ahead: Vec<i64> = vec![];
    let mut callee = String::new();
    // lines since the call, and whether the last one was a branch on its result
    let (mut since, mut branch) = (9, false);
    for line in asm.lines() {
        let t = line.rsplit("*/").next().unwrap_or(line).trim();
        if t.is_empty() {
            continue;
        }
        if t.ends_with(':') {
            ahead.clear();
            since = 9;
            continue;
        }
        let mut w = t.splitn(2, char::is_whitespace);
        let (op, rest) = (w.next().unwrap_or(""), w.next().unwrap_or("").trim());
        let parts: Vec<&str> = rest.split(',').map(|x| x.trim()).collect();
        since += 1;
        if let ("addiu", [a, b, k]) = (op, &parts[..]) {
            if let (true, Some(k)) = (a == b && *a != "$sp", k.strip_prefix('-').map_or(number(k), |k| number(k).map(|k| -k))) {
                if since == 1 || since == 3 && branch {
                    slot.insert((callee.clone(), k));
                } else {
                    ahead.push(k);
                }
            }
        }
        branch = since == 2 && op.starts_with('b') && rest.starts_with("$v0");
        if op == "jal" {
            callee = rest.to_string();
            other.extend(ahead.drain(..).map(|k| (callee.clone(), k)));
            since = 0;
        }
    }
    slot.difference(&other).cloned().collect()
}

/// `p += 8; f(*p);` as `f(*p); p += 8;` for those steps: m2c writes the delay slot before the call it belongs to.
fn after_call(body: &mut Vec<S>, cx: &Cx, steps: &BTreeSet<(String, i64)>) {
    if steps.is_empty() {
        return;
    }
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            after_call(b, cx, steps);
        }
    }
    let mut k = 0;
    while k + 1 < body.len() {
        if let Some((x, by)) = step_of(&body[k], cx).filter(|s| steps.iter().any(|t| t.1 == s.1)) {
            // the step's own call: the next statement, or the one after others that leave the local alone
            let next = (k + 1..body.len()).find(|&j| {
                let mut hit = false;
                each_expr(std::slice::from_ref(&body[j]), &mut |e| hit |= *e == id(&x) || matches!(e, E::Call(..)));
                hit || !bodies(&body[j]).is_empty() || matches!(body[j], S::Label(_))
            });
            let Some(j) = next else {
                k += 1;
                continue;
            };
            let mut reads = false;
            for e in own(&body[j]) {
                walk(e, &mut |e| {
                    if let E::Call(f, a) = e {
                        let named = matches!(&**f, E::Id(f) if steps.contains(&(f.clone(), by)));
                        reads |= named && a.iter().any(|a| uses(a, &x));
                    }
                });
            }
            if reads {
                match &mut body[j] {
                    S::Expr(_) => {
                        let s = body.remove(k);
                        body.insert(j, s);
                    }
                    S::If(_, a, b) => {
                        let (mut a2, mut b2) = (std::mem::take(a), std::mem::take(b));
                        let s = body[k].clone();
                        a2.insert(0, s.clone());
                        b2.insert(0, s);
                        if let S::If(_, a, b) = &mut body[j] {
                            (*a, *b) = (a2, b2);
                        }
                        body.remove(k);
                    }
                    _ => {}
                }
            }
        }
        k += 1;
    }
}

pub struct Prepared {
    /// What the source reads in memory, which locals are there, and what it does.
    shared: Vec<i64>,
    arrays: Names,
    traces: Vec<(u64, tree_run::Trace)>,
    /// Locals that hold the address of one element, and stay.
    held: Names,
    /// Symbols the target reads by their own address.
    named: Names,
    pub cx: Cx,
    pub func: Func,
    /// The body in plain C, blocks opened, before any rewrite.
    pub original: Vec<S>,
    pub body: Vec<S>,
    pub keep: Names,
    pub taken: Names,
    pub places: BTreeMap<String, i64>,
    /// The constants the target compares with, and whether as unsigned.
    pub bounds: BTreeSet<(bool, i64)>,
    /// The target cuts no register it counts in to a halfword.
    whole: bool,
    /// The symbols the target takes the address of and never reads at a distance from: what a record assignment copies.
    blocks: Names,
    /// Every step in memory whose result is tested is loaded again for it: `sw $v0, 0x10($s4); lw $v0, 0($s0)`.
    again: bool,
    /// The places in the frame the target takes the address of.
    framed: BTreeSet<i64>,
}

/// A name two blocks declare gets one of its own in each: `{ s8 *p = a; .. } { s8 *p = b; .. }`.
fn own_names(func: &mut Func) {
    let mut seen: Names = func.params.iter().map(|p| p.name.clone()).collect();
    fn go(b: &mut Vec<S>, seen: &mut Names) {
        let mut k = 0;
        while k < b.len() {
            let mut again: Vec<String> = vec![];
            if let S::Decl(v) = &b[k] {
                again.extend(v.iter().filter(|v| !seen.insert(v.name.clone())).map(|v| v.name.clone()));
            }
            for n in again {
                let mut new = n.clone();
                for i in 2.. {
                    new = format!("{n}_{i}");
                    if seen.insert(new.clone()) {
                        break;
                    }
                }
                let mut rest = b.split_off(k);
                map_body(&mut rest, &mut |e| subst(e, &n, &id(&new)));
                if let S::Decl(v) = &mut rest[0] {
                    v.iter_mut().filter(|v| v.name == n).for_each(|v| v.name = new.clone());
                }
                b.append(&mut rest);
            }
            for x in bodies_mut(&mut b[k]) {
                go(x, seen);
            }
            k += 1;
        }
    }
    go(&mut func.body, &mut seen);
}

/// Locals of inner blocks are left there; every top-level one is known by type.
pub fn prepare(source: &[char], header: &[char], name: &str, asm: &str) -> Option<Prepared> {
    let (unit, func) = read(source, header, name)?;
    let mut func = func;
    own_names(&mut func);
    let mut vars = BTreeMap::new();
    for p in &func.params {
        vars.insert(p.name.clone(), p.ty.clone());
    }
    let mut twice = false;
    let mut raw = false;
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            for v in v {
                twice |= vars.insert(v.name.clone(), v.ty.clone()).is_some();
            }
        }
        raw |= matches!(s, S::Raw(_));
    });
    if twice || raw || size(&func.body) > 2500 {
        return None;
    }
    // `jr $ra` as the listing's word
    let little = asm.contains("0800E003");
    let mut cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little };
    // `sizeof(t[0])`
    fn sized(e: E, cx: &Cx, good: &mut bool) -> E {
        match e {
            E::Un("sizeof", a) => match cx.ty(&a).and_then(|t| cx.unit.size(&t)) {
                Some(z) => num(z),
                None => {
                    *good = false;
                    E::Un("sizeof", a)
                }
            },
            // `(&x)[0]` is `x`: a search left it to hold a value in place
            E::Index(a, z) if *z == num(0) && matches!(&*a, E::Un("&", x) if matches!(**x, E::Id(_))) => match *a {
                E::Un(_, x) => *x,
                _ => unreachable!(),
            },
            // `at += sizeof(Item)`: a step is a number
            E::Asg("+=", x, k) if matches!(&*k, E::SizeOf(t) if cx.unit.size(t).is_some()) => {
                let E::SizeOf(t) = &*k else { unreachable!() };
                E::Asg("+=", x, Box::new(num(cx.unit.size(t).unwrap())))
            }
            e => map_kids(e, &mut |k| sized(k, cx, good)),
        }
    }
    let mut good = true;
    map_body(&mut func.body, &mut |e| sized(e, &cx, &mut good));
    if !good {
        return None;
    }
    let mut own = addressed(&func.body);
    let members = frame_members(&func.body);
    own.extend(members.iter().cloned());
    half_rows(&mut func.body, &cx, asm);
    unsigned_conversions(&mut func.body, &cx);
    one_value_at_label(&mut func.body, &cx);
    one_step_at_label(&mut func.body, &cx);
    rows_in_each_arm(&mut func.body, &cx, &own);
    for g in held_addresses(&func.body, &cx) {
        cx.unit.globals.insert(g, Ty::to("u8"));
    }
    // the declarations go to the top; what they set becomes a statement
    let mut body = vec![];
    let mut decls = vec![];
    fn lift(b: Vec<S>, decls: &mut Vec<Var>) -> Option<Vec<S>> {
        let mut out = vec![];
        for mut s in b {
            if let S::Decl(v) = s {
                for mut v in v {
                    if v.storage != "static" && !matches!(v.init, Some(E::Init(_))) {
                        if !v.ty.dims.is_empty() && v.init.is_some() {
                            return None;
                        }
                        if let Some(e) = v.init.take() {
                            out.push(asg(id(&v.name), e));
                        }
                    }
                    decls.push(v);
                }
                continue;
            }
            for x in bodies_mut(&mut s) {
                *x = lift(std::mem::take(x), decls)?;
            }
            out.push(s);
        }
        Some(out)
    }
    body.extend(lift(func.body.clone(), &mut decls)?);
    let mut body = plain_loops(body);
    say_inline_tests(&mut body, &source.iter().collect::<String>());
    let again = tests_read_again(&body, &cx);
    settle(&mut body, &cx);
    byte_cursors(&body, &mut cx, asm);
    byte_sums(&mut body, &cx, asm);
    say_addresses(&mut body, &cx, asm);
    say_widths(&mut body, &cx, asm);
    say_words(&mut body, &cx, asm);
    // `&p[n]` of a pointer takes no address of `p`
    fn sums(e: E, cx: &Cx) -> E {
        match map_kids(e, &mut |k| sums(k, cx)) {
            E::Un("&", a) => match *a {
                E::Index(p, n) if matches!(&*p, E::Id(x) if cx.vars.get(x).map_or(false, |t| t.ptr > 0 && t.dims.is_empty())) => bin("+", *p, *n),
                a => un("&", a),
            },
            e => e,
        }
    }
    map_body(&mut body, &mut |e| sums(e, &cx));
    say_frame(&mut body, &cx);
    say_pointers(&mut body, &cx);
    say_floats(&mut body, &cx, asm);
    say_bytes(&mut body, &cx, &immediates(asm));
    signed_counters(&body, &mut cx);
    let mut places = addresses(&cx, asm);
    renamed(&body, &cx, asm, &mut places);
    say_narrow(&mut body, &cx, &places);
    let steps = slot_steps(asm);
    let names = if steps.is_empty() { BTreeMap::new() } else { listed(&body, &|n| cx.is_local(n), asm) };
    let steps = names.iter().flat_map(|(n, there)| steps.iter().filter(move |s| s.0 == *there).map(move |s| (n.clone(), s.1))).collect();
    after_call(&mut body, &cx, &steps);
    let original = body.clone();
    func.body = vec![S::Decl(decls)];
    let mut taken: Names = lex(source)?.into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    taken.extend(cx.unit.globals.keys().cloned());
    taken.extend(cx.unit.typedefs.keys().cloned());
    let mut keep = addressed(&body);
    keep.extend(members);
    row_numbers(&mut body, &mut cx, &mut taken, &keep);
    // `&sp10` walked over: what m2c calls sp14, sp18... above it may be more of the same array, up to one that can't be:
    // an array of its own, or a pointer m2c saw spilled there
    // (one that steps is a variable the compiler had no register for, not the rest of an array)
    let mut steps = Names::new();
    each(&body, &mut |s| {
        if let Some((x, _)) = step_of(s, &cx) {
            steps.insert(x);
        }
    });
    let mut frame: Vec<(i64, &String, &Ty)> = cx.vars.iter().filter_map(|(n, t)| Some((stack_offset(n)?, n, t))).collect();
    frame.sort_by_key(|x| x.0);
    let lows: Vec<usize> = (0..frame.len()).filter(|&k| frame[k].2.dims.is_empty() && keep.contains(frame[k].1)).collect();
    for k in lows {
        let own = |t: &Ty| !t.dims.is_empty() || t.ptr > 0 && frame[k].2.ptr == 0;
        keep.extend(frame[k + 1..].iter().take_while(|x| !own(x.2)).filter(|x| !steps.contains(x.1)).map(|x| x.1.clone()));
    }
    let mut bounds = BTreeSet::new();
    let named = asm.split("%lo(").skip(1).filter_map(|x| x.split(')').next()).map(|x| x.to_string()).collect();
    for line in asm.lines() {
        if let Some(at) = line.find("slti") {
            if let Some(v) = line.rsplit(',').next().and_then(|t| number(t.trim())) {
                bounds.insert((line[at..].starts_with("sltiu"), v));
            }
        }
    }
    Some(Prepared { again, framed: framed(asm), whole: counts_in_words(asm), blocks: blocks(asm), cx, func, original, body, keep, taken, places, bounds, named, held: Names::new(), shared: vec![], arrays: Names::new(), traces: vec![] })
}

/// Whether an assignment's value is worth carrying to its uses: a constant, a copy or a sum without memory reads.
fn carried(cx: &Cx, x: &str, e: &E, keep: &Names) -> bool {
    // `v = &vec.x; v[1] = ..;`: the pointer into a local record stays, `(&vec.x)[1]` is nobody's
    if matches!(e, E::Un("&", m) if matches!(&**m, E::Mem(o, _, false) if matches!(&**o, E::Id(r) if cx.is_local(r)))) {
        return false;
    }
    let Some(t) = cx.vars.get(x) else { return false };
    let t = cx.unit.plain(t);
    if keep.contains(x) || !t.dims.is_empty() || t.is_float() || cx.loads(e) {
        return false;
    }
    if t.ptr == 0 && cx.unit.size(&t) != Some(4) && !matches!(e, E::Num(..)) {
        return false;
    }
    let l = cx.lin(e);
    // `sp5C = arg2 - 1`: a count the target worked out once and kept in its frame
    if let ([(E::Id(n), 1)], true) = (&l.t[..], l.c != 0 && t.ptr == 0 && stack_offset(x).is_some()) {
        if cx.func_params.contains(n) && cx.vars.get(n).map_or(false, |t| t.ptr == 0) {
            return false;
        }
    }
    l.t.iter().all(|(a, _)| match a {
        E::Id(n) => !keep.contains(n) && cx.name_type(n).map_or(false, |t| !t.is_float()),
        E::Un("&", _) => true,
        E::Cast(_, a) => matches!(**a, E::Id(_)),
        _ => false,
    })
}

/// The value as the local's type reads it.
fn as_type(cx: &Cx, x: &str, e: &E) -> E {
    let t = cx.unit.plain(&cx.vars[x]);
    match cx.promoted(e) {
        Some(f) if f.base == t.base && f.ptr == t.ptr => e.clone(),
        _ if matches!(e, E::Num(..)) && t.ptr == 0 => e.clone(),
        _ => cast(t, e.clone()),
    }
}

/// A local set once, to an address of a global or a constant, is that wherever it is read.
fn carry_fixed(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut set: BTreeMap<String, (usize, Option<E>)> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Asg(op, a, _) | E::Post(op, a) | E::Un(op @ ("++" | "--"), a) = e {
            if let E::Id(n) = &**a {
                let v = match e {
                    E::Asg("=", _, v) if *op == "=" => Some((**v).clone()),
                    _ => None,
                };
                let c = set.entry(n.clone()).or_insert((0, None));
                *c = (c.0 + 1, v);
            }
        }
    });
    for (n, (k, v)) in set {
        let (1, Some(v)) = (k, v) else { continue };
        let l = cx.lin(&v);
        let symbol = l.t.len() == 1 && l.t[0].1 == 1 && matches!(&l.t[0].0, E::Un("&", x) if matches!(&**x, E::Id(g) if !cx.is_local(g)));
        if !(symbol || l.constant().is_some()) || !carried(cx, &n, &v, keep) || cx.func_params.contains(&n) {
            continue;
        }
        let by = as_type(cx, &n, &v);
        map_body(body, &mut |e| match e {
            E::Asg("=", ref a, ref b) if **a == id(&n) && **b == v => e,
            e => subst(e, &n, &by),
        });
    }
}

/// `i < 0x20U` where the target compares with `sltiu` only.
fn unsigned_bounds(body: &mut Vec<S>, p: &Prepared) {
    for s in body.iter_mut() {
        if let S::For(_, Some(c), ..) | S::Do(_, c) | S::While(c, _) = s {
            if let E::Bin("<", a, b) = c {
                if let (E::Id(x), E::Num(v, t)) = (&**a, &**b) {
                    let (signed, unsigned) = (p.bounds.contains(&(false, *v)), p.bounds.contains(&(true, *v)));
                    if unsigned && !signed && *v > 0 && !t.ends_with('U') && p.cx.vars.get(x).map_or(false, |t| *t == Ty::of("s32")) {
                        **b = E::Num(*v, format!("{t}U"));
                    }
                }
            }
        }
        for b in bodies_mut(s) {
            unsigned_bounds(b, p);
        }
    }
}

/// Whether the target has a loop that ends in a plain jump to its top.
fn jumps_back(asm: &str) -> bool {
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    for (k, line) in asm.lines().enumerate() {
        let t = line.rsplit("*/").next().unwrap_or(line).trim();
        if let Some(l) = t.strip_suffix(':') {
            at.insert(l.rsplit(' ').next().unwrap_or(l).to_string(), k);
        }
        let mut w = t.split_whitespace();
        if matches!(w.next(), Some("j" | "b")) && w.next().map_or(false, |l| at.contains_key(l)) {
            return true;
        }
    }
    false
}

/// Marks the loops tested at the top so that they stay as they are.
fn open_loops(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            open_loops(b);
        }
        if let S::Loop(b) = s {
            if matches!(b.first(), Some(S::If(_, a, e)) if e.is_empty() && matches!(a.last(), Some(S::Break | S::Return(_)))) {
                *s = S::While(num(1), std::mem::take(b));
            }
        }
    }
}

/// A local that holds what memory holds, read from memory instead: `t = p->n; if (t != 0) { p->n = t - 1; }` is
/// `if (p->n != 0) { p->n = p->n - 1; }`, and `t = p->n - 1; p->n = t; if (t == 0)` tests `p->n`. The compiler keeps the
/// value in a register either way; which locals there are decides what it has registers for.
fn reread(body: &mut Vec<S>, p: &Prepared) {
    let cx = &p.cx;
    let mut sets: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if matches!(**a, E::Id(_)) => sets.entry(show(a)).or_default().0 += 1,
        E::Id(n) => sets.entry(n.clone()).or_default().1 += 1,
        _ => {}
    });
    for (n, (writes, seen)) in sets {
        if writes != 1 || !(2..10).contains(&seen) || !cx.is_local(&n) || p.keep.contains(&n) || p.held.contains(&n) || cx.func_params.contains(&n) {
            continue;
        }
        let mut new = body.clone();
        if (Reread { p, n: &n }).from_set(&mut new) == Some(true) {
            *body = new;
        }
    }
}

/// `t = G;` above a loop, with a float global the function only reads: the loop reads G, which is `const`. That is what
/// lets GCC take the load out of a loop that makes calls. Returns those globals.
fn read_constants(body: &mut Vec<S>, p: &Prepared) -> Names {
    let cx = &p.cx;
    let mut sets: BTreeMap<String, (usize, Option<String>)> = BTreeMap::new();
    let mut written = Names::new();
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) => {
            let E::Id(x) = &**a else { return };
            let c = sets.entry(x.clone()).or_insert((0, None));
            c.0 += 1;
            if let E::Asg("=", _, v) = e {
                if let E::Id(g) = &**v {
                    c.1 = Some(g.clone());
                }
            }
            written.insert(x.clone());
        }
        _ => {}
    });
    let mut out = Names::new();
    for (x, (n, from)) in sets {
        let (1, Some(g)) = (n, from) else { continue };
        let float = |n: &str| cx.name_type(n).filter(|t| t.is_float() && t.ptr == 0 && t.dims.is_empty() && t.func.is_none());
        if !cx.is_local(&x) || p.keep.contains(&x) || cx.func_params.contains(&x) || cx.is_local(&g) || written.contains(&g) || float(&x).is_none() || float(&x) != float(&g) || cx.unit.given.contains_key(&g) {
            continue;
        }
        // above a loop, not a load the source keeps for the order of things
        let mut above = false;
        let set = asg(id(&x), id(&g));
        let mut look = |b: &[S]| above |= b.iter().position(|s| *s == set).map_or(false, |k| b[k + 1..].iter().any(|s| matches!(s, S::Loop(_))));
        look(body);
        each(body, &mut |s| bodies(s).into_iter().for_each(|b| look(b)));
        if !above {
            continue;
        }
        fn go(b: &mut Vec<S>, set: &S) {
            b.retain(|s| s != set);
            b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| go(b, set)));
        }
        go(body, &set);
        map_body(body, &mut |e| subst(e, &x, &id(&g)));
        out.insert(g);
    }
    out
}

/// `(u32) (x - 3) < 2U || x == 5`, what GCC folds `x == 3 || x == 4 || x == 5` to, as those tests.
fn plain_ranges(e: E) -> E {
    let e = map_kids(e, &mut plain_ranges);
    let pair = |a: &E| match a {
        E::Bin("<", d, n) if matches!(**n, E::Num(2, _)) => match &**d {
            E::Cast(t, s) if t.base == "u32" && t.ptr == 0 => match &**s {
                E::Bin("-", x, k) if pure(x) => match &**k {
                    E::Num(k, _) => Some(((**x).clone(), *k)),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    if let E::Bin("||", a, b) = &e {
        if let (Some((x, k)), E::Bin("==", y, _)) = (pair(a), &**b) {
            if x == **y {
                let is = |k| bin("==", x.clone(), num(k));
                return bin("||", bin("||", is(k), is(k + 1)), (**b).clone());
            }
        }
    }
    e
}

/// A place in the frame m2c gives by its distance from the stack pointer, `M2C_FIELD((sp + x), s32 *, 0xB8)`, as one in
/// the local it names after that distance, `spB8`; and the end a pointer over `spA8` is compared with, `var_s1 != spB0`,
/// as the distance from where it starts: the pointer's own array ends there.
fn say_frame(body: &mut Vec<S>, cx: &Cx) {
    let mut frame: Vec<(i64, String)> = cx.vars.iter().filter(|(n, _)| cx.is_local(n)).filter_map(|(n, _)| Some((stack_offset(n)?, n.clone()))).collect();
    if frame.is_empty() {
        return;
    }
    frame.sort();
    let start = |n: &str| un("&", id(n));
    let whole = |a: &E| match a {
        E::Un("&", x) => match &**x {
            E::Id(n) => Some(n.clone()),
            _ => None,
        },
        E::Id(n) => Some(n.clone()),
        _ => None,
    };
    let place = |e: &E| -> Option<E> {
        let l = cx.lin(e);
        let k = l.t.iter().position(|(a, k)| *k == 1 && whole(a).map_or(false, |n| n == "sp"))?;
        let (at, n) = frame.iter().rev().find(|x| x.0 <= l.c)?;
        let mut rest = l.clone();
        rest.t.remove(k);
        rest.c = 0;
        let mut new = cast(Ty::to("s8"), start(n));
        if !rest.t.is_empty() {
            new = bin("+", new, rest.show());
        }
        Some(if l.c > *at { bin("+", new, num(l.c - at)) } else { new })
    };
    fn places(e: E, f: &dyn Fn(&E) -> Option<E>) -> E {
        if let E::Un("*", p) = &e {
            if let (Some(new), E::Cast(t, _)) = (f(p), &**p) {
                return un("*", cast(t.clone(), new));
            }
        }
        map_kids(e, &mut |k| places(k, f))
    }
    map_body(body, &mut |e| places(e, &place));
    // where each pointer starts, one place in the frame for all its values but its own steps
    let mut from: BTreeMap<String, String> = BTreeMap::new();
    for (p, v) in assigned(body, cx) {
        if cx.vars.get(&p).map_or(true, |t| t.ptr == 0) {
            continue;
        }
        let mut to: Option<Option<String>> = None;
        for (_, e) in &v {
            let l = cx.lin(e);
            if l.coef(&p) == 1 && l.t.len() == 1 || l.constant().is_some() {
                continue;
            }
            let one = match &l.t[..] {
                [(a, 1)] if l.c == 0 => whole(a).filter(|n| stack_offset(n).is_some() && cx.is_local(n)),
                _ => None,
            };
            to = Some(match to {
                Some(old) if old != one => None,
                _ => one,
            });
        }
        if let Some(Some(n)) = to {
            from.insert(p, n);
        }
    }
    let end = |p: &E, q: &E| -> Option<E> {
        let mut x = p;
        while let E::Cast(_, y) = x {
            x = y;
        }
        let E::Id(x) = x else { return None };
        let (l, a) = (cx.lin(q), from.get(x)?);
        let n = match &l.t[..] {
            [(b, 1)] if l.c == 0 => whole(b).filter(|n| cx.is_local(n) && n != a)?,
            _ => return None,
        };
        let far = stack_offset(&n)? - stack_offset(a)?;
        let t = cx.vars.get(x)?;
        (far > 0 && !matches!(q, E::Id(_)) || far > 0 && !cx.vars[&n].dims.is_empty()).then(|| cast(t.clone(), bin("+", cast(Ty::to("s8"), start(a)), num(far))))
    };
    fn ends(e: E, f: &dyn Fn(&E, &E) -> Option<E>) -> E {
        match map_kids(e, &mut |k| ends(k, f)) {
            E::Bin(op @ ("!=" | "==" | "<" | ">" | "<=" | ">="), a, b) => {
                if let Some(new) = f(&a, &b) {
                    return bin(op, *a, new);
                }
                if let Some(new) = f(&b, &a) {
                    return bin(op, new, *b);
                }
                bin(op, *a, *b)
            }
            e => e,
        }
    }
    if !from.is_empty() {
        map_body(body, &mut |e| ends(e, &end));
    }
}

/// `t = cur + (x != 1) * 4; .. t->x .. t->y`, the address m2c worked out once for `r->x[k]` and `r->y[k]`: the number has
/// a local, `k = x != 1;`, and each use counts from the cursor.
fn row_numbers(body: &mut Vec<S>, cx: &mut Cx, taken: &mut Names, keep: &Names) {
    let sets = assigned(body, cx);
    let steps: Names = {
        let mut out = Names::new();
        each(body, &mut |s| out.extend(step_of(s, cx).map(|x| x.0)));
        out
    };
    let mut found: Vec<(String, E, E)> = vec![];
    for (p, v) in &sets {
        let [(_, v)] = &v[..] else { continue };
        if keep.contains(p) || !cx.vars[p].is_ptr() || !matches!(cx.vars[p].base.as_str(), "void" | "s32" | "M2C_UNK" | "u8" | "s8" | "char") {
            continue;
        }
        let l = cx.lin(v);
        let (plain, worked): (Vec<_>, Vec<_>) = l.t.iter().partition(|t| matches!(t.0, E::Id(_)));
        let ([(cur, 1)], [(e, k)]) = (&plain[..], &worked[..]) else { continue };
        // beside a cursor, with a number no plain name has
        let near = matches!(cur, E::Id(c) if steps.contains(c) && !keep.contains(c));
        if !near || !(2..=16).contains(k) || !matches!(e, E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&", ..)) || !pure(e) {
            continue;
        }
        let mut uses = [0, 0];
        each_expr(body, &mut |e| {
            uses[0] += (*e == id(p)) as usize;
            uses[1] += matches!(e, E::Un("*", a) if matches!(&cx.lin(a).t[..], [(E::Id(n), 1)] if n == p)) as usize;
        });
        // (its set, and reads through it)
        if uses[1] < 2 || uses[0] != uses[1] + 1 {
            continue;
        }
        let Some(n) = ["k", "n", "m", "idx", "idx2", "idx3"].into_iter().find(|n| !taken.contains(*n)) else { continue };
        taken.insert(n.into());
        let new = Lin { t: vec![((*cur).clone(), 1), (id(n), *k)], c: l.c };
        found.push((p.clone(), E::Asg("=", Box::new(id(n)), Box::new((*e).clone())), cast(cx.vars[p].clone(), new.show())));
        cx.vars.insert(n.into(), Ty::of("s32"));
    }
    fn go(b: &mut Vec<S>, p: &str, set: &E) {
        for s in b.iter_mut() {
            if matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(p)) {
                *s = S::Expr(set.clone());
            }
            bodies_mut(s).into_iter().for_each(|x| go(x, p, set));
        }
    }
    for (p, set, value) in found {
        go(body, &p, &set);
        map_body(body, &mut |e| subst(e, &p, &value));
    }
}

/// Whether the draft tests what it has just stepped in memory by reading it again (`*p = t - 1; if (*q == 0)`), every
/// time: m2c writes the read where the target has a load, and GCC loads nothing for `if (--p->n == 0)`.
fn tests_read_again(body: &[S], cx: &Cx) -> bool {
    fn go(b: &[S], cx: &Cx, seen: &mut [usize; 2]) {
        for (k, s) in b.iter().enumerate() {
            bodies(s).into_iter().for_each(|x| go(x, cx, seen));
            let S::Expr(E::Asg("=", a, v)) = s else { continue };
            let mut v = &**v;
            while let E::Cast(_, x) = v {
                v = x;
            }
            if matches!(**a, E::Id(_)) || !matches!(v, E::Bin("+" | "-", _, n) if matches!(**n, E::Num(1, ..))) {
                continue;
            }
            if let Some(S::If(E::Bin("==" | "!=" | "<" | ">=" | ">" | "<=", x, _), ..)) = b.get(k + 1) {
                seen[cx.loads(x) as usize] += 1;
            }
        }
    }
    let mut seen = [0, 0];
    go(body, cx, &mut seen);
    seen[1] > 0 && seen[0] == 0
}

/// `p->n -= 1;` as `p->n--;`, and in the test after it as `if (--p->n == 0)`: GCC works out the address of an operand of
/// `--` once, of one of `=` and `-=` for the read and again for the store.
fn steps_in_memory(body: &mut Vec<S>, cx: &Cx, again: bool) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            steps_in_memory(b, cx, again);
        }
        let one = match &body[k] {
            S::Expr(E::Asg(op @ ("+=" | "-="), a, v)) if **v == num(1) && !matches!(**a, E::Id(_)) && cx.ty(a).map_or(true, |t| t.ptr == 0 && !t.is_float()) => {
                Some((if *op == "+=" { "++" } else { "--" }, (**a).clone()))
            }
            _ => None,
        };
        if let Some((op, a)) = one {
            let mut next = body.get(k + 1).cloned();
            if let Some(S::If(E::Bin("==" | "!=" | "<" | ">=" | ">" | "<=", x, y), ..)) = &mut next {
                if !again && **x == a && !uses_place(y, &a) {
                    **x = un(op, a);
                    body[k + 1] = next.unwrap();
                    body.remove(k);
                    continue;
                }
            }
            body[k] = S::Expr(E::Post(op, Box::new(a)));
        }
        k += 1;
    }
}

/// `t = i + 1; i = t; if (t >= n) break;`, how m2c writes a halfword counter's step (the compiler keeps the sum before
/// it is cut to a halfword): `i = i + 1; if (i >= n) break;`.
fn own_steps(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *seen.entry(n.clone()).or_default() += 1;
        }
    });
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, seen: &BTreeMap<String, usize>) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| go(x, cx, keep, seen));
        }
        let mut k = 0;
        while k < b.len() {
            let found = (|| {
                let S::Expr(E::Asg("=", t, v)) = &b[k] else { return None };
                let E::Id(t) = &**t else { return None };
                let l = cx.lin(v);
                let ([(E::Id(i), 1)], true) = (&l.t[..], l.c != 0) else { return None };
                if t == i || !cx.is_local(t) || !cx.is_local(i) || keep.contains(t) || keep.contains(i) || cx.vars.get(t) != cx.vars.get(i) {
                    return None;
                }
                // the step may stand a few statements on, before anything reads either
                let quiet = |s: &S| !matches!(s, S::Label(_) | S::Goto(_) | S::Break | S::Continue | S::Return(_)) && bodies(s).is_empty() && !own(s).iter().any(|e| uses(e, t) || uses(e, i));
                let at = (k + 1..b.len()).find(|&j| !quiet(&b[j]))?;
                if b[at] != asg(id(i), id(t)) {
                    return None;
                }
                let mut reads = 0;
                for s in &b[at + 1..] {
                    if matches!(s, S::Label(_)) {
                        break;
                    }
                    each_expr(std::slice::from_ref(s), &mut |e| reads += (*e == id(t)) as usize);
                    let w = writes(std::slice::from_ref(s)).0;
                    if w.contains(t) || w.contains(i) {
                        return None;
                    }
                }
                // the sum, the copy and the reads after it: nothing else knows the name
                (seen.get(t) == Some(&(2 + reads))).then(|| (at, t.clone(), i.clone()))
            })();
            if let Some((at, t, i)) = found {
                let step = b.remove(k);
                let S::Expr(E::Asg(_, _, v)) = step else { return };
                b[at - 1] = asg(id(&i), *v);
                let mut rest = b.split_off(at);
                map_body(&mut rest, &mut |e| subst(e, &t, &id(&i)));
                b.append(&mut rest);
            }
            k += 1;
        }
    }
    go(body, cx, keep, &seen);
}

/// `for (i = 0; ok == 0; i++) { if (i >= n) break; ..`: the counter's test, first in the body, is the loop's too.
fn both_tests(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(both_tests);
        let S::For(_, Some(t), Some(step), b) = s else { continue };
        let E::Post(_, i) = &*step else { continue };
        let E::Id(i) = &**i else { continue };
        if uses(t, i) {
            continue;
        }
        let head = match b.first() {
            Some(S::If(c, a, e)) if *a == [S::Break] && e.is_empty() && uses(c, i) => not(c),
            _ => continue,
        };
        b.remove(0);
        *t = bin("&&", t.clone(), head);
    }
}

/// Jumps to a label that ends a loop's body are `continue;`, or `break;` out of the switch that stands right before it.
fn to_the_end(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(to_the_end);
        let (S::For(_, _, _, b) | S::While(_, b)) = s else { continue };
        let Some(S::Label(l)) = b.last().cloned() else { continue };
        fn go(b: &mut Vec<S>, l: &str, end: bool, switch: bool) {
            let n = b.len();
            for k in 0..n {
                // nothing between the statement and the label
                let last = end && (k + 1 == n || matches!(b.get(k + 1), Some(S::Label(x)) if x == l) || switch && matches!(b.get(k + 1), Some(S::Break)));
                match &mut b[k] {
                    S::Goto(x) if x == l => b[k] = if switch { S::Break } else { S::Continue },
                    S::Switch(_, c) => go(c, l, false, last),
                    S::Loop(_) | S::For(..) | S::While(..) | S::Do(..) => {}
                    // an arm of an `if` keeps the switch it stands in
                    s => bodies_mut(s).into_iter().for_each(|x| go(x, l, last, switch)),
                }
            }
        }
        go(b, &l, true, false);
        let mut left = 0;
        each(b, &mut |s| left += matches!(s, S::Goto(x) if *x == l) as usize);
        if left == 0 {
            b.pop();
        }
    }
}

/// One way out for a value worked out at each: `while (1) { v = E; if (c) break; ..; if (d) { v = E; break; } }` sets it
/// after the loop, `if (c) { ..; return E; } rest; return E;` returns once, and a counter both arms start from zero is
/// started in each.
fn one_exit(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let own = |n: &str| cx.is_local(n) && !keep.contains(n);
    let set = |s: Option<&S>| match s {
        Some(S::Expr(E::Asg("=", a, v))) if pure(v) && !cx.loads(v) => match &**a {
            E::Id(n) if own(n) && !uses(v, n) => Some((n.clone(), (**v).clone())),
            _ => None,
        },
        _ => None,
    };
    let count = |b: &[S], n: &str| {
        let mut k = 0;
        each_expr(b, &mut |e| k += (*e == id(n)) as usize);
        k
    };
    // the loop without its sets of `n`; how many breaks had one
    fn strip(b: &[S], want: &S, breaks: &mut [usize; 2], top: bool) -> Vec<S> {
        let mut out: Vec<S> = vec![];
        let mut k = 0;
        while k < b.len() {
            if b[k] == *want {
                let ends = match b.get(k + 1) {
                    Some(S::Break) => top,
                    Some(S::If(_, a, e)) => top && *a == [S::Break] && e.is_empty(),
                    _ => false,
                };
                if ends {
                    breaks[0] += 1;
                    out.push(b[k + 1].clone());
                    k += 2;
                    continue;
                }
            }
            let mut s = b[k].clone();
            match &mut s {
                S::Break => breaks[1] += top as usize,
                S::Return(_) | S::Goto(_) | S::Label(_) => breaks[1] += 1,
                _ => {}
            }
            let inner = top && !matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..));
            for x in bodies_mut(&mut s) {
                *x = strip(x, want, breaks, inner);
            }
            out.push(s);
            k += 1;
        }
        out
    }
    fn list(b: &mut Vec<S>, f: &dyn Fn(&mut Vec<S>)) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| list(x, f));
        }
        f(b);
    }
    list(body, &|b| {
        let mut k = 0;
        while k < b.len() {
            if let S::Loop(l) = &b[k] {
                let head = l.iter().position(|s| matches!(s, S::If(_, a, e) if *a == [S::Break] && e.is_empty())).and_then(|k| k.checked_sub(1));
                if let Some((n, v)) = head.and_then(|k| set(l.get(k))) {
                    let mut breaks = [0, 0];
                    let new = strip(l, &asg(id(&n), v.clone()), &mut breaks, true);
                    if breaks[0] > 1 && breaks[1] == 0 && count(&new, &n) == 0 {
                        b[k] = S::Loop(new);
                        b.insert(k + 1, asg(id(&n), v));
                    }
                }
            }
            k += 1;
        }
        // the value returned at the end, whatever local carries it
        let n = b.len();
        let Some(S::Return(Some(last))) = b.last() else { return };
        let (value, end) = match (last, n.checked_sub(2).and_then(|k| set(b.get(k)))) {
            (E::Id(v), Some((n1, e))) if n1 == *v => (e, n - 2),
            (e, _) => (e.clone(), n - 1),
        };
        if matches!(value, E::Id(_) | E::Num(..)) || cx.loads(&value) || !pure(&value) {
            return;
        }
        let ends = |a: &Vec<S>| match &a[..] {
            [.., S::Return(Some(e))] if *e == value => 1,
            [.., S::Expr(E::Asg("=", x, e)), S::Return(Some(r))] if x == &Box::new(r.clone()) && **e == value && matches!(r, E::Id(n) if own(n)) => 2,
            _ => 0,
        };
        // both the arm's own ways to the same return: an inner `if` that ends in it falls through to it
        fn inner(a: &mut Vec<S>, ends: &dyn Fn(&Vec<S>) -> usize) {
            let k = ends(a);
            if k == 0 {
                return;
            }
            a.truncate(a.len() - k);
            if let Some(S::If(_, x, y)) = a.last_mut() {
                inner(x, ends);
                inner(y, ends);
            }
        }
        let Some(at) = b[..end].iter().rposition(|s| matches!(s, S::If(_, a, e) if e.is_empty() && ends(a) > 0)) else { return };
        if b[at + 1..end].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default)) {
            return;
        }
        let rest: Vec<S> = b.splice(at + 1..end, []).collect();
        if let S::If(_, a, e) = &mut b[at] {
            inner(a, &ends);
            *e = rest;
        }
        // `i = 0;` above the two arms
        let Some((i, v)) = at.checked_sub(1).and_then(|k| set(b.get(k))) else { return };
        let after = count(&b[at + 1..], &i);
        if let S::If(c, a, e) = &mut b[at] {
            if after == 0 && !uses(c, &i) && cx.lin(&v).constant().is_some() && count(a, &i) > 0 && count(e, &i) > 0 {
                a.insert(0, asg(id(&i), v.clone()));
                e.insert(0, asg(id(&i), v));
                b.remove(at - 1);
            }
        }
    });
}

/// The next value of a counter worked out at the end of every way through a loop's body, `t = i + 1;` in each arm and
/// `i = t;` below them: `i = i + 1;`. And `x = i << 16;` kept beside it for the top of the next pass is said there.
fn arm_steps(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    fn sets(b: &[S], t: &str) -> Vec<E> {
        let mut v = vec![];
        each_expr(b, &mut |e| match e {
            E::Asg("=", a, by) if **a == id(t) => v.push((**by).clone()),
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(t) => v.push(E::Str(String::new())),
            _ => {}
        });
        v
    }
    let count = |b: &[S], t: &str| {
        let mut n = 0;
        each_expr(b, &mut |e| n += (*e == id(t)) as usize);
        n
    };
    let own = |n: &str| cx.is_local(n) && !keep.contains(n) && !cx.func_params.contains(&n.to_string());
    // (the counter, its next value and how) for one list
    let next = |b: &[S], whole: &[S]| -> Option<(usize, String, String, E)> {
        let at = b.iter().rposition(|s| matches!(s, S::Expr(E::Asg("=", i, t)) if matches!((&**i, &**t), (E::Id(i), E::Id(t)) if own(i) && own(t) && i != t)))?;
        let S::Expr(E::Asg(_, i, t)) = &b[at] else { return None };
        let (E::Id(i), E::Id(t)) = (&**i, &**t) else { return None };
        let all = sets(whole, t);
        let first = all.first()?.clone();
        let l = cx.lin(&first);
        let step = matches!(&l.t[..], [(E::Id(x), 1)] if x == i) && l.c != 0;
        // more than one arm; the same step in each; nothing above reads it
        let above = &b[..at];
        (step && all.len() > 1 && all.iter().all(|e| cx.lin(e) == l) && sets(above, t).len() == all.len() && count(above, t) == all.len() && cx.vars.get(t) == cx.vars.get(i)).then(|| (at, i.clone(), t.clone(), first))
    };
    for _ in 0..8 {
        let whole = body.clone();
        fn find(b: &mut Vec<S>, f: &dyn Fn(&[S]) -> Option<(usize, String, String, E)>) -> Option<(String, String)> {
            for s in b.iter_mut() {
                let looped = matches!(s, S::Loop(_) | S::Do(..) | S::While(..));
                for x in bodies_mut(s) {
                    if let Some(y) = find(x, f) {
                        return Some(y);
                    }
                    if let (true, Some((at, i, t, by))) = (looped, f(x)) {
                        fn strip(b: &mut Vec<S>, t: &str) {
                            b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(t)));
                            b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| strip(x, t)));
                            b.retain(|s| !matches!(s, S::If(c, a, b) if a.is_empty() && b.is_empty() && pure(c)));
                        }
                        let mut above: Vec<S> = x.drain(..=at).collect();
                        above.pop();
                        strip(&mut above, &t);
                        above.push(asg(id(&i), by));
                        above.append(x);
                        *x = above;
                        return Some((i, t));
                    }
                }
            }
            None
        }
        let Some((i, t)) = find(body, &|b| next(b, &whole)) else { break };
        map_body(body, &mut |e| subst(e, &t, &id(&i)));
    }
    // x = i << 16
    let mut beside: Vec<(String, E)> = vec![];
    each(body, &mut |s| {
        let (S::Loop(b) | S::Do(b, _) | S::While(_, b)) = s else { return };
        let ends = b.iter().rposition(|s| !matches!(s, S::If(_, x, y) if y.is_empty() && matches!(x[..], [S::Break])));
        let Some(k) = ends else { return };
        let S::Expr(E::Asg("=", x, by)) = &b[k] else { return };
        let (E::Id(x), E::Bin("<<", i, _)) = (&**x, &**by) else { return };
        let E::Id(i) = &**i else { return };
        if !own(x) || !own(i) || k == 0 || !cx.vars.get(i).map_or(false, |t| matches!(t.base.as_str(), "s16" | "u16")) {
            return;
        }
        // read only above the first statement that changes the counter, and set once more: at the start
        let first = b.iter().position(|s| writes(std::slice::from_ref(s)).0.contains(i)).unwrap_or(k);
        let all = sets(body, x);
        let start = all.iter().filter(|e| *e != &**by).collect::<Vec<_>>();
        let reads = count(body, x) - all.len();
        let [start] = start[..] else { return };
        if all.len() == 2 && reads > 0 && count(&b[..first], x) == reads && cx.lin(start).constant() == Some(0) {
            // what the counter was last set to above that start is zero too
            let mut last = None;
            let mut fits = false;
            each_expr(body, &mut |e| match e {
                E::Asg("=", a, v) if **a == id(x) => fits |= **v == *start && last == Some(0),
                E::Asg("=", a, v) if **a == id(i) => last = cx.lin(v).constant(),
                _ => {}
            });
            if fits {
                beside.push((x.clone(), (**by).clone()));
            }
        }
    });
    for (x, by) in beside {
        fn strip(b: &mut Vec<S>, t: &str) {
            b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(t)));
            b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| strip(x, t)));
        }
        strip(body, &x);
        map_body(body, &mut |e| subst(e, &x, &by));
    }
}

/// `t = p + 8; q[i] = t; p = t + n * 6;`, one cursor m2c split at each step: `p = p + 8; q[i] = p; p = p + n * 6;`.
/// Returns whether anything was joined.
/// Rows m2c numbers itself (`(2 * 0x10) + &table`), counted by the local that ends as their number: `table[n]`, `n++`
/// after a row's last use, and the loop that carries on from there steps it too. `n = 4;` in each arm says how many rows
/// that arm wrote; the target's offsets are what the compiler made of `n` while it still knew its value.
fn counted_rows(body: &mut Vec<S>, cx: &Cx) -> bool {
    // the distance between two rows, from the loops that walk a table
    let mut strides: BTreeMap<String, i64> = BTreeMap::new();
    let table = |e: &E| match e {
        E::Un("&", s) => match &**s {
            E::Id(s) => Some(s.clone()),
            _ => None,
        },
        _ => None,
    };
    let row = |e: &E| -> Option<(String, Lin)> {
        let bare = matches!(e, E::Un("&", _) | E::Bin(..) | E::Cast(..));
        let l = (bare && cx.ty(e).is_some_and(|t| t.is_ptr())).then(|| cx.lin(e))?;
        let mut names = l.t.iter().filter(|a| a.1 == 1).filter_map(|a| table(&a.0));
        let name = names.next()?;
        names.next().is_none().then_some((name, l))
    };
    each_expr(body, &mut |e| {
        if let Some((s, l)) = row(e) {
            if let [(E::Id(_), k)] = l.t.iter().filter(|a| table(&a.0).is_none()).collect::<Vec<_>>()[..] {
                let kept = strides.entry(s).or_insert(*k);
                if *kept != *k {
                    *kept = 0;
                }
            }
        }
    });
    strides.retain(|_, k| *k > 1);
    if strides.is_empty() {
        return false;
    }
    /// The lists that set `n`, each set being a number, or a loop's counter and a number.
    fn arms(b: &[S], n: &str, inside: bool, out: &mut usize, other: &mut bool) {
        for s in b {
            if let S::Expr(E::Asg(op, a, _)) = s {
                if **a == id(n) {
                    *out += 1;
                    *other |= inside || *op != "=";
                }
            }
            let looped = inside || matches!(s, S::For(..) | S::While(..) | S::Do(..) | S::Loop(_) | S::Switch(..));
            for x in bodies(s) {
                arms(x, n, looped, out, other);
            }
        }
    }
    /// The list with its rows counted, or `None`.
    fn list(b: &[S], n: &str, cx: &Cx, strides: &BTreeMap<String, i64>, row: &dyn Fn(&E) -> Option<(String, Lin)>) -> Option<Vec<S>> {
        let at = b.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n)))?;
        let S::Expr(E::Asg(_, _, v)) = &b[at] else { return None };
        let end = cx.lin(v);
        let counter = match &end.t[..] {
            [] => None,
            [(E::Id(i), 1)] => Some(i.clone()),
            _ => return None,
        };
        let total = end.c;
        if !(2..=64).contains(&total) {
            return None;
        }
        /// (a row's number, whether the loop's counter is added to it): every table row in `e` put as `table[n]`.
        fn put(e: E, n: &str, cx: &Cx, strides: &BTreeMap<String, i64>, row: &dyn Fn(&E) -> Option<(String, Lin)>, seen: &mut Vec<(i64, Option<String>)>, bad: &mut bool) -> E {
            if let Some((s, l)) = row(&e) {
                if let Some(&by) = strides.get(&s) {
                    let others: Vec<(E, i64)> = l.t.iter().filter(|a| !matches!(&a.0, E::Un("&", _))).cloned().collect();
                    let i = match &others[..] {
                        [] => None,
                        [(E::Id(i), k)] if *k == by => Some(i.clone()),
                        _ => {
                            *bad = true;
                            return e;
                        }
                    };
                    seen.push((l.c.div_euclid(by), i));
                    let on = l.t.iter().find(|a| matches!(&a.0, E::Un("&", _))).unwrap().0.clone();
                    let ty = cx.ty(&e).unwrap();
                    let bytes = Lin { t: vec![(id(n), by)], c: l.c.rem_euclid(by) };
                    return cast(ty, bin("+", cast(Ty::to("s8"), on), bytes.show()));
                }
            }
            map_kids(e, &mut |k| put(k, n, cx, strides, row, seen, bad))
        }
        let step = || S::Expr(E::Post("++", Box::new(id(n))));
        let (mut out, mut now, mut walked): (Vec<S>, i64, bool) = (vec![], 0, false);
        // where the last use of the row being written is in `out`
        let mut last: Option<usize> = None;
        for (x, s) in b.iter().enumerate() {
            if x == at {
                continue;
            }
            let (mut seen, mut bad) = (vec![], false);
            let mut one = vec![s.clone()];
            map_body(&mut one, &mut |e| put(e, n, cx, strides, row, &mut seen, &mut bad));
            if bad {
                return None;
            }
            if seen.is_empty() {
                out.append(&mut one);
                continue;
            }
            let k = seen[0].0;
            if seen.iter().any(|x| x.0 != k) || walked {
                return None;
            }
            let looped = seen.iter().any(|x| x.1.is_some());
            if k == now + 1 {
                out.insert(last? + 1, step());
                now = k;
            } else if k != now {
                return None;
            }
            if looped {
                let S::Loop(inner) = &mut one[0] else { return None };
                let i = counter.as_ref()?;
                if k != total || seen.iter().any(|x| x.1.as_ref() != Some(i)) {
                    return None;
                }
                // the two counters step together, the loop's own last: it is the one the test reads
                let own = inner.iter().position(|s| step_of(s, cx).is_some_and(|s| s.0 == *i))?;
                inner.insert(own, step());
                walked = true;
            } else if !matches!(s, S::Expr(_)) || k >= total {
                return None;
            }
            out.append(&mut one);
            last = Some(out.len() - 1);
        }
        if walked != counter.is_some() || !walked && now != total - 1 {
            return None;
        }
        if !walked {
            out.insert(last? + 1, step());
        }
        Some(out)
    }
    fn go(b: &mut Vec<S>, n: &str, f: &dyn Fn(&[S]) -> Option<Vec<S>>, done: &mut usize) {
        if b.iter().any(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n))) {
            if let Some(new) = f(b) {
                *b = new;
                *done += 1;
            }
            return;
        }
        for s in b {
            for x in bodies_mut(s) {
                go(x, n, f, done);
            }
        }
    }
    for n in cx.vars.keys().filter(|n| cx.vars[*n].ptr == 0 && !cx.func_params.contains(n)) {
        let (mut sets, mut other) = (0, false);
        arms(body, n, false, &mut sets, &mut other);
        if sets == 0 || other {
            continue;
        }
        let (mut new, mut done) = (body.clone(), 0);
        go(&mut new, n, &|b| list(b, n, cx, &strides, &row), &mut done);
        if done == sets {
            new.insert(0, asg(id(n), num(0)));
            *body = new;
            return true;
        }
    }
    false
}

fn one_cursor(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let mut done = false;
    for _ in 0..40 {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        each_expr(body, &mut |e| {
            if let E::Id(n) = e {
                *seen.entry(n.clone()).or_default() += 1;
            }
        });
        fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, seen: &BTreeMap<String, usize>) -> bool {
            for k in 0..b.len() {
                if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, cx, keep, seen)) {
                    return true;
                }
                let S::Expr(E::Asg("=", t, _)) = &b[k] else { continue };
                let E::Id(t) = &**t else { continue };
                let t = t.clone();
                let Some(ty) = cx.vars.get(&t).filter(|t| t.ptr > 0) else { continue };
                if keep.contains(&t) || cx.func_params.contains(&t) {
                    continue;
                }
                // where the next piece of the cursor starts
                let next = (k + 1..b.len()).find_map(|j| match &b[j] {
                    S::Expr(E::Asg("=", v, e)) if uses(e, &t) && pure(e) => match &**v {
                        E::Id(v) if *v != t && cx.vars.get(v) == Some(ty) && !keep.contains(v) && !cx.func_params.contains(v) && cx.lin(e).t.iter().any(|(a, k)| *k == 1 && *a == id(&t)) => Some((j, v.clone())),
                        _ => None,
                    },
                    _ => None,
                });
                let Some((j, v)) = next else { continue };
                let (mut here, mut other) = (0, false);
                for (x, s) in b[k..=j].iter().enumerate() {
                    other |= matches!(s, S::Label(_) | S::Case(_) | S::Default);
                    each(std::slice::from_ref(s), &mut |s| other |= matches!(s, S::Goto(_) | S::Label(_)));
                    each_expr(std::slice::from_ref(s), &mut |e| {
                        here += (*e == id(&t)) as usize;
                        // the piece may start from the cursor itself; nothing after that reads it
                        other |= *e == id(&v) && x > 0 && x < j - k;
                    });
                }
                let S::Expr(E::Asg(_, _, last)) = &b[j] else { continue };
                if other || uses(last, &v) || seen.get(&t) != Some(&here) {
                    continue;
                }
                let mut part: Vec<S> = b.splice(k..=j, []).collect();
                map_body(&mut part, &mut |e| subst(e, &t, &id(&v)));
                b.splice(k..k, part);
                return true;
            }
            false
        }
        if !go(body, cx, keep, &seen) {
            break;
        }
        done = true;
    }
    done
}

fn uses_place(e: &E, a: &E) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= x == a);
    y
}

struct Reread<'a> {
    p: &'a Prepared,
    n: &'a str,
}

impl Reread<'_> {
    /// Finds the assignment and rewrites what follows it. `Some(false)`: some read can't see the value in memory.
    fn from_set(&self, b: &mut Vec<S>) -> Option<bool> {
        for k in 0..b.len() {
            if let S::Expr(E::Asg("=", a, v)) = &b[k] {
                if **a == id(self.n) {
                    let v = (**v).clone();
                    if !pure(&v) || !self.p.cx.loads(&v) || !narrow_kept(&v, self.n, &self.p.cx) || uses(&v, self.n) {
                        return Some(false);
                    }
                    // read by name from here on, a global the loop never writes is no value to look up again
                    let mut rest = b.split_off(k + 1);
                    b.pop();
                    let good = self.list(&mut rest, Some(v)).is_ok();
                    b.append(&mut rest);
                    let mut left = false;
                    each_expr(b, &mut |e| left |= *e == id(self.n));
                    return Some(good && !left);
                }
            }
            for x in bodies_mut(&mut b[k]) {
                if let Some(y) = self.from_set(x) {
                    return Some(y);
                }
            }
        }
        None
    }
    fn put(&self, s: &mut S, now: &Option<E>) -> Result<(), ()> {
        if !own(s).iter().any(|e| uses(e, self.n)) {
            return Ok(());
        }
        let by = now.as_ref().ok_or(())?;
        let mut one = vec![shallow(s)];
        map_body(&mut one, &mut |e| subst(e, self.n, by));
        put_shallow(s, one.remove(0));
        Ok(())
    }
    /// Where the value is after these statements, when it is anywhere.
    fn list(&self, b: &mut [S], mut now: Option<E>) -> Result<Option<E>, ()> {
        for s in b.iter_mut() {
            match s {
                S::Expr(e) => {
                    // `p->n = t`: that is where it is from now on
                    let home = match &*e {
                        E::Asg("=", a, v) if **v == id(self.n) && !matches!(&**a, E::Id(x) if self.p.cx.is_local(x)) && pure(a) && !uses(a, self.n) && narrow_kept(a, self.n, &self.p.cx) => Some((**a).clone()),
                        E::Asg(_, a, v) if uses(a, self.n) && !pure(v) => return Err(()),
                        _ => None,
                    };
                    self.put(s, &now)?;
                    now = home.or_else(|| now.filter(|v| self.stays(s, v)));
                }
                S::If(_, a, c) => {
                    let (mut a, mut c) = (std::mem::take(a), std::mem::take(c));
                    self.put(s, &now)?;
                    if !own(s).iter().all(|e| pure(e)) {
                        now = None;
                    }
                    let (x, y) = (self.list(&mut a, now.clone())?, self.list(&mut c, now)?);
                    now = match (ends(&a), ends(&c)) {
                        (true, false) => y,
                        (false, true) => x,
                        _ => x.filter(|x| y.as_ref() == Some(x)),
                    };
                    if let S::If(_, p, q) = s {
                        (*p, *q) = (a, c);
                    }
                }
                S::Switch(_, b) => {
                    let mut b = std::mem::take(b);
                    self.put(s, &now)?;
                    let mut from = 0;
                    let mut after = now.clone();
                    while from < b.len() {
                        let to = (from + 1..b.len()).find(|&k| matches!(b[k], S::Case(_) | S::Default)).unwrap_or(b.len());
                        // falling into the next case needs the value where that one looks for it
                        let x = self.list(&mut b[from..to], now.clone())?;
                        if x != now && b[from..to].last() != Some(&S::Break) && !ends(&b[from..to]) {
                            return Err(());
                        }
                        after = after.filter(|a| x.as_ref() == Some(a));
                        from = to;
                    }
                    now = after;
                    if let S::Switch(_, x) = s {
                        *x = b;
                    }
                }
                S::Block(b) => now = self.list(b, now)?,
                S::Case(_) | S::Default | S::Break | S::Continue => {}
                S::Label(_) => now = None,
                s if bodies(s).is_empty() => self.put(s, &now)?,
                s => {
                    // a loop: the value must hold through every pass
                    now = now.filter(|v| self.stays(s, v));
                    self.put(s, &now)?;
                    for b in bodies_mut(s) {
                        self.list(b, now.clone())?;
                    }
                }
            }
        }
        Ok(now)
    }
    /// Whether the scalar may be a member of a record in the array.
    fn near(&self, n: &str, array: &str) -> bool {
        match (self.p.places.get(n), self.p.places.get(array)) {
            (Some(n), Some(a)) => (0..0x1000).contains(&(n - a)),
            _ => false,
        }
    }
    /// Whether nothing in `s` can change the value.
    fn stays(&self, s: &S, v: &E) -> bool {
        let cx = &self.p.cx;
        let names = writes(std::slice::from_ref(s)).0;
        let mut good = true;
        walk(v, &mut |e| good &= !matches!(e, E::Id(x) if names.contains(x)));
        // an address with the symbols in it as numbers
        let place = |e: &E| {
            let (l, t) = cx.address(e)?;
            let mut out = Lin { t: vec![], c: l.c };
            for (a, k) in &l.t {
                match a {
                    E::Un("&", x) if matches!(&**x, E::Id(n) if !cx.is_local(n)) => out.c += k * placed(self.p, &show(x)),
                    a => out = out.add(&Lin::atom(a.clone()), *k),
                }
            }
            Some((out, cx.unit.size(&t).unwrap_or(4)))
        };
        // (the name of an array, or a symbol under `&`, is no read)
        fn reads<'e>(e: &'e E, cx: &Cx, out: &mut Vec<&'e E>) {
            match e {
                E::Un("&", a) if matches!(**a, E::Id(_)) => return,
                E::Id(n) if cx.is_local(n) || cx.name_type(n).map_or(false, |t| !t.dims.is_empty()) => return,
                E::Id(_) | E::Un("*", _) | E::Index(..) | E::Mem(..) => out.push(e),
                _ => {}
            }
            kids(e).into_iter().for_each(|k| reads(k, cx, out));
        }
        let mut all = vec![];
        reads(v, cx, &mut all);
        let plain: Vec<_> = all.iter().map(|e| if let E::Id(n) = e { Some(n.clone()) } else { None }).collect();
        let read: Vec<_> = all.into_iter().map(|e| place(e)).collect();
        each_expr(std::slice::from_ref(s), &mut |e| match e {
            E::Call(..) => good = false,
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if !matches!(&**a, E::Id(n) if cx.is_local(n)) => {
                let to = place(a);
                // `D_80010000[n].x = 1;` leaves the scalar D_80020000 alone
                let array = cx.address(a).and_then(|(l, _)| l.t.iter().find_map(|(x, _)| if let E::Un("&", x) = x { Some(show(x)) } else { None }));
                good &= read.iter().zip(&plain).all(|(r, n)| match (r, &to) {
                    _ if matches!((n, &array), (Some(n), Some(a)) if n != a && !self.near(n, a)) => true,
                    (Some((x, n)), Some((y, m))) => {
                        let d = y.clone().add(x, -1);
                        // the same element, another member; or arrays far from each other
                        d.t.is_empty() && (d.c >= *n || d.c <= -m) || d.c.abs() > 0x1000 && x.c != 0 && y.c != 0
                    }
                    _ => false,
                });
            }
            _ => {}
        });
        good
    }
}

/// `f(x = v)` where nothing reads `x`.
fn drop_unread(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut read = Names::new();
    fn see(e: &E, read: &mut Names) {
        match e {
            E::Asg("=", a, b) if matches!(**a, E::Id(_)) => see(b, read),
            E::Id(n) => {
                read.insert(n.clone());
            }
            e => kids(e).into_iter().for_each(|k| see(k, read)),
        }
    }
    each(body, &mut |s| {
        for e in own(s) {
            see(e, &mut read);
        }
    });
    fn go(e: E, gone: &dyn Fn(&str) -> bool) -> E {
        match e {
            E::Asg("=", a, b) if matches!(&*a, E::Id(n) if gone(n)) => go(*b, gone),
            e => map_kids(e, &mut |k| go(k, gone)),
        }
    }
    let gone = |n: &str| cx.is_local(n) && !keep.contains(n) && !read.contains(n);
    map_body(body, &mut |e| match e {
        E::Asg("=", a, b) => E::Asg("=", a, Box::new(go(*b, &gone))),
        e => map_kids(e, &mut |k| go(k, &gone)),
    });
}

/// `x + 0` and `x * 1`, which carrying a constant leaves behind.
fn no_shift(e: E, cx: &Cx) -> E {
    let e = map_kids(e, &mut |k| no_shift(k, cx));
    // (i << 16) >> 16, and (i << 16) >> 13 for an index of 8-byte elements
    if let E::Bin(">>", a, n) = &e {
        let halfword = |t: &Ty| t.base == "s32" && t.ptr == 0;
        if **n == num(16) && cx.promoted(a).map_or(false, |t| halfword(&t)) {
            let l = cx.lin(a);
            if !l.t.is_empty() && l.c % 65536 == 0 && l.t.iter().all(|t| t.1 % 65536 == 0) {
                let part = Lin { t: l.t.into_iter().map(|(a, k)| (a, k / 65536)).collect(), c: l.c / 65536 };
                return cast(Ty::of("s16"), part.show());
            }
        }
        if matches!(**n, E::Num(8..=15, _)) {
            let l = cx.lin(&e);
            if matches!(&l.t[..], [(E::Cast(..), k)] if *k > 1) {
                return l.show();
            }
        }
    }
    e
}

fn no_zero(e: E) -> E {
    match map_kids(e, &mut no_zero) {
        E::Bin("+" | "-", a, b) if *b == num(0) => *a,
        E::Bin("+", a, b) if *a == num(0) => *b,
        E::Bin("*", a, b) if *b == num(1) => *a,
        E::Bin("*", a, b) if *a == num(0) || *b == num(0) && pure(&a) => num(0),
        e => e,
    }
}

/// `(s32) &D_80010008[i] < (s32) &D_80010200`: the loop optimiser compares a walking address with where the array ends, the
/// next symbol. With both addresses known that is `i < 0x3F`.
fn symbol_bounds(e: E, p: &Prepared) -> E {
    let e = map_kids(e, &mut |k| symbol_bounds(k, p));
    let E::Bin(op @ ("<" | ">" | "<=" | ">=" | "==" | "!="), a, b) = &e else { return e };
    let d = p.cx.lin(a).add(&p.cx.lin(b), -1);
    // `&t[i] < &t[n]` is `i < n`
    if let ([(E::Id(x), k), (E::Id(y), j)], true) = (&d.t[..], [a, b].iter().any(|e| p.cx.promoted(e).map_or(false, |t| t.ptr > 0 || t.base == "u32"))) {
        let word = |n: &String| p.cx.is_local(n) && p.cx.vars[n].ptr == 0 && matches!(p.cx.unit.plain(&p.cx.vars[n]).base.as_str(), "s32" | "int");
        let one = |e: &E| p.cx.lin(e).t.iter().any(|t| matches!(t.0, E::Un("&", _)));
        if *k == -*j && matches!(k.abs(), 4 | 8 | 12 | 16) && d.c == 0 && word(x) && word(y) && one(a) && one(b) {
            let (x, y) = if p.cx.lin(a).coef(x) != 0 { (x, y) } else { (y, x) };
            return bin(op, id(x), id(y));
        }
    }
    let mut left = Lin { t: vec![], c: d.c };
    let mut symbols = 0;
    for (x, k) in &d.t {
        match x {
            E::Un("&", s) => {
                let at = if let E::Id(n) = &**s { p.places.get(n) } else { None };
                let Some(at) = at else { return e };
                left.c += at * k;
                symbols += k;
            }
            x => left.t.push((x.clone(), *k)),
        }
    }
    match &left.t[..] {
        [(E::Id(n), k)] if d.t.len() == 3 && symbols == 0 && k.abs() > 1 && left.c.abs() < 0x10_0000 && p.cx.is_local(n) => {
            let far = Lin { t: vec![(id(n), *k)], c: 0 };
            solve(&bin(op, far.show(), num(-left.c)), n, &p.cx)
        }
        _ => e,
    }
}

/// `n = 0; p = &t[i].m; ... { *p = x; p++; n++; }`: a pointer that only moves where a count does is `&t[i].m[n]`. GCC makes
/// such a pointer from the count; one of m2c's own it keeps beside it.
fn moved_together(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 1;
            }
        }
    });
    fn pair(b: &[S], p: &str, n: &str, cx: &Cx) -> Option<(i64, i64)> {
        for (k, s) in b.iter().enumerate() {
            if let Some((_, by)) = step_of(s, cx).filter(|x| x.0 == p) {
                let near = [k.checked_sub(1), Some(k + 1)];
                let own = near.into_iter().flatten().filter_map(|j| step_of(b.get(j)?, cx)).find(|x| x.0 == n)?;
                return Some((by, own.1));
            }
            if let Some(x) = bodies(s).into_iter().find_map(|b| pair(b, p, n, cx)) {
                return Some(x);
            }
        }
        None
    }
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, sets: &BTreeMap<String, usize>) {
        for s in b.iter_mut() {
            for x in bodies_mut(s) {
                go(x, cx, keep, sets);
            }
        }
        let mut k = 0;
        while k < b.len() {
            let found = (|| {
                let S::Expr(E::Asg("=", x, from)) = &b[k] else { return None };
                let E::Id(p) = &**x else { return None };
                if sets.get(p) != Some(&2) || keep.contains(p) || cx.func_params.contains(p) || cx.vars.get(p).map_or(true, |t| t.ptr == 0 || !t.dims.is_empty()) || !pure(from) {
                    return None;
                }
                // set beside it: n = 0
                let (n, start) = b.iter().enumerate().find_map(|(j, s)| match s {
                    S::Expr(E::Asg("=", y, v)) if j != k => match (&**y, &**v) {
                        (E::Id(n), E::Num(v, _)) if sets.get(n) == Some(&2) && !keep.contains(n) && pair(&b[k + 1..], p, n, cx).is_some() => Some((n.clone(), *v)),
                        _ => None,
                    },
                    _ => None,
                })?;
                let (by, one) = pair(&b[k + 1..], p, &n, cx)?;
                // a pointer that moves in every pass is an induction like any other
                let always = b[k + 1..].iter().any(|s| matches!(s, S::Loop(b) if b.iter().any(|s| step_of(s, cx).map_or(false, |x| x.0 == *p))));
                if one.abs() != 1 || always {
                    return None;
                }
                // where it starts is the same all along
                let (written, _) = writes(&b[k + 1..]);
                let mut same = true;
                walk(from, &mut |e| match e {
                    E::Id(x) => same &= !written.contains(x) || !cx.is_local(x) && {
                        let last = b.iter().rposition(|s| { let mut y = false; each_expr(std::slice::from_ref(s), &mut |e| y |= *e == id(p)); y }).unwrap_or(k);
                        !writes(&b[k + 1..=last.max(k)]).0.contains(x)
                    },
                    E::Un("*", _) | E::Index(..) | E::Mem(..) => same = false,
                    _ => {}
                });
                same.then(|| (p.clone(), cx.lin(from).add(&Lin { t: vec![(id(&n), by * one)], c: -start * by * one }, 1), cx.vars[p].clone()))
            })();
            if let Some((p, sum, t)) = found {
                b.remove(k);
                fn drop(b: &mut Vec<S>, p: &str, cx: &Cx) {
                    b.retain(|s| step_of(s, cx).map_or(true, |x| x.0 != p));
                    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| drop(b, p, cx)));
                }
                drop(b, &p, cx);
                let mut rest = sum.clone();
                let whole = match sum.t.iter().position(|t| t.1 == 1 && matches!(t.0, E::Un("&", _))) {
                    Some(j) => bin("+", cast(Ty::to("s8"), rest.t.remove(j).0), rest.show()),
                    None => sum.show(),
                };
                let now = cast(t, whole);
                map_body(b, &mut |e| subst(e, &p, &now));
                continue;
            }
            k += 1;
        }
    }
    go(body, cx, keep, &sets);
}

/// The tree with loops over one counter, before any type is made.
/// The locals set once to a float cut to an integer and read more than once, `n = (u32) x;`: the target cuts it once, and a
/// copy at each use would cut it again.
fn converted_once(body: &[S], cx: &Cx) -> Names {
    let mut sets: BTreeMap<String, (usize, bool, usize)> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(op, a, v) if matches!(**a, E::Id(_)) => {
            let c = sets.entry(show(a)).or_default();
            c.0 += 1;
            c.1 = *op == "=" && matches!(&**v, E::Cast(t, x) if !t.is_float() && cx.ty(x).map_or(false, |t| t.is_float()));
        }
        E::Id(n) => sets.entry(n.clone()).or_default().2 += 1,
        _ => {}
    });
    sets.into_iter().filter(|(n, c)| cx.is_local(n) && c.0 == 1 && c.1 && c.2 > 2).map(|x| x.0).collect()
}

/// The addresses the function works out from a parameter m2c took for a number, `f(arg1 + i * 0xB0 + 0x2C)`, when it also
/// reads memory through it: what is passed on is a member or a row of the same records.
fn passed_on(body: &[S], cx: &Cx, counters: &Names, acc: &[Access]) -> Vec<Access> {
    let number = |n: &String| cx.func_params.contains(n) && cx.vars.get(n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty());
    let read: Names = acc.iter().filter(|a| a.ty.is_some()).filter_map(|a| if let E::Id(n) = &a.base { Some(n.clone()) } else { None }).filter(number).collect();
    fn go(e: &E, cx: &Cx, counters: &Names, read: &Names, out: &mut Vec<Access>) {
        // an access has its own address: only the terms of that are looked at
        if let (E::Un("*", _) | E::Index(..) | E::Mem(..), Some((l, _))) = (e, cx.address(e)) {
            return l.t.iter().for_each(|(a, _)| if !matches!(a, E::Un("&", _)) && a != e { go(a, cx, counters, read, out) });
        }
        if matches!(e, E::Bin("+", ..)) {
            if let Some((base, rest)) = split(&cx.lin(e), cx, counters) {
                if matches!(&base, E::Id(n) if read.contains(n)) {
                    out.push(Access { base, trips: vec![None; rest.t.len()], rest, ty: None, stored: false, first: 0 });
                    return;
                }
            }
        }
        kids(e).into_iter().for_each(|k| go(k, cx, counters, read, out));
    }
    let mut out = vec![];
    if !read.is_empty() {
        each(body, &mut |s| own(s).into_iter().for_each(|e| go(e, cx, counters, &read, &mut out)));
    }
    out
}

fn loops(p: &mut Prepared, cursors: bool, locals: bool, elements: bool, tails: bool) -> (Vec<S>, Names) {
    // `p = &t[n]` with several reads of it stays a local when `locals` says so
    let mut held = Names::new();
    if locals {
        let mut sets: BTreeMap<String, (usize, bool, usize)> = BTreeMap::new();
        each_expr(&p.body, &mut |e| match e {
            E::Asg(_, a, v) if matches!(**a, E::Id(_)) => {
                let l = p.cx.lin(v);
                let c = sets.entry(show(a)).or_default();
                c.0 += 1;
                c.1 = matches!(&l.t[..], [(E::Id(_), 1)] if l.c > 0) || l.t.len() > 1 && l.t.iter().any(|t| t.1 == 1 && matches!(t.0, E::Un("&", _))) && l.t.iter().any(|t| t.1.abs() > 1 && !p.cx.loads(&t.0));
            }
            E::Id(n) => sets.entry(n.clone()).or_default().2 += 1,
            _ => {}
        });
        held.extend(sets.into_iter().filter(|x| x.1 .0 == 1 && x.1 .1 && x.1 .2 > 2).map(|x| x.0));
    }
    held.append(&mut converted_once(&p.body, &p.cx));
    let mut body = p.body.clone();
    join_tests(&mut body);
    let mut body = if tails { structure_tails(body) } else { structure_turned(body) };
    one_exit(&mut body, &p.cx, &p.keep);
    arm_steps(&mut body, &p.cx, &p.keep);
    own_steps(&mut body, &p.cx, &p.keep);
    go_on_at_the_end(&mut body, &p.cx);
    after_the_test(&mut body, &p.cx);
    mirrored(&mut body, &p.cx, &p.keep);
    if !cursors {
        lockstep(&mut body, &p.cx, &p.keep);
        moved_together(&mut body, &p.cx, &p.keep);
    }
    for _ in 0..3 {
        let keep = p.keep.clone();
        let cx = &p.cx;
        drop_unread(&mut body, cx, &keep);
        past_loop(&mut body, cx, &keep);
        carry_fixed(&mut body, cx, &keep);
        carry(&mut body, &|x, e| (!held.contains(x) && carried(cx, x, e, &keep)).then(|| as_type(cx, x, e)));
        drop_dead(&mut body, &p.cx.vars, &p.keep);
        let mut l = Loops { cx: &mut p.cx, keep: p.keep.clone(), changed: 0, left: 60, cursors, elements, made: Names::new(), jumped: BTreeMap::new(), taken: std::mem::take(&mut p.taken) };
        l.all(&mut body);
        let changed = l.changed;
        p.taken = std::mem::take(&mut l.taken);
        held.append(&mut l.made);
        settle(&mut body, &p.cx);
        if changed == 0 {
            break;
        }
    }
    let keep = p.keep.clone();
    let cx = &p.cx;
    carry(&mut body, &|x, e| (!held.contains(x) && carried(cx, x, e, &keep)).then(|| as_type(cx, x, e)));
    settle(&mut body, &p.cx);
    drop_unread(&mut body, &p.cx, &p.keep);
    drop_dead(&mut body, &p.cx.vars, &p.keep);
    map_body(&mut body, &mut |e| symbol_bounds(e, p));
    map_body(&mut body, &mut no_zero);
    map_body(&mut body, &mut |e| no_shift(e, &p.cx));
    sink_starts(&mut body, &p.cx, &p.keep, &|_| false);
    unnest(&mut body);
    sink_starts(&mut body, &p.cx, &p.keep, &|_| false);
    drop_dead(&mut body, &p.cx.vars, &p.keep);
    let mut labels = false;
    each(&body, &mut |s| labels |= matches!(s, S::Label(_)));
    if tails || labels {
        // without the steps that stood between a jump and its label
        body = structure_turned(body);
    }
    if tails {
        join_arms(&mut body);
    }
    reloaded(&mut body, &p.cx, &p.keep);
    carried_reads(&mut body, &p.cx, &p.keep);
    count_down(&mut body, &p.cx, &p.keep);
    one_count(&mut body, &p.cx, &p.keep);
    (body, held)
}

/// `x = 0` in every pass of a loop that doesn't read it: a start for later code, from the delay slot of the loop's test.
fn past_loop(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            past_loop(b, cx, keep);
        }
        let mut moved = vec![];
        if let S::Loop(b) = &mut body[k] {
            let one_way = matches!(b.last(), Some(S::If(_, a, e)) if *a == [S::Break] && e.is_empty()) && count_breaks(b) == 1;
            let mut jumps = false;
            each(b, &mut |s| jumps |= matches!(s, S::Goto(_) | S::Label(_)));
            if one_way && !jumps && !has_continue(b) {
                let mut j = 0;
                while j < b.len() {
                    let mut go = false;
                    if let S::Expr(E::Asg("=", x, v)) = &b[j] {
                        if let E::Id(n) = &**x {
                            let mut seen = 0;
                            each_expr(b, &mut |e| seen += (*e == id(n)) as usize);
                            go = seen == 1 && matches!(**v, E::Num(..)) && cx.is_local(n) && !keep.contains(n);
                        }
                    }
                    if go {
                        moved.push(b.remove(j));
                    } else {
                        j += 1;
                    }
                }
            }
        }
        let n = moved.len();
        body.splice(k + 1..k + 1, moved);
        k += 1 + n;
    }
}

/// `if (c) { A; if (c) { B } }` as two ifs: m2c nests the second, whose test the first's jump goes past.
fn unnest(body: &mut Vec<S>) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            unnest(b);
        }
        if let S::If(c, a, b) = &mut body[k] {
            if b.is_empty() && a.len() > 1 && pure(c) && matches!(a.last(), Some(S::If(d, _, e)) if d == c && e.is_empty()) {
                let inner = a.pop().unwrap();
                body.insert(k + 1, inner);
                k += 1;
            }
        }
        k += 1;
    }
}

/// `x = 0; if (c) { ... loop over x }`: the start moves to the arms that read it, where the loop takes it.
/// `later`: what the code after this block still reads, as the `return x;` that `if (c) { x = 1; }` leaves at 0.
fn sink_starts(body: &mut Vec<S>, cx: &Cx, keep: &Names, later: &dyn Fn(&str) -> bool) {
    let mut k = 0;
    while k < body.len() {
        let mut found = None;
        if let S::Expr(E::Asg("=", x, v)) = &body[k] {
            if let E::Id(n) = &**x {
                if cx.is_local(n) && !keep.contains(n) && pure(v) && !cx.loads(v) {
                    for j in k + 1..body.len() {
                        let one = std::slice::from_ref(&body[j]);
                        if let S::If(c, a, b) = &body[j] {
                            let mut looped = false;
                            each(one, &mut |s| looped |= matches!(s, S::Loop(b) if writes(b).0.contains(n)));
                            if looped && !uses(c, n) && !own_reads_later(&body[j + 1..], n).unwrap_or_else(|| later(n)) {
                                let reads = |b: &Vec<S>| {
                                    let mut y = false;
                                    each_expr(b, &mut |e| y |= *e == id(n));
                                    y
                                };
                                found = Some((j, reads(a), reads(b)));
                            }
                            if found.is_some() {
                                break;
                            }
                        }
                        let w = writes(one).0;
                        let mut stop = w.contains(n) || !bodies(&body[j]).is_empty() || matches!(body[j], S::Label(_) | S::Case(_) | S::Default);
                        each_expr(one, &mut |e| stop |= *e == id(n));
                        walk(v, &mut |e| stop |= matches!(e, E::Id(m) if w.contains(m)));
                        if stop {
                            break;
                        }
                    }
                }
            }
        }
        if let Some((j, first, second)) = found {
            let s = body.remove(k);
            if let S::If(_, a, b) = &mut body[j - 1] {
                if first {
                    a.insert(0, s.clone());
                }
                if second {
                    b.insert(0, s);
                }
            }
            continue;
        }
        k += 1;
    }
    for k in 0..body.len() {
        let (first, rest) = body.split_at_mut(k + 1);
        // a loop's next pass reads too
        let again = matches!(first[k], S::Loop(_) | S::While(..) | S::Do(..) | S::For(..)).then(|| first[k].clone());
        let after = |n: &str| {
            let mut y = false;
            if let Some(s) = &again {
                y = bodies(s).iter().any(|b| own_reads_later(b, n) == Some(true));
            }
            y || own_reads_later(rest, n).unwrap_or_else(|| later(n))
        };
        for b in bodies_mut(&mut first[k]) {
            sink_starts(b, cx, keep, &after);
        }
    }
}

/// Whether `n` is read in these statements before one of them sets it; `None` when they do neither.
fn own_reads_later(rest: &[S], n: &str) -> Option<bool> {
    for s in rest {
        if let S::Expr(E::Asg("=", x, v)) = s {
            if **x == id(n) {
                return Some(uses(v, n));
            }
        }
        let mut y = matches!(s, S::Label(_) | S::Goto(_) | S::Continue | S::Break);
        each_expr(std::slice::from_ref(s), &mut |e| y |= *e == id(n));
        if y {
            return Some(true);
        }
    }
    None
}

/// Puts each run of stores to members of one record element in the members' order. False when that changes nothing.
fn order_stores(body: &mut Vec<S>, cx: &Cx, layout: &Layout, counters: &Names) -> bool {
    let mut any = false;
    let place = |s: &S| -> Option<(String, i64)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        if !pure(v) || matches!(**a, E::Id(_)) {
            return None;
        }
        let (base, rest) = split(&cx.address(a)?.0, cx, counters)?;
        let t = layout.typed.get(&key(&base, cx))?;
        let mut index: Vec<String> = rest.t.iter().map(|(a, k)| format!("{}{k}", show(a))).collect();
        index.sort();
        Some((format!("{}{}", t.name, index.join(" ")), rest.c + t.shift))
    };
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= order_stores(b, cx, layout, counters);
        }
        let mut run = vec![];
        while let Some((r, at)) = body.get(k + run.len()).and_then(&place) {
            // a value read from the record itself holds the stores back
            let S::Expr(E::Asg(_, _, v)) = &body[k + run.len()] else { break };
            let mut itself = false;
            walk(v, &mut |e| itself |= place(&asg(e.clone(), num(0))).map_or(false, |p| p.0 == r));
            if itself || run.first().map_or(false, |x: &(String, i64)| x.0 != r) {
                break;
            }
            run.push((r, at));
        }
        if run.len() > 1 && !run.windows(2).all(|w| w[0].1 <= w[1].1) {
            let mut part: Vec<(i64, S)> = run.iter().map(|r| r.1).zip(body[k..k + run.len()].iter().cloned()).collect();
            part.sort_by_key(|p| p.0);
            body.splice(k..k + run.len(), part.into_iter().map(|p| p.1));
            any = true;
        }
        k += run.len().max(1);
    }
    any
}

/// The operands of an instruction line.
fn operands<'a>(line: &'a str, op: &str) -> Option<Vec<&'a str>> {
    let t = line.rsplit("*/").next().unwrap_or(line).trim();
    let (o, rest) = t.split_once(char::is_whitespace)?;
    (o == op).then(|| rest.split(',').map(|x| x.trim()).collect())
}

fn framed(asm: &str) -> BTreeSet<i64> {
    asm.lines().filter_map(|l| operands(l, "addiu")).filter(|o| o.len() == 3 && matches!(o[1], "$sp" | "$29") && o[0] != o[1]).filter_map(|o| number(o[2])).collect()
}

fn blocks(asm: &str) -> Names {
    let (mut taken, mut read) = (Names::new(), Names::new());
    for l in asm.lines() {
        let Some(at) = l.find("%lo(") else { continue };
        let name = l[at + 4..].split([')', '+', ' ']).next().unwrap_or("").to_string();
        if operands(l, "addiu").is_some() && l[at..].starts_with(&format!("%lo({name})")) {
            taken.insert(name);
        } else {
            read.insert(name);
        }
    }
    &taken - &read
}

/// `sp10 = D[0]; sp14 = D[1]; ..` into an array the function walks, from a symbol the target copies through its address:
/// one assignment of a record of that many words.
fn copy_blocks(body: &mut Vec<S>, p: &mut Prepared, layout: &Layout) {
    // the place in the frame, the symbol and how far into it
    let from = |s: &S, cx: &Cx| -> Option<(i64, String, i64)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let mut v = &**v;
        while let E::Cast(t, x) = v {
            if t.is_float() || cx.unit.size(t) != Some(4) {
                return None;
            }
            v = x;
        }
        let word = |e: &E| cx.ty(e).map_or(false, |t| t.dims.is_empty() && cx.unit.size(&t) == Some(4) && cx.unit.record(&t).is_none());
        if !word(a) || !word(v) {
            return None;
        }
        let one = |e: &E| match cx.address(e) {
            Some((Lin { t, c }, _)) => match &t[..] {
                [(E::Un("&", x), 1)] => match &**x {
                    E::Id(n) => Some((n.clone(), c)),
                    E::Index(x, k) if **k == num(0) => if let E::Id(n) = &**x { Some((n.clone(), c)) } else { None },
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        let ((a, at), (d, c)) = (one(a)?, one(v)?);
        Some((stack_offset(&a).filter(|_| cx.is_local(&a))? + at, d, c))
    };
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            copy_blocks(b, p, layout);
        }
    }
    let mut k = 0;
    while k < body.len() {
        let mut n = 0;
        let mut first: Option<(i64, String)> = None;
        let mut seen: BTreeSet<i64> = BTreeSet::new();
        while let Some((at, d, c)) = body.get(k + n).and_then(|s| from(s, &p.cx)) {
            let start = (at - c, d);
            if !p.blocks.contains(&start.1) || first.as_ref().map_or(false, |f| *f != start) || !seen.insert(c) {
                break;
            }
            first = Some(start);
            n += 1;
        }
        let found = first.and_then(|(at, d)| {
            let a = p.cx.vars.keys().find(|x| p.cx.is_local(x) && stack_offset(x) == Some(at))?;
            Some((a.clone(), d, at))
        });
        // every word of it, from the first
        let full = seen.iter().copied().eq((0..n as i64).map(|x| x * 4));
        if let (Some((a, d, at)), true) = (&found, n >= 2 && full) {
            let whole = n >= 3 && layout.typed.get(&format!("&{a}")).map_or(false, |t| t.shift == 0 && t.name == *a && p.cx.unit.size(&t.ty) == Some(4 * n as i64));
            // (two words GCC stores in the frame one by one: only a compiler that takes the address of both is sure)
            let whole = whole || p.framed.contains(at);
            if whole {
                let mut name = format!("Words{n}");
                while p.taken.contains(&name) {
                    name.push('_');
                }
                let words = Ty { dims: vec![n as i64], ..Ty::of("s32") };
                p.cx.unit.records.insert(name.clone(), Record { members: vec![Member { name: "w".into(), ty: words, at: 0 }], size: 4 * n as i64, align: 4 });
                p.cx.unit.typedefs.insert(name.clone(), Ty::of(&name));
                p.cx.unit.unnamed.insert(name.clone(), format!("typedef struct {{ s32 w[{n}]; }} {name};"));
                let at = |x: &str| un("*", cast(Ty::to(&name), un("&", id(x))));
                body.splice(k..k + n, [asg(at(a), at(d))]);
            }
        }
        k += 1;
    }
}

/// Whether no register the target steps by one is cut to a halfword, as a `u16` counter is before each use.
fn counts_in_words(asm: &str) -> bool {
    // (`addiu $v0, $a2, 1` with `move $a2, $v0` after it steps one too)
    let copied: BTreeSet<(&str, &str)> = asm.lines().filter_map(|l| ["move", "addu", "or", "daddu"].iter().find_map(|op| operands(l, op))).filter(|o| o.len() == 2 || o.len() == 3 && matches!(o[2], "$zero" | "$0")).map(|o| (o[0], o[1])).collect();
    let stepped: BTreeSet<&str> = asm.lines().filter_map(|l| operands(l, "addiu")).filter(|o| o.len() == 3 && number(o[2]) == Some(1) && (o[0] == o[1] || copied.contains(&(o[1], o[0])))).flat_map(|o| [o[0], o[1]]).collect();
    !asm.lines().any(|l| {
        let cut = operands(l, "andi").filter(|o| o.len() == 3 && number(o[2]) == Some(0xFFFF));
        let shift = || operands(l, "sll").filter(|o| o.len() == 3 && number(o[2]) == Some(16));
        cut.or_else(shift).map_or(false, |o| stepped.contains(o[1]))
    })
}

/// m2c's `u16 i` of a loop whose counter the target never cuts: a word counts the same up to a small constant. Returns
/// the types those had.
fn word_counters(body: &[S], p: &mut Prepared) -> BTreeMap<String, Ty> {
    let mut fine: BTreeMap<String, usize> = BTreeMap::new();
    each(body, &mut |s| {
        let S::For(Some(E::Asg("=", a, from)), Some(E::Bin("<", b, to)), Some(E::Post("++", c)), _) = s else { return };
        if let (E::Id(n), E::Num(0.., _), E::Num(0..=0x7FFF, _), true) = (&**a, &**from, &**to, a == b && a == c) {
            *fine.entry(n.clone()).or_default() += 2;
        }
    });
    let mut set: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            *set.entry(show(a)).or_default() += 1;
        }
    });
    let mut had = BTreeMap::new();
    for (n, k) in fine {
        let Some(t) = p.cx.vars.get(&n).map(|t| p.cx.unit.plain(t)) else { continue };
        let word = match t.base.as_str() {
            "u16" if t.ptr == 0 && t.dims.is_empty() => "u32",
            "s16" if t.ptr == 0 && t.dims.is_empty() => "s32",
            _ => continue,
        };
        if set.get(&n) != Some(&k) || p.keep.contains(&n) || p.func.params.iter().any(|v| v.name == n) {
            continue;
        }
        had.extend(p.cx.vars.insert(n.clone(), Ty::of(word)).map(|t| (n, t)));
    }
    had
}

/// What cut a counter to a halfword, gone now that it is a word that never passes one: `(s16) i`, `(s32) (i << 16) >> 14`.
fn uncut(e: E, cx: &Cx, words: &BTreeMap<String, Ty>) -> E {
    let counter = |e: &E| matches!(e, E::Id(n) if words.contains_key(n));
    if let E::Bin(">>", a, k) = &e {
        let mut a = &**a;
        while let E::Cast(t, x) = a {
            if *t != Ty::of("s32") {
                break;
            }
            a = x;
        }
        if let (E::Bin("<<", i, up), Some(down)) = (a, cx.lin(k).constant()) {
            if counter(i) && cx.lin(up).constant() == Some(16) && (8..=16).contains(&down) {
                return if down == 16 { (**i).clone() } else { bin("*", (**i).clone(), num(1 << (16 - down))) };
            }
        }
    }
    match map_kids(e, &mut |k| uncut(k, cx, words)) {
        E::Cast(t, i) if counter(&i) && t.ptr == 0 && matches!(t.base.as_str(), "s16" | "u16") => *i,
        e => e,
    }
}

/// `*(D_80010002 + off) = (s32) x` with `extern char D_80010002[];`, where the target loads and stores words there.
fn say_words(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let mut by: BTreeMap<&str, bool> = BTreeMap::new();
    for line in asm.lines() {
        let t = line.rsplit("*/").next().unwrap_or(line).trim();
        let (Some(op), Some(at)) = (t.split_whitespace().next(), t.find("%lo(")) else { continue };
        if op != "addiu" {
            let name = t[at + 4..].split([')', '+', ' ']).next().unwrap_or("");
            *by.entry(name).or_insert(true) &= matches!(op, "lw" | "sw");
        }
    }
    let bytes = |t: &Ty| t.ptr == 0 && matches!(t.base.as_str(), "char" | "s8" | "u8");
    by.retain(|n, word| *word && !cx.unit.given.contains_key(*n) && cx.unit.globals.get(*n).map_or(false, |t| bytes(t) && t.dims == [-1]));
    fn go(e: E, cx: &Cx, by: &BTreeMap<&str, bool>) -> E {
        let word = match &e {
            E::Un("*", p) if cx.ty(&e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && cx.unit.size(&t) == Some(1)) => {
                cx.lin(p).t.iter().any(|(a, k)| *k == 1 && matches!(a, E::Un("&", x) if matches!(&**x, E::Id(n) if by.contains_key(n.as_str()))))
            }
            _ => false,
        };
        match map_kids(e, &mut |k| go(k, cx, by)) {
            E::Un("*", p) if word => un("*", cast(Ty::to("s32"), *p)),
            e => e,
        }
    }
    if !by.is_empty() {
        map_body(body, &mut |e| go(e, cx, &by));
    }
}

/// `D[(s16) i]` in every place that needs it: the target cuts the counter to a halfword each time, so it is one. Returns
/// the types those had.
fn halfword_counters(body: &mut Vec<S>, p: &mut Prepared, count: &Names) -> BTreeMap<String, Ty> {
    let mut wide = BTreeMap::new();
    for n in count {
        if p.cx.vars.get(n).map_or(true, |t| p.cx.unit.plain(t) != Ty::of("s32")) || p.keep.contains(n) || p.func.params.iter().any(|v| v.name == *n) {
            continue;
        }
        let cut = E::Cast(Ty::of("s16"), Box::new(id(n)));
        // a sum over the whole word would be another number
        let (mut cuts, mut sums) = (0, 0);
        each_expr(body, &mut |e| {
            cuts += (*e == cut) as usize;
            sums += matches!(e, E::Bin("+" | "-" | "*" | "<<" | "|", a, b) if **a == id(n) || **b == id(n)) as usize;
        });
        if cuts == 0 || sums > 0 {
            continue;
        }
        fn go(e: E, cut: &E, n: &str) -> E {
            if e == *cut {
                return id(n);
            }
            map_kids(e, &mut |k| go(k, cut, n))
        }
        map_body(body, &mut |e| go(e, &cut, n));
        wide.insert(n.clone(), p.cx.vars.insert(n.clone(), Ty::of("s16")).unwrap());
    }
    wide
}

/// Whether the target steps three or more registers by one distance, longer than an element: `T[i * 6 + 1]`,
/// `T[i * 6 + 2]` .. take one each, the members of `T[i]` share one.
fn steps_apart(asm: &str) -> bool {
    let mut by: BTreeMap<i64, BTreeSet<&str>> = BTreeMap::new();
    for o in asm.lines().filter_map(|l| operands(l, "addiu")).filter(|o| o.len() == 3 && o[0] == o[1] && !matches!(o[0], "$sp" | "$29")) {
        if let Some(n) = number(o[2]).filter(|n| *n > 4 && n % 2 == 0) {
            by.entry(n).or_default().insert(o[0]);
        }
    }
    by.values().any(|r| r.len() > 2)
}

/// `r.b = *(u8 *) (T + 0xB);` into a byte is the low half of the halfword at 0xA: `r.b = *(u16 *) (T + 0xA);`.
fn whole_halves(body: &mut Vec<S>, cx: &Cx) {
    let byte = |e: &E| cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(cx.unit.plain(&t).base.as_str(), "u8" | "s8"));
    fn go(e: E, byte: &dyn Fn(&E) -> bool, cx: &Cx) -> E {
        match map_kids(e, &mut |k| go(k, byte, cx)) {
            E::Asg("=", a, v) if byte(&a) => {
                let mut x = &*v;
                while let E::Cast(t, y) = x {
                    if t.is_float() {
                        break;
                    }
                    x = y;
                }
                if let (E::Un("*", q), true) = (x, byte(x)) {
                    let l = cx.lin(q);
                    let symbol = l.t.iter().any(|t| matches!(&t.0, E::Un("&", d) if matches!(&**d, E::Id(n) if !cx.is_local(n))));
                    if symbol && l.c.rem_euclid(2) == 1 && l.t.iter().all(|t| t.1 % 2 == 0 || matches!(t.0, E::Un("&", _))) {
                        let at = bin("-", cast(Ty::to("s8"), (**q).clone()), num(1));
                        return E::Asg("=", a, Box::new(un("*", cast(Ty::to("u16"), at))));
                    }
                }
                E::Asg("=", a, v)
            }
            e => e,
        }
    }
    map_body(body, &mut |e| go(e, &byte, cx));
}

fn child(source: &[char], p: &mut Prepared, body: &[S], o: Options) -> Option<(Text, Vec<S>, Layout)> {
    let mut body = body.to_vec();
    let records = p.cx.unit.records.clone();
    let typedefs = p.cx.unit.typedefs.clone();
    if o.open {
        open_loops(&mut body);
    }
    let constant = if o.reread { read_constants(&mut body, p) } else { Names::new() };
    if o.switches && switches(&mut body) + range_switches(&mut body, &p.cx) == 0 {
        return None;
    }
    if o.stored && !through_stored(&mut body, &p.cx) {
        return None;
    }
    if o.returns {
        if !leave_early(&mut body, &p.cx, &p.keep) {
            return None;
        }
        drop_dead(&mut body, &p.cx.vars, &p.keep);
    }
    let mut body = write_loops(body, &p.cx, None);
    if o.lists && !list_loops(&mut body, &p.cx, &p.keep) {
        return None;
    }
    if o.formulas && !formulas(&mut body, &p.cx, &p.keep) {
        return None;
    }
    let bytes = if o.formulas { byte_params(&mut body, &mut p.cx, &p.keep) } else { BTreeMap::new() };
    named_sum(&mut body, &p.cx, &p.keep);
    one_position(&mut body, &p.cx, &p.keep);
    counted_down(&mut body, &p.cx, &p.keep);
    unsigned_bounds(&mut body, p);
    if o.reread {
        reread(&mut body, p);
        map_body(&mut body, &mut plain_ranges);
    }
    if o.inlined {
        count_in_place(&mut body, &p.cx, &p.keep);
        read_again(&mut body, &p.cx, &p.keep);
        let keep = p.keep.union(&p.held).cloned().collect();
        rows_in_place(&mut body, &p.cx, &keep);
        inline_single(&mut body, &p.cx, &keep);
        guards_in_loops(&mut body, &p.cx);
    }
    found_below(&mut body, &p.cx);
    defaults_below(&mut body, &p.cx);
    local_pointers(&mut body, &p.cx, &p.keep);
    both_tests(&mut body);
    to_the_end(&mut body);
    let whole = if p.whole { word_counters(&body, p) } else { BTreeMap::new() };
    if !whole.is_empty() {
        map_body(&mut body, &mut |e| uncut(e, &p.cx, &whole));
    }
    if o.shared {
        share_counters(&mut body, &p.cx, &p.func.params, &p.keep);
    }
    if o.table {
        whole_halves(&mut body, &p.cx);
    }
    let count = counters(&body, &p.cx, o.cursors);
    let mut wide = halfword_counters(&mut body, p, &count);
    wide.extend(whole);
    wide.extend(bytes);
    // a number that is only ever a comparison, `k = x != 1;`, is one of two
    let choice = |e: &E| matches!(e, E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||", ..) | E::Un("!", _) | E::Num(0 | 1, _));
    let two: BTreeMap<String, i64> = assigned(&body, &p.cx).into_iter().filter(|(n, v)| !count.contains(n) && v.iter().all(|x| choice(&x.1)) && v.iter().any(|x| !matches!(x.1, E::Num(..)))).map(|(n, _)| (n, 2)).collect();
    let mut found = Finder { cx: &p.cx, counters: &count, trips: two, first: BTreeMap::new(), out: vec![], stored: false, rows: row_params(&body, &p.cx) };
    found.list(&body);
    let acc = found.out;
    // what is read through `p = &t[i]` is a member of `t`
    let element = elements(&body, &p.cx, &p.held);
    let mut more = vec![];
    for a in &acc {
        if let E::Id(n) = &a.base {
            if let Some((base, rest)) = element.get(n) {
                let sum = rest.clone().add(&a.rest, 1);
                more.push(Access { base: base.clone(), trips: vec![None; sum.t.len()], rest: sum, ty: a.ty.clone(), stored: a.stored, first: 0 });
            }
        }
    }
    let mut acc = acc;
    acc.extend(more);
    // device registers are no record of the game's
    acc.retain(|a| !matches!(&a.base, E::Id(n) if p.cx.vars.get(n).map_or(false, |t| t.ptr > 0 && t.quals.contains("volatile"))));
    let passed = passed_on(&body, &p.cx, &count, &acc);
    acc.extend(passed);
    let places = p.places.clone();
    // the pointers that step, with how far when it is always the same
    let mut stepped: BTreeMap<String, Option<i64>> = BTreeMap::new();
    let cx = &p.cx;
    each_expr(&body, &mut |e| {
        let (n, by) = match e {
            E::Asg(..) => match (step_of(&S::Expr(e.clone()), cx), e) {
                (Some((n, c)), _) => (n, Some(c)),
                (None, E::Asg(op, a, _)) if *op != "=" => (show(a), None),
                _ => return,
            },
            E::Post(_, a) | E::Un("++" | "--", a) => (show(a), cx.unit_of(a)),
            _ => return,
        };
        stepped.entry(n).and_modify(|x| *x = x.filter(|x| Some(*x) == by)).or_insert(by.filter(|_| o.cursors));
    });
    let filled = if o.whole { rows(&body, &p.cx) } else { BTreeMap::new() };
    let mut m = Maker::new(&mut p.cx, p.taken.clone());
    m.named = p.named.clone();
    m.whole = o.whole;
    m.rows = filled;
    m.table = o.table;
    m.solve(&acc, &places, o.flat, &stepped);
    let mut layout = std::mem::take(&mut m.out);
    for g in constant {
        if let (Some(t), false) = (p.cx.unit.globals.get(&g), layout.merged.contains(&g)) {
            layout.externs.push((g.clone(), Ty { quals: "const".into(), ..t.clone() }));
            layout.merged.insert(g);
        }
    }
    for (n, (base, rest)) in &element {
        // the pointer is to the table's own record
        let Some(t) = layout.typed.get(&key(base, &p.cx)).cloned() else { continue };
        let row = if !t.ty.dims.is_empty() { Ty { dims: t.ty.dims[1..].to_vec(), ..t.ty.clone() } } else { t.ty.inner().unwrap_or(t.ty.clone()) };
        let size = p.cx.unit.size(&row).unwrap_or(0);
        if row.dims.is_empty() && size > 0 && (rest.c + t.shift) % size == 0 && rest.t.iter().all(|x| x.1 % size == 0) {
            layout.typed.insert(n.clone(), Typed { name: n.clone(), ty: row.pointer(), shift: 0, loaded: false });
        }
    }
    if o.ordered && !order_stores(&mut body, &p.cx, &layout, &count) {
        p.cx.unit.records = records;
        p.cx.unit.typedefs = typedefs;
        p.cx.vars.extend(wide);
        return None;
    }
    copy_blocks(&mut body, p, &layout);
    let emit = Emit { cx: &p.cx, layout: &layout, counters: &count, failed: false.into() };
    map_body(&mut body, &mut |e| emit.expr(e, Use::Read));
    map_body(&mut body, &mut |e| compound(cut_by_the_store(e, &p.cx)));
    let failed = emit.failed.get();
    pointer_members(&mut body, &mut p.cx, &mut layout);
    if o.reread {
        steps_in_memory(&mut body, &p.cx, p.again);
    }
    if failed {
        p.cx.unit.records = records;
        p.cx.unit.typedefs = typedefs;
        p.cx.vars.extend(wide);
        return None;
    }
    let rows = if o.rows { hold_rows(&mut body, p, &mut layout) } else { vec![] };
    let good = (!o.header || steps_in_header(&mut body, &p.cx)) && (!o.rows || !rows.is_empty()) && (!o.copies || own_copies(&mut body, p, &mut layout));
    let text = if good { write(source, p, &body, &layout) } else { None };
    let good = text.is_some() && agrees(p, &body, &layout);
    for n in &rows {
        p.cx.vars.remove(n);
    }
    p.cx.unit.records = records;
    p.cx.unit.typedefs = typedefs;
    p.cx.vars.extend(wide);
    good.then_some((text?, body, layout))
}

/// Globals where their names say, the others and the locals in memory far apart.
/// `u32 var_s2;` that every test reads as `(s32) var_s2 < 5`: m2c took the type from a call it is passed to, and the
/// target compares it signed. It is an `s32`.
fn signed_counters(body: &[S], cx: &mut Cx) {
    let mut tests: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    each_expr(body, &mut |e| {
        let E::Bin("<" | ">" | "<=" | ">=" | "/" | "%" | ">>", a, b) = e else { return };
        for (x, y) in [(a, b), (b, a)] {
            match &**x {
                E::Cast(t, n) if *t == Ty::of("s32") && matches!((&**n, &**y), (E::Id(_), E::Num(..))) => tests.entry(show(n)).or_default()[0] += 1,
                x => walk(x, &mut |e| {
                    if let E::Id(n) = e {
                        tests.entry(n.clone()).or_default()[1] += 1;
                    }
                }),
            }
        }
    });
    for (n, [signed, other]) in tests {
        if signed > 0 && other == 0 && !cx.func_params.contains(&n) && cx.vars.get(&n) == Some(&Ty::of("u32")) {
            cx.vars.insert(n, Ty::of("s32"));
        }
    }
}

/// A symbol the source calls by another name than the target does: the one the target counts from by the same distances
/// (`%lo(D_80010000 + 0x2)` and `&gTable + 2`), when one symbol of each fits.
fn renamed(body: &[S], cx: &Cx, asm: &str, places: &mut BTreeMap<String, i64>) {
    let mut at: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for line in asm.lines() {
        let Some(k) = line.find("%lo(") else { continue };
        let inside = line[k + 4..].split(')').next().unwrap_or("");
        if let Some((n, k)) = inside.split_once('+') {
            if let (true, Some(k)) = (address_of_name(n.trim()).is_some() && !cx.unit.globals.contains_key(n.trim()), number(k.trim())) {
                at.entry(n.trim().to_string()).or_default().insert(k);
            }
        }
    }
    if at.is_empty() {
        return;
    }
    let mut from: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if !matches!(e, E::Bin("+", ..)) {
            return;
        }
        let l = cx.lin(e);
        let mut names = l.t.iter().filter_map(|(a, k)| match a {
            E::Un("&", x) if *k == 1 => match &**x {
                E::Id(n) if !cx.is_local(n) && !places.contains_key(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        });
        if let Some(n) = names.next() {
            from.entry(n).or_default().insert(l.c);
        }
    });
    let fits: Vec<(&String, &String)> = from.iter().flat_map(|(n, k)| at.iter().filter(|(_, j)| j.is_subset(k)).map(move |(d, _)| (n, d))).collect();
    for (n, d) in &fits {
        if fits.iter().filter(|f| f.0 == *n || f.1 == *d).count() == 1 {
            places.insert(n.to_string(), address_of_name(d).unwrap());
        }
    }
}

/// `*(&t + 1 + off)` through a symbol with no type, at a place no word can be: a halfword, or a byte.
fn say_narrow(body: &mut Vec<S>, cx: &Cx, places: &BTreeMap<String, i64>) {
    let set = assigned(body, cx);
    fn go(e: E, by: &dyn Fn(&E) -> Option<Ty>) -> E {
        let to = by(&e);
        match (to, map_kids(e, &mut |k| go(k, by))) {
            (Some(t), E::Un(op, p)) => un(op, cast(t.pointer(), *p)),
            (_, e) => e,
        }
    }
    let by = |e: &E| {
        let E::Un("*", p) = e else { return None };
        if !matches!(cx.ty(p), Some(t) if t.ptr == 1 && matches!(t.base.as_str(), "M2C_UNK" | "s32")) {
            return None;
        }
        let mut l = cx.lin(p);
        let k = l.t.iter().position(|(a, k)| *k == 1 && matches!(a, E::Un("&", x) if matches!(&**x, E::Id(n) if cx.unit.globals.get(n).map_or(false, |t| t.ptr == 0 && t.func.is_none()))))?;
        let n = show(&l.t.remove(k).0).trim_start_matches('&').to_string();
        l.c += places.get(&n).copied().unwrap_or(0) & 3;
        // a shift of something with no known stride says nothing: `n >> 0xC` may well be a multiple of 16, and reading
        // a byte there would be another program
        let mut shifted = 0;
        let mut all = true;
        l.t.retain(|(a, k)| {
            let mut a = a;
            while let E::Cast(t, x) = a {
                if t.ptr > 0 {
                    break;
                }
                a = x;
            }
            let E::Bin(">>", x, by) = a else { return true };
            let E::Num(by, _) = &**by else { return true };
            let stride = grain(&cx.lin(x), cx, &set, 3);
            let fine = (0..32).contains(by) && stride >= 1 << by && stride % (1 << by) == 0;
            if fine {
                shifted = gcd(shifted, k * (stride >> by));
            } else {
                all = false;
            }
            false
        });
        if !all {
            return None;
        }
        match gcd(grain(&l, cx, &set, 3), shifted) & 3 {
            0 => None,
            2 => Some(Ty::of("s16")),
            _ => Some(Ty::of("u8")),
        }
    };
    let mut new = body.clone();
    map_body(&mut new, &mut |e| go(e, &by));
    *body = new;
}

fn placed(p: &Prepared, n: &str) -> i64 {
    p.places.get(n).copied().or(address_of_name(n)).unwrap_or_else(|| {
        if let (Some(at), true) = (stack_offset(n), p.cx.vars.contains_key(n)) {
            return 0x7000_0000 + at;
        }
        let h = n.bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64);
        0x1000_0000 + (h % 0x7FFF) as i64 * 0x8000
    })
}

/// What the source does on each made-up memory. False when that can't be told: then no child can be checked.
fn trace(p: &mut Prepared) -> bool {
    let mut shared: Vec<i64> = vec![];
    each_expr(&p.original, &mut |e| {
        if let E::Id(n) = e {
            if !p.cx.is_local(n) && p.cx.name_type(n).map_or(false, |t| t.func.is_none()) && !shared.contains(&placed(p, n)) {
                shared.push(placed(p, n));
            }
        }
    });
    // no call changes a constant
    let constant = read_constants(&mut structure(p.body.clone()), p);
    shared.retain(|at| !constant.iter().any(|g| placed(p, g) == *at));
    let mut arrays: BTreeSet<String> = p.keep.clone();
    arrays.extend(p.cx.vars.iter().filter(|v| !v.1.dims.is_empty() || p.cx.unit.record(v.1).is_some()).map(|v| v.0.clone()));
    let place = |n: &str| placed(p, n);
    let in_memory = |n: &str| arrays.contains(n);
    let old = tree_run::Setting { cx: &p.cx, params: &p.func.params, body: &p.original, addresses: &place, in_memory: &in_memory };
    let mut traces = vec![];
    let mut left = STEPS;
    let mut most = STEPS / 3;
    let mut ended = 0;
    for seed in 0..SEEDS * 4 {
        let Some(t) = tree_run::run(&old, seed, &shared, left.min(most)) else { return false };
        left -= t.steps;
        if t.end.is_some() {
            ended += 1;
        } else {
            // it may well never end from others either
            most = 10_000;
        }
        traces.push((seed, t));
        if left < 1_000 || traces.len() as u64 >= SEEDS && ended > 1 {
            break;
        }
    }
    if ended == 0 {
        // counts of thousands in a halfword: with small numbers the loops end
        traces.clear();
        left = STEPS;
        for seed in tree_run::CALM..tree_run::CALM + SEEDS {
            let Some(t) = tree_run::run(&old, seed, &shared, left.min(STEPS / 3)) else { return false };
            left -= t.steps;
            ended += t.end.is_some() as usize;
            traces.push((seed, t));
            if left < 1_000 {
                break;
            }
        }
    }
    // a source that never comes to its end can't be compared with anything
    if ended == 0 {
        return false;
    }
    if traces.len() as u64 > SEEDS {
        traces.retain(|t| t.1.end.is_some());
    }
    (p.shared, p.arrays, p.traces) = (shared, arrays, traces);
    true
}

/// The locals that are a parameter's copy and nothing else.
pub fn copies_of_params(body: &[S], cx: &Cx) -> Names {
    let mut sets: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            if let E::Id(n) = &**a {
                let param = |v: &E| matches!(&cx.lin(v), Lin { t, c: 0 } if matches!(&t[..], [(E::Id(p), 1)] if cx.func_params.contains(p)));
                let c = sets.entry(n.clone()).or_default();
                *c = (c.0 + 1, matches!(e, E::Asg("=", _, v) if param(v)));
            }
        }
    });
    let own = |n: &String| cx.func_params.contains(n);
    sets.iter().filter(|(n, c)| **c == (1, true) && !own(n) && !sets.keys().any(|p| own(p))).map(|x| x.0.clone()).collect()
}

/// A function that other forms of it can be checked against.
pub struct Checked(Prepared);

impl Checked {
    pub fn new(source: &[char], header: &[char], name: &str, asm: &str) -> Option<Checked> {
        let mut p = prepare(source, header, name, asm)?;
        if !trace(&mut p) {
            return None;
        }
        // runs that don't come to an end count too, as far as they go: a loop that waits for a key ends on few memories
        let place = |n: &str| placed(&p, n);
        let in_memory = |n: &str| p.arrays.contains(n);
        let on = tree_run::Setting { cx: &p.cx, params: &p.func.params, body: &p.original, addresses: &place, in_memory: &in_memory };
        let more: Vec<_> = (100..140).filter_map(|seed| Some((seed, tree_run::run(&on, seed, &p.shared, 2_000)?))).collect();
        p.traces.extend(more);
        Some(Checked(p))
    }

    /// Whether the form does what the function does on a few made-up memories.
    pub fn agrees(&self, form: &[char], header: &[char], asm: &str) -> bool {
        let Some(q) = prepare(form, header, &self.0.func.name, asm) else { return false };
        let new = Prepared { places: self.0.places.clone(), shared: self.0.shared.clone(), traces: self.0.traces.clone(), arrays: self.0.arrays.clone(), ..q };
        let body = new.original.clone();
        agrees(&new, &body, &Layout::default())
    }
}

/// How many made-up memories a child is tried on.
const SEEDS: u64 = 8;
/// How many steps the source may take on all of them.
const STEPS: usize = 300_000;

/// Whether the child does what the source does on a few made-up memories. False too when that can't be told.
fn agrees(p: &Prepared, body: &[S], layout: &Layout) -> bool {
    let mut vars = p.cx.vars.clone();
    let mut unit = p.cx.unit.clone();
    for (n, t) in &layout.typed {
        if !n.starts_with('&') {
            if let Some(v) = vars.get_mut(n) {
                *v = t.ty.clone();
            } else {
                unit.globals.insert(n.clone(), t.ty.clone());
            }
        }
    }
    for (n, t) in &layout.typed {
        if let Some(v) = n.strip_prefix('&').filter(|n| *n == t.name).and_then(|n| vars.get_mut(n)) {
            *v = t.ty.clone();
        }
    }
    for (n, t) in &layout.externs {
        unit.globals.insert(n.clone(), t.clone());
    }
    let new = Cx { unit, vars, func_params: p.cx.func_params.clone(), little: p.cx.little };
    let place = |n: &str| placed(p, n);
    let shared = &p.shared;
    let in_memory = |n: &str| p.arrays.contains(n);
    let new = tree_run::Setting { cx: &new, params: &p.func.params, body, addresses: &place, in_memory: &in_memory };
    let mut ended = 0;
    for (seed, a) in &p.traces {
        let most = if a.end.is_some() { a.steps * 3 / 2 + 200 } else { a.steps.min(10_000) };
        let b = tree_run::run(&new, *seed, shared, most);
        let Some(b) = b else { return false };
        if !tree_run::same(a, &b) {
            return false;
        }
        if a.end.is_some() {
            // the child has more steps to come to the same end
            if b.end.is_none() {
                return false;
            }
            ended += 1;
        }
    }
    ended > 0
}

/// The source with the function and the declarations of its symbols replaced.
fn write(source: &[char], p: &Prepared, body: &[S], layout: &Layout) -> Option<Text> {
    let s = |a: usize, b: usize| source[a..b].iter().collect::<String>();
    // the header's declaration stays, and so does what the other functions read
    if layout.externs.iter().any(|(n, t)| p.cx.unit.given.get(n).map_or(false, |g| g != t)) {
        return None;
    }
    let ours = |at: usize| (p.func.start..p.func.end).contains(&at) || p.cx.unit.tops.iter().any(|t| t.is_extern && (t.start..t.end).contains(&at));
    if lex(source)?.iter().any(|(t, at, _)| matches!(t, T::Id(w) if layout.merged.contains(w)) && !ours(*at)) {
        return None;
    }
    let mut used = Names::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            used.insert(n.clone());
        }
    });
    let mut decl = String::new();
    for (_, t) in &layout.records {
        decl.push_str(t);
        decl.push('\n');
    }
    for (n, t) in &layout.externs {
        decl.push_str(&format!("extern {};\n", t.declare(n)));
    }
    let mut out = String::new();
    let mut at = 0;
    let mut placed = decl.is_empty();
    // a record of a type the source declares only further down goes right above the function
    let words = |text: &str| lex(&cs(text)).unwrap_or_default().into_iter().filter_map(|(t, _, _)| if let T::Id(w) = t { Some(w) } else { None }).collect::<Vec<_>>();
    let needed: BTreeSet<String> = words(&decl).into_iter().collect();
    let above = {
        let (mut depth, mut from, mut name, mut found) = (0i32, None, String::new(), 0);
        for (t, at, _) in lex(source)?.into_iter().take_while(|t| t.1 < p.func.start) {
            match t {
                T::Id(w) if w == "typedef" && depth == 0 => from = Some(at),
                T::Id(w) => name = w,
                T::P("{") => depth += 1,
                T::P("}") => depth -= 1,
                T::P(";") if depth == 0 => {
                    if from.take().is_some() && needed.contains(&name) {
                        found = at;
                    }
                }
                _ => {}
            }
        }
        found
    };
    for t in &p.cx.unit.tops {
        if !t.is_extern || t.start < at || !t.vars.iter().any(|v| layout.merged.contains(&v.name)) {
            continue;
        }
        out.push_str(&s(at, t.start));
        let mut one = vec![];
        if !placed && t.start >= above {
            one.push(decl.trim_end().to_string());
            placed = true;
        }
        for v in t.vars.iter().filter(|v| !layout.merged.contains(&v.name)) {
            one.push(format!("extern {};", v.ty.declare(&v.name)));
        }
        out.push_str(&one.join("\n"));
        at = t.end;
        if one.is_empty() && source.get(at) == Some(&'\n') {
            at += 1;
        }
    }
    out.push_str(&s(at, p.func.start));
    if !placed {
        out.push_str(&decl);
        out.push('\n');
    }
    for t in &p.cx.unit.local {
        out.push_str(t);
        out.push('\n');
    }
    let from = out.len();
    // a counter that became a halfword, or a signed one
    let cut = |v: &Var| match p.cx.vars.get(&v.name) {
        Some(t) if (*t == Ty::of("s16") || *t == Ty::of("u8")) && p.cx.unit.plain(&v.ty) != *t => t.clone(),
        Some(t) if *t == Ty::of("s32") && v.ty == Ty::of("u32") => t.clone(),
        Some(t) if ["s16", "u16"].iter().any(|h| p.cx.unit.plain(&v.ty) == Ty::of(h)) => t.clone(),
        _ => v.ty.clone(),
    };
    let typed = |v: &Var| layout.typed.get(&v.name).or_else(|| layout.typed.get(&format!("&{}", v.name)).filter(|t| t.name == v.name)).map_or_else(|| cut(v), |t| t.ty.clone());
    let f = &p.func;
    let params = f.params.iter().map(|v| typed(v).declare(&v.name)).collect::<Vec<_>>().join(", ");
    let params = if params.is_empty() && f.void_params { "void".to_string() } else { params };
    let head = if f.storage.is_empty() { String::new() } else { format!("{} ", f.storage) };
    out.push_str(&format!("{head}{}({params}) {{\n", f.ret.declare(&f.name)));
    let mut any = false;
    let declared: BTreeSet<String> = f.params.iter().map(|v| v.name.clone()).collect();
    let mut names = BTreeSet::new();
    let S::Decl(decls) = &f.body[0] else { return None };
    for v in decls {
        names.insert(v.name.clone());
        if used.contains(&v.name) || !v.ty.dims.is_empty() || v.storage == "static" || v.init.is_some() {
            let v = Var { ty: typed(v), ..v.clone() };
            print(&[S::Decl(vec![v])], 1, &mut out);
            any = true;
        }
    }
    for (n, t) in &p.cx.vars {
        if used.contains(n) && !names.contains(n) && !declared.contains(n) {
            out.push_str(&format!("    {};\n", t.declare(n)));
            any = true;
        }
    }
    if any {
        out.push('\n');
    }
    print(&field_spelling(source, &p.func, body), 1, &mut out);
    out.push('}');
    // a record without a tag that a local or a cast names now
    let text = out.split_off(from);
    for (n, t) in &p.cx.unit.unnamed {
        if text.contains(&format!("{n} ")) {
            out.push_str(t);
            out.push('\n');
        }
    }
    out.push_str(&text);
    out.push_str(&s(f.end, source.len()));
    // a read or a store the source asks for by name stays one
    // (a float is no device register: `*(volatile f64 *)` there is what an earlier search left to hold a load in place)
    let source: String = source.iter().collect();
    let asked = source.matches("volatile").count() - source.matches("(volatile f32 *)").count() - source.matches("(volatile f64 *)").count();
    // (nor is a local nothing reads: `volatile f64 pad;` only fills the frame)
    let unread = decls.iter().filter(|v| !used.contains(&v.name) && v.init.is_none() && v.ty.declare(&v.name).contains("volatile")).count();
    if out.matches("volatile").count() + unread < asked {
        return None;
    }
    Some(cs(&out))
}

/// `*(T *) (table + index * stride + K)`: a member of one row, or the row's address set apart.
fn product_row(e: &E, cx: &Cx) -> bool {
    let (E::Un("*", a) | E::Asg("=", _, a)) = e else { return false };
    let l = cx.lin(a);
    // (or a global that holds the table's address)
    let table = |e: &E| matches!(e, E::Un("&", _)) || matches!(e, E::Id(n) if !cx.is_local(n) && cx.name_type(n).map_or(false, |t| t.ptr == 1));
    l.t.iter().any(|a| a.1 == 1 && table(&a.0)) && l.t.iter().any(|a| a.1 > 4)
}

/// Only the loops inside loops, each on its own: `offset = i * 0x1E0` and the other steps of an inner nest are products of
/// its counters again, and everything around it stays as it is written, jumps between arms included.
fn inner_nests(p: &mut Prepared) -> Option<Vec<S>> {
    fn nest(s: &S) -> bool {
        let inside = |b: &[S]| {
            let mut n = false;
            each(b, &mut |s| n |= matches!(s, S::Loop(_)));
            n
        };
        matches!(s, S::Loop(b) if inside(b))
    }
    fn go(b: &mut Vec<S>, within: bool, whole: &BTreeMap<String, usize>, p: &mut Prepared) -> bool {
        let mut any = false;
        let mut at = structure(b.clone());
        if within && at.iter().any(nest) && !breaks(&at) && !has_continue(&at) {
            let mut own: BTreeMap<String, usize> = BTreeMap::new();
            each_expr(&at, &mut |e| if let E::Id(n) = e { *own.entry(n.clone()).or_default() += 1 });
            let mut jumps = 0;
            each(&at, &mut |s| jumps += matches!(s, S::Goto(_) | S::Label(_)) as usize);
            if jumps > 0 {
                return false;
            }
            let outside = whole.iter().filter(|(n, k)| own.get(*n) != Some(*k)).map(|x| x.0.clone());
            let keep: Names = p.keep.iter().cloned().chain(outside).collect();
            let (was, kept) = (std::mem::replace(&mut p.body, std::mem::take(&mut at)), std::mem::replace(&mut p.keep, keep));
            let mut made = loops(p, false, false, false, false).0;
            let old = std::mem::replace(&mut p.body, was);
            // `at = row * 64 + col + x;` with an `x` from outside, which the nest only reads
            let own = std::mem::replace(&mut p.keep, kept);
            let (cx, keep) = (&p.cx, &p.keep);
            carry(&mut made, &|x, e| (!own.contains(x) && carried(cx, x, e, keep)).then(|| as_type(cx, x, e)));
            drop_dead(&mut made, &cx.vars, &own);
            let same = made == old;
            *b = made;
            return !same;
        }
        for s in b.iter_mut() {
            let within = within || matches!(s, S::Loop(_));
            for b in bodies_mut(s) {
                any |= go(b, within, whole, p);
            }
        }
        any
    }
    // the arms as they jump, or, where a loop around the nest is itself made of jumps, in blocks
    for mut body in [p.body.clone(), structure(p.body.clone())] {
        let mut whole: BTreeMap<String, usize> = BTreeMap::new();
        each_expr(&body, &mut |e| if let E::Id(n) = e { *whole.entry(n.clone()).or_default() += 1 });
        if go(&mut body, false, &whole, p) {
            return Some(write_loops(body, &p.cx, None));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let (plain, numbers) = plain_source(source);
    let source = &plain[..];
    let Some(mut p) = prepare(source, header, &name, &asm) else { return out };
    let mut other = false;
    each_expr(&p.body, &mut |e| if let E::Asg("=", a, v) = e {
        other |= matches!(&**a, E::Id(n) if numbers.contains(n)) && p.cx.ty(v).map_or(true, |t| t.is_float() || t.ptr > 0);
    });
    if other {
        return out;
    }
    default_at_label(&mut p.body);
    let mut nested = 0;
    each(&structure(p.body.clone()), &mut |s| nested += matches!(s, S::Loop(_)) as usize);
    // the work grows with both: a big function gets the likeliest forms only, a huge one none
    let work = nested.max(1) * size(&p.body);
    let forms = if work > 8_000 { 11 } else { 18 };
    let ways = if work > 8_000 { 2 } else { 6 };
    // no loop to write: only rows named by a product (`*(T *) ((s8 *) &table + i * 0xC8 + K)`) make the reading worth it
    let rows = nested == 0 && {
        let any = |b: &[S]| {
            let mut n = 0;
            each_expr(b, &mut |e| n += product_row(e, &p.cx) as usize);
            n > 0
        };
        // (or the product is in a local, `at = frame * 0x70;`)
        any(&p.body) || {
            let mut whole = structure(p.body.clone());
            byte_offsets(&mut whole, &p.cx, &p.keep) && any(&whole)
        }
    };
    if nested == 0 && !rows || work > 40_000 || p.cx.vars.len() > 1_000 || !trace(&mut p) {
        return out;
    }
    // labels left in the arms of an `if`: the tails the compiler shared, written in each arm
    let left = |b: &[S]| {
        let mut n = 0;
        each(b, &mut |s| n += matches!(s, S::Label(_)) as usize);
        n
    };
    let mut shape = structure(p.body.clone());
    let latched = latches(&mut shape, &p.cx, &p.keep);
    let mut on = shape.clone();
    if left(&shape) > 0 && one_way_on(&mut on) {
        on = structure(on);
        if left(&on) < left(&shape) {
            p.body = on;
        }
    }
    if latched && left(&shape) <= left(&structure(p.body.clone())) {
        p.body = shape;
    }
    let mut searched = structure(p.body.clone());
    if search_loops(&mut searched, &p.cx, &p.keep) {
        p.body = searched;
    }
    let shape = structure(p.body.clone());
    let tails = left(&shape) > 0 && left(&structure_tails(p.body.clone())) < left(&shape);
    let body = loops(&mut p, false, false, false, tails);
    let walked = loops(&mut p, true, true, false, tails);
    let held = loops(&mut p, false, true, false, tails);
    // without a pointer that walks the third is the second
    let elements = if walked.0 == held.0 { walked.clone() } else { loops(&mut p, true, true, true, tails) };
    let split = p.body.clone();
    let mut whole = structure(split.clone());
    let joined = one_cursor(&mut whole, &p.cx, &p.keep).then(|| {
        p.body = whole;
        let made = loops(&mut p, false, false, false, tails);
        p.body = split;
        made
    });
    let mut whole = body.0.clone();
    let offsets = byte_offsets(&mut whole, &p.cx, &p.keep).then_some((whole, body.1.clone()));
    let mut any = false;
    each(&body.0, &mut |s| any |= matches!(s, S::Loop(_)));
    let open = jumps_back(&asm);
    if !any && !rows {
        return out;
    }
    let with = |inlined, cursors| Options { shared: true, inlined, flat: false, ordered: false, open: false, cursors, held: false, elements: false, switches: false, reread: false, whole: false, param_copies: false, joined: false, returns: false, stored: false, table: false, rows: false, copies: false, header: false, lists: false, formulas: false };
    // the ways out and the stored pointers go together with a switch or with each other: few functions have any
    let early = [(true, true, true), (false, true, true), (true, true, false), (true, false, true), (false, true, false), (false, false, true)];
    for (switches, returns, stored) in early.into_iter().take(ways) {
        let o = Options { switches, returns, stored, flat: stored, ..with(true, false) };
        p.held = body.1.clone();
        if let Some((t, _, layout)) = child(source, &mut p, &body.0, o) {
            if !layout.typed.is_empty() && !out.iter().any(|x| x.1 == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    let mut counted = body.0.clone();
    if counted_rows(&mut counted, &p.cx) {
        p.held = body.1.clone();
        if let Some((t, _, layout)) = child(source, &mut p, &counted, with(true, false)) {
            if !layout.typed.is_empty() && !out.iter().any(|x| x.1 == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    // a cursor no loop could count, for it steps in one arm, and the lists
    let mut stepped = body.0.clone();
    let (keep, mut taken) = (p.keep.clone(), p.taken.clone());
    let vars = p.cx.vars.clone();
    let own = own_index(&mut stepped, &mut p.cx, &keep, &mut taken);
    let flat = |inlined| Options { flat: true, ..with(inlined, false) };
    for o in [Options { lists: true, ..flat(true) }, Options { lists: true, ..flat(false) }, Options { lists: true, shared: false, ..flat(true) }, flat(true), flat(false)] {
        if !own && !o.lists {
            continue;
        }
        p.held = body.1.clone();
        if let Some((t, _, layout)) = child(source, &mut p, &stepped, o) {
            if !layout.typed.is_empty() && !out.iter().any(|x| x.1 == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    p.cx.vars = vars;
    if steps_apart(&asm) {
        for o in [Options { table: true, ..with(true, false) }, Options { table: true, ..with(false, false) }] {
            p.held = body.1.clone();
            if let Some((t, _, _)) = child(source, &mut p, &body.0, o) {
                if !out.iter().any(|x| x.1 == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    let most = out.len() + 9;
    for o in [
        Options { joined: true, reread: true, ..with(true, false) },
        Options { joined: true, ..with(true, false) },
        Options { switches: true, reread: true, ..with(true, false) },
        Options { switches: true, ..with(true, false) },
        Options { switches: true, ..with(false, false) },
        Options { reread: true, ..with(true, false) },
        with(true, false),
        Options { open: true, ..with(true, false) },
        Options { open: true, ..with(false, false) },
        Options { held: true, ..with(true, false) },
        Options { elements: true, ..with(true, true) },
        with(true, true),
        Options { ordered: true, ..with(true, false) },
        Options { flat: true, ..with(true, false) },
        Options { shared: false, ..with(true, false) },
        with(false, true),
        with(false, false),
        Options { shared: false, ..with(false, false) },
        Options { flat: true, ..with(false, false) },
    ]
    .into_iter()
    .take(forms)
    {
        if o.open && !open || o.joined && joined.is_none() || o.elements && elements.0 == walked.0 || o.cursors && walked.0 == body.0 || o.held && held.0 == body.0 || out.len() >= most {
            continue;
        }
        let (body, own) = if o.joined { joined.as_ref().unwrap() } else if o.elements { &elements } else if o.cursors { &walked } else if o.held { &held } else { &body };
        p.held = own.clone();
        if let Some((t, _, layout)) = child(source, &mut p, body, o) {
            if layout.typed.is_empty() {
                continue;
            }
            if !out.iter().any(|x| x.1 == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    // the step in the header, second in line: most games' loops are over subscripts
    if walked.0 != body.0 {
        p.held = walked.1.clone();
        for (formulas, flat) in [(true, true), (true, false), (false, false)] {
            if let Some((t, _, layout)) = child(source, &mut p, &walked.0, Options { header: true, formulas, flat, ..with(true, true) }) {
                if !layout.typed.is_empty() && !out.iter().any(|x| x.1 == t) {
                    out.insert(out.len().min(1), (cs(FAMILY), t));
                }
            }
        }
    }
    // (each makes nothing where no loop inside another reads its row, or no pointer was copied for a loop)
    if forms > 11 {
        let row = |o: Options| Options { rows: true, ..o };
        let copy = |o: Options| Options { copies: true, ..o };
        for o in [row(flat(false)), row(with(true, false)), copy(with(true, false)), copy(with(false, false))] {
            if o.rows && nested < 2 {
                continue;
            }
            p.held = body.1.clone();
            if let Some((t, ..)) = child(source, &mut p, &body.0, o) {
                if !out.iter().any(|x| x.1 == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    let read = offsets.as_ref().and_then(|(made, own)| {
        let mut made = made.clone();
        reads_in_place(&mut made, &p.cx, &p.keep).then(|| (made, own.clone()))
    });
    for (made, own) in read.iter().chain(&offsets) {
        for o in [with(false, false), with(true, false), Options { flat: true, ..with(false, false) }] {
            p.held = own.clone();
            if let Some((t, _, layout)) = child(source, &mut p, made, o) {
                if !layout.typed.is_empty() && !out.iter().any(|x| x.1 == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    let mut counted = structure(p.body.clone());
    if on_the_count(&mut counted, &p.cx, &p.keep) {
        let (made, layout) = (write_loops(counted, &p.cx, None), Layout::default());
        if let Some(t) = write(source, &p, &made, &layout).filter(|_| agrees(&p, &made, &layout)) {
            if !out.iter().any(|x| x.1 == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    if nested > 1 {
        if let Some(made) = inner_nests(&mut p) {
            let layout = Layout::default();
            if let Some(t) = write(source, &p, &made, &layout).filter(|_| agrees(&p, &made, &layout)) {
                if !out.iter().any(|x| x.1 == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    out
}

/// The forms `options` ask for, of a function with or without a loop: for `typed_draft`, whose drafts often have none.
pub fn forms(source: &[char], name: &str, header: &[char], asm: &str, options: &[Options]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let Some(mut p) = prepare(source, header, name, asm) else { return out };
    let mut nested = 0;
    each(&structure(p.body.clone()), &mut |s| nested += matches!(s, S::Loop(_)) as usize);
    if (nested + 1) * size(&p.body) > 8_000 || p.cx.vars.len() > 400 || !trace(&mut p) {
        return out;
    }
    let mut made: BTreeMap<(bool, bool, bool, bool), (Vec<S>, Names)> = BTreeMap::new();
    // a pointer to registers is one the source has
    p.keep.extend(p.cx.vars.iter().filter(|(_, t)| t.ptr > 0 && t.quals.contains("volatile")).map(|x| x.0.clone()));
    let keep = p.keep.clone();
    for o in options {
        let key = (o.cursors, o.held || o.cursors, o.elements, o.param_copies);
        p.keep = keep.clone();
        if o.param_copies {
            p.keep.extend(copies_of_params(&p.body, &p.cx));
        }
        if !made.contains_key(&key) {
            let body = loops(&mut p, key.0, key.1, key.2, false);
            made.insert(key, body);
        }
        let (body, own) = made[&key].clone();
        p.held = own;
        if let Some((t, ..)) = child(source, &mut p, &body, *o) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_record_loops.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(source: &str, asm: &str) -> String {
        let source: Vec<char> = source.chars().collect();
        forms(&source, "func_1", &[], asm, &[Options::default()]).iter().map(|t| t.iter().collect::<String>()).collect()
    }

    /// The linear form cannot take a cast of a float to a pointer apart, so `(s32 *) a` is its own base. Writing it
    /// inside its record asked for it as an address again, without end: a stack overflow, which ends the process.
    #[test]
    fn a_float_used_as_a_pointer_does_not_recurse() {
        for (params, read) in [("f32 a", "*(s32 *) a"), ("f32 a", "*(s32 *) ((s8 *) a + 8)"), ("f32 a, s32 *q", "*(s32 *) ((s32 *) q + a)"), ("f32 a", "*(s32 *) &*(s32 *) a")] {
            made(&format!("f32 func_1({params}) {{\n    if ({read} < 0) {{\n        return -a;\n    }}\n    return a;\n}}\n"), "");
        }
    }

    #[test]
    fn a_word_read_at_an_unknown_shift_stays_a_word() {
        let source = "typedef s32 M2C_UNK;\nextern M2C_UNK D_80010000;\nextern s32 D_80011000;\nvoid put(void *);\nvoid func_1(s32 n) {\n    void *p;\n    p = *((M2C_UNK *)((s8 *)&D_80010000 + (n >> 0xC)));\n    put(p);\n    put(*((M2C_UNK *)((s8 *)&D_80010000 + (D_80011000 * 0x10))));\n}\n";
        let out = made(source, "");
        assert!(!out.contains("*(u8 *)"), "{out}");
    }

    #[test]
    fn a_byte_offset_added_to_a_word_symbol_is_not_scaled_again() {
        let source = "extern s32 D_80010000;\nvoid put(s32);\nvoid func_1(void) {\n    s32 var_v0;\n    s32 var_s0;\n    s32 temp_v0;\n    var_s0 = 0;\n    var_v0 = 0 << 0x10;\n    do {\n        put(*(s32 *)((var_v0 >> 0xE) + &D_80010000));\n        temp_v0 = var_s0 + 1;\n        var_s0 = temp_v0;\n        var_v0 = var_s0 << 0x10;\n    } while (temp_v0 < 5);\n}\n";
        let asm = "sra $v0, $v0, 14\nlui $t0, %hi(D_80010000)\naddiu $t0, $t0, %lo(D_80010000)\naddu $v0, $v0, $t0\njal put\nlw $a0, 0x0($v0)\n";
        let out = made(source, asm);
        assert!(!out.contains("pad4[0xC]"), "{out}");
    }

    #[test]
    fn what_a_record_is_made_of() {
        let r = |n: &str, members: &str| (n.to_string(), format!("typedef struct {{\n{members}}} {n};\n"));
        let all = [r("Own", "    s32 unk0;\n"), r("Slot", "    Cell unk0[2];\n"), r("Cell", "    Dot *unk0;\n"), r("Dot", "    Own unk0;\n"), r("SlotOwn", "    s32 unk0;\n")];
        // through others too, and not by a part of a name
        assert_eq!(made_of(&all, 1).into_iter().collect::<Vec<_>>(), [0, 2, 3]);
        assert!(made_of(&all, 4).is_empty());
    }

    #[test]
    fn numbered_rows_are_counted_by_the_local_that_ends_as_their_number() {
        let source = "extern s32 D_80010000;\nextern s32 D_80011000;\nvoid put(void *, s32);\nvoid show(void *, s32);\nvoid func_1(s32 flag) {\n    s32 i;\n    s32 n;\n    void *p;\n    i = 0;\n    p = (u8 *) &D_80010000;\n    do {\n        *(s32 *) ((s8 *) p + 0) = 0;\n        *(s32 *) ((s8 *) p + 4) = 1;\n        i += 1;\n        p = (s8 *) p + 0x10;\n    } while (i < 8);\n    if (flag != 0) {\n        *(s32 *) ((s8 *) &D_80010000 + (0 * 0x10) + 8) = 5;\n        *(s32 *) ((s8 *) &D_80010000 + (1 * 0x10) + 4) = 6;\n        n = 2;\n        *(s32 *) ((s8 *) &D_80010000 + (1 * 0x10) + 8) = 7;\n    } else {\n        *(s32 *) ((s8 *) &D_80010000 + (0 * 0x10) + 8) = 8;\n        n = 2;\n        *(s32 *) ((s8 *) &D_80010000 + (1 * 0x10) + 8) = 9;\n        i = 0;\n        p = (u8 *) &D_80010000 + 0x20;\n        do {\n            *(s32 *) ((s8 *) p + 0) = 6;\n            *(s32 *) ((s8 *) p + 8) = i;\n            i += 1;\n            n += 1;\n            p = (s8 *) p + 0x10;\n        } while (i < 3);\n    }\n    show(&D_80010000, n);\n}\n";
        let out = run(source, "");
        let at = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let arm = "D_80010000[n].unk8 = 5; n++; D_80010000[n].unk4 = 6; D_80010000[n].unk8 = 7; n++; }";
        let walk = "D_80010000[n].unk8 = 9; n++; for (i = 0; i < 3; i++) { D_80010000[n].unk0 = 6; D_80010000[n].unk8 = i; n++; }";
        assert!(out.iter().any(|t| at(t).contains(arm) && at(t).contains(walk) && at(t).contains("n = 0; for (i = 0")), "{out:#?}");
        // a row written out of turn is not counted
        let turned = source.replace("(0 * 0x10) + 8) = 5", "(1 * 0x10) + 0) = 5").replace("(1 * 0x10) + 4) = 6", "(0 * 0x10) + 4) = 6");
        assert!(run(&turned, "").iter().all(|t| !t.contains("n++")));
    }

    #[test]
    fn rows_past_a_member_of_their_own_are_an_array_in_one_record() {
        let source = "extern s32 gHits;\ns32 func_1(void) {\n    s32 i;\n    s32 sum;\n    s32 *a;\n\n    sum = 0;\n    if (*(s16 *) ((s8 *) &gHits + 0x16) != 0) {\n        a = &gHits;\n        i = 0;\n        do {\n            sum += *(s32 *) ((s8 *) a + 0x1C) * *(s16 *) ((s8 *) a + 0x24);\n            a += 3;\n            i += 1;\n        } while (i < 5);\n    }\n    return sum;\n}\n";
        let out = run(source, "");
        assert!(out.iter().any(|t| t.contains("Rec_gHits_1C unk1C[5];") && t.contains("s16 unk16;") && t.contains("sum += gHits.unk1C[i].unk0 * gHits.unk1C[i].unk8;")), "{out:#?}");
        // a member every row has is read from row 0
        let row = source.replace("0x16", "0x10");
        assert!(run(&row, "").iter().any(|t| t.contains("extern Rec_gHits gHits[];")));
    }

    #[test]
    fn a_row_named_by_a_parameter_needs_no_loop() {
        let source = "extern s32 D_80010000;\nvoid func_1(s32 arg0) {\n    void *t;\n    t = (void *) ((s32) (arg0 * 0x18) + (s32) &D_80010000);\n    if (*(f64 *) ((s8 *) t + 8) < 1.0) {\n        *(s32 *) ((s8 *) t + 0x10) = 3;\n    }\n}\n";
        let out = run(source, "");
        assert!(out.iter().any(|t| t.contains("if (D_80010000[arg0].unk8 < 1.0) {\n        D_80010000[arg0].unk10 = 3;") && t.contains("f64 unk8;")), "{out:#?}");
        // without a row there is nothing to type
        assert!(run(&source.replace("(s32) (arg0 * 0x18) + ", ""), "").is_empty());
    }

    fn run(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("func_1"), &cs(header), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    fn aimed(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    /// Three symbols of one record and a walking pointer.
    #[test]
    fn a_row_passed_on_and_a_doubled_counter_are_the_records() {
        // `twice` is always `n * 2`, the member at 0x1C is only passed on, and the float is cut to an integer once
        let source = "\
s32 func_1(s32 arg0, u32 arg1, f32 arg2) {
    s32 start;
    s32 n;
    s32 twice;
    s32 at;
    u32 done;
    void *row;

    start = (u32) arg2;
    n = start;
    done = 0;
    twice = n * 2;
    do {
        at = (twice + n) * 0x10;
        row = arg0 + at;
        if (*(s32 *) ((s8 *) row + 8) & 1) {
            *(s32 *) ((s8 *) row + 8) = 4;
            func_80010100(arg0 + at + 0x1C);
            func_80010200(arg0 + (n * 0x14 + 0x3C8));
            done += 1;
            *(f32 *) ((s8 *) row + 0x34) = 2.0f;
            *(s32 *) ((s8 *) (arg0 + n * 0x14) + 0x3D4) = 0;
        }
        n += 1;
        n &= -((u32) n < 0x14U);
        twice = n * 2;
    } while ((n != start) & (done < arg1));
    return done;
}
";
        let forms = run(source, "s32 func_80010100(s32);\ns32 func_80010200(s32);\n");
        let good = |f: &String| f.contains("(s32) &arg0->unk8[n].unk14") && f.contains("(s32) &arg0->unk3C8[n]") && f.contains("n = start;") && !f.contains("twice");
        assert!(forms.iter().any(good), "{}", forms.join("\n---\n"));
    }

    #[test]
    fn a_goto_loop_over_fields_becomes_one_over_records() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
extern u8 D_80200006[];
extern s32 D_80200100;
void func_1(void) {
    s32 var_v0;
    u8 *var_v1;

    var_v0 = 0;
    var_v1 = D_80200000;
loop_1:
    *(s32 *)var_v1 = 0;
    *(s16 *)(D_80200004 + var_v0 * 8) = -1;
    *(u8 *)(D_80200006 + var_v0 * 8) = 3;
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    D_80200100 = 1;
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"for (var_v0 = 0; var_v0 < 0x10; var_v0++) {
        D_80200000[var_v0].unk0 = 0;
        D_80200000[var_v0].unk4 = -1;
        D_80200000[var_v0].unk6 = 3;
    }"#), "{}", made[0]);
        assert!(made[0].contains(r#"extern Rec_D_80200000 D_80200000[];"#), "{}", made[0]);
    }

    /// Two tests that jump to one store, and one that jumps over it.
    #[test]
    fn jumps_to_one_store_are_one_condition() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_2(s32);
void func_1(s32 arg0) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
loop_1:
    if (*(s32 *)(D_80200000 + var_v1) == arg0) {
        goto block_5;
    }
    if (*(s16 *)(D_80200004 + var_v1) == 7) {
        goto block_5;
    }
    goto block_6;
block_5:
    *(s16 *)(D_80200004 + var_v1) = 0;
block_6:
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
}
"#, "");
        assert!(!made.is_empty() && made.len() <= 8);
        assert!(made.iter().any(|t| t.contains("D_80200000[var_v0].unk0 == arg0 || D_80200000[var_v0].unk4 == 7")), "{made:?}");
        assert!(made.iter().all(|t| !t.contains("goto")), "{made:?}");
    }

    /// The compiler's own compare tree over one member.
    #[test]
    fn a_compare_tree_is_a_switch() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_v0;
    s32 var_v1;
    s32 temp_a0;

    var_v0 = 0;
    var_v1 = 0;
    do {
        temp_a0 = *(s32 *)(D_80200000 + var_v1);
        if (temp_a0 == 4) {
            *(s32 *)(D_80200004 + var_v1) = 40;
        } else if (temp_a0 < 5) {
            if (temp_a0 == 3) {
                *(s32 *)(D_80200004 + var_v1) = 30;
            }
        } else if (temp_a0 == 5) {
            *(s32 *)(D_80200004 + var_v1) = 50;
        }
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < 0x10);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("switch (") && t.contains("case 3:") && t.contains("case 5:")), "{made:?}");
    }

    /// `-= 1` in memory, tested by the statement after it: one address for the read and the store.
    #[test]
    fn a_member_is_counted_down_in_place() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
extern s32 D_80200100;
void func_1(void) {
    s32 var_v0;
    s32 var_v1;
    s32 temp_v0;

    var_v0 = 0;
    var_v1 = 0;
    do {
        temp_v0 = *(s32 *)(D_80200000 + var_v1);
        if (temp_v0 != 0) {
            *(s32 *)(D_80200000 + var_v1) = temp_v0 - 1;
        } else {
            *(s32 *)(D_80200004 + var_v1) = 1;
        }
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < 0x10);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("if (D_80200000[var_v0].unk0 != 0) {\n            D_80200000[var_v0].unk0--;")), "{made:?}");
        assert!(made.iter().any(|t| t.contains("temp_v0 - 1")), "{made:?}");
    }

    /// A float global nothing writes, loaded above a loop that makes calls: `const` lets GCC take it out itself.
    #[test]
    fn a_float_read_above_the_loop_is_a_constant() {
        let source = |more: &str| format!(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
extern f32 D_80200100;
void func_2(f32, s32);
void func_1(void) {{
    s32 var_v0;
    s32 var_v1;
    f32 temp_fs0;

    var_v0 = 0;
    var_v1 = 0;
    temp_fs0 = D_80200100;
    do {{
        func_2(temp_fs0, *(s32 *)(D_80200000 + var_v1));
        *(s32 *)(D_80200004 + var_v1) = 1;{more}
        var_v0 += 1;
        var_v1 += 8;
    }} while (var_v0 < 0x10);
}}
"#);
        let made = run(&source(""), "");
        assert!(made.iter().any(|t| t.contains("extern const f32 D_80200100;") && t.contains("func_2(D_80200100, D_80200000[var_v0].unk0)")), "{made:?}");
        let made = run(&source("\n        D_80200100 = 2.0f;"), "");
        assert!(made.iter().all(|t| !t.contains("const f32")), "{made:?}");
    }

    /// `(i << 16) >> 13` indexes by a halfword counter.
    #[test]
    fn a_counter_read_as_a_halfword_is_one() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_v0;
    s32 temp_v1;

    var_v0 = 0;
    do {
        temp_v1 = (s32) (var_v0 << 0x10) >> 0xD;
        *(s32 *)(D_80200000 + temp_v1) = 0;
        *(s16 *)(D_80200004 + temp_v1) = -1;
        var_v0 += 1;
    } while ((s16) var_v0 < 0x10);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("s16 var_v0;") && t.contains("D_80200000[var_v0].unk4 = -1;")), "{made:?}");
    }

    /// A type of the source that a member has, declared below the symbols.
    #[test]
    fn records_come_after_the_types_they_use() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200010[];
typedef struct { s32 w[4]; } four_words;
void func_1(void) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
    do {
        *(four_words *)(D_80200000 + var_v1) = *(four_words *)(D_80200010 + var_v1);
        var_v0 += 1;
        var_v1 += 0x20;
    } while (var_v0 < 0x10);
}
"#, "");
        assert!(!made.is_empty());
        for t in &made {
            let (Some(a), Some(b)) = (t.find("} four_words;"), t.find("    four_words unk0;")) else { panic!("{t}") };
            assert!(a < b, "{t}");
        }
    }

    /// m2c counts from a symbol it has no type for in bytes (`&D_80200000 + 2 + 0xA`), gives every read of it a word, and
    /// keeps a `void *` and an offset the compiler spilled beside the counter.
    #[test]
    fn untyped_symbols_count_in_bytes() {
        let made = run(r#"typedef s32 M2C_UNK;
extern M2C_UNK gTable;
extern M2C_UNK D_80200014;
extern M2C_UNK gLinks;
u8 *func_2(u8 *, u8 *);
void func_3(void *);
void func_1(void) {
    u8 sp10;
    void *sp24;
    s32 sp2C;
    s32 var_s0;
    s32 var_s1;
    u8 *var_s6;

    var_s0 = 0;
    var_s1 = 0;
    var_s6 = &gTable + 2;
    sp24 = &gTable + 2 + 0xA;
    sp2C = 0;
    do {
        func_2(var_s6, &sp10);
        *(&gTable + 1 + var_s1) = *(&gTable + 1 + var_s1) | 1;
        *(&D_80200014 + var_s1) = 0;
        *(s32 *) sp24 = 5;
        *(&gLinks + sp2C) = 0;
        var_s0 += 1;
        var_s1 += 0x20;
        var_s6 += 0x20;
        sp24 += 0x20;
        sp2C += 0x30;
    } while (var_s0 < 4);
}
"#, "");
        assert!(!made.is_empty());
        assert!(made[0].contains("gTable[var_s0].unk1 |= 1;"), "{}", made[0]);
        assert!(made[0].contains("func_2((u8 *) &gTable[var_s0].unk2, &sp10)") || made[0].contains("gTable[var_s0].unk2"), "{}", made[0]);
        assert!(made[0].contains("gTable[var_s0].unkC = 5;"), "{}", made[0]);
        assert!(made[0].contains("gLinks[var_s0].unk0 = 0;"), "{}", made[0]);
        assert!(!made[0].contains("sp24") && !made[0].contains("sp2C"), "{}", made[0]);
    }

    #[test]
    fn a_counter_tested_signed_is_signed() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_2(u32);
void func_1(void) {
    u32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
    do {
        func_2(var_v0);
        *(s32 *)(D_80200000 + var_v1) = 0;
        *(s16 *)(D_80200004 + var_v1) = 1;
        var_v0 += 1;
        var_v1 += 8;
    } while ((s32) var_v0 < 0x10);
}
"#, "");
        assert!(!made.is_empty() && made[0].contains("    s32 var_v0;"), "{made:?}");
    }

    #[test]
    fn a_renamed_symbol_is_the_one_counted_from_by_the_same_distance() {
        let s = |t: &str| cs(t);
        let source = r#"typedef s32 M2C_UNK;
extern M2C_UNK gTable;
extern M2C_UNK D_80200014;
void func_2(u8 *);
void func_1(void) {
    s32 var_s0;
    s32 var_s1;
    u8 *var_s6;

    var_s0 = 0;
    var_s1 = 0;
    var_s6 = &gTable + 2;
    do {
        func_2(var_s6);
        *(&D_80200014 + var_s1) = 0;
        var_s0 += 1;
        var_s1 += 0x20;
        var_s6 += 0x20;
    } while (var_s0 < 4);
}
"#;
        let made: Vec<String> = variants(&s(source), &s("func_1"), &s(""), &s("addiu $s6, $s6, %lo(D_80200000 + 0x2)\n")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert!(!made.is_empty() && made[0].contains("gTable[var_s0].unk14 = 0;"), "{made:?}");
    }

    /// A file read front to back: m2c splits the cursor at each step, writes a halfword counter's step through a second
    /// local, and the first bytes of each row are copied as one. The counts come from memory.
    #[test]
    fn a_file_is_read_with_one_cursor() {
        let made: Vec<String> = variants(&cs(r#"typedef struct { unsigned char b[8]; } bytes8;
extern u8 gCount;
extern void *gFile;
extern char D_80200000[];
extern char D_80200004[];
extern char D_80200100[];
void func_1(void) {
    s16 temp_v0;
    s16 temp_v0_2;
    s16 var_a2;
    s16 var_a3;
    s32 temp_a1;
    s32 var_v1;
    u16 temp_v1;
    void *temp_t1;
    void *var_t1;

    var_t1 = gFile;
    if (gCount != 0) {
        var_a2 = 0;
        var_v1 = 0 << 0x10;
        do {
            temp_a1 = (s16) var_a2 * 8;
            *(bytes8 *)(temp_a1 + D_80200000) = *(bytes8 *) var_t1;
            temp_t1 = (u8 *) var_t1 + 8;
            *(s32 *)(((s16) var_a2 * 2) + D_80200100) = *(D_80200000 + temp_a1);
            temp_v1 = *(D_80200000 + temp_a1);
            *(s32 *)(D_80200004 + temp_a1) = (s32) temp_t1;
            var_t1 = (u8 *) temp_t1 + temp_v1 * 6;
            var_a3 = 0;
            if ((s32) temp_v1 > 0) {
                do {
                    temp_v0_2 = var_a3 + 1;
                    var_a3 = temp_v0_2;
                } while (temp_v0_2 < (s32) temp_v1);
            }
            temp_v0 = var_a2 + 1;
            var_a2 = temp_v0;
            var_v1 = var_a2 << 0x10;
        } while (temp_v0 < (s32) gCount);
    }
}
"#), &cs("func_1"), &cs(""), &cs("lhu $a0, %lo(D_80200000)($a0)\n")).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert!(!made.is_empty());
        let one = &made[0];
        assert!(one.contains("for (var_a2 = 0; var_a2 < (s32) gCount; var_a2++) {"), "{one}");
        assert!(one.contains("D_80200100[var_a2] = D_80200000[var_a2].unk0;"), "{one}");
        assert!(one.contains("D_80200000[var_a2].unk4 = (s32) var_t1;"), "{one}");
        assert!(one.contains("D_80200000[var_a2].unk0 * 6") && !one.contains("temp_v1") && !one.contains("temp_t1"), "{one}");
        assert!(made.iter().any(|t| t.contains("temp_v1 * 6")), "{made:?}");
    }

    /// `0 < n` and `n != 0` are one test only where n can't be negative.
    #[test]
    fn a_signed_count_keeps_its_guard() {
        let source = |ty: &str| format!(r#"extern {ty} gCount;
extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {{
    s32 var_v0;
    s32 var_v1;

    if (gCount != 0) {{
        var_v0 = 0;
        var_v1 = 0;
        do {{
            *(s32 *)(D_80200000 + var_v1) = 0;
            *(s16 *)(D_80200004 + var_v1) = 1;
            var_v0 += 1;
            var_v1 += 8;
        }} while (var_v0 < gCount);
    }}
}}
"#);
        assert!(run(&source("u16"), "").iter().any(|t| !t.contains("if (")));
        let made = run(&source("s16"), "");
        assert!(!made.is_empty() && made.iter().all(|t| t.contains("if (")), "{made:?}");
    }

    /// The target steps through a second register and cuts that one: the counter is a halfword.
    #[test]
    fn a_counter_stepped_through_a_copy_is_cut() {
        assert!(!counts_in_words("    addiu $v0, $a2, 1\n    addu $a2, $v0, $zero\n    sll $v0, $v0, 16\n"));
        assert!(counts_in_words("    addiu $v0, $a2, 1\n    sll $v0, $v0, 0x10\n    addiu $a1, $a1, 1\n"));
    }

    /// The next value of a halfword counter in every arm, the counter's shift kept beside it for the top of the loop, and
    /// one untyped local that holds two arrays of floats read as words.
    #[test]
    fn a_step_in_every_arm_is_one() {
        let source = r#"typedef struct { s16 a; s16 b; f32 c[3]; f32 *last; } Zone;
extern s16 gCount;
extern u8 gZones[];
void func_1(f32 arg0) {
    M2C_UNK sp10;
    s16 var_a0;
    s16 temp_v0;
    s32 temp_v1;
    s32 var_v1;
    u16 var_a2;
    u16 var_v0;
    void *temp_a1;
    void *temp_s0;

    var_a2 = 0;
    if (gCount > 0) {
        var_v1 = 0 << 0x10;
        do {
            temp_s0 = ((var_v1 >> 0x10) * 0x14) + gZones;
            if (*(s16 *) ((s8 *) temp_s0 + 2) < 0x28) {
                var_a0 = 0;
                do {
                    temp_v1 = (s32) (var_a0 << 0x10) >> 0xE;
                    temp_a1 = temp_v1 + (s8 *) &sp10;
                    *(s32 *) temp_a1 = *(f32 *) ((s8 *) temp_s0 + temp_v1 + 4) - arg0;
                    *(s32 *) ((s8 *) temp_a1 + 0x10) = *(f32 *) ((s8 *) temp_s0 + temp_v1 + 4) + arg0;
                    *(f32 *) ((s8 *) temp_s0 + temp_v1 + 4) = *(f32 *) temp_a1 * *(f32 *) ((s8 *) temp_a1 + 0x10);
                    temp_v0 = var_a0 + 1;
                    var_a0 = temp_v0;
                } while (temp_v0 < 3);
                var_v0 = var_a2 + 1;
                if (arg0 < 4.0f) {
                    var_a2 = (u16) gCount;
                    var_v0 = var_a2 + 1;
                }
            } else {
                var_v0 = var_a2 + 1;
            }
            var_a2 = var_v0;
            var_v1 = var_a2 << 0x10;
        } while ((s16) var_v0 < gCount);
    }
}
"#;
        let made = aimed(source, "    lwc1 $f0, 0x4($a0)\n");
        assert!(!made.is_empty());
        for t in &made {
            assert_eq!(t.matches("var_a2 = var_a2 + 1;").count() + t.matches("var_a2++").count(), 1, "{t}");
            assert!(!t.contains("var_v0") && !t.contains("var_v1"), "{t}");
        }
        assert!(made.iter().any(|t| t.contains("f32 sp10[7];") && t.contains("sp10[var_a0 + 4] = ")), "{made:?}");
    }

    /// Four rows copied to the frame word by word from a symbol the target takes the address of, and a vertex cursor kept
    /// 15 bytes in (`p + 0xF` on an `s16 *`, in m2c's bytes).
    #[test]
    fn rows_are_copied_as_one_record() {
        let source = r#"extern s32 D_80010000;
extern s32 D_80020000;
void func_1(s32 arg0) {
    s32 sp10;
    s32 sp14;
    s32 sp18;
    s32 sp1C;
    s16 *var_t1;
    s32 *var_t0;
    s32 var_t2;
    void *var_a2;

    sp10 = *(s32 *) ((s8 *) &D_80010000 + 0);
    sp14 = *(s32 *) ((s8 *) &D_80010000 + 4);
    sp18 = *(s32 *) ((s8 *) &D_80010000 + 8);
    sp1C = *(s32 *) ((s8 *) &D_80010000 + 0xC);
    var_t1 = D_80020000 + arg0 * 0x10;
    var_t0 = &sp10;
    var_t2 = 0;
    var_a2 = var_t1 + 0xF;
    do {
        *var_t1 = *(s32 *) ((s8 *) var_t0 + 0);
        *(s16 *) ((s8 *) var_a2 + -0xD) = *(s32 *) ((s8 *) var_t0 + 4);
        *(s8 *) var_a2 = 1;
        var_t2 += 1;
        var_t1 += 0x10;
        var_a2 += 0x10;
        var_t0 += 8;
    } while (var_t2 < 2);
}
"#;
        let copied = "    addiu $a1, $a1, %lo(D_80010000)\n    addiu $a2, $t1, 0xF\n    addiu $t1, $t1, 0x10\n    addiu $t0, $t0, 0x8\n";
        let made = aimed(source, copied);
        assert!(made.iter().any(|t| t.contains("typedef struct { s32 w[4]; } Words4;") && t.contains("= *(Words4 *) &D_80010000;") && !t.contains("sp14")), "{made:?}");
        assert!(made.iter().any(|t| t.contains("var_t1->unk2 = ") && t.contains("var_t1->unkF = 1;") && t.contains("var_t1++;")), "{made:?}");
        // read word by word in the target
        let made = aimed(source, &format!("{copied}    lw $v0, %lo(D_80010000+0x4)($v0)\n"));
        assert!(!made.is_empty() && made.iter().all(|t| !t.contains("Words4")), "{made:?}");
    }

    /// Two bytes can't hold an address: the member is a pointer to rows.
    #[test]
    fn a_halfword_added_to_offsets_is_a_pointer() {
        let source = r#"typedef struct { u16 f0; u8 pad[54]; } Slot;
extern Slot gSlots[];
extern u8 gRecords[];
void func_1(s32 arg0) {
    s32 var_a0;
    s32 var_a2;
    s32 temp_a1;
    f32 temp_f0;

    var_a2 = 0;
    do {
        temp_a1 = var_a2 * 0xC;
        var_a0 = 0;
        do {
            temp_f0 = *(s32 *) (var_a0 * 4 + (temp_a1 + gSlots[arg0].f0));
            *(s32 *) (var_a0 * 4 + (temp_a1 + gRecords)) = temp_f0;
            var_a0 += 1;
        } while (var_a0 < 3);
        var_a2 += 1;
    } while (var_a2 < 3);
}
"#;
        let made = aimed(source, "    lwc1 $f0, ($v0)\n");
        assert!(made.iter().any(|t| t.contains("f32 unk0[3];") && t.contains("_row *unk0;") && t.contains("= gSlots[arg0].unk0[var_a2].unk0[var_a0]")), "{made:?}");
        // with a conversion in the target, the word may be an integer
        let made = aimed(source, "    lwc1 $f0, ($v0)\n    cvt.s.w $f0, $f0\n");
        assert!(made.iter().all(|t| !t.contains("f32 unk0[3];")), "{made:?}");
    }

    #[test]
    fn a_search_keeps_its_return() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
s32 func_1(s32 arg0) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
loop_1:
    if (*(s32 *)(D_80200000 + var_v1) == arg0) {
        return *(s16 *)(D_80200004 + var_v1);
    }
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    return -1;
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"for (var_v0 = 0; var_v0 < 0x10; var_v0++) {
        if (D_80200000[var_v0].unk0 == arg0) {
            return D_80200000[var_v0].unk4;
        }
    }
    return -1;"#), "{}", made[0]);
    }

    #[test]
    fn rows_inside_records() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_a0;
    s32 var_a1;
    u8 *var_v1;

    var_a0 = 0;
    do {
        *(s32 *)(D_80200000 + var_a0 * 0x14) = 0;
        var_a1 = 0;
        var_v1 = D_80200004 + var_a0 * 0x14;
        do {
            *(s32 *)var_v1 = -1;
            var_a1 += 1;
            var_v1 += 4;
        } while (var_a1 < 4);
        var_a0 += 1;
    } while (var_a0 < 0x20);
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"s32 unk4[4];"#), "{}", made[0]);
        assert!(made[0].contains(r#"D_80200000[var_a0].unk4[var_a1] = -1;"#), "{}", made[0]);
    }

    /// The bound is a global: nothing says it is above zero.
    #[test]
    fn a_loop_that_always_runs_once_is_no_for() {
        let made = run(r#"extern s32 D_80200100;
void func_2(s32);
extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
    do {
        func_2(*(s32 *)(D_80200000 + var_v1));
        *(s16 *)(D_80200004 + var_v1) = 0;
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < D_80200100);
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"do {"#), "{}", made[0]);
        assert!(made[0].contains(r#"} while (var_v0 < D_80200100);"#), "{}", made[0]);
        assert!(made.iter().all(|t| !t.contains(r#"for ("#)), "{made:?}");
    }

    #[test]
    fn a_guard_is_the_first_test_of_the_for() {
        let made = run(r#"extern s32 D_80200100;
void func_2(s32);
extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
    if (D_80200100 > 0) {
    do {
        func_2(*(s32 *)(D_80200000 + var_v1));
        *(s16 *)(D_80200004 + var_v1) = 0;
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < D_80200100);
    }
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"for (var_v0 = 0; var_v0 < D_80200100; var_v0++) {"#), "{}", made[0]);
        assert!(made.iter().all(|t| !t.contains(r#"if ("#)), "{made:?}");
    }

    #[test]
    fn an_offset_read_after_the_loop_is_worked_out_there() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
s32 func_1(s32 arg0) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
    do {
        if (*(s32 *)(D_80200000 + var_v1) == arg0) {
            break;
        }
        *(s16 *)(D_80200004 + var_v1) = 0;
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < 0x10);
    return var_v1;
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"return var_v0 * 8;"#), "{}", made[0]);
    }

    /// The loop writes over it.
    #[test]
    fn a_value_read_before_the_loop_stays_before_it() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
s32 func_1(void) {
    s32 temp_a0;
    s32 var_v0;
    s32 var_v1;

    temp_a0 = *(s32 *)(D_80200000 + 8);
    var_v0 = 0;
    var_v1 = 0;
    do {
        *(s32 *)(D_80200000 + var_v1) = 7;
        *(s16 *)(D_80200004 + var_v1) = 0;
        var_v0 += 1;
        var_v1 += 8;
    } while (var_v0 < 0x10);
    return temp_a0;
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"temp_a0 = D_80200000[1].unk0;
    for ("#), "{}", made[0]);
        assert!(made[0].contains(r#"return temp_a0;"#), "{}", made[0]);
    }

    #[test]
    fn a_loop_without_end_has_nothing_to_compare() {
        assert_eq!(run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
void func_1(void) {
    s32 var_v1;

    var_v1 = 0;
loop_1:
    *(s32 *)(D_80200000 + var_v1) = 0;
    *(s16 *)(D_80200004 + var_v1) = 0;
    var_v1 += 8;
    goto loop_1;
}
"#, ""), Vec::<String>::new());
    }

    #[test]
    fn volatile_accesses_stay() {
        assert_eq!(run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
extern u8 D_80200006[];
extern s32 D_80200100;
void func_1(void) {
    s32 var_v0;
    u8 *var_v1;

    var_v0 = 0;
    var_v1 = D_80200000;
loop_1:
    *(s32 *)var_v1 = 0;
    *(volatile s16 *)(D_80200004 + var_v0 * 8) = -1;
    *(u8 *)(D_80200006 + var_v0 * 8) = 3;
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    D_80200100 = 1;
}
"#, ""), Vec::<String>::new());
    }

    #[test]
    fn statements_it_cannot_read_are_left() {
        assert_eq!(run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
s32 func_1(s32 arg0) {
    s32 var_v0;
    s32 var_v1;

    var_v0 = 0;
    var_v1 = 0;
loop_1:
    if (*(s32 *)(D_80200000 + var_v1) == arg0) {
        asm("nop");
        return *(s16 *)(D_80200004 + var_v1);
    }
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    return -1;
}
"#, ""), Vec::<String>::new());
    }

    #[test]
    fn a_symbol_another_function_reads_keeps_its_type() {
        let made = run(r#"extern u8 D_80200000[];
extern u8 D_80200004[];
extern u8 D_80200006[];
extern s32 D_80200100;
u8 func_3(void) {
    return D_80200000[3];
}
void func_1(void) {
    s32 var_v0;
    u8 *var_v1;

    var_v0 = 0;
    var_v1 = D_80200000;
loop_1:
    *(s32 *)var_v1 = 0;
    *(s16 *)(D_80200004 + var_v0 * 8) = -1;
    *(u8 *)(D_80200006 + var_v0 * 8) = 3;
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    D_80200100 = 1;
}
"#, r#""#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"extern u8 D_80200000[];"#), "{}", made[0]);
        assert!(made[0].contains(r#"return D_80200000[3];"#), "{}", made[0]);
        assert!(made.iter().all(|t| !t.contains(r#"extern Rec_D_80200000 D_80200000[];"#)), "{made:?}");
    }

    #[test]
    fn a_symbol_the_header_declares_keeps_its_type() {
        let made = run(r#"extern u8 D_80200004[];
extern u8 D_80200006[];
extern s32 D_80200100;
void func_1(void) {
    s32 var_v0;
    u8 *var_v1;

    var_v0 = 0;
    var_v1 = D_80200000;
loop_1:
    *(s32 *)var_v1 = 0;
    *(s16 *)(D_80200004 + var_v0 * 8) = -1;
    *(u8 *)(D_80200006 + var_v0 * 8) = 3;
    var_v0 += 1;
    var_v1 += 8;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
    D_80200100 = 1;
}
"#, r#"extern u8 D_80200000[];
"#);
        assert!(!made.is_empty() && made.len() <= 6);
        assert!(made[0].contains(r#"(Rec_var_v1 *) D_80200000;"#), "{}", made[0]);
        assert!(made.iter().all(|t| !t.contains(r#"extern Rec_D_80200000 D_80200000[];"#)), "{made:?}");
    }

    /// The slot pointer, and the array four bytes on whose counter starts at 1: two members, not one array of words.
    #[test]
    fn an_array_counted_from_one_starts_at_its_own_symbol() {
        let source = "extern char D_80001000[];\nextern char D_80001004[];\nvoid func_1(s32 arg0, void *arg1) {\n    char *var_v1;\n    s32 temp_v0;\n    s32 var_a1;\n    *(void **)(D_80001000 + arg0 * 0x3C) = arg1;\n    *(s32 *)(D_80001004 + arg0 * 0x3C) = 5;\n    var_a1 = 1;\n    var_v1 = D_80001004;\n    do {\n        temp_v0 = *(s32 *)(var_v1 + arg0 * 0x3C);\n        var_v1 += 4;\n        *(s32 *)(D_80001004 + arg0 * 0x3C + var_a1 * 4) = temp_v0 + 0x800;\n        var_a1 += 1;\n    } while (var_a1 < 8);\n}\n";
        let got = run(source, "");
        assert!(got.iter().any(|c| c.contains("void *unk0;") && c.contains("].unk4[var_a1 - 1] + 0x800")), "{got:?}");
    }

    /// `char` arrays read through casts m2c made up: the target's instructions say the types. An address the target adds
    /// a constant to, whose bytes are read as symbols of their own, is a row of an array of rows. A pointer spilled above
    /// an addressed local is no part of it.
    #[test]
    fn members_have_the_targets_types_and_rows() {
        let source = r#"extern char D_80200000[];
extern char D_80200004[];
extern char D_8020001C[];
extern char D_80200020[];
extern char D_80200024[];
extern char D_8020002A[];
void func_2(void *, void *);
void func_1(void) {
    f32 sp10[3];
    s32 sp20;
    f32 *sp34;
    s32 var_v0;
    s32 var_v1;
    char *var_a0;

    var_v0 = 0;
    var_v1 = 0;
    sp34 = sp10;
loop_1:
    if (*(s32 *)((u8 *)D_8020002A + var_v1) & 1) {
        var_a0 = sp34;
        *(f32 *)var_a0 = *(s32 *)((u8 *)D_8020001C + var_v1);
        sp10[1] = *(s32 *)((u8 *)D_80200020 + var_v1);
        sp10[2] = *(s32 *)((u8 *)D_80200024 + var_v1);
        func_2(&sp20, var_v1 + (u8 *)D_80200004 + 0x18);
        *(s32 *)((u8 *)D_80200000 + var_v1) = 2;
    }
    var_v0 += 1;
    var_v1 += 0x2C;
    if (var_v0 < 0x10) {
        goto loop_1;
    }
}
"#;
        let asm = "lbu $v0, %lo(D_8020002A)($v0)
lwc1 $f0, %lo(D_8020001C)($at)
lwc1 $f0, %lo(D_80200020)($at)
lwc1 $f0, %lo(D_80200024)($at)
sh $v0, %lo(D_80200000)($at)
";
        let made: Vec<String> = variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        let one = made.iter().find(|t| t.contains("&D_80200000[var_v0].unk4[2]")).unwrap_or_else(|| panic!("{made:?}"));
        for part in ["s16 unk0;", "f32 unk4[3][3];", "u8 unk2A;", "= D_80200000[var_v0].unk4[2][0];", "sp10[2] = D_80200000[var_v0].unk4[2][2];", "unk0 = 2;"] {
            assert!(one.contains(part), "{part}: {one}");
        }
        assert!(!one.contains("sp34"), "{one}");
    }

    /// m2c left the `&` out of members of one record, bounds its loop by the symbol after the array, reads a word's low half
    /// and jumps over a return to the end of the pass.
    #[test]
    fn scalars_indexed_by_address_are_members() {
        let source = r#"extern s32 D_80200000;
extern s32 D_80200004;
extern s32 D_80200080;
extern s32 D_80200084;
void func_2(s32, s16);
s32 func_1(void) {
    s32 var_v0;
    s32 var_v1;
    u8 *var_s0;

    var_v0 = 0;
    var_v1 = 0;
    var_s0 = (u8 *)&D_80200000;
loop_1:
    func_2(var_v0, *(s16 *)((u8 *)&D_80200004 + var_v1 + 2));
    if (*(s32 *)(D_80200000 + var_v1) == 3) {
        if (D_80200084 == 0) {
            if (D_80200080 != 0) {
                *(s32 *)(D_80200000 + var_v1) = 1;
                goto block_2;
            }
            return 0;
        }
        return 8;
    }
block_2:
    *(s32 *)((u8 *)&D_80200004 + var_v1) = 5;
    var_v1 += 8;
    var_s0 += 8;
    var_v0 += 1;
    if ((s32)var_s0 < (s32)&D_80200080) {
        goto loop_1;
    }
    return -1;
}
"#;
        let asm = "/* 0 80200000 */ lui $at, %hi(D_80200000)
/* 4 80200004 */ addu $at, $at, $s0
/* 8 80200008 */ lw $v0, %lo(D_80200000)($at)
";
        let made: Vec<String> = variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        let one = made.first().unwrap_or_else(|| panic!("none"));
        for part in ["func_2(var_v0, (s16) D_80200000[var_v0].unk4);", "if (D_80200000[var_v0].unk0 == 3)", "var_v0 < 0x10"] {
            assert!(one.contains(part), "{part}: {one}");
        }
        assert!(!one.contains("goto") && !one.contains("block_2"), "{one}");
    }

    /// m2c's `s32 *` steps by 5 where the target adds 5 bytes; two cases share a tail, and jump to the loop's step block.
    #[test]
    fn cases_sharing_a_tail_in_a_goto_loop() {
        let source = r#"extern s8 D_80200000;
extern s32 D_80200040;
extern s32 D_80200060;
extern s32 D_80200080;
void func_2(s32, s32);
void func_1(void) {
    s32 *var_s0;
    s32 *var_s1;
    s32 var_a0;
    s32 var_s2;
    s32 temp_t0;
    s32 var_s4;

    if (D_80200080 > 0) {
        var_s0 = &D_80200000;
        var_s1 = &D_80200040;
        var_s2 = 0;
        var_s4 = 1;
loop_2:
        switch (*var_s1) {
        case 1:
            var_a0 = *(s8 *)((s8 *)var_s0 + 1);
block_5:
            func_2(var_a0, var_s4);
            goto block_9;
        case 2:
            var_a0 = *(s8 *)((s8 *)var_s0 + 2);
            goto block_5;
        case 3:
            func_2(0, 0);
            goto block_9;
        }
block_9:
        temp_t0 = var_s2 + 1;
        var_s0 += 5;
        var_s1 = (s32 *)((s8 *)var_s1 + 4);
        var_s4 += 3;
        var_s2 = temp_t0;
        if (temp_t0 < D_80200080) {
            goto loop_2;
        }
    }
}
"#;
        let asm = "/* 0 80200100 00000000 */ addiu $s0, $s0, 0x5
/* 4 80200104 00000000 */ addiu $s1, $s1, 0x4
/* 8 80200108 00000000 */ addiu $s4, $s4, 0x3
";
        let made: Vec<String> = variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        let one = made.first().unwrap_or_else(|| panic!("none"));
        for part in ["for (var_s2 = 0; var_s2 < D_80200080; var_s2++)", "switch (D_80200040[var_s2])", "D_80200000[var_s2].unk1", "D_80200000[var_s2].unk2", "var_s2 * 3 + 1"] {
            assert!(one.contains(part), "{part}: {one}");
        }
        assert!(!one.contains("block_5") && !one.contains("loop_2"), "{one}");
        assert_eq!(one.matches("func_2(var_a0").count(), 2, "{one}");
    }

    /// A loop that also stops at a failure flag, in the ways m2c writes it, and one return for all.
    #[test]
    fn a_failure_flag_is_a_test_of_the_for() {
        let made = run(r#"s32 open_1(s32 *);
void shut_1(s32);
s32 func_1(u32 *arg0, s32 *arg1) {
    s32 *var_a0;
    s32 *var_s7;
    s32 temp_v0;
    s32 var_s5;
    s32 var_v0;
    u32 *var_s6;
    u32 var_s1;

    var_s5 = 0;
    var_s1 = 0;
    var_s7 = arg1;
    var_s6 = arg0;
loop_1:
    if (var_s1 < (u32) *arg0) {
        temp_v0 = open_1(M2C_FIELD(var_s6, s32 **, 4));
        *var_s7 = temp_v0;
        if (temp_v0 == 0) {
            var_s5 = 1;
        }
        var_s7 += 4;
        var_s6 += 4;
        var_s1 += 1;
        if (var_s5 == 0) {
            goto loop_1;
        }
    }
    var_s1 = 0;
    if (var_s5 != 0) {
        var_a0 = arg1;
        if (*arg0 != 0) {
            do {
                shut_1(*var_a0);
                var_s1 += 1;
                var_a0 += 4;
            } while (var_s1 < (u32) *arg0);
            return var_s5 ^ 1;
        }
        goto block_20;
    }
    var_a0 = arg1;
loop_18:
    var_v0 = var_s5 ^ 1;
    if (var_s1 < *arg0) {
        M2C_FIELD(*var_a0, s32 *, 0x44) = 1;
        var_a0 += 4;
        var_s1 += 1;
        if (var_s5 != 0) {
block_20:
            var_v0 = var_s5 ^ 1;
        } else {
            goto loop_18;
        }
    }
    return var_v0;
}
"#, "");
        assert!(made.iter().any(|t| t.matches("var_s5 == 0 && var_s1 < ").count() == 2 && t.matches("return ").count() == 1 && t.contains("shut_1(arg1[var_s1]);") && !t.contains("goto")), "{made:#?}");
    }

    /// A counter in memory the draft reads back after the step, tests an earlier search wrote as a call, and cursors
    /// that start below the symbol they are named after.
    #[test]
    fn a_step_read_back_is_tested_after_it() {
        let made = run(r#"static __inline__ int __repair_inline(s32 a, s32 b) { return a > b; }
extern s32 D_80200000[];
extern s32 D_80300004[];
extern s32 D_8030000C[];
void func_2(s32);
void func_1(void) {
    s32 *var_s0;
    s32 *var_s1;
    s32 *var_s4;
    s32 *var_s2;
    s32 temp_v0;
    s32 var_s3;
    s32 var_s5;

    var_s5 = 0;
    var_s1 = D_80200000;
    var_s0 = (u8 *)&D_80200000 + 0x10;
    var_s4 = D_80200000;
    do {
        temp_v0 = *var_s0;
        if (temp_v0 != -1) {
            M2C_FIELD(var_s4, s32 *, 0x10) = (s32) (temp_v0 - 1);
            if (*var_s0 == 0) {
                func_2(*var_s1);
            }
        }
        var_s1 += 5;
        var_s0 += 5;
        var_s4 += 5;
        var_s5 += 1;
    } while (__repair_inline(8, var_s5));
    var_s5 = 0;
    var_s2 = D_80300004 - 1;
    var_s1 = D_80300004;
    var_s3 = 0;
    do {
        if (*var_s2 != 0) {
            *var_s1 = 0;
            *(s32 *)((u8 *)&D_8030000C + var_s3) = 0;
        }
        var_s1 += 5;
        var_s2 += 5;
        var_s5 += 1;
        var_s3 += 0x14;
    } while (__repair_inline(8, var_s5));
}
"#, "");
        assert!(made.iter().any(|t| t.contains("D_80200000[var_s5].unk10--;") && t.contains("if (D_80200000[var_s5].unk10 == 0)") && t.contains("D_80300000[var_s5].unkC = 0;") && t.matches("for (var_s5 = 0; var_s5 < 8; var_s5++)").count() == 2), "{made:#?}");
    }

    /// Places in the frame by their distance from the stack pointer, a loop that ends where the next local starts, and
    /// two words copied through both addresses.
    #[test]
    fn frame_places_are_the_locals_there() {
        let source = r#"extern s32 D_80200000;
extern s32 D_80200010;
void func_2(s32, s32);
void func_1(s32 arg0, s32 arg1) {
    u8 sp[256];
    s32 sp20;
    s32 sp28;
    s32 sp30;
    s32 *temp_a0;
    s32 *var_s1;
    s32 var_s2;
    s32 var_s3;

    if (arg0 != 0) {
        M2C_FIELD(&sp28, s32 *, 4) = M2C_FIELD(&D_80200000, s32 *, 4);
        M2C_FIELD(&sp28, s32 *, 0) = M2C_FIELD(&D_80200000, s32 *, 0);
        M2C_FIELD(&sp20, s32 *, 4) = M2C_FIELD(&D_80200010, s32 *, 4);
        M2C_FIELD(&sp20, s32 *, 0) = M2C_FIELD(&D_80200010, s32 *, 0);
        var_s1 = &sp20;
        temp_a0 = &var_s1[arg1];
        var_s2 = 0;
        do {
            var_s3 = 0;
            if ((u32) var_s1 < (u32) temp_a0) {
                var_s3 = 1;
            }
            func_2(*var_s1 + var_s3, M2C_FIELD((sp + var_s2), s32 *, 0x28));
            var_s1 += 1;
            var_s2 += 4;
        } while (var_s1 != &sp28);
    }
}
"#;
        let asm = "lui $t6, %hi(D_80200000)\naddiu $t6, $t6, %lo(D_80200000)\nlw $at, 0x0($t6)\naddiu $t5, $sp, 0x28\nlui $t0, %hi(D_80200010)\naddiu $t0, $t0, %lo(D_80200010)\naddiu $t9, $sp, 0x20\n";
        let made = aimed(source, asm);
        assert!(made.iter().any(|t| t.contains("i < 2; i++") && t.contains("if (i < arg1)") && t.contains("sp20[i]") && t.contains("sp28[i]") && t.matches("*(Words2 *) &D_802000").count() == 2), "{made:#?}");
        // nothing says that both are copied through their addresses
        assert!(aimed(source, "nop\n").iter().all(|t| !t.contains("Words2")));
    }

    /// Every place of a row has a register of its own in the target: one flat table of halfwords, not records.
    #[test]
    fn rows_read_through_a_register_each_are_a_flat_table() {
        let source = r#"extern u8 D_80200000[];
typedef struct { u16 a; u16 b; u8 c; } Out;
extern Out D_80300000;
void func_2(Out *);
void func_1(void) {
    u8 *base;
    s32 var_s1;
    s32 var_s2;
    s32 var_s3;
    s32 var_s4;

    var_s4 = 0;
    var_s3 = 6;
    var_s2 = 4;
    var_s1 = 2;
    do {
        base = D_80200000;
        D_80300000.a = *(var_s1 + base);
        D_80300000.b = *(var_s2 + base);
        D_80300000.c = M2C_FIELD((var_s3 + base), u8 *, 1);
        func_2(&D_80300000);
        var_s1 += 8;
        var_s2 += 8;
        var_s3 += 8;
        var_s4 += 1;
    } while (var_s4 < 0xA);
}
"#;
        let load = |r: &str| format!("addu $v0, {r}, $s0\nlhu $v0, 0x0($v0)\naddiu {r}, {r}, 0x8\n");
        let head = "lui $v0, %hi(D_80200000)\naddiu $s0, $v0, %lo(D_80200000)\n";
        let made = aimed(source, &format!("{head}{}{}addu $a0, $s3, $s0\nlbu $v0, 0x1($a0)\naddiu $s3, $s3, 0x8\n", load("$s1"), load("$s2")));
        assert!(made.iter().any(|t| t.contains("extern u16 D_80200000[];") && t.contains("D_80200000[var_s4 * 4 + 1]") && t.contains("D_80200000[var_s4 * 4 + 3]")), "{made:#?}");
        // one register for the row: records
        let made = aimed(source, &format!("{head}{}", load("$s1")));
        assert!(!made.is_empty() && made.iter().all(|t| !t.contains("* 4 + 1]")), "{made:#?}");
    }

    /// Rows behind members of their own record, over a cursor that starts at the record, with one of two places in each
    /// chosen by a test m2c worked into an address.
    #[test]
    fn rows_behind_members_are_an_array_in_the_record() {
        let made = run(r#"void func_2(s32, s32);
void func_1(void *arg0) {
    void *var_s1;
    void *temp_s0;
    s32 *temp_s6;

    temp_s6 = M2C_FIELD(arg0, s32 **, 0x10);
    var_s1 = temp_s6;
    do {
        temp_s0 = (s8 *)var_s1 + ((M2C_FIELD(var_s1, s32 *, 8) != 1) * 4);
        func_2(M2C_FIELD(temp_s6, s32 *, 4), M2C_FIELD(temp_s0, s32 *, 0xC));
        if (M2C_FIELD(temp_s0, s32 *, 0x14) != 0) {
            func_2(0, M2C_FIELD(var_s1, s32 *, 8));
        }
        var_s1 = (s8 *)var_s1 + 0x14;
    } while ((u32) var_s1 < (u32) ((s8 *)temp_s6 + 0x3C));
}
"#, "");
        assert!(made.iter().any(|t| t.contains("i < 3") && t.contains("temp_s6->unk4, ") && t.contains(" unk8[3];") && t.contains("temp_s6->unk8[i].unk0 != 1") && t.contains(".unk4[k]") && t.contains(".unkC[k] != 0") && !t.contains("var_s1")), "{made:#?}");
    }

    /// A jump out of a `switch` to the steps is `continue`; and a subscript with a whole row taken off, `p[n - n / 21 * 21]`,
    /// stays one, though it has terms of more than an element beside the one that counts elements.
    #[test]
    fn jumps_to_the_steps_continue_and_remainders_subscript() {
        let made = run(r#"extern s32 D_80200000;
extern s32 D_80200100;
extern s32 D_80300000[];
void func_2(s32, s32);
void func_1(s32 arg0) {
    s32 *sp34;
    s32 *sp44;
    s32 *var_t0;
    s32 temp_t0;
    s32 temp_v0;
    s32 temp_v1;
    s32 var_s0;

    var_s0 = 0;
    if (arg0 > 0) {
        sp34 = &D_80200000;
        sp44 = &D_80200100;
loop_2:
        temp_v0 = D_80300000[var_s0];
        switch (temp_v0) {
        case 0:
            func_2(var_s0, 1);
            if (arg0 == 7) {
                goto block_9;
            }
            func_2(var_s0, 2);
            goto block_9;
        case 1:
            func_2(var_s0, 3);
            break;
        }
        temp_v1 = temp_v0 / 21;
        if (temp_v0 == 4) {
            var_t0 = sp44;
        } else {
            var_t0 = sp34;
        }
        func_2(var_s0, *(var_t0 + (temp_v0 - ((temp_v1 * 0x14) + temp_v1))));
block_9:
        temp_t0 = var_s0 + 1;
        sp34 += 0x15;
        sp44 += 0x15;
        var_s0 = temp_t0;
        if (temp_t0 < arg0) {
            goto loop_2;
        }
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("continue;")) && !made[0].contains("block_9"), "{made:#?}");
        assert!(made[0].contains("var_t0[temp_v0 - temp_v1 * 0x15]"), "{made:#?}");
    }

    /// A loop inside another reads the outer one's row: one child holds the row in a pointer.
    #[test]
    fn the_row_of_an_outer_loop_has_a_pointer() {
        let made = aimed(r#"typedef s32 M2C_UNK;
extern M2C_UNK D_80200000;
void func_2(s32, s32);
void func_1(void) {
    M2C_UNK *var_s0;
    M2C_UNK *var_s2;
    s32 var_s1;
    s32 var_s3;

    var_s3 = 0;
    var_s2 = &D_80200000;
    do {
        if ((M2C_FIELD(var_s2, s32 *, 0) != 0) && (M2C_FIELD(var_s2, s16 *, 6) != 0)) {
            var_s1 = 0;
            var_s0 = var_s2;
loop_4:
            if (M2C_FIELD(var_s0, s32 *, 0xC) != -1) {
                func_2(M2C_FIELD(var_s0, s32 *, 0xC), M2C_FIELD(var_s0, s32 *, 0x10));
                var_s1 += 1;
                var_s0 += 3;
                if (var_s1 < 3) {
                    goto loop_4;
                }
            }
        }
        var_s3 += 1;
        var_s2 += 14;
    } while (var_s3 < 6);
}
"#, "addiu $s0, $s0, 0xC\naddiu $s2, $s2, 0x38\n");
        assert!(made.iter().any(|t| t.contains("row = &D_80200000[var_s3];") && t.contains("row->unk0 != 0 && row->unk6 != 0") && t.contains("row->unkC[var_s1].unk4")), "{made:#?}");
        assert!(made.iter().any(|t| !t.contains("row") && t.contains("D_80200000[var_s3].unkC[var_s1].unk4")), "{made:#?}");
    }

    /// Arrays behind the header a pointer was declared as, one read a row back by a counter that never is zero; and the
    /// loop's own copy of the pointer.
    #[test]
    fn arrays_behind_a_declared_header_and_the_row_before() {
        let made = run(r#"typedef struct { f32 x; f32 y; f32 z; } V3;
typedef struct { u32 n; V3 *to; } Head;
typedef struct { Head *head; V3 at; } Obj;
f32 func_2(f32);
void func_3(V3 *);
void func_1(Obj *arg0) {
    u32 trail = 0;
    s32 offset = 0;
    Head *head = arg0->head;
    u8 *first = (u8 *) head;
    u8 *base = (u8 *) head;
    u32 *count = (u32 *) base;
loop_0:
    if (base != NULL) {
        s32 i = 3;
        s32 row = offset;
        do {
            s32 next = i - 1;
            V3 *src = (V3 *) (base + (next * 12 + row));
            V3 *dst = (V3 *) (base + (i * 12 + row));
            dst[1].x = func_2(src[1].x);
            dst[1].y = func_2(src[1].y);
            dst[1].z = func_2(src[1].z);
            i = next;
        } while (i != 0);
        *((V3 *) (first + 0xC)) = arg0->at;
        if ((++count[0x27]) > 10U) {
            count[0x27] = 10;
        }
    }
    count++;
    first += 0x30;
    offset += 0x30;
    trail++;
    if (trail < 3U) {
        goto loop_0;
    }
    if (head->to != NULL) {
        func_3(head->to);
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("V3 unkC[3][4];") && t.contains("u32 unk9C[3];") && t.contains("->unkC[trail][i].y = func_2(") && t.contains("->unkC[trail][i - 1].y)") && t.contains("->unkC[trail][0] = arg0->at;")), "{made:#?}");
        assert!(made.iter().any(|t| t.contains("= head;") && t.contains("->unk9C[trail] = 10;") && !t.contains("head->unk9C") && t.contains("head->unk4")), "{made:#?}");
    }

    /// `i = n - 1; p = &r->t[i];`, both stepping down, is `r->t[i]`; `n - 1 > i - 1` is `i < n`; and a `volatile` local
    /// nothing reads asks for no access.
    #[test]
    fn a_pointer_that_starts_at_the_counters_own_start_is_the_subscript() {
        let made = run(r#"typedef struct { s32 a[8]; s32 b[8]; s32 n; } Obj;
void func_2(s32, s32 *);
void func_1(Obj *arg0, s32 arg1, s32 arg2) {
    s32 i;
    s32 *p;
    volatile f64 pad;

    if (arg2 != 0) {
        i = arg1 - 1;
        if (i >= 0) {
            p = &arg0->a[i];
loop_0:
            *p = (*p + p[8]) & 0x1FF;
            --i;
            --p;
            if (i >= 0) {
                goto loop_0;
            }
        }
    } else {
        i = arg1 - 1;
        if (i >= 0) {
            p = &arg0->a[i];
loop_1:
            func_2(*p, &arg0->n);
            --i;
            --p;
            if (i >= 0) {
                goto loop_1;
            }
        }
    }
    i = 0;
    if (arg0->n > 0) {
        do {
            func_2(arg0->b[i], &arg0->a[i]);
            ++i;
        } while ((arg0->n - 1) > (i - 1));
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("arg0->a[i] = (arg0->a[i] + arg0->b[i]) & 0x1FF;") && t.contains("i < arg0->n; i++") && t.contains("func_2(arg0->a[i],") && !t.contains("*p") && !t.contains("volatile")), "{made:#?}");
    }

    /// Two arrays written beside one count in every arm, the words of one kept in a byte buffer: the count is the subscript of
    /// both, and a loop whose arms go on from its middle is a `for` that breaks.
    #[test]
    fn a_count_stepped_in_every_arm_subscripts_the_arrays_beside_it() {
        let made = run(r#"typedef struct { u8 n; u8 kind[4]; } Desk;
extern s32 D_80010000;
void func_2(s32, s32);
void func_1(Desk *arg0) {
    u8 sp10[8];
    u8 sp18[16];
    s32 i;
    s32 n;
    s32 k;
    u8 *p;
    s32 *q;

    i = 0;
    n = 0;
    p = sp10;
    q = (s32 *) sp18;
loop_1:
    if (i < 4) {
        if (arg0->kind[i] & 2) {
            *p = 0x58;
            *q = 6;
            q += 1;
            p += 1;
            n += 1;
            if (D_80010000 != 0) {
                goto block_5;
            }
        } else {
            *p = 0x2D;
            *q = 8;
            q += 1;
            p += 1;
            n += 1;
block_5:
            i += 1;
            goto loop_1;
        }
    }
    for (k = 0; k < n; k++) {
        func_2(sp10[k], ((s32 *) sp18)[k]);
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("s32 sp18[4];") && t.contains("sp10[n] = 0x58;") && t.contains("sp18[n] = 6;") && t.contains("i < 4; i++") && t.contains("break;") && !t.contains("goto") && !t.contains("*q") && !t.contains("*p")), "{made:#?}");
    }

    /// The bits read by a loop that keeps its own test in a local, arms that all jump to one place, and `do .. while (j != -1)`
    /// behind its own test.
    #[test]
    fn a_kept_test_is_the_loops_test_and_a_count_down_to_minus_one_is_a_while() {
        let made = run(r#"extern s32 D_80010000[];
s32 func_2(void);
s32 func_1(s32 arg0, s32 arg1, s32 bits) {
    s32 more;
    s32 v;
    s32 j;
    s32 *p;

    if (arg0 < arg1) {
loop_1:
        if (bits == 0) {
            D_80010000[arg0] = 1;
            arg0 += 1;
            more = arg0 < arg1;
            goto block_9;
        }
        v = bits & 3;
        if (bits < 2) {
            bits = func_2();
            v = bits & 3;
        }
        if (arg1 >= arg0 + v) {
            j = v - 1;
            if (j != -1) {
                p = &D_80010000[arg0];
                do {
                    *p = 0;
                    p += 1;
                    j -= 1;
                    arg0 += 1;
                } while (j != -1);
            }
            more = arg0 < arg1;
            goto block_9;
        }
        return 8;
block_9:
        if (more != 0) {
            goto loop_1;
        }
    }
    return 0;
}
"#, "");
        assert!(made.iter().any(|t| !t.contains("more") && !t.contains("goto") && t.contains("j--") && t.contains("D_80010000[arg0] = 0;") && t.contains("arg0 < arg1") && t.matches("v = bits & 3;").count() == 1), "{made:#?}");
    }

    /// A parameter m2c typed as a number, `arg0 + i * 12 + 24` in every call: a pointer to records of three words. And the
    /// count the target keeps in its frame stays a local.
    #[test]
    fn a_number_rows_are_counted_from_is_a_pointer_to_them() {
        let made = run(r#"void func_2(s32, s32);
s32 func_3(s32, s32, s32);
void func_1(s32 arg0, u32 arg1) {
    s32 next;
    s32 after;
    s32 row;
    u32 sp24;
    u32 i;

    i = 0;
    sp24 = arg1 - 1;
    if (arg1 != 0) {
        next = arg0;
        row = next;
        do {
            next += 0xC;
            i += 1;
            func_2(row, 1);
            row = next;
        } while (i < arg1);
    }
    i = 0;
    if (sp24 != 0) {
        after = 0x18;
        next = 0xC;
        row = arg0;
        do {
            func_3(row, arg0 + next, arg0 + after);
            after += 0xC;
            next += 0xC;
            i += 1;
            row += 0xC;
        } while (i < sp24);
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("s32 unk0[3];") && t.contains("Rec_arg0 *arg0") && t.contains("&arg0[i], 1") && t.contains("&arg0[i + 1]") && t.contains("&arg0[i + 2]") && t.contains("sp24 = arg1 - 1;") && t.contains("i < sp24")), "{made:#?}");
    }

    /// The nest inside a loop is written with products of its counters while the arms around it keep their jumps.
    #[test]
    fn an_inner_nest_is_rewritten_alone() {
        let made = run(r#"extern u8 D_80010000[];
void func_2(s32);
void func_1(s32 arg0, u8 *arg1, s32 arg2, s32 arg3) {
    s32 row;
    s32 col;
    s32 from;
    s32 to;
    s32 x;

    if (arg3 != 0) {
        if (arg0 != 0) {
            goto block_3;
        }
        goto block_2;
    }
    if (arg0 != 0) {
block_2:
        func_2(1);
    } else {
block_3:
        func_2(2);
    }
    x = 0;
    do {
        if (x != 3) {
            row = 0;
            from = x * 7;
            do {
                col = 0;
                to = row << 6;
loop_4:
                if (D_80010000[from + col] != 0) {
                    arg1[to + x] = D_80010000[from + col];
                }
                col += 1;
                to += 1;
                if (col < 0xD) {
                    goto loop_4;
                }
                row += 1;
                from += 0x1E0;
            } while (row < 0x16);
        }
        x += 1;
    } while (x < arg2);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("goto block_3;") && t.contains("row * 0x1E0") && t.contains("for (row = 0; row < 0x16; row++)") && t.contains("for (col = 0; col < 0xD; col++)") && t.contains("} while (x < arg2);")), "{made:#?}");
    }

    /// `v = bits & 3;` read only as `v + 3`, and `j = v + 3;` counting it down: one count.
    #[test]
    fn a_value_read_only_with_the_same_number_added_is_the_count() {
        let made = run(r#"extern s32 D_80010000[];
s32 func_1(u32 n, u32 max, s32 bits) {
    s32 v;
    u32 j;
    s32 *p;
    s32 last;

    last = 0;
    do {
        v = bits & 3;
        bits = bits >> 2;
        if (max < n + (v + 3)) {
            return 8;
        }
        if (v + 2 != -1) {
            p = &D_80010000[n];
            j = v + 2;
            do {
                *p = last;
                p += 1;
                j -= 1;
                n += 1;
            } while (j != -1);
        }
    } while (n < max);
    return 0;
}
"#, "");
        assert!(made.iter().any(|t| t.contains("j = (bits & 3) + 3;") && t.contains("max < n + j") && t.contains("j--") && !t.contains("v + ")), "{made:#?}");
    }

    /// Rows of three tables whose symbols lie four bytes apart, found through a byte offset a local holds and an `if` adds a
    /// row to, and a frame buffer filled through a byte cursor: records with two subscripts, read where they are used.
    #[test]
    fn a_byte_offset_in_a_local_is_written_where_it_is_added() {
        let made = run(r#"extern M2C_UNK D_80010000;
extern M2C_UNK D_80010004;
extern s32 D_80020000[];
void func_2(u8 *);
void func_1(s32 arg0, f32 arg1) {
    u8 sp10[128];
    s32 i;
    s32 at;
    s32 v;
    s32 row;
    s32 w;
    s32 next;
    f32 *to;
    f32 a;
    f32 b;

    next = (arg0 + 1) * 0x50;
    i = 0;
    at = 0;
    do {
        to = (f32 *) (sp10 + at);
        v = D_80020000[i] * 8;
        row = v + arg0 * 0x50;
        if (arg0 != 9) {
            v += next;
        }
        a = *(f32 *) ((s8 *) &D_80010000 + row);
        to[0] = a + (*(f32 *) ((s8 *) &D_80010000 + v) - a) * arg1;
        w = D_80020000[i] * 8;
        b = *(f32 *) ((s8 *) &D_80010004 + (w + arg0 * 0x50));
        to[1] = b + b * arg1;
        i += 1;
        at += 8;
    } while (i < 16);
    func_2(sp10);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("D_80010000[][10];") && t.contains("sp10[16];") && t.contains("sp10[i].unk0 = D_80010000[arg0][D_80020000[i]].unk0 + (D_80010000[arg0 != 9 ? arg0 + 1 : 0][D_80020000[i]].unk0 - D_80010000[arg0][D_80020000[i]].unk0) * arg1;") && t.contains("sp10[i].unk4 = D_80010000[arg0][D_80020000[i]].unk4 +")), "{made:#?}");
    }

    /// No loop at all: the fields of one record array named by symbols of their own, the row's offset in a local that stores
    /// to other symbols and to a packet leave alone, and what a search left around the reads.
    #[test]
    fn a_row_offset_in_a_local_makes_the_record_array() {
        let made = run(r#"static __inline__ s32 __repair_inline(s32 a) { return a; }
extern s32 D_80010000;
extern char D_80020000[];
extern char D_80020008[];
extern char D_8002000C[];
extern s32 D_80030000[];
extern s32 *D_80040000;
extern char D_80050000[];
void func_1(s32 arg0) {
    s32 at;
    s32 *p;

    p = D_80040000;
    at = D_80010000 * 0x70;
    p[0] = 7;
    *(s32 *)((u8 *)D_80020000 + at) = 1;
    {
        __typeof__((D_80030000[arg0]) + 0) held = D_80030000[arg0];
        *(s32 *)((u8 *)D_80020008 + at) = __repair_inline(held);
    }
    *(s32 *)((u8 *)D_8002000C + at) = (s32) &D_80050000 - (s32) &D_80040000;
}
"#, "");
        assert!(made.iter().any(|t| t.contains("D_80020000[D_80010000].unk0 = 1;") && t.contains("D_80020000[D_80010000].unk8 = ") && t.contains("D_80020000[D_80010000].unkC = ") && !t.contains("__typeof__") && !t.contains("[-")), "{made:#?}");
    }

    /// `sizeof(t[0])`, a member behind a `#define`, and a count kept in a float: read like the rest.
    #[test]
    fn sizeof_a_defined_member_and_a_float_count_are_read() {
        let made = run(r#"typedef struct { u8 pad0[0x14]; f32 unk14; } S_D_80010000;
#define D_80010000_unk14 (((S_D_80010000 *) D_80010000)->unk14)
typedef struct { f32 count; s16 n; } Obj;
typedef struct { s16 x; s16 y; s16 z; } Vert;
extern s32 D_80010000[];
void func_1(Obj *arg0, Vert *arg1) {
    s32 i;
    s16 *p;

    i = 0;
    p = (s16 *) arg1;
    do {
        ((Vert *) (i * (s32) sizeof(arg1[0]) + (s32) arg1))->y = p[2];
        arg0->count++;
        p += 3;
        i++;
    } while (i < 8);
    arg0->count += D_80010000_unk14;
}
"#, "");
        assert!(made.iter().any(|t| t.contains("arg1[i].y = arg1[i].z;") && t.contains("i < 8; i++") && t.contains("->unk14;")), "{made:#?}");
    }

    /// A pointer and a count that wrap together, and one stepped by four beside a count by four: read by the counts, with
    /// everything else as it was.
    #[test]
    fn a_pointer_that_wraps_with_its_count_is_read_by_the_count() {
        let made = run(r#"typedef struct { f32 x, y, z; } Vec;
typedef struct { Vec pts[10][64]; f32 size; } Trail;
typedef struct { s16 x, y; } Vtx;
void func_2(Vtx *, f32);
void func_1(Trail *arg0, Vtx *arg1, s32 arg2, s32 arg3) {
    s32 i;
    s32 j;
    s32 k;
    s32 count;
    Vec *p;
    Vtx *v;

    for (i = 0; i < 10; i++) {
        k = arg3;
        count = 0;
        p = &arg0->pts[i][k];
        v = arg1;
        for (j = 0; j < arg2; j++) {
            func_2(v, p->x);
            p++;
            k++;
            if (k == 30) {
                p = arg0->pts[i];
                k = 0;
            }
            func_2(v + 1, p->y);
            v += 4;
            count += 4;
        }
        func_2(arg1, count);
    }
}
"#, "");
        assert!(made.iter().any(|t| t.contains("func_2(&arg1[count], arg0->pts[i][k].x);") && t.contains("func_2(&arg1[count + 1], arg0->pts[i][k].y);") && t.contains("count += 4;") && !t.contains("p = ") && !t.contains("v = ")), "{made:#?}");
    }

    /// `{ u8 *bp = T; t = bp + i * 0x34; }` three times over, each read through a view of its own: one record.
    #[test]
    fn partial_views_of_one_row_are_one_record() {
        let made = run(r#"typedef struct { char pad0[0xC]; s32 mC; char pad10[4]; s16 m14; } Rec_a;
typedef struct { char pad0[4]; s32 m4; } Rec_b;
typedef struct { char pad0[0x16]; s16 m16; } Rec_c;
extern char D_80010000[];
extern s32 D_80020000;
void func_2(s32, s32);
void func_1(s32 arg0) {
    u8 *temp_s0;
    u8 *temp_s1;
    void *temp_s2;

    { u8 *bp = D_80010000; temp_s0 = bp + arg0 * 0x34; }
    func_2(((Rec_a *) temp_s0)->mC, ((Rec_a *) temp_s0)->m14);
    { u8 *bp = D_80010000; temp_s1 = bp + arg0 * 0x34; }
    D_80020000 = ((Rec_b *) temp_s1)->m4;
    temp_s2 = (u8 *) D_80010000 + arg0 * 0x34;
    func_2(((Rec_c *) temp_s2)->m16, 1);
}
"#, "");
        assert!(made.iter().any(|t| t.contains("func_2(D_80010000[arg0].unkC, D_80010000[arg0].unk14);") && t.contains("D_80020000 = D_80010000[arg0].unk4;") && t.contains("func_2(D_80010000[arg0].unk16, 1);")), "{made:#?}");
    }
    /// A place in a ring counted on in copies of one register, tested by its own name; a tail that counts down.
    #[test]
    fn the_search_loop_has_its_own_first_test() {
        let source = "typedef unsigned int u32; typedef int s32; typedef signed char s8;\nextern s32 *gRecs; extern u32 gN;\ns32 func_1(s32 cur) {\n    s32 *p;\n    u32 i;\n    if (cur == 0) {\n        i = 0;\n        if (gN != 0) {\n            p = gRecs;\nloop_55:\n            i += 1;\n            if ((*(s32 *)((s8 *)p + 4) == 0) || (*(s32 *)((s8 *)p + 0) == 0)) {\n                p += 23;\n                if (i < (u32) gN) {\n                    goto loop_55;\n                }\n            } else {\n                *(s32 *)((s8 *)p + 8) = 1;\n            }\n        }\n    }\n    return cur;\n}\n";
        let out = run(source, "");
        let want = "for (i = 0; i < (u32) gN; i++) {";
        let inside = format!("    if (cur == 0) {{\n        {want}\n            if (gRecs[i].unk4 != 0 && gRecs[i].unk0 != 0) {{");
        assert!(out.iter().any(|t| t.contains(&inside)), "{}", out.join("\n"));
        let early = format!("    if (cur != 0) {{\n        return cur;\n    }}\n    if (gN == 0) {{\n        return cur;\n    }}\n    p = (Rec_p *) gRecs;\n    {want}\n");
        assert!(out.iter().any(|t| t.contains(&early)), "{}", out.join("\n"));
    }

    /// The record the source declares stays, a pointer into a local record is set where it is read, a step of
    /// `sizeof(Item)` is a row, and what was just stored in a global is read through it.
    #[test]
    fn a_declared_record_stays_and_a_local_pointer_stands_where_it_is_read() {
        let source = r#"typedef int s32;
typedef float f32;
typedef struct { f32 x; f32 y; f32 z; } Vec;
typedef struct { s32 pad[7]; s32 rows; } Table;
typedef struct { s32 kind; Table *table; s32 count; } Item;
typedef struct { s32 n; Item s[5]; } Group;
extern Group gGroups[2];
extern Table *gTable;
extern f32 gScale[];
f32 func_1(s32 want) {
    s32 i;
    s32 at;
    f32 *vp;
    f32 *q;
    Vec vec;

    if (gGroups[0].n != 0) {
        vp = &vec.x;
        at = 0;
        i = 0;
        do {
            if (gGroups[0].s[i].kind == want) {
                gTable = gGroups[0].s[i].table;
                q = (f32 *) ((want << 4) + gGroups[0].s[i].table->rows);
                vec.x = q[0];
                vp[1] = q[1] * *(f32 *) ((s32) gScale + at);
                vp[2] = q[2];
                func_2(&vec);
            }
            at += sizeof(Vec);
            i++;
        } while (i < 5);
    }
    return 0.0f;
}
"#;
        let out = run(source, "");
        let all = out.join("\n");
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("extern Group gGroups[2];")), "{all}");
        assert!(out.iter().any(|t| t.contains("vec.x = q[0];\n                vp = &vec.x;\n                vp[1] = ")), "{all}");
        assert!(!all.contains("(&vec.x)[1]") && !all.contains("at += "), "{all}");
        assert!(out.iter().any(|t| t.contains("(want << 4) + gTable->unk1C")), "{all}");
    }

    /// A word global that holds an array's address is a pointer to its records, a row named for the next lines is read in
    /// place, and an out-parameter's one store makes no record.
    #[test]
    fn a_word_that_holds_an_address_is_a_pointer_to_records() {
        let source = r#"extern s32 gPoints;
extern s32 gSlots;
extern s32 gCount;
void func_1(s32 arg0, void *arg1, s32 *out) {
    f32 dx;
    f32 dy;
    f32 best;
    s32 i;
    void *p;

    *out = -1;
    best = 100.0f;
    for (i = 0; i < gCount; i++) {
        p = i * 6 + gPoints;
        dx = (f32) (*(s16 *) ((s8 *) p + 0) - *(s16 *) ((s8 *) arg1 + 0));
        dy = (f32) (*(s16 *) ((s8 *) p + 4) - *(s16 *) ((s8 *) arg1 + 4));
        if (dx * dx + dy * dy < best && *(s32 *) ((s8 *) (i * 0x10 + gSlots) + 0xC) != arg0) {
            best = dx * dx + dy * dy;
            *out = i;
        }
    }
}
"#;
        let out = run(source, "");
        let all = out.join("\n");
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("s32 *out)") && t.contains("*out = i;")), "{all}");
        assert!(out.iter().any(|t| t.contains("Rec_gPoints *gPoints;") && t.contains("gPoints[i].unk4 - ") && t.contains("gSlots[i].unkC != arg0")), "{all}");
        // a word that is also a number stays one
        let number = source.replace("*out = -1;", "*out = gSlots;");
        assert!(run(&number, "").iter().all(|t| t.contains("extern s32 gSlots;")), "{all}");
    }

    /// `m = p->m;` above the loop and again at its end: the loop reads `p->m`.
    #[test]
    fn a_member_loaded_again_is_read_in_place() {
        let source = r#"typedef struct { s32 n; s16 *v; } Mesh;
typedef struct { s32 id; Mesh *mesh; } Obj;
extern f32 gStep;
void func_1(Obj *obj) {
    Mesh *mesh;
    f32 step;
    s16 *q;
    s32 i;

    mesh = obj->mesh;
    i = 0;
    if (mesh->n > 0) {
        step = gStep;
        do {
            q = &mesh->v[i];
            *q = (s16) (*q * step);
            i++;
            mesh = obj->mesh;
        } while (i < mesh->n);
    }
}
"#;
        let out = run(source, "");
        assert!(out.iter().any(|t| t.contains("i < obj->mesh->n; i++)") && t.contains("obj->mesh->v)[i]") && !t.contains("    Mesh *mesh;")), "{}", out.join("\n"));
        // read after the store, the old value is another one
        let late = source.replace("            i++;\n", "            i++;\n            func_2(mesh);\n");
        assert!(run(&late, "").iter().all(|t| t.contains("func_2(mesh)")));
    }

    #[test]
    fn a_table_search_reads_the_table_where_the_draft_carried_its_key() {
        let source = r#"typedef int s32;
typedef struct { s32 id; s32 sound; } Snd;
typedef struct { s32 n; s32 made; } Actor;
extern Snd gSnd[];
s32 func_1(Actor *a, s32 want) {
    Snd *table;
    Snd *sound;
    s32 i;
    s32 id;
    s32 entry;
    s32 v;

    i = 0;
    if (gSnd[0].id != -1) {
        table = gSnd;
        id = a->n;
        sound = table;
        entry = sound->id;
scan:
        if (id == entry) {
            goto found;
        }
        sound++;
        entry = sound->id;
        i++;
        if (entry != -1) {
            goto scan;
        }
found:
        sound = (void *) (i * (s32) sizeof(table[0]) + (s32) table);
        v = 0;
        if (sound->id != -1) {
            v = sound->sound;
            goto store;
        }
    }
    v = 0;
store:
    a->made = v;
    return want;
}
"#;
        let out = run(source, "");
        let want = "    for (i = 0; gSnd[i].id != -1; i++) {\n        if (a->n == gSnd[i].id) {\n            break;\n        }\n    }\n    if (gSnd[i].id != -1) {\n        v = gSnd[i].sound;\n    } else {\n        v = 0;\n    }\n    a->made = v;\n";
        assert!(out.iter().any(|t| t.contains(want)), "{}", out.join("\n"));
        // a table the loop writes is read when the draft read it
        let stored = source.replace("        i++;\n", "        i++;\n        gSnd[i].id = want;\n");
        assert!(!run(&stored, "").iter().any(|t| t.contains("i++) {\n        if (a->n == gSnd[i].id)")));
    }

    #[test]
    fn a_position_is_one_local_and_a_count_down_stays_one() {
        let source = r#"extern u8 gFree[];
extern s32 gCount;
void func_1(void) {
    s32 var_s1;
    s32 var_s2;
    s32 var_s0;
    s32 var_s0_2;
    s32 var_v0;

    var_s1 = 0;
    var_s2 = 0;
    if (gCount > 0) {
        do {
            var_s0 = func_2(var_s1);
            *(s32 *)((s8 *)gFree + (var_s0 * 8)) = 0;
            var_s0_2 = var_s0 + 1;
            func_3(var_s1);
            if (var_s0_2 >= 4) {
                var_s0_2 -= 4;
            }
            *(s32 *)((s8 *)gFree + (var_s0_2 * 8)) = var_s2;
            var_s2 += 4;
            var_s1 += 1;
        } while (var_s1 < gCount);
    }
    var_v0 = 0xA0;
    do {
        *(s32 *)((s8 *)gFree + var_v0) = 1;
        var_v0 -= 8;
    } while (var_v0 >= 0);
}
"#;
        let made = aimed(source, "");
        assert!(made.iter().any(|t| t.contains("var_s0++;") || t.contains("var_s0 += 1;")), "{made:#?}");
        assert!(made.iter().any(|t| t.contains("if (var_s0 >= 4) {")), "{made:#?}");
        assert!(made.iter().any(|t| t.contains("= 0x14; ") && t.contains(">= 0; ") && t.contains("--) {")), "{made:#?}");
    }
    /// The neighbour four bytes on, declared as rows of two words, is the record's second member.
    #[test]
    fn a_neighbour_declared_as_rows_is_a_member() {
        let source = r#"extern u8 D_80010000[];
extern s32 D_80010004[][2];
extern s32 gCount;
void func_1(void) {
    s32 i;
    s32 k;

    i = 0;
    if (gCount > 0) {
        do {
            k = func_2(i);
            *(s32 *)((s8 *)D_80010000 + (k * 8)) = 0;
            D_80010004[k][0] = i;
            i += 1;
        } while (i < gCount);
    }
}
"#;
        let made = aimed(source, "");
        assert!(made.iter().any(|t| t.contains("D_80010000[k].unk0 = 0;") && t.contains("D_80010000[k].unk4 = i;")), "{made:#?}");
    }
}
