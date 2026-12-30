//! Rust-only repair: a run of statements a function has twice or more, the same up to a value or two and the names of its own
//! locals, as one `static __inline__` function called in each place.
//!
//! ```c
//! if (p->n < MAX) {                            static __inline__ void f_block(Path *p, s16 value) {
//!     for (i = 0; i < p->cur; i++)                 s16 buf[0x100]; u16 i;
//!         buf[i] = p->route[i];           ->       if (p->n < MAX) { ... buf[i++] = value; ... }
//!     buf[i++] = v; ...                        }
//! }                                            ...
//! ... the same again with w ...                f_block(p, v); ... f_block(p, w);
//! ```
//!
//! GCC 2.7.2 gives each inlined copy its own registers and frame words, works its arguments out ahead of it, and copies a
//! narrow parameter once more; the block written out over the function's own locals shares them. An N64 game's list
//! insertion of 40 lines, written twice: 2170 written out, 575 as the inline with a `s32` value, 0 with a `s16` one.
//!
//! The locals only the copies use move into the function; what the copies only read, and the values they differ in, are its
//! parameters (a word that differs also as `s16` and `u16`); one local set first in the block and read after it is its result.
//! A block that returns, jumps out, or sets anything else that is read later is left.
//!
//! A local record the copies touch only by member (`lo.x` in one, `hi.x` in the other) is handed over by address: the helper
//! writes `lo->x` and each call passes `&lo` or `&hi`, which reaches the same object, so the program is unchanged.
//!
//! Rule capability considered: a back-reference compares equal text. Two blocks equal but for a value in the middle and renamed
//! temporaries, and which locals live only in them, need the syntax tree. `repeated_call_inline_helper` takes runs of calls to one
//! function, `if_else_arms_shared_tail_inline_helper` the tail of two arms.
use super::c_tree::{asg, bodies, each, each_expr, id, kids, map_body, map_kids, own, print, read, rewritten, un, uses, walk, Ty, Unit, E, S};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_block_inline",
    families: &["repeated_block_inline"],
    needs: &["source", "name", "header", "flags"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_block_inline";
/// Expression nodes and statements a copy holds, at least: below this a macro or an expression's helper is likelier.
const NODES: usize = 24;
const STATEMENTS: usize = 3;
const HOLES: usize = 2;
const PARAMS: usize = 6;
const BLOCKS: usize = 3;
const LONGEST: usize = 600;

pub(super) type Names = BTreeSet<String>;

/// A place in the function: which of its statement lists, and where in it.
type Place = (usize, usize);

fn lists<'a>(body: &'a Vec<S>, out: &mut Vec<&'a Vec<S>>) {
    out.push(body);
    for s in body {
        for b in bodies(s) {
            lists(b, out);
        }
    }
}

fn count(body: &[S]) -> (usize, usize) {
    let (mut nodes, mut statements) = (0, 0);
    each(body, &mut |_| statements += 1);
    each_expr(body, &mut |_| nodes += 1);
    (nodes, statements)
}

/// The variable a place belongs to: `a` of `a`, `a.x` and `a[i]`, none for what a pointer reaches.
fn root<'a>(e: &'a E, types: &BTreeMap<String, Ty>) -> Option<&'a str> {
    match e {
        E::Id(n) => Some(n),
        E::Mem(a, _, false) => root(a, types),
        E::Index(a, _) => root(a, types).filter(|n| types.get(*n).is_some_and(|t| !t.dims.is_empty())),
        _ => None,
    }
}

/// What the statements set, and whose address they take.
fn touched(body: &[S], types: &BTreeMap<String, Ty>) -> (Names, Names) {
    let (mut set, mut addressed) = (Names::new(), Names::new());
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => set.extend(root(a, types).map(str::to_string)),
        E::Un("&", a) => addressed.extend(root(a, types).map(str::to_string)),
        _ => {}
    });
    each(body, &mut |s| {
        if let S::Decl(vars) = s {
            set.extend(vars.iter().map(|v| v.name.clone()));
        }
    });
    (set, addressed)
}

/// Whether evaluation, read in order, sets `name` before it reads it.
fn set_first(body: &[S], name: &str) -> bool {
    fn first(e: &E, name: &str) -> Option<bool> {
        if let E::Asg("=", a, b) = e {
            if matches!(&**a, E::Id(n) if n == name) {
                return first(b, name).or(Some(true));
            }
        }
        if matches!(e, E::Id(n) if n == name) {
            return Some(false);
        }
        kids(e).into_iter().find_map(|k| first(k, name))
    }
    fn within(body: &[S], name: &str) -> Option<bool> {
        body.iter().find_map(|s| match s {
            S::Do(b, c) => within(b, name).or_else(|| first(c, name)),
            S::For(a, c, n, b) => a.iter().chain(c).find_map(|e| first(e, name)).or_else(|| within(b, name)).or_else(|| n.as_ref().and_then(|e| first(e, name))),
            S::Decl(vars) if vars.iter().any(|v| v.name == name) => Some(true),
            _ => own(s).into_iter().find_map(|e| first(e, name)).or_else(|| bodies(s).into_iter().find_map(|b| within(b, name))),
        })
    }
    within(body, name).unwrap_or(false)
}

/// Statements that leave the run, or that a function of its own can't hold.
fn leaves(body: &[S]) -> bool {
    fn out(body: &[S], in_loop: bool, in_switch: bool) -> bool {
        body.iter().any(|s| match s {
            S::Return(_) | S::Goto(_) | S::Label(_) | S::Raw(_) => true,
            S::Case(_) | S::Default => !in_switch,
            S::Break => !in_loop && !in_switch,
            S::Continue => !in_loop,
            S::Switch(_, b) => out(b, in_loop, true),
            S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) => out(b, true, false),
            _ => bodies(s).into_iter().any(|b| out(b, in_loop, in_switch)),
        })
    }
    out(body, false, false) || body.iter().any(|s| matches!(s, S::Decl(_)))
}

pub(super) fn quiet(e: &E) -> bool {
    let mut quiet = true;
    walk(e, &mut |x| quiet &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Str(_) | E::Init(_)));
    quiet
}

/// Two runs read side by side into one: what differs becomes a parameter, a local each sets for itself keeps the first's name.
pub(super) struct Merge<'a> {
    pub(super) set: [&'a Names; 2],
    /// The first run's own locals and what the second calls them.
    pub(super) pairs: BTreeMap<String, String>,
    pub(super) holes: Vec<(E, E)>,
    /// How many values may differ.
    pub(super) most: usize,
}

pub(super) fn hole(k: usize) -> String {
    format!("value{}", if k == 0 { String::new() } else { (k + 1).to_string() })
}

impl Merge<'_> {
    fn name(&mut self, a: &str, b: &str) -> bool {
        if !self.set[0].contains(a) || !self.set[1].contains(b) {
            return a == b && !self.set[0].contains(a) && !self.set[1].contains(b);
        }
        match self.pairs.get(a) {
            Some(other) => other == b,
            None if self.pairs.values().any(|v| v == b) => false,
            None => {
                self.pairs.insert(a.to_string(), b.to_string());
                true
            }
        }
    }

    fn differ(&mut self, a: &E, b: &E) -> Option<E> {
        let mine = |e: &E, set: &Names| set.iter().any(|n| uses(e, n));
        if !quiet(a) || !quiet(b) || mine(a, self.set[0]) || mine(b, self.set[1]) {
            return None;
        }
        let k = self.holes.iter().position(|(x, y)| x == a && y == b).unwrap_or(self.holes.len());
        if k == self.holes.len() {
            if k == self.most {
                return None;
            }
            self.holes.push((a.clone(), b.clone()));
        }
        Some(id(&hole(k)))
    }

    /// `place`: the expression is written to or its address taken, so it can't be a value handed over.
    pub(super) fn e(&mut self, a: &E, b: &E, place: bool) -> Option<E> {
        let kept = (self.pairs.clone(), self.holes.clone());
        if let Some(e) = self.same(a, b, place) {
            return Some(e);
        }
        (self.pairs, self.holes) = kept;
        if place {
            return None;
        }
        self.differ(a, b)
    }

    fn b(&mut self, a: &E, b: &E, place: bool) -> Option<Box<E>> {
        self.e(a, b, place).map(Box::new)
    }

    fn same(&mut self, a: &E, b: &E, place: bool) -> Option<E> {
        Some(match (a, b) {
            (E::Num(x, _), E::Num(y, _)) if x == y => a.clone(),
            (E::Flt(x), E::Flt(y)) | (E::Str(x), E::Str(y)) if x == y => a.clone(),
            (E::Id(x), E::Id(y)) if self.name(x, y) => a.clone(),
            (E::SizeOf(x), E::SizeOf(y)) if x == y => a.clone(),
            (E::Un(o, x), E::Un(p, y)) if o == p => E::Un(o, self.b(x, y, matches!(*o, "&" | "++" | "--"))?),
            (E::Post(o, x), E::Post(p, y)) if o == p => E::Post(o, self.b(x, y, true)?),
            (E::Bin(o, x, z), E::Bin(p, y, w)) if o == p => E::Bin(o, self.b(x, y, false)?, self.b(z, w, false)?),
            (E::Asg(o, x, z), E::Asg(p, y, w)) if o == p => E::Asg(o, self.b(x, y, true)?, self.b(z, w, false)?),
            (E::Comma(x, z), E::Comma(y, w)) => E::Comma(self.b(x, y, false)?, self.b(z, w, false)?),
            (E::Index(x, z), E::Index(y, w)) => E::Index(self.b(x, y, place)?, self.b(z, w, false)?),
            (E::Mem(x, m, r), E::Mem(y, n, q)) if m == n && r == q => E::Mem(self.b(x, y, place && !r)?, m.clone(), *r),
            (E::Cast(t, x), E::Cast(u, y)) if t == u => E::Cast(t.clone(), self.b(x, y, false)?),
            (E::Tern(x, z, v), E::Tern(y, w, u)) => E::Tern(self.b(x, y, false)?, self.b(z, w, false)?, self.b(v, u, false)?),
            (E::Call(f, xs), E::Call(g, ys)) if f == g && xs.len() == ys.len() => {
                let args = xs.iter().zip(ys).map(|(x, y)| self.e(x, y, false)).collect::<Option<Vec<_>>>()?;
                E::Call(f.clone(), args)
            }
            (E::Init(xs), E::Init(ys)) if xs == ys => a.clone(),
            _ => return None,
        })
    }

    fn list(&mut self, a: &[S], b: &[S]) -> Option<Vec<S>> {
        if a.len() != b.len() {
            return None;
        }
        a.iter().zip(b).map(|(x, y)| self.s(x, y)).collect()
    }

    fn maybe(&mut self, a: &Option<E>, b: &Option<E>) -> Option<Option<E>> {
        match (a, b) {
            (None, None) => Some(None),
            (Some(a), Some(b)) => self.e(a, b, false).map(Some),
            _ => None,
        }
    }

    fn s(&mut self, a: &S, b: &S) -> Option<S> {
        Some(match (a, b) {
            (S::Expr(x), S::Expr(y)) => S::Expr(self.same(x, y, false)?),
            (S::If(c, x, z), S::If(d, y, w)) => S::If(self.e(c, d, false)?, self.list(x, y)?, self.list(z, w)?),
            (S::Loop(x), S::Loop(y)) => S::Loop(self.list(x, y)?),
            (S::Block(x), S::Block(y)) => S::Block(self.list(x, y)?),
            (S::While(c, x), S::While(d, y)) => S::While(self.e(c, d, false)?, self.list(x, y)?),
            (S::Do(x, c), S::Do(y, d)) => S::Do(self.list(x, y)?, self.e(c, d, false)?),
            (S::For(p, c, n, x), S::For(q, d, m, y)) => S::For(self.maybe(p, q)?, self.maybe(c, d)?, self.maybe(n, m)?, self.list(x, y)?),
            (S::Switch(c, x), S::Switch(d, y)) => S::Switch(self.e(c, d, false)?, self.list(x, y)?),
            (S::Case(x), S::Case(y)) if x == y => a.clone(),
            (S::Default, S::Default) | (S::Break, S::Break) | (S::Continue, S::Continue) => a.clone(),
            (S::Decl(x), S::Decl(y)) if x.len() == y.len() => {
                let mut out = x.clone();
                for (v, w) in out.iter_mut().zip(y) {
                    if v.ty != w.ty || v.storage != w.storage || !self.name(&v.name, &w.name) {
                        return None;
                    }
                    v.init = self.maybe(&v.init, &w.init)?;
                }
                S::Decl(out)
            }
            _ => return None,
        })
    }
}

/// Whether the statements name `name` only as the record of a member (`name.x`), never whole.
fn only_members(body: &[S], name: &str) -> bool {
    let (mut all, mut member) = (0, 0);
    each_expr(body, &mut |e| match e {
        E::Id(n) if n == name => all += 1,
        E::Mem(a, _, false) if matches!(&**a, E::Id(n) if n == name) => member += 1,
        _ => {}
    });
    all > 0 && all == member
}

/// `name.x` as `name->x`, wherever the expression says it.
fn by_address(e: E, name: &str) -> E {
    match e {
        E::Mem(a, m, false) if matches!(&*a, E::Id(n) if n == name) => E::Mem(a, m, true),
        e => map_kids(e, &mut |k| by_address(k, name)),
    }
}

/// How often each name is written in the statements.
fn mentions(body: &[S]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *out.entry(n.clone()).or_default() += 1;
        }
    });
    out
}

struct Found {
    /// The function's statements, its parameters (name, type) and the locals it declares.
    body: Vec<S>,
    params: Vec<(String, Ty)>,
    result: Option<(String, Ty)>,
    locals: Vec<(String, Ty)>,
    /// Which parameters are values that differ.
    holes: usize,
    /// Where each copy is, how long, and its call.
    places: Vec<(Place, S)>,
    len: usize,
    weight: usize,
}

struct Reader<'a> {
    unit: &'a Unit,
    body: &'a [S],
    lists: Vec<&'a Vec<S>>,
    types: BTreeMap<String, Ty>,
    whole: BTreeMap<String, usize>,
    /// The locals declared at the top, which can move.
    movable: Names,
}

impl Reader<'_> {
    fn run(&self, at: Place, len: usize) -> &[S] {
        &self.lists[at.0][at.1..at.1 + len]
    }

    fn merged(&self, a: Place, b: Place, len: usize) -> Option<(Vec<S>, BTreeMap<String, String>, Vec<(E, E)>)> {
        let (x, y) = (self.run(a, len), self.run(b, len));
        let local = |names: Names| names.into_iter().filter(|n| self.types.contains_key(n)).collect::<Names>();
        let ((one, _), (two, _)) = (touched(x, &self.types), touched(y, &self.types));
        let (one, two) = (local(one), local(two));
        let mut m = Merge { set: [&one, &two], pairs: BTreeMap::new(), holes: vec![], most: HOLES };
        let body = m.list(x, y)?;
        Some((body, m.pairs, m.holes))
    }

    /// The type a value is handed over in, when the text says it.
    fn type_of(&self, e: &E) -> Option<Ty> {
        let word = |b: &str| Ty { base: b.to_string(), ..Ty::default() };
        Some(match e {
            E::Num(..) => word("s32"),
            E::Flt(f) => word(if f.ends_with(['f', 'F']) { "f32" } else { "f64" }),
            E::Cast(t, _) => t.clone(),
            E::Id(n) => {
                let mut t = self.types.get(n).or_else(|| self.unit.globals.get(n))?.clone();
                match t.dims.len() {
                    0 => {}
                    1 => {
                        t.dims.clear();
                        t.ptr += 1;
                    }
                    _ => return None,
                }
                if t.func.is_some() || t.ptr == 0 && self.unit.records.contains_key(&self.unit.plain(&t).base) {
                    return None;
                }
                t
            }
            _ => return None,
        })
    }

    fn found(&self, a: Place, b: Place, len: usize) -> Option<Found> {
        let (body, pairs, holes) = self.merged(a, b, len)?;
        let first = self.run(a, len);
        let (nodes, statements) = count(first);
        if nodes < NODES || statements < STATEMENTS || leaves(first) {
            return None;
        }
        // (the other names the pattern takes elsewhere: every copy is read against the first)
        let mut places = vec![(a, pairs.keys().map(|k| (k.clone(), k.clone())).collect::<BTreeMap<_, _>>(), holes.iter().map(|h| h.0.clone()).collect::<Vec<_>>())];
        places.push((b, pairs, holes.iter().map(|h| h.1.clone()).collect()));
        for l in 0..self.lists.len() {
            for at in 0..(self.lists[l].len() + 1).saturating_sub(len) {
                let here = (l, at);
                if places.iter().any(|(p, ..)| p.0 == l && p.1 < at + len && at < p.1 + len) {
                    continue;
                }
                let Some((again, pairs, others)) = self.merged(a, here, len) else { continue };
                if again == body && others.iter().zip(&holes).all(|(o, h)| o.0 == h.0) && !leaves(self.run(here, len)) {
                    places.push((here, pairs, others.into_iter().map(|h| h.1).collect()));
                }
            }
        }
        places.sort_by_key(|p| p.0);
        let mut inside: BTreeMap<String, usize> = BTreeMap::new();
        for (p, ..) in &places {
            for (n, k) in mentions(self.run(*p, len)) {
                *inside.entry(n).or_default() += k;
            }
        }
        let addressed = touched(first, &self.types).1;
        let mut declared = Names::new();
        each(&body, &mut |s| {
            if let S::Decl(vars) = s {
                declared.extend(vars.iter().map(|v| v.name.clone()));
            }
        });
        let own: Vec<&String> = places[0].1.keys().filter(|n| !declared.contains(*n)).collect();
        let (mut result, mut locals, mut records) = (None, vec![], vec![]);
        let ty = |n: &String| self.types.get(n).cloned();
        for n in own {
            let t = ty(n)?;
            // Each copy's name for it lives in the copies alone, or one is what comes out of them.
            let names: Names = places.iter().map(|(_, pairs, _)| pairs.get(n).cloned()).collect::<Option<_>>()?;
            if names.iter().any(|m| ty(m).is_none_or(|u| u != t)) {
                return None;
            }
            if names.iter().all(|m| self.whole.get(m) == inside.get(m) && self.movable.contains(m)) && (!t.dims.is_empty() || addressed.contains(n) || set_first(&body, n)) {
                locals.push((n.clone(), t));
                continue;
            }
            let record = t.ptr == 0 && t.dims.is_empty() && self.unit.records.contains_key(&self.unit.plain(&t).base);
            if record && !declared.contains(n) && only_members(first, n) {
                records.push((n.clone(), t));
                continue;
            }
            let sets = body.iter().find(|s| own_mention(s, n));
            let given = matches!(sets, Some(S::Expr(E::Asg("=", l, r))) if matches!(&**l, E::Id(m) if m == n) && !uses(r, n));
            if result.is_some() || !given || addressed.contains(n) || !t.dims.is_empty() || self.type_of(&id(n)).is_none() {
                return None;
            }
            result = Some((n.clone(), t));
        }
        let mut params: Vec<(String, Ty)> = vec![];
        let mut bad = false;
        each_expr(&body, &mut |e| {
            let E::Id(n) = e else { return };
            if params.iter().any(|p| p.0 == *n) || !self.types.contains_key(n) || places[0].1.contains_key(n) {
                return;
            }
            match self.type_of(e).filter(|_| !addressed.contains(n)) {
                Some(t) => params.push((n.clone(), t)),
                None => bad = true,
            }
        });
        for (k, h) in holes.iter().enumerate() {
            let types: Vec<Ty> = places.iter().filter_map(|p| self.type_of(&p.2[k])).collect();
            // (a name the function has already, or values of two kinds)
            let number = |t: &Ty| t.ptr == 0 && !matches!(self.unit.plain(t).base.as_str(), "f32" | "float" | "f64" | "double");
            if self.whole.contains_key(&hole(k)) || types.len() != places.len() || types.iter().any(|t| number(t) != number(&types[0]) || !number(t) && *t != types[0]) {
                return None;
            }
            let wide = Ty { base: "s32".to_string(), ..Ty::default() };
            let t = if types.iter().all(|t| *t == types[0]) || !number(&types[0]) { types[0].clone() } else { wide };
            let _ = h;
            params.push((hole(k), t));
        }
        if bad || params.len() + records.len() > PARAMS {
            return None;
        }
        let plain = params.len() - holes.len();
        let mut body = body;
        for (n, _) in &records {
            map_body(&mut body, &mut |e| by_address(e, n));
        }
        let calls = places
            .iter()
            .map(|(p, pairs, values)| {
                let held = records.iter().map(|(n, _)| un("&", id(&pairs[n])));
                let args = held.chain(params[..plain].iter().map(|(n, _)| id(n))).chain(values.iter().cloned()).collect();
                let call = E::Call(Box::new(id("")), args);
                let call = match &result {
                    Some((n, _)) => asg(id(&pairs[n]), call),
                    None => S::Expr(call),
                };
                (*p, call)
            })
            .collect::<Vec<_>>();
        // (the records first, in the order of the arguments above)
        let params = records.into_iter().map(|(n, t)| (n, t.pointer())).chain(params).collect();
        Some(Found { body, params, result, locals, holes: holes.len(), weight: nodes * (places.len() - 1), places: calls, len })
    }

    /// The longest runs that occur again, the ones that save the most first.
    fn blocks(&self) -> Vec<Found> {
        let all: Vec<Place> = (0..self.lists.len()).flat_map(|l| (0..self.lists[l].len()).map(move |k| (l, k))).collect();
        if all.len() > LONGEST {
            return vec![];
        }
        let mut out: Vec<Found> = vec![];
        for (x, &a) in all.iter().enumerate() {
            for &b in &all[x + 1..] {
                let (left, right) = (self.lists[a.0].len() - a.1, self.lists[b.0].len() - b.1);
                let most = left.min(right).min(if a.0 == b.0 { b.1 - a.1 } else { usize::MAX });
                // One further back starts longer.
                if a.1 > 0 && b.1 > 0 && (a.0 != b.0 || b.1 - a.1 > most) && self.merged((a.0, a.1 - 1), (b.0, b.1 - 1), 1).is_some() && self.merged((a.0, a.1 - 1), (b.0, b.1 - 1), most + 1).is_some() {
                    continue;
                }
                if self.merged(a, b, 1).is_none() {
                    continue;
                }
                let long = (1..=most).take_while(|&n| self.merged(a, b, n).is_some()).last().unwrap_or(0);
                // (a shorter run where the longest also sets something read later)
                if let Some(found) = (1..=long).rev().take(8).find_map(|n| self.found(a, b, n)) {
                    out.push(found);
                }
            }
        }
        out.sort_by_key(|f| std::cmp::Reverse(f.weight));
        let mut kept: Vec<Found> = vec![];
        for f in out {
            // (the same statements, or some inside the other's: a guard's body beside the guard)
            let inside = |p: &Place, len: usize, q: &Found| q.places.iter().any(|(r, _)| r.0 == p.0 && r.1 < p.1 + len && p.1 < r.1 + q.len || self.under(*r, q.len, p.0) || self.under(*p, len, r.0));
            if kept.len() < BLOCKS && !kept.iter().any(|k| f.places.iter().any(|(p, _)| inside(p, f.len, k))) {
                kept.push(f);
            }
        }
        kept
    }

    /// Whether the list `l` is in a statement of the run.
    fn under(&self, at: Place, len: usize, l: usize) -> bool {
        let mut held = vec![];
        self.run(at, len).iter().flat_map(bodies).for_each(|b| lists(b, &mut held));
        held.iter().any(|b| std::ptr::eq(*b, self.lists[l]))
    }

    fn replaced(&self, body: &[S], found: &Found, name: &str) -> Vec<S> {
        let mut out = vec![];
        let list = self.lists.iter().position(|l| std::ptr::eq(l.as_slice(), body));
        let mut k = 0;
        while k < body.len() {
            if let Some((_, call)) = found.places.iter().find(|(p, _)| Some(p.0) == list && p.1 == k) {
                let mut call = call.clone();
                if let S::Expr(E::Asg(_, _, c)) = &mut call {
                    named(c, name);
                } else if let S::Expr(c) = &mut call {
                    named(c, name);
                }
                out.push(call);
                k += found.len;
                continue;
            }
            let again = |b: &Vec<S>| self.replaced(b, found, name);
            out.push(match &body[k] {
                S::If(c, a, b) => S::If(c.clone(), again(a), again(b)),
                S::Loop(b) => S::Loop(again(b)),
                S::While(c, b) => S::While(c.clone(), again(b)),
                S::Do(b, c) => S::Do(again(b), c.clone()),
                S::For(a, c, n, b) => S::For(a.clone(), c.clone(), n.clone(), again(b)),
                S::Switch(c, b) => S::Switch(c.clone(), again(b)),
                S::Block(b) => S::Block(again(b)),
                s => s.clone(),
            });
            k += 1;
        }
        out
    }
}

fn named(call: &mut E, name: &str) {
    if let E::Call(f, _) = call {
        **f = id(name);
    }
}

fn own_mention(s: &S, name: &str) -> bool {
    let mut found = false;
    each_expr(std::slice::from_ref(s), &mut |e| found |= matches!(e, E::Id(n) if n == name));
    found
}

/// IDO's C front end has no inline functions.
pub(super) fn no_inline(flags: &[String]) -> bool {
    flags.iter().any(|f| f == "-non_shared" || f == "-Xcpluscomm" || f.starts_with("-Wab,"))
}

/// `flags`: the compiler's.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[String]) -> Vec<(Vec<char>, Vec<char>)> {
    if no_inline(flags) {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else {
        return vec![];
    };
    let mut types: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let (mut movable, mut twice) = (Names::new(), false);
    for s in &func.body {
        if let S::Decl(vars) = s {
            movable.extend(vars.iter().filter(|v| v.storage.is_empty() && v.init.is_none()).map(|v| v.name.clone()));
        }
    }
    each(&func.body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars.iter().filter(|v| v.storage != "extern") {
                twice |= types.insert(v.name.clone(), v.ty.clone()).is_some_and(|t| t != v.ty);
            }
        }
    });
    if twice || !unit.local.is_empty() {
        return vec![];
    }
    let mut all = vec![];
    lists(&func.body, &mut all);
    let reader = Reader { unit: &unit, body: &func.body, lists: all, types, whole: mentions(&func.body), movable };
    let text: String = source.iter().collect();
    let mut helper = format!("{name}_block");
    while text.contains(&helper) {
        helper.push('_');
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for found in reader.blocks() {
        let mut body = reader.replaced(reader.body, &found, &helper);
        let left = mentions(&body);
        // The locals the copies had for themselves are gone from the function.
        for s in &mut body {
            if let S::Decl(vars) = s {
                vars.retain(|v| left.contains_key(&v.name) || !reader.movable.contains(&v.name) || !reader.whole.contains_key(&v.name));
            }
        }
        body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
        let after = rewritten(source, &unit, &func, &body);
        let last = found.params.len().checked_sub(1).filter(|_| found.holes > 0);
        let word = last.is_some_and(|k| {
            let t = unit.plain(&found.params[k].1);
            t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32" | "int" | "unsigned int" | "long" | "unsigned long" | "s16" | "u16" | "short" | "unsigned short")
        });
        let mut kinds: Vec<Option<&str>> = vec![None];
        if word {
            kinds.extend([Some("s16"), Some("u16"), Some("s32")]);
        }
        for kind in kinds {
            let mut params = found.params.clone();
            if let (Some(base), Some(k)) = (kind, last) {
                if params[k].1.base == base {
                    continue;
                }
                params[k].1 = Ty { base: base.to_string(), ..Ty::default() };
            }
            let head = params.iter().map(|(n, t)| t.declare(n)).collect::<Vec<_>>().join(", ");
            let gives = found.result.as_ref().map_or("void ".to_string(), |(_, t)| t.declare("").trim_end().to_string() + " ");
            let mut text = format!("static __inline__ {gives}{helper}({}) {{\n", if head.is_empty() { "void" } else { &head });
            for (n, t) in found.locals.iter().chain(&found.result) {
                text.push_str(&format!("    {};\n", t.declare(n)));
            }
            if !found.locals.is_empty() || found.result.is_some() {
                text.push('\n');
            }
            print(&found.body, 1, &mut text);
            if let Some((n, _)) = &found.result {
                text.push_str(&format!("    return {n};\n"));
            }
            text.push_str("}\n\n");
            let mut child = after[..func.start].to_vec();
            child.extend(text.chars());
            child.extend_from_slice(&after[func.start..]);
            if !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_block_inline.variants" => {
            let flags: Vec<String> = a.get(3).map(|f| items(f).into_iter().map(|w| text(w).into_iter().collect()).collect()).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct Path { s16 route[8]; u16 cur; u16 n; } Path;\nextern s16 MAX;\nvoid copy(void *, void *, s32);\ns32 next(s32);\n";

    fn block(buf: &str, i: &str, v: &str) -> String {
        format!("if (p->n < MAX - 2) {{ for ({i} = 0; {i} < p->cur; {i}++) {{ {buf}[{i}] = p->route[{i}]; }} {buf}[{i}++] = {v}; p->n++; for (; {i} < p->n; {i}++) {{ {buf}[{i}] = p->route[{i} - 1]; }} copy(p->route, {buf}, p->n * 2); }}\n")
    }

    fn children(body: &str) -> Vec<String> {
        let source = format!("{HEAD}{body}");
        variants(&cs(&source), &cs("f"), &[], &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_block_written_twice_with_another_value_is_one_function() {
        let body = format!("void f(Path *p, s32 v) {{\n s16 buf[8]; u16 i; s32 w;\n if (v & 1) {{ {} }} else {{ w = next(v); {} p->cur = w; }}\n}}\n", block("buf", "i", "v"), block("buf", "i", "w"));
        let out = children(&body);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("static __inline__ void f_block(Path *p, s32 value) {\n    s16 buf[8];\n    u16 i;\n"), "{}", out[0]);
        assert!(out[1].contains("f_block(Path *p, s16 value)") && out[2].contains("f_block(Path *p, u16 value)"));
        let main = out[0].split("void f(").nth(1).unwrap();
        assert!(main.contains("f_block(p, v);") && main.contains("f_block(p, w);") && !main.contains("buf") && !main.contains("u16 i"), "{main}");
        assert!(out[0].contains("buf[i++] = value;"), "{}", out[0]);
    }

    #[test]
    fn each_copy_may_name_its_locals_its_own_way_and_give_a_result() {
        let run = |x: &str, y: &str, k: &str| format!("{x} = next({k}); if ({x} > 3) {{ {y} = {x} * 2; p->route[{y}] = {y} + {x}; p->cur = {y} + p->n; }}\n");
        let body = format!("s32 f(Path *p) {{\n s32 a; s32 b; s32 c; s32 d;\n {} next(a); {} next(5); return c;\n}}\n", run("a", "b", "7"), run("c", "d", "9"));
        let out = children(&body);
        assert!(out[0].contains("static __inline__ s32 f_block(Path *p, s32 value) {") && out[0].contains("    return a;\n}"), "{}", out[0]);
        assert!(out[0].contains("a = f_block(p, 7);") && out[0].contains("c = f_block(p, 9);") && !out[0].contains("s32 d;"), "{}", out[0]);
    }

    #[test]
    fn a_block_on_two_local_records_takes_their_address() {
        let run = |c: &str| format!("{c}.x = {c}.x - p->n; {c}.z = {c}.z - p->cur; if ({c}.x <= 0) {{ {c}.x = 1; }} if ({c}.z <= 0) {{ {c}.z = 1; }} {c}.y = {c}.x + {c}.z * p->n;");
        let body = format!("typedef struct Cell {{ s32 x; s32 y; s32 z; }} Cell;\nvoid f(Path *p) {{\n Cell lo; Cell hi;\n lo.x = next(1); lo.z = next(2); hi.x = next(3); hi.z = next(4);\n {} {} p->cur = lo.y + hi.y;\n}}\n", run("lo"), run("hi"));
        let out = children(&body);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static __inline__ void f_block(Cell *lo, Path *p) {") && out[0].contains("lo->x = lo->x - p->n;"), "{}", out[0]);
        assert!(out[0].contains("f_block(&lo, p);") && out[0].contains("f_block(&hi, p);") && out[0].contains("p->cur = lo.y + hi.y;"), "{}", out[0]);
        // the record used whole inside the block: no helper holds that statement; and records of two types: left
        let whole = body.replace("if (lo.z <= 0)", "copy(&lo, &lo, 1); if (lo.z <= 0)").replace("if (hi.z <= 0)", "copy(&hi, &hi, 1); if (hi.z <= 0)");
        assert!(children(&whole).iter().all(|c| !c.split("void f(Path").next().unwrap().split("f_block(").last().unwrap().contains("copy(lo")), "{:?}", children(&whole));
        assert!(children(&whole).iter().all(|c| !c.contains("copy(&lo, &lo, 1);\n    lo->") ), "{:?}", children(&whole));
        let two = body.replace("typedef struct Cell", "typedef struct Other { s32 x; s32 y; s32 z; } Other;\ntypedef struct Cell").replace("Cell hi;", "Other hi;");
        assert!(children(&two).is_empty(), "{:?}", children(&two));
    }

    #[test]
    fn a_compiler_without_inline_functions_is_left_alone() {
        let source = format!("{HEAD}void f(Path *p, s32 v) {{\n s16 buf[8]; u16 i;\n if (v & 1) {{ {} }} else {{ {} }}\n}}\n", block("buf", "i", "v"), block("buf", "i", "3"));
        assert!(!variants(&cs(&source), &cs("f"), &[], &["-G0".to_string(), "-O2".to_string()]).is_empty());
        assert!(variants(&cs(&source), &cs("f"), &[], &["-O2".to_string(), "-Xcpluscomm".to_string()]).is_empty());
    }

    #[test]
    fn what_a_function_of_its_own_can_not_hold_is_left() {
        let twice = |b: &str| format!("s32 f(Path *p, s32 v) {{\n s32 a; s32 b;\n if (v) {{ {b} }} else {{ next(1); {b} }}\n return a;\n}}\n");
        let run = "a = next(1) + p->cur; b = a * 3 + p->n; p->route[a] = b; p->route[b] = a; p->cur = a + b;";
        assert_eq!(children(&twice(run)).len(), 1);
        // two results, a return in the block, a local that carries a value in
        assert!(children(&twice(run).replace("return a;", "return a + b;")).is_empty());
        assert!(children(&twice(&run.replace("p->route[a] = b;", "if (a) { return 1; }"))).is_empty());
        assert!(children(&twice(&run.replace("a = next(1) + p->cur;", "a += next(1) + p->cur;"))).is_empty());
        // too little to be a function
        assert!(children(&twice("p->cur = 1; p->n = 2;")).is_empty());
    }
}
