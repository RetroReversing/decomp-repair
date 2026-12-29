//! strided_symbols_one_record: symbols indexed a stride apart by one global counter, and the scalars around them, as one record.
//!
//! ```text
//! extern s32 D_80002004;  (and 2008, 200C, ..)      typedef struct { f32 m0; f32 m4; } OneElem0;
//! extern s16 D_80002054;                             typedef struct { .. OneElem0 a0[5]; s16 m50; } OneRecord;
//! t = D_80002054 * 0x10;                             extern OneRecord D_80002000;
//! *(f32 *) ((s8 *) &D_80002004 + t) = v;       ->    D_80002000.a0[D_80002000.m50].m0 = v;
//! base = &D_80002054 - 0x54;
//! ```
//!
//! cse relates addresses only inside one symbol, so a target that forms one object's address from another's (`addiu $v1, $v1,
//! -0x2C0` from the counter) or reloads the counter after a store to an element had them in one object. Every address is worked
//! out from the symbols' own addresses (their names, or the listing's `%hi`/`%lo` words) through the locals that only carry
//! products and pointers; such a local is read back only while nothing could have changed the counter (a call, a store to it or
//! through an unknown pointer). Pointer arithmetic the draft wrote on a wider symbol counts bytes only where the listing adds
//! that very number. A member is a float only where the source says so or the listing moves it with `swc1`/`lwc1`.
//!
//! Why no rule: the layout follows from every symbol and offset of the function at once.
use super::c_tree::{cast, id, map_kids, num, show, un, Ty, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "strided_symbols_one_record";
/// The widest object made: symbols further apart are not one record.
const REACH: i64 = 0x1000;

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

/// `c` + `n` times the counter; an address when `ptr`.
#[derive(Clone, PartialEq, Debug)]
struct V {
    c: i64,
    n: i64,
    /// Where the counter lies, when `n` isn't 0.
    at: i64,
    ptr: bool,
    /// Formed by adding bytes to a symbol the draft typed wider: so does whatever is added to it next.
    raw: bool,
}

struct Access {
    c: i64,
    n: i64,
    at: i64,
    /// `None`: only the address is used.
    ty: Option<Ty>,
    /// As it was written, for one that stays outside the record.
    was: E,
}

struct Seen<'a> {
    d: &'a Draft,
    asm: &'a str,
    address: BTreeMap<String, i64>,
    accesses: Vec<Access>,
    /// Locals that hold one constant address wherever they are read.
    held: BTreeMap<String, V>,
    failed: bool,
    /// What most accesses step by per count of the counter.
    stride: Option<i64>,
}

type State = BTreeMap<String, V>;

fn named_address(n: &str) -> Option<i64> {
    let at = n.rfind('_')? + 1;
    (n.len() - at == 8 && n[at..].starts_with('8')).then(|| i64::from_str_radix(&n[at..], 16).ok())?
}

/// Where the listing's symbols are, from the instruction words beside them.
fn listed(asm: &str) -> BTreeMap<String, i64> {
    let (mut high, mut low): (BTreeMap<&str, i64>, BTreeMap<&str, i64>) = Default::default();
    for line in asm.lines() {
        let Some((note, code)) = line.trim_start().strip_prefix("/*").and_then(|l| l.split_once("*/")) else { continue };
        let Some(word) = note.split_whitespace().last().filter(|w| w.len() == 8).and_then(|w| i64::from_str_radix(w, 16).ok()) else { continue };
        for (kind, to) in [("%hi(", &mut high), ("%lo(", &mut low)] {
            if let Some(n) = code.split_once(kind).and_then(|x| x.1.split_once(')')).map(|x| x.0).filter(|n| !n.contains(['+', '-', ' '])) {
                to.insert(n, word & 0xFFFF);
            }
        }
    }
    high.into_iter().filter_map(|(n, h)| low.get(n).map(|l| (n.to_string(), (h << 16) + if *l >= 0x8000 { l - 0x10000 } else { *l }))).collect()
}

fn hex(k: i64) -> String {
    if k < 0 { format!("-0x{:X}", -k) } else { format!("0x{k:X}") }
}

impl Seen<'_> {
    fn adds(&self, k: i64) -> bool {
        let (a, b) = (hex(k), k.to_string());
        self.asm.lines().any(|l| l.contains("addiu") && l.split(',').last().map(str::trim).is_some_and(|x| x == a || x == b))
    }

    fn global(&self, n: &str) -> Option<(i64, &Ty)> {
        if self.d.cx.is_local(n) {
            return None;
        }
        Some((*self.address.get(n)?, self.d.cx.unit.globals.get(n)?))
    }

    fn unknown(t: &Ty) -> bool {
        t.base.starts_with("M2C_UNK")
    }

    /// The bytes one step of pointer arithmetic on `e` counts, and whether the listing is to decide (a wider symbol's address).
    fn step(&self, e: &E) -> Option<(i64, bool)> {
        let mut x = e;
        while let E::Cast(t, a) = x {
            // m2c's pointer to something it knows nothing of counts bytes
            if t.ptr == 1 && Self::unknown(t) {
                return Some((1, false));
            }
            if t.ptr == 0 && t.dims.is_empty() {
                x = a;
                continue;
            }
            return Some((self.d.cx.unit_of(e)?, false));
        }
        if let E::Un("&", a) = x {
            if let E::Id(n) = &**a {
                let t = &self.d.cx.unit.globals.get(n.as_str())?;
                if Self::unknown(t) {
                    return Some((1, false));
                }
                return Some((self.d.cx.unit.size(t)?, true));
            }
        }
        if let E::Bin("+" | "-", a, b) = x {
            let pointer = |e: &E| self.d.cx.ty(e).is_some_and(|t| t.ptr > 0 || !t.dims.is_empty());
            return self.step(if pointer(a) { a } else { b });
        }
        if let E::Id(n) = x {
            if self.d.cx.name_type(n).is_some_and(|t| t.ptr == 1 && Self::unknown(&t)) {
                return Some((1, false));
            }
        }
        Some((self.d.cx.unit_of(e)?, false))
    }

    /// The value of `e` as an address or an integer sum, when it is one of constants, symbols and one counter.
    fn eval(&self, e: &E, st: &State) -> Option<V> {
        let cx = &self.d.cx;
        let flat = |c| Some(V { c, n: 0, at: 0, ptr: false, raw: false });
        match e {
            E::Num(v, _) => flat(*v),
            E::Id(n) if cx.is_local(n) => st.get(n).or_else(|| self.held.get(n)).cloned(),
            E::Id(n) => {
                let (a, t) = self.global(n)?;
                if !t.dims.is_empty() {
                    return Some(V { c: a, n: 0, at: 0, ptr: true, raw: false });
                }
                self.counter(a, t)
            }
            E::Un("&", x) => self.place(x, st).map(|v| V { ptr: true, ..v }),
            E::Un("*", p) => {
                let v = self.eval(p, st).filter(|v| v.ptr && v.n == 0)?;
                let t = cx.ty(e)?;
                self.counter(v.c, &t)
            }
            E::Cast(t, x) => {
                let t = cx.unit.plain(t);
                (t.ptr > 0 || matches!(t.base.as_str(), "s32" | "u32")).then(|| self.eval(x, st))?
            }
            E::Bin("*", a, b) => {
                let (x, y) = (self.eval(a, st)?, self.eval(b, st)?);
                let (x, k) = if y.n == 0 && !y.ptr { (x, y.c) } else if x.n == 0 && !x.ptr { (y, x.c) } else { return None };
                (!x.ptr).then(|| V { c: x.c * k, n: x.n * k, at: x.at, ptr: false, raw: false })
            }
            E::Bin("<<", a, b) => {
                let (x, k) = (self.eval(a, st)?, self.eval(b, st).filter(|v| v.n == 0 && !v.ptr && (0..16).contains(&v.c))?);
                (!x.ptr).then(|| V { c: x.c << k.c, n: x.n << k.c, at: x.at, ptr: false, raw: false })
            }
            E::Bin(op @ ("+" | "-"), a, b) => {
                let (x, y) = (self.eval(a, st)?, self.eval(b, st)?);
                if x.ptr && y.ptr || (*op == "-" && y.ptr) || (x.n != 0 && y.n != 0 && x.at != y.at) {
                    return None;
                }
                let sign = if *op == "-" { -1 } else { 1 };
                let (mut x, mut y) = (x, y);
                let mut raw = x.raw || y.raw;
                if x.ptr || y.ptr {
                    let held = if x.ptr { x.raw } else { y.raw };
                    let (from, other) = if x.ptr { (a, &mut y) } else { (b, &mut x) };
                    let (mut size, ask) = self.step(from)?;
                    // m2c adds bytes to a symbol it typed by one of its loads: the listing's own `addiu` says so
                    if ask && size > 1 && other.n == 0 && self.adds(sign * other.c) && !self.adds(sign * other.c * size) {
                        size = 1;
                        raw = true;
                    }
                    // a byte index the draft added to a symbol it typed wider: its step is the other accesses'
                    if ask && self.stride == Some(other.n) {
                        size = 1;
                        raw = true;
                    }
                    if held {
                        size = 1;
                    }
                    other.c *= size;
                    other.n *= size;
                }
                Some(V { c: x.c + sign * y.c, n: x.n + sign * y.n, at: if x.n != 0 { x.at } else { y.at }, ptr: x.ptr || y.ptr, raw })
            }
            _ => None,
        }
    }

    /// A load of an integer global at a constant address: it can be the counter.
    fn counter(&self, a: i64, t: &Ty) -> Option<V> {
        let t = self.d.cx.unit.plain(t);
        (t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s16" | "u16" | "s32" | "u32")).then_some(V { c: 0, n: 1, at: a, ptr: false, raw: false })
    }

    /// The address of an lvalue (`ptr` is left unset).
    fn place(&self, e: &E, st: &State) -> Option<V> {
        match e {
            E::Id(n) => self.global(n).map(|x| V { c: x.0, n: 0, at: 0, ptr: false, raw: false }),
            E::Un("*", p) => self.eval(p, st).filter(|v| v.ptr),
            E::Index(a, b) => {
                let x = self.eval(a, st).filter(|v| v.ptr)?;
                let y = self.eval(b, st).filter(|v| !v.ptr)?;
                let size = if x.raw { 1 } else { self.step(a)?.0 };
                (x.n == 0 || y.n == 0 || x.at == y.at).then(|| V { c: x.c + y.c * size, n: x.n + y.n * size, at: if x.n != 0 { x.at } else { y.at }, ptr: true, raw: x.raw })
            }
            _ => None,
        }
    }

    fn note(&mut self, v: V, ty: Option<Ty>, was: &E) -> E {
        // `cx` reads through the typedef; whether the draft knew the type at all is in the spelling
        let guessed = match was {
            E::Un("*", p) => matches!(&**p, E::Cast(t, _) if Self::unknown(t)),
            E::Id(n) => self.d.cx.unit.globals.get(n).is_some_and(Self::unknown),
            _ => false,
        };
        let ty = ty.map(|t| if guessed { Ty::of("M2C_UNK") } else { t });
        self.accesses.push(Access { c: v.c, n: v.n, at: v.at, ty, was: was.clone() });
        id(&format!("__at{}", self.accesses.len() - 1))
    }

    /// `e` with every place and address the function can name as a note.
    fn rw(&mut self, e: E, st: &State) -> E {
        match &e {
            E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) => {
                // a store inside an expression is not followed
                self.failed = true;
                e
            }
            E::Id(n) if self.d.cx.is_local(n) => match self.eval(&e, st).filter(|v| v.ptr) {
                Some(v) => {
                    let at = self.note(v, None, &e);
                    un("&", at)
                }
                None => e,
            },
            E::Id(n) => match self.global(n) {
                Some((a, t)) => {
                    let ty = t.clone();
                    if ty.dims.is_empty() {
                        self.note(V { c: a, n: 0, at: 0, ptr: false, raw: false }, Some(ty), &e)
                    } else {
                        let at = self.note(V { c: a, n: 0, at: 0, ptr: false, raw: false }, None, &e);
                        un("&", at)
                    }
                }
                None => e,
            },
            E::Un("*", _) | E::Index(..) => match (self.place(&e, st), self.d.cx.ty(&e)) {
                (Some(v), Some(t)) if t.dims.is_empty() && self.d.cx.unit.record(&t).is_none() => self.note(v, Some(t), &e),
                _ => map_kids(e, &mut |k| self.rw(k, st)),
            },
            E::Un("&", x) => match self.place(x, st) {
                Some(v) => {
                    let at = self.note(v, None, &e);
                    un("&", at)
                }
                None => map_kids(e, &mut |k| self.rw(k, st)),
            },
            E::Bin("+" | "-", ..) | E::Cast(..) => match self.eval(&e, st).filter(|v| v.ptr) {
                Some(v) => {
                    let at = self.note(v, None, &e);
                    un("&", at)
                }
                None => map_kids(e, &mut |k| self.rw(k, st)),
            },
            _ => map_kids(e, &mut |k| self.rw(k, st)),
        }
    }

    /// A whole integer stored through a pointer of unknown type keeps its bits when the member turns out a float; the value
    /// `0` is the same either way, and one read through such a pointer is the member itself.
    fn stored_word(&mut self, to: &E, value: &E, ty: Option<Ty>) {
        let Some(k) = noted(to).filter(|k| self.accesses[*k].ty.as_ref().is_some_and(Self::unknown)) else { return };
        let copied = noted(value).is_some_and(|j| self.accesses[j].ty.as_ref().is_some_and(Self::unknown));
        if !copied && !matches!(value, E::Num(0, _)) && ty.is_some_and(|t| !t.is_float() && t.ptr == 0) {
            self.accesses[k].ty = Some(Ty::of("s32"));
        }
    }

    /// Forgets what a write could change: everything that reads the counter at `at`, or any counter.
    fn forget(st: &mut State, at: Option<i64>) {
        st.retain(|_, v| v.n == 0 || at.is_some_and(|a| v.at != a));
    }

    fn after_calls(e: &E, st: &mut State) {
        let mut calls = false;
        super::c_tree::walk(e, &mut |x| calls |= matches!(x, E::Call(..)));
        if calls {
            Self::forget(st, None);
        }
    }

    /// A loop can come round with any counter: only what reads none holds inside it and after it.
    fn looped(&mut self, b: &mut Vec<S>, c: Option<&mut E>, st: &mut State) {
        Self::forget(st, None);
        let mut inside = st.clone();
        super::c_tree::each_expr(b, &mut |e| {
            if let E::Asg(_, a, _) = e {
                if let E::Id(n) = &**a {
                    inside.remove(n);
                    st.remove(n);
                }
            }
        });
        self.list(b, &mut inside);
        if let Some(c) = c {
            Self::forget(&mut inside, None);
            let new = self.rw(std::mem::replace(c, E::Num(0, String::new())), &inside);
            *c = new;
        }
    }

    /// Returns whether the list can end only by leaving (`goto`, `return`, `break`, `continue`).
    fn list(&mut self, b: &mut Vec<S>, st: &mut State) -> bool {
        for s in b.iter_mut() {
            let hole = E::Num(0, String::new());
            match s {
                S::Expr(E::Asg(op, a, v)) => {
                    let value = self.eval(v, st);
                    let had = self.d.cx.ty(v);
                    // an element's address held in a local is only read where the local is: there is its use
                    let carried = *op == "=" && matches!(&**a, E::Id(n) if self.d.cx.is_local(n)) && value.as_ref().is_some_and(|x| x.n != 0);
                    if !carried {
                        let new = self.rw(std::mem::replace(&mut **v, hole.clone()), st);
                        Self::after_calls(&new, st);
                        **v = new;
                    }
                    match &**a {
                        E::Id(n) if self.d.cx.is_local(n) => {
                            match value {
                                Some(x) if *op == "=" => {
                                    st.insert(n.clone(), x);
                                }
                                _ => {
                                    st.remove(n);
                                }
                            };
                        }
                        _ => {
                            let to = self.place(a, st).or_else(|| match &**a {
                                E::Mem(..) => None,
                                _ => None,
                            });
                            let new = self.rw(std::mem::replace(&mut **a, hole), st);
                            **a = new;
                            self.stored_word(a, v, had);
                            match to {
                                // a write at a known place changes only a counter that lies there
                                Some(x) if x.n == 0 => Self::forget(st, Some(x.c)),
                                Some(_) => {}
                                None => Self::forget(st, None),
                            }
                        }
                    }
                }
                S::Expr(e) => {
                    let new = self.rw(std::mem::replace(e, hole), st);
                    Self::after_calls(&new, st);
                    *e = new;
                }
                S::Return(e) => {
                    if let Some(e) = e {
                        let new = self.rw(std::mem::replace(e, hole), st);
                        *e = new;
                    }
                    return true;
                }
                S::Goto(_) | S::Break | S::Continue => return true,
                S::Label(_) | S::Case(_) | S::Default => st.clear(),
                S::If(c, a, b) => {
                    let new = self.rw(std::mem::replace(c, hole), st);
                    Self::after_calls(&new, st);
                    *c = new;
                    let (mut x, mut y) = (st.clone(), st.clone());
                    let (left, right) = (self.list(a, &mut x), self.list(b, &mut y));
                    *st = match (left, right) {
                        (true, false) => y,
                        (false, true) => x,
                        _ => {
                            x.retain(|k, v| y.get(k) == Some(v));
                            x
                        }
                    };
                }
                S::Block(b) => {
                    if self.list(b, st) {
                        st.clear();
                    }
                }
                S::Decl(v) if v.iter().all(|v| v.init.is_none()) => {}
                S::Raw(_) => {}
                S::Loop(b) => self.looped(b, None, st),
                S::While(c, b) | S::Do(b, c) => self.looped(b, Some(c), st),
                // the other statements are left to the passes that make them
                _ => self.failed = true,
            }
        }
        false
    }
}

/// Locals assigned once in the whole function, to an address that reads no counter.
fn constant_locals(s: &Seen) -> BTreeMap<String, V> {
    let mut sets: BTreeMap<String, Vec<E>> = BTreeMap::new();
    super::c_tree::each_expr(&s.d.body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().push(if *op == "=" { (**v).clone() } else { num(0) });
            }
        }
        E::Un("&" | "++" | "--", a) | E::Post(_, a) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().extend([num(0), num(0)]);
            }
        }
        _ => {}
    });
    let none = State::new();
    sets.into_iter()
        .filter(|(n, v)| s.d.cx.is_local(n) && v.len() == 1)
        .filter_map(|(n, v)| Some((n, s.eval(&v[0], &none).filter(|v| v.ptr && v.n == 0)?)))
        .collect()
}

/// The names the statements read: all but the target of a plain assignment.
fn reads(body: &mut Vec<S>) -> BTreeSet<String> {
    let mut read = BTreeSet::new();
    super::c_tree::each(body, &mut |s| match s {
        S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(_)) => super::c_tree::walk(v, &mut |x| {
            if let E::Id(n) = x {
                read.insert(n.clone());
            }
        }),
        s => super::c_tree::own(s).into_iter().for_each(|e| {
            super::c_tree::walk(e, &mut |x| {
                if let E::Id(n) = x {
                    read.insert(n.clone());
                }
            })
        }),
    });
    read
}

/// Takes out the assignments of carriers: the locals something read before the rewrite and nothing reads after it. A
/// local never read (a draft's stack word, stored and left) is not the rewrite's to remove: the target stores it.
fn drop_unread(body: &mut Vec<S>, carriers: &BTreeSet<String>) {
    loop {
        let read = reads(body);
        fn go(b: &mut Vec<S>, gone: &dyn Fn(&str) -> bool, any: &mut bool) {
            b.retain(|s| {
                let out = matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if gone(n)) && pure(v));
                *any |= out;
                !out
            });
            for s in b {
                super::c_tree::bodies_mut(s).into_iter().for_each(|x| go(x, gone, any));
            }
        }
        let mut any = false;
        go(body, &|n| carriers.contains(n) && !read.contains(n), &mut any);
        if !any {
            return;
        }
    }
}

fn pure(e: &E) -> bool {
    !matches!(e, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)) && super::c_tree::kids(e).into_iter().all(pure)
}

/// The members of one element, or the scalars of the record: what lies at each offset.
type Members = BTreeMap<i64, Ty>;

struct Array {
    start: i64,
    len: i64,
    members: Members,
}

struct Layout {
    base: i64,
    stride: i64,
    counter: i64,
    arrays: Vec<Array>,
    scalars: Members,
}

/// The type a member has, from every access of its bytes and from the listing.
fn member_type(seen: &[(Option<&Ty>, &E)], s: &Seen) -> Option<Ty> {
    let cx = &s.d.cx;
    let typed: Vec<Ty> = seen.iter().filter_map(|x| x.0).filter(|t| !Seen::unknown(t)).map(|t| cx.unit.plain(t)).collect();
    let moved = seen.iter().any(|x| {
        let mut names = vec![];
        super::c_tree::walk(x.1, &mut |e| {
            if let E::Id(n) = e {
                if s.address.contains_key(n) {
                    names.push(format!("%lo({n})("));
                }
            }
        });
        s.asm.lines().any(|l| (l.contains("swc1") || l.contains("lwc1")) && names.iter().any(|n| l.contains(n.as_str())))
    });
    if typed.iter().any(|t| t.base == "f32" && t.ptr == 0) || (moved && typed.iter().all(|t| t.ptr == 0 && cx.unit.size(t) == Some(4))) {
        return Some(Ty::of("f32"));
    }
    let mut sizes: Vec<i64> = typed.iter().filter_map(|t| cx.unit.size(t)).collect();
    sizes.dedup();
    match (sizes.len(), typed.first()) {
        (0, _) => Some(Ty::of(match seen.iter().find_map(|x| x.0).and_then(|t| if Seen::unknown(t) { Some(4) } else { cx.unit.size(t) }) {
            Some(1) => "u8",
            Some(2) => "s16",
            Some(4) => "s32",
            _ => return None,
        })),
        (1, Some(t)) => Some(t.clone()),
        _ => None,
    }
}

fn layout(s: &Seen) -> Option<Layout> {
    let size = |t: &Ty| s.d.cx.unit.size(t);
    let strided: Vec<&Access> = s.accesses.iter().filter(|a| a.n != 0).collect();
    let (stride, counter) = (strided.first()?.n, strided.first()?.at);
    if stride < 4 || stride > 0x200 || strided.iter().any(|a| a.n != stride || a.at != counter) {
        return None;
    }
    // the data: each element's first byte read or written starts an array
    let mut data: Vec<i64> = strided.iter().filter(|a| a.ty.is_some()).map(|a| a.c).collect();
    data.sort();
    data.dedup();
    let mut starts: Vec<i64> = vec![];
    for c in &data {
        if starts.last().map_or(true, |f| c - f >= stride) {
            starts.push(*c);
        }
    }
    let first = *starts.first()?;
    // two arrays, or a symbol of its own for each of two members: less is what the other record modules make
    let symbols: BTreeSet<String> = strided.iter().map(|a| show(&a.was)).collect();
    if starts.len() < 2 && symbols.len() < 2 {
        return None;
    }
    // the next thing that is not an element: where an array ends
    let typed_fixed: Vec<i64> = s.accesses.iter().filter(|a| a.n == 0 && a.ty.is_some()).map(|a| a.c).collect();
    let mut arrays = vec![];
    for (i, &start) in starts.iter().enumerate() {
        let next = starts.get(i + 1).copied().unwrap_or_else(|| {
            std::iter::once(counter).chain(typed_fixed.iter().copied()).filter(|c| *c >= start + stride).min().unwrap_or(start + stride)
        });
        // a constant element beyond the counter is no element
        let next = if counter > start { next.min(counter) } else { next };
        let len = (next - start) / stride;
        if len < 1 {
            return None;
        }
        arrays.push(Array { start, len, members: Members::new() });
    }
    let end = arrays.iter().map(|a| a.start + a.len * stride).max()?.max(counter + 4);
    // the base: the lowest of the arrays and of the addresses the draft forms by adding to or taking from a symbol
    let formed = s.accesses.iter().filter(|a| a.n == 0 && !matches!(a.was, E::Id(_))).map(|a| a.c);
    let lowest_scalar = s.accesses.iter().filter(|a| a.n == 0).map(|a| a.c).filter(|c| *c < first && first - c < 0x300).min();
    let base = formed.filter(|c| *c <= first && first - c < REACH).chain(lowest_scalar).min().unwrap_or(first).min(counter);
    if end - base > REACH || first - base > REACH {
        return None;
    }
    // what lies at each place
    let mut places: BTreeMap<(usize, i64), Vec<(Option<&Ty>, &E)>> = BTreeMap::new();
    let mut fixed: BTreeMap<i64, Vec<(Option<&Ty>, &E)>> = BTreeMap::new();
    for a in &s.accesses {
        let inside = arrays.iter().position(|x| a.c >= x.start && a.c < x.start + x.len * stride);
        if a.n != 0 {
            match inside {
                Some(i) if a.c - arrays[i].start < stride => places.entry((i, a.c - arrays[i].start)).or_default().push((a.ty.as_ref(), &a.was)),
                _ if a.ty.is_some() => return None,
                // an element before or after: the address alone
                _ => {
                    if !arrays.iter().any(|x| (a.c - x.start).rem_euclid(stride) == 0 && (a.c - x.start).abs() <= stride) {
                        return None;
                    }
                }
            }
        } else if a.c >= base && a.c < end {
            match inside {
                Some(i) => places.entry((i, (a.c - arrays[i].start) % stride)).or_default().push((a.ty.as_ref(), &a.was)),
                None => fixed.entry(a.c - base).or_default().push((a.ty.as_ref(), &a.was)),
            }
        } else if !matches!(a.was, E::Id(_) | E::Un("&", _)) {
            return None;
        }
    }
    // arrays with members at the same offsets hold the same element: what one of them shows of a member holds for all
    let shape = |i: usize, places: &BTreeMap<(usize, i64), Vec<(Option<&Ty>, &E)>>| places.keys().filter(|k| k.0 == i).map(|k| k.1).collect::<BTreeSet<i64>>();
    let shapes: Vec<BTreeSet<i64>> = (0..arrays.len()).map(|i| shape(i, &places)).collect();
    for i in 0..arrays.len() {
        for k in shapes[i].clone() {
            let all: Vec<(Option<&Ty>, &E)> = (0..arrays.len()).filter(|j| shapes[*j] == shapes[i]).flat_map(|j| places.get(&(j, k)).cloned().unwrap_or_default()).collect();
            let t = if all.iter().any(|x| x.0.is_some()) { member_type(&all, s)? } else { Ty::of("u8") };
            arrays[i].members.insert(k, t);
        }
    }
    let mut scalars = Members::new();
    for (k, seen) in &fixed {
        if base + k == counter {
            continue;
        }
        let t = if seen.iter().any(|x| x.0.is_some()) { member_type(seen, s)? } else { Ty::of("u8") };
        scalars.insert(*k, t);
    }
    let counted = s.accesses.iter().filter(|a| a.n == 0 && a.c == counter).find_map(|a| a.ty.clone()).map(|t| s.d.cx.unit.plain(&t));
    let counted = counted.filter(|t| !Seen::unknown(t)).unwrap_or_else(|| Ty::of("s16"));
    if scalars.insert(counter - base, counted).is_some() {
        return None;
    }
    let apart = |m: &Members, limit: i64| {
        let mut end = 0;
        m.iter().all(|(k, t)| {
            let z = size(t).unwrap_or(1);
            let fits = *k >= end && k % z == 0 && k + z <= limit;
            end = k + z;
            fits
        })
    };
    if !arrays.iter().all(|a| apart(&a.members, stride)) || !apart(&scalars, REACH) {
        return None;
    }
    // no scalar inside an array
    if scalars.keys().any(|k| arrays.iter().any(|a| base + k >= a.start && base + k < a.start + a.len * stride)) {
        return None;
    }
    Some(Layout { base, stride, counter, arrays, scalars })
}

fn members(m: &Members, to: i64, s: &Seen) -> String {
    let mut t = String::new();
    let mut end = 0;
    for (k, ty) in m {
        let z = s.d.cx.unit.size(ty).unwrap_or(1);
        if (end + z - 1) / z * z < *k {
            t.push_str(&format!("    u8 pad{end:X}[0x{:X}];\n", k - end));
        }
        t.push_str(&format!("    {};\n", ty.declare(&format!("m{k:X}"))));
        end = k + z;
    }
    if end < to {
        t.push_str(&format!("    u8 pad{end:X}[0x{:X}];\n", to - end));
    }
    t
}

impl Layout {
    /// Whether `e` spells a member of the record that is a `f32`.
    fn float_member(&self, e: &E, name: &str) -> bool {
        let E::Mem(of, m, false) = e else { return false };
        let at = |members: &Members| members.iter().any(|(k, t)| format!("m{k:X}") == *m && *t == Ty::of("f32"));
        match &**of {
            E::Id(n) => n == name && at(&self.scalars),
            E::Index(a, _) => matches!(&**a, E::Mem(_, field, false) if self.arrays.iter().any(|x| format!("a{:X}", x.start - self.base) == *field && at(&x.members))),
            _ => false,
        }
    }

    fn declarations(&self, name: &str, s: &Seen) -> Vec<String> {
        let mut out = vec![];
        let mut elements: Vec<(String, usize)> = vec![];
        let mut fields: Vec<(i64, String, i64)> = vec![];
        for a in &self.arrays {
            let body = members(&a.members, self.stride, s);
            let n = match elements.iter().find(|e| e.0 == body) {
                Some(e) => e.1,
                None => {
                    elements.push((body.clone(), elements.len()));
                    out.push(format!("typedef struct {{\n{body}}} OneElement{};", elements.len() - 1));
                    elements.len() - 1
                }
            };
            let at = a.start - self.base;
            fields.push((at, format!("OneElement{n} a{at:X}[{}]", a.len), a.len * self.stride));
        }
        for (k, t) in &self.scalars {
            fields.push((*k, t.declare(&format!("m{k:X}")), s.d.cx.unit.size(t).unwrap_or(1)));
        }
        fields.sort();
        let mut text = "typedef struct {\n".to_string();
        let mut end = 0;
        for (at, field, z) in fields {
            if at > end {
                text.push_str(&format!("    u8 pad{end:X}[0x{:X}];\n", at - end));
            }
            text.push_str(&format!("    {field};\n"));
            end = at + z;
        }
        out.push(format!("{text}}} OneRecord;\nextern OneRecord {name};"));
        out
    }

    fn mem(e: E, k: i64) -> E {
        E::Mem(Box::new(e), format!("m{k:X}"), false)
    }

    /// The member at an access; its address when `addr`.
    fn spell(&self, a: &Access, name: &str, s: &Seen, addr: bool) -> Option<E> {
        let cx = &s.d.cx;
        let inside = |c: i64| self.arrays.iter().find(|x| c >= x.start && c < x.start + x.len * self.stride);
        let element = |x: &Array, index: E| E::Index(Box::new(E::Mem(Box::new(id(name)), format!("a{:X}", x.start - self.base), false)), Box::new(index));
        let count = Self::mem(id(name), self.counter - self.base);
        let at = |m: E, t: &Ty| -> E {
            if addr {
                return un("&", m);
            }
            match &a.ty {
                // a stack word the draft typed `s32` keeps its bits
                // any other type the draft wrote: its width, sign and bits are what it says
                Some(had) if !Seen::unknown(had) && cx.unit.plain(had) != *t => {
                    un("*", cast(cx.unit.plain(had).pointer(), un("&", m)))
                }
                _ => m,
            }
        };
        if a.n != 0 {
            let (x, off, k) = match inside(a.c).filter(|x| a.c - x.start < self.stride) {
                Some(x) => (x, a.c - x.start, 0),
                None => {
                    let x = self.arrays.iter().find(|x| (a.c - x.start).rem_euclid(self.stride) == 0 && (a.c - x.start).abs() <= self.stride)?;
                    (x, 0, (a.c - x.start) / self.stride)
                }
            };
            let index = match k {
                0 => count,
                k if k > 0 => E::Bin("+", Box::new(count), Box::new(num(k))),
                k => E::Bin("-", Box::new(count), Box::new(num(-k))),
            };
            let e = element(x, index);
            if addr && off == 0 {
                return Some(un("&", e));
            }
            let t = x.members.get(&off)?;
            return Some(at(Self::mem(e, off), t));
        }
        if let Some(x) = inside(a.c) {
            let (i, off) = ((a.c - x.start) / self.stride, (a.c - x.start) % self.stride);
            let e = element(x, num(i));
            if addr && off == 0 {
                return Some(un("&", e));
            }
            let t = x.members.get(&off)?;
            return Some(at(Self::mem(e, off), t));
        }
        let k = a.c - self.base;
        let t = self.scalars.get(&k)?;
        Some(at(Self::mem(id(name), k), t))
    }
}

fn noted(e: &E) -> Option<usize> {
    match e {
        E::Id(n) => n.strip_prefix("__at")?.parse().ok(),
        _ => None,
    }
}

/// The notes as members; those outside the record as they were written.
fn spelled(e: E, l: &Layout, name: &str, s: &Seen, failed: &mut bool) -> E {
    let outside = |a: &Access| a.n == 0 && !l.scalars.contains_key(&(a.c - l.base)) && !l.arrays.iter().any(|x| a.c >= x.start && a.c < x.start + x.len * l.stride);
    if let E::Un("&", x) = &e {
        if let Some(a) = noted(x).map(|k| &s.accesses[k]) {
            if outside(a) {
                return a.was.clone();
            }
            return l.spell(a, name, s, true).unwrap_or_else(|| {
                *failed = true;
                e.clone()
            });
        }
    }
    if let Some(a) = noted(&e).map(|k| &s.accesses[k]) {
        if outside(a) {
            return a.was.clone();
        }
        return l.spell(a, name, s, false).unwrap_or_else(|| {
            *failed = true;
            e.clone()
        });
    }
    map_kids(e, &mut |k| spelled(k, l, name, s, failed))
}

/// Where the source declares `n`, when it does so once and names it nowhere else above the function.
fn declared(above: &str, n: &str) -> Option<(usize, usize)> {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let at: Vec<usize> = above.match_indices(n).map(|m| m.0).filter(|&k| !word(above[..k].chars().last()) && !word(above[k + n.len()..].chars().next())).collect();
    let [at] = at[..] else { return None };
    let from = above[..at].rfind(['\n', ';']).map_or(0, |k| k + 1);
    let to = at + above[at..].find(';')? + 1;
    let line = &above[from..to];
    (line.trim_start().starts_with("extern ") && !line.contains([',', '(', '{', '\n'])).then_some((from, to))
}

/// `a = v; b = v;` to members of the record as `b = a = v;`, where `v` is a local or a number: read once or twice it is one value.
fn chain(b: &mut Vec<S>, name: &str, locals: &BTreeSet<String>) -> usize {
    fn member(e: &E, name: &str) -> bool {
        match e {
            E::Id(n) => n == name,
            E::Mem(a, _, false) => member(a, name),
            E::Index(a, _) => member(a, name),
            _ => false,
        }
    }
    let mut made = 0;
    let mut i = 0;
    while i + 1 < b.len() {
        if let (S::Expr(E::Asg("=", a, v)), S::Expr(E::Asg("=", c, w))) = (&b[i], &b[i + 1]) {
            let once = matches!(&**v, E::Id(n) if locals.contains(n)) || matches!(&**v, E::Num(..) | E::Flt(_));
            if once && v == w && a != c && member(a, name) && member(c, name) {
                let value = E::Asg("=", a.clone(), v.clone());
                b[i] = S::Expr(E::Asg("=", c.clone(), Box::new(value)));
                b.remove(i + 1);
                made += 1;
            }
        }
        i += 1;
    }
    for s in b {
        made += super::c_tree::bodies_mut(s).into_iter().map(|x| chain(x, name, locals)).sum::<usize>();
    }
    made
}

/// A stack word nothing writes and the draft typed as an integer, which the listing loads with `lwc1`: a float, so its store to a
/// float member needs no cast that keeps its bits.
fn stack_floats(body: &mut Vec<S>, d: &mut Draft, asm: &str, l: &Layout, name: &str) {
    let loaded = |n: &str| {
        let Some(at) = n.strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok()) else { return false };
        let at = format!("0x{at:X}($sp)");
        asm.lines().any(|l| l.contains("lwc1") && l.split(',').last().map(str::trim) == Some(at.as_str()))
    };
    let mut written = BTreeSet::new();
    super::c_tree::each_expr(body, &mut |e| {
        if let E::Asg(_, a, _) | E::Un("&" | "++" | "--", a) | E::Post(_, a) = e {
            if let E::Id(n) = &**a {
                written.insert(n.clone());
            }
        }
    });
    let floats: BTreeSet<String> = d.locals.iter().filter(|v| v.ty == Ty::of("s32") && v.init.is_none() && !written.contains(&v.name) && loaded(&v.name)).map(|v| v.name.clone()).collect();
    // every use is such a store, or retyping would change what the others compute
    let kept = |e: &E| -> Option<E> {
        let E::Asg("=", to, v) = e else { return None };
        let E::Id(n) = &**v else { return None };
        let E::Un("*", p) = &**to else { return None };
        let E::Cast(t, a) = &**p else { return None };
        let E::Un("&", m) = &**a else { return None };
        (floats.contains(n) && *t == Ty::of("s32").pointer()).then(|| E::Asg("=", m.clone(), v.clone()))
    };
    for n in &floats {
        let (mut uses, mut stores) = (0, 0);
        super::c_tree::each_expr(body, &mut |e| {
            uses += matches!(e, E::Id(x) if x == n) as usize;
            stores += matches!(&kept(e).unwrap_or_else(|| e.clone()), E::Asg("=", to, v) if **v == id(n) && l.float_member(to, name)) as usize;
        });
        if uses == 0 || uses != stores {
            continue;
        }
        fn go(e: E, n: &str, kept: &dyn Fn(&E) -> Option<E>) -> E {
            match kept(&e) {
                Some(k) if matches!(&k, E::Asg(_, _, v) if **v == id(n)) => k,
                _ => map_kids(e, &mut |x| go(x, n, kept)),
            }
        }
        super::c_tree::map_body(body, &mut |e| go(e, n, &kept));
        d.locals.iter_mut().filter(|v| v.name == *n).for_each(|v| v.ty = Ty::of("f32"));
    }
}

fn made(source: &[char], mut d: Draft, asm: &str) -> Option<Vec<Text>> {
    let above: String = source[..d.func.start].iter().collect();
    if above.contains("OneRecord") {
        return None;
    }
    let mut address: BTreeMap<String, i64> = d.cx.unit.globals.keys().filter_map(|n| Some((n.clone(), named_address(n)?))).collect();
    for (n, a) in listed(asm) {
        address.entry(n).or_insert(a);
    }
    // only what this source declares itself
    address.retain(|n, _| declared(&above, n).is_some());
    let read = |stride| {
        let mut body = d.body.clone();
        let mut s = Seen { d: &d, asm, address: address.clone(), accesses: vec![], held: BTreeMap::new(), failed: false, stride };
        s.held = constant_locals(&s);
        s.list(&mut body, &mut State::new());
        (body, s)
    };
    let (mut body, mut s) = read(None);
    let mut steps: BTreeMap<i64, usize> = BTreeMap::new();
    s.accesses.iter().filter(|a| a.n != 0).for_each(|a| *steps.entry(a.n).or_default() += 1);
    if steps.len() > 1 {
        let most = steps.iter().max_by_key(|x| (*x.1, -x.0)).map(|x| *x.0);
        (body, s) = read(most);
    }
    if s.failed {
        return None;
    }
    // an address the sums could not consume would now step by the member's size
    let mut stepped = false;
    super::c_tree::each_expr(&body, &mut |e| {
        let pointer = |k: &E| matches!(k, E::Un("&", x) if noted(x).is_some());
        if matches!(e, E::Bin("+" | "-", ..) | E::Index(..) | E::Mem(..) | E::Un("*", _) | E::Cast(..)) {
            stepped |= super::c_tree::kids(e).into_iter().any(pointer);
        }
    });
    if stepped {
        return None;
    }
    let l = layout(&s)?;
    let name = format!("D_{:08X}", l.base);
    let used: BTreeSet<&String> = s.address.iter().filter(|(_, a)| l.scalars.contains_key(&(**a - l.base)) || l.arrays.iter().any(|x| **a >= x.start && **a < x.start + x.len * l.stride)).map(|x| x.0).collect();
    if used.len() < 3 || (d.cx.unit.globals.contains_key(&name) && !used.contains(&name)) {
        return None;
    }
    let mut failed = false;
    super::c_tree::map_body(&mut body, &mut |e| spelled(e, &l, &name, &s, &mut failed));
    if failed {
        return None;
    }
    let locals: BTreeSet<String> = d.locals.iter().map(|v| v.name.clone()).collect();
    let was_read = reads(&mut d.body.clone());
    drop_unread(&mut body, &locals.intersection(&was_read).cloned().collect());
    let held: BTreeSet<String> = locals.iter().cloned().chain(d.func.params.iter().map(|p| p.name.clone())).collect();
    let records = l.declarations(&name, &s);
    let mut cuts: Vec<(usize, usize)> = used.iter().filter_map(|n| declared(&above, n)).collect();
    cuts.sort();
    cuts.dedup();
    // a member's symbol that something still names stays as it is: two declarations of one object would not link alike
    let mut left = false;
    super::c_tree::each_expr(&body, &mut |e| {
        if let E::Id(n) = e {
            left |= used.contains(n) && *n != name;
        }
    });
    if left {
        return None;
    }
    d.above.extend(records);
    stack_floats(&mut body, &mut d, asm, &l, &name);
    let mut chained = body.clone();
    let mut bodies = vec![body];
    if chain(&mut chained, &name, &held) > 0 {
        bodies.insert(0, chained);
    }
    let mut out = vec![];
    for body in bodies {
        d.body = body;
        let text: String = render(source, &d).into_iter().collect();
        let mut kept = String::new();
        let mut from = 0;
        for (a, b) in &cuts {
            kept.push_str(&text[from..*a]);
            from = *b;
        }
        kept.push_str(&text[from..]);
        out.push(cs(&kept));
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(d) = load_plain(source, header, &n) else { return vec![] };
    made(source, d, &listing).into_iter().flatten().filter(|m| m != source).map(|m| (cs(FAMILY), m)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "strided_symbols_one_record.variants" {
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

    const DRAFT: &str = "extern M2C_UNK D_80002000;\nextern f32 D_80002004;\nextern M2C_UNK D_80002008;\nextern f32 D_80002040;\nextern s16 D_8000207C;\nvoid use(void *);\nvoid step(f32 arg0) {\n    s32 t;\n    s32 v;\n    void *base;\n\n    base = &D_8000207C - 0x7C;\n    t = D_8000207C * 0xC;\n    *((f32 *) ((s8 *) &D_80002004 + t)) = arg0;\n    *((M2C_UNK *) ((s8 *) &D_80002008 + t)) = D_80002004;\n    *((f32 *) ((s8 *) &D_80002040 + t)) = arg0;\n    v = D_8000207C * 2;\n    *((f32 *) ((s8 *) base + 0x44 + ((v + D_8000207C) * 4))) = arg0;\n    use(&D_80002000 + (D_8000207C * 0xC) + 0x34);\n}\n";

    const ASM: &str = "/* 0 80001000 E4200000 */  swc1 $f0, %lo(D_80002008)($at)\n/* 4 80001004 2463FF84 */  addiu $v1, $v1, -0x7C\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("step"), &[], &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn strided_symbols_and_the_counter_are_one_record() {
        let out = all(DRAFT, ASM);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("D_80002000.a40[D_80002000.m7C].m4 = D_80002000.a40[D_80002000.m7C].m0 = arg0;"), "{}", out[0]);
        let one = &out[1];
        assert!(one.contains("extern OneRecord D_80002000;") && one.contains("OneElement0 a4[5];") && one.contains("s16 m7C;"), "{one}");
        assert!(one.contains("D_80002000.a4[D_80002000.m7C].m0 = arg0;"), "{one}");
        assert!(one.contains("D_80002000.a4[D_80002000.m7C].m4 = D_80002000.a4[0].m0;"), "{one}");
        assert!(one.contains("D_80002000.a40[D_80002000.m7C].m4 = arg0;"), "{one}");
        // one element before the second array
        assert!(one.contains("use(&D_80002000.a40[D_80002000.m7C - 1]);"), "{one}");
        assert!(!one.contains("base") && !one.contains("t = ") && !one.contains("v = ") && !one.contains("D_80002040"), "{one}");
    }

    #[test]
    fn equal_stores_in_a_row_are_offered_chained() {
        let twice = DRAFT.replace("    *((f32 *) ((s8 *) &D_80002040 + t)) = arg0;\n", "    *((f32 *) ((s8 *) &D_80002040 + t)) = arg0;\n    *((f32 *) ((s8 *) &D_80002004 + t)) = arg0;\n");
        let out = all(&twice, ASM);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("D_80002000.a4[D_80002000.m7C].m0 = D_80002000.a40[D_80002000.m7C].m0 = arg0;"), "{}", out[0]);
    }

    #[test]
    fn a_stack_word_the_listing_loads_as_a_float_is_one() {
        let word = DRAFT.replace("    s32 v;\n", "    s32 v;\n    s32 sp20;\n").replace("*((f32 *) ((s8 *) &D_80002040 + t)) = arg0;", "*((s32 *) ((s8 *) &D_80002040 + t)) = sp20;\n    *((f32 *) ((s8 *) &D_80002040 + t)) = arg0;");
        let loaded = format!("{ASM}/* 8 80001008 C7A00020 */  lwc1 $f0, 0x20($sp)\n");
        assert!(all(&word, &loaded)[1].contains("f32 sp20;") && all(&word, &loaded)[1].contains("D_80002000.a40[D_80002000.m7C].m0 = sp20;"));
        assert!(all(&word, ASM)[1].contains("*(s32 *) &D_80002000.a40[D_80002000.m7C].m0 = sp20;"));
    }

    #[test]
    fn an_integer_stored_through_an_unknown_pointer_keeps_its_bits() {
        let int = DRAFT.replace("*((M2C_UNK *) ((s8 *) &D_80002008 + t)) = D_80002004;", "*((M2C_UNK *) ((s8 *) &D_80002008 + t)) = 7;");
        assert!(all(&int, ASM)[1].contains("*(s32 *) &D_80002000.a4[D_80002000.m7C].m4 = 7;"), "{}", all(&int, ASM)[1]);
    }

    #[test]
    fn a_product_is_not_read_back_past_a_call() {
        // `t` would still index a symbol that is now a member: nothing is offered
        let called = DRAFT.replace("    v = D_8000207C * 2;\n", "    use(0);\n    *((f32 *) ((s8 *) &D_80002040 + t)) = arg0;\n    v = D_8000207C * 2;\n");
        assert!(all(&called, ASM).is_empty(), "{:?}", all(&called, ASM));
    }

    #[test]
    fn a_word_stored_and_never_read_keeps_its_store() {
        let stored = DRAFT.replace("    s32 v;\n", "    s32 v;\n    s16 sp20;\n").replace("    use(", "    sp20 = 5;\n    use(");
        let out = all(&stored, ASM);
        assert!(out[1].contains("sp20 = 5;") && !out[1].contains("v = "), "{}", out[1]);
    }

    #[test]
    fn one_array_of_one_symbol_is_left() {
        let one = "extern f32 D_80002004;\nextern s16 D_8000207C;\nvoid step(f32 arg0) {\n    *((f32 *) ((s8 *) &D_80002004 + (D_8000207C * 0xC))) = arg0;\n}\n";
        assert!(all(one, "").is_empty());
    }
}
