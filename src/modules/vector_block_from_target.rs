//! vector_block_from_target: a run of float member updates written again as the target's own block computes them, in vectors.
//!
//! ```text
//! sp18 = p[0x78] * p[0x18] - p[0x68] * p[0x28];          v.x = r->v68.y * r->v18.z - r->v68.z * r->v18.y;
//! p[0x18] = p[0x18] + (p[0x70] * p[0x28] - ..);          v.y = r->v68.z * r->v18.x - r->v68.x * r->v18.z;
//! p[0x20] = p[0x20] + sp18;                        ->    v.z = r->v68.x * r->v18.y - r->v68.y * r->v18.x;
//! sp20 = p[0x68] * p[0x20] - p[0x70] * p[0x18];          r->v18.x += v.x;
//! p[0x28] = p[0x28] + sp20;                              r->v18.y += v.y;
//! ..                                                     ..
//! ```
//!
//! The compiler interleaves the components of several vector statements, m2c folds a component that stays in a register into
//! the store that uses it, and a search on that text then moves statements over the values they read. The block's meaning is still
//! in the target: its loads, float operations and stores are followed register by register, each store is one statement over the
//! members and frame slots as they were then, and three stores to neighbouring places are one vector's.
//! The statements stand vector by vector, in the order of each one's first store (one child) or its last (the other), and only when
//! every member still has the value the target read there.
//!
//! The draft's run is replaced only when it stores to the same members through one pointer as the target's block, and nothing else reads
//! the locals it sets.
//!
//! `vector_statement_swap`: two neighbouring vector statements (`a.x = ..; a.y = ..; a.z = ..;`) in the other order, when neither reads or
//! stores what the other stores. The order of the last stores alone scores worse until the loop and the constants are right, so a search
//! needs it as a step of its own.
//!
//! Why no rule: the statements come from following values through the target's registers, not from the draft's text.
use super::c_tree::{bin, bodies_mut, cast, each_expr, id, un, Ty, Var, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "vector_block_from_target";
const SWAP: &str = "vector_statement_swap";
/// Fewer stores than two vectors' are not worth reading the target for.
const LEAST: usize = 6;
const SWAPS: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SWAP],
    needs: &["source", "name", "header", "asm"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// Where a value is: a member behind the block's pointer, a frame slot, or a named constant.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Place {
    Member(i64),
    Slot(i64),
    Name(String),
}

/// A value the target computes. `Leaf` carries how often its place had been stored to when it was read.
#[derive(Clone, PartialEq, Debug)]
enum V {
    Leaf(Place, usize),
    Op(&'static str, Box<V>, Box<V>),
    Neg(Box<V>),
}

struct Store {
    to: Place,
    value: V,
}

struct Block {
    stores: Vec<Store>,
    size: i64,
}

fn number(t: &str) -> Option<i64> {
    let (minus, t) = t.strip_prefix('-').map_or((false, t), |t| (true, t));
    let v = t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
    Some(if minus { -v } else { v })
}

/// `0x10($sp)`
fn indirect(t: &str) -> Option<(i64, &str)> {
    let (k, base) = t.strip_suffix(')')?.split_once('(')?;
    Some((if k.is_empty() { 0 } else { number(k)? }, base))
}

fn symbol(t: &str) -> Option<&str> {
    t.strip_prefix("%lo(")?.split_once(')').map(|s| s.0)
}

fn lines(asm: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for line in asm.lines() {
        let text = line.rsplit_once("*/").map_or(line, |s| s.1).trim();
        if text.is_empty() || text.contains("label ") {
            continue;
        }
        let (op, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        out.push((op.to_string(), rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()));
    }
    out
}

/// The runs of float code between two jumps, with at least `LEAST` stores through one pointer.
fn blocks(asm: &str) -> Vec<Block> {
    let all = lines(asm);
    let mut out = vec![];
    let mut at = 0;
    while at < all.len() {
        let start = at;
        let float = |l: &(String, Vec<String>)| matches!(l.0.as_str(), "nop" | "ldc1" | "sdc1" | "lwc1" | "swc1") || l.0.ends_with(".d") || l.0.ends_with(".s");
        while at < all.len() && float(&all[at]) {
            at += 1;
        }
        if at - start > 2 * LEAST {
            out.extend(follow(&all[start..at], &all[..start]));
        }
        at = at.max(start + 1);
    }
    out
}

fn follow(run: &[(String, Vec<String>)], before: &[(String, Vec<String>)]) -> Option<Block> {
    let bases: BTreeSet<&str> = run.iter().filter(|l| matches!(l.0.as_str(), "ldc1" | "sdc1" | "lwc1" | "swc1")).filter_map(|l| indirect(&l.1[1])).map(|b| b.1).filter(|b| *b != "$sp").collect();
    if bases.len() != 1 {
        return None;
    }
    let wide = run.iter().any(|l| l.0 == "sdc1");
    let size = if wide { 8 } else { 4 };
    let place = |t: &str| {
        let (k, base) = indirect(t)?;
        Some(if base == "$sp" { Place::Slot(k) } else { Place::Member(k) })
    };
    let mut regs: BTreeMap<String, V> = BTreeMap::new();
    let mut stored: BTreeMap<Place, usize> = BTreeMap::new();
    let mut stores = vec![];
    // a constant loaded before the block
    let outside = |r: &str| {
        let l = before.iter().rev().find(|l| l.1.first().is_some_and(|a| a == r) && !matches!(l.0.as_str(), "sdc1" | "swc1"))?;
        matches!((l.0.as_str(), wide), ("ldc1", true) | ("lwc1", false)).then(|| symbol(&l.1[1]).map(|s| V::Leaf(Place::Name(s.to_string()), 0)))?
    };
    for (op, a) in run {
        let read = |r: &str| regs.get(r).cloned().or_else(|| outside(r));
        let (kind, suffix) = op.split_once('.').unwrap_or((op, ""));
        if !suffix.is_empty() && (suffix == "d") != wide {
            return None;
        }
        match kind {
            "nop" => {}
            "ldc1" | "lwc1" => {
                if (kind == "ldc1") != wide {
                    return None;
                }
                let v = match symbol(&a[1]) {
                    Some(s) => V::Leaf(Place::Name(s.to_string()), 0),
                    None => {
                        let p = place(&a[1])?;
                        let n = stored.get(&p).copied().unwrap_or(0);
                        V::Leaf(p, n)
                    }
                };
                regs.insert(a[0].clone(), v);
            }
            "sdc1" | "swc1" => {
                if (kind == "sdc1") != wide {
                    return None;
                }
                let (value, to) = (read(&a[0])?, place(&a[1])?);
                let n = stored.entry(to.clone()).or_default();
                *n += 1;
                // what is still in a register is read from its place
                let leaf = V::Leaf(to.clone(), *n);
                if !matches!(value, V::Leaf(..)) {
                    regs.values_mut().filter(|v| **v == value).for_each(|v| *v = leaf.clone());
                }
                stores.push(Store { to, value });
            }
            "add" | "sub" | "mul" | "div" => {
                let sign = match kind {
                    "add" => "+",
                    "sub" => "-",
                    "mul" => "*",
                    _ => "/",
                };
                let v = V::Op(sign, Box::new(read(&a[1])?), Box::new(read(&a[2])?));
                regs.insert(a[0].clone(), v);
            }
            "neg" => {
                let v = V::Neg(Box::new(read(&a[1])?));
                regs.insert(a[0].clone(), v);
            }
            "mov" => {
                let v = read(&a[1])?;
                regs.insert(a[0].clone(), v);
            }
            _ => return None,
        }
    }
    (stores.iter().filter(|s| matches!(s.to, Place::Member(_))).count() >= LEAST).then_some(Block { stores, size })
}

/// Which vector a place belongs to, and which component it is: three neighbours at a time from the start of each stretch.
fn triples(at: &BTreeSet<i64>, size: i64) -> BTreeMap<i64, (i64, usize)> {
    let all: Vec<i64> = at.iter().copied().collect();
    let mut out = BTreeMap::new();
    let mut k = 0;
    while k < all.len() {
        let mut n = 1;
        while k + n < all.len() && all[k + n] == all[k + n - 1] + size {
            n += 1;
        }
        if n % 3 == 0 {
            (0..n).for_each(|j| {
                out.insert(all[k + j], (all[k + j / 3 * 3], j % 3));
            });
        }
        k += n;
    }
    out
}

struct Names {
    members: BTreeMap<i64, (i64, usize)>,
    slots: BTreeMap<i64, (i64, usize)>,
    pointer: E,
    /// The frame's vectors by where they start.
    vectors: BTreeMap<i64, String>,
}

const PART: [&str; 3] = ["x", "y", "z"];

impl Names {
    fn place(&self, p: &Place) -> E {
        let mem = |e: E, m: String, arrow: bool| E::Mem(Box::new(e), m, arrow);
        match p {
            Place::Name(n) => id(n),
            Place::Member(k) => match self.members.get(k) {
                Some((from, j)) => mem(mem(self.pointer.clone(), format!("v{from:X}"), true), PART[*j].into(), false),
                None => mem(self.pointer.clone(), format!("m{k:X}"), true),
            },
            Place::Slot(k) => match self.slots.get(k) {
                Some((from, j)) => mem(id(&self.vectors[from]), PART[*j].into(), false),
                None => id(&self.vectors[k]),
            },
        }
    }
    fn value(&self, v: &V) -> E {
        match v {
            V::Leaf(p, _) => self.place(p),
            V::Op(op, a, b) => bin(op, self.value(a), self.value(b)),
            V::Neg(a) => un("-", self.value(a)),
        }
    }
}

fn leaves(v: &V, f: &mut dyn FnMut(&Place, usize)) {
    match v {
        V::Leaf(p, n) => f(p, *n),
        V::Op(_, a, b) => {
            leaves(a, f);
            leaves(b, f);
        }
        V::Neg(a) => leaves(a, f),
    }
}

/// The block's stores vector by vector, or `None` when one would read another value than the target did.
fn ordered(b: &Block, names: &Names, last: bool) -> Option<Vec<usize>> {
    let mut round: BTreeMap<Place, usize> = BTreeMap::new();
    let mut groups: Vec<((bool, i64, usize), Vec<usize>)> = vec![];
    for (k, s) in b.stores.iter().enumerate() {
        let n = round.entry(s.to.clone()).or_default();
        *n += 1;
        let key = match &s.to {
            Place::Member(at) => (true, names.members.get(at).map_or(*at, |t| t.0), *n),
            Place::Slot(at) => (false, names.slots.get(at).map_or(*at, |t| t.0), *n),
            Place::Name(_) => return None,
        };
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(k),
            None => groups.push((key, vec![k])),
        }
    }
    if last {
        groups.sort_by_key(|g| g.1.last().copied());
    }
    for g in &mut groups {
        g.1.sort_by_key(|&k| b.stores[k].to.clone());
    }
    let order: Vec<usize> = groups.into_iter().flat_map(|g| g.1).collect();
    let mut now: BTreeMap<Place, usize> = BTreeMap::new();
    for &k in &order {
        let mut same = true;
        leaves(&b.stores[k].value, &mut |p, n| same &= now.get(p).copied().unwrap_or(0) == n);
        if !same {
            return None;
        }
        *now.entry(b.stores[k].to.clone()).or_default() += 1;
    }
    Some(order)
}

/// `do { x; } while (0)` around statements a search kept apart.
fn opened(list: &[S]) -> Vec<S> {
    let mut out = vec![];
    for s in list {
        match s {
            S::Do(b, E::Num(0, _)) if b.iter().all(|s| matches!(s, S::Expr(_) | S::Do(..))) => out.extend(opened(b)),
            S::Block(b) if b.iter().all(|s| matches!(s, S::Expr(_) | S::Do(..))) => out.extend(opened(b)),
            s => out.push(s.clone()),
        }
    }
    out
}

/// What a statement stores to: a member behind a local pointer or a local.
enum To {
    Behind(String, i64, Ty),
    Local(String),
}

fn target(s: &S, d: &Draft) -> Option<To> {
    let S::Expr(E::Asg("=", a, _)) = s else { return None };
    if let E::Id(n) = &**a {
        return d.cx.is_local(n).then(|| To::Local(n.clone()));
    }
    let (l, ty) = d.cx.address(a)?;
    match &l.t[..] {
        [(E::Id(p), 1)] if d.cx.is_local(p) => Some(To::Behind(p.clone(), l.c, d.cx.unit.plain(&ty))),
        _ => None,
    }
}

fn calls(s: &S) -> bool {
    let mut any = false;
    each_expr(std::slice::from_ref(s), &mut |e| any |= matches!(e, E::Call(..)));
    any
}

/// The run in `list` that stores exactly the members `want`, with the pointer it uses.
fn run(list: &[S], want: &BTreeSet<i64>, size: i64, d: &Draft) -> Option<(usize, usize, String)> {
    let mut k = 0;
    while k < list.len() {
        let mut n = k;
        let mut pointer: Option<String> = None;
        let mut at = BTreeSet::new();
        while let Some(s) = list.get(n).filter(|s| !calls(s)) {
            match target(s, d) {
                Some(To::Behind(p, c, ty)) if ty.is_float() && d.cx.unit.size(&ty) == Some(size) && pointer.as_ref().map_or(true, |q| *q == p) => {
                    pointer = Some(p);
                    at.insert(c);
                }
                Some(To::Local(x)) if d.cx.vars[&x].is_float() => {}
                _ => break,
            }
            n += 1;
        }
        if let Some(p) = pointer.filter(|_| at == *want) {
            return Some((k, n, p));
        }
        k = n.max(k) + 1;
    }
    None
}

fn replace(list: &mut Vec<S>, want: &BTreeSet<i64>, size: i64, d: &Draft, write: &dyn Fn(&str) -> Option<Vec<S>>) -> bool {
    let flat = opened(list);
    if let Some((from, to, pointer)) = run(&flat, want, size, d) {
        let Some(new) = write(&pointer) else { return false };
        *list = flat;
        list.splice(from..to, new);
        return true;
    }
    list.iter_mut().any(|s| bodies_mut(s).into_iter().any(|b| replace(b, want, size, d, write)))
}

fn set_and_read(body: &[S]) -> (BTreeSet<String>, BTreeMap<String, usize>) {
    let (mut set, mut all) = (BTreeSet::new(), BTreeMap::new());
    each_expr(body, &mut |e| match e {
        E::Asg("=", a, _) if matches!(**a, E::Id(_)) => {
            set.insert(super::c_tree::show(a));
        }
        E::Id(n) => *all.entry(n.clone()).or_default() += 1,
        _ => {}
    });
    (set, all)
}

/// Declarations in a block of what nothing names any more.
fn unused(list: &mut Vec<S>, named: &BTreeMap<String, usize>) {
    for s in list.iter_mut() {
        if let S::Decl(v) = s {
            v.retain(|v| named.contains_key(&v.name));
        }
        bodies_mut(s).into_iter().for_each(|b| unused(b, named));
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

fn written(source: &[char], header: &[char], name: &str, b: &Block, last: bool) -> Option<Text> {
    let mut d = load_plain(source, header, name)?;
    d.body = d.func.body.iter().filter(|s| !matches!(s, S::Decl(_))).cloned().collect();
    let mut at: [BTreeSet<i64>; 2] = Default::default();
    let mut syms = BTreeSet::new();
    let mut note = |p: &Place| match p {
        Place::Member(k) => {
            at[0].insert(*k);
        }
        Place::Slot(k) => {
            at[1].insert(*k);
        }
        Place::Name(n) => {
            syms.insert(n.clone());
        }
    };
    for s in &b.stores {
        note(&s.to);
        leaves(&s.value, &mut |p, _| note(p));
    }
    // a slot the block only reads is not the block's
    let own: BTreeSet<i64> = b.stores.iter().filter_map(|s| if let Place::Slot(k) = s.to { Some(k) } else { None }).collect();
    if at[1] != own || at[0].iter().any(|k| *k < 0) || syms.iter().any(|s| !d.cx.unit.globals.get(s).is_some_and(|t| t.is_float())) {
        return None;
    }
    let text: String = source.iter().collect();
    let kind = if b.size == 8 { "f64" } else { "f32" };
    let (vector, record) = (format!("BlockVec{kind}"), "BlockRecord".to_string());
    if text.contains(&vector) || text.contains(&record) {
        return None;
    }
    let (members, slots) = (triples(&at[0], b.size), triples(&at[1], b.size));
    let mut vectors = BTreeMap::new();
    let mut new: Vec<Var> = vec![];
    for k in own.iter().filter(|k| slots.get(k).map_or(true, |t| t.0 == **k)) {
        let whole = slots.contains_key(k);
        let mut n = if whole { format!("vec{k:X}") } else { format!("slot{k:X}") };
        while d.cx.vars.contains_key(&n) {
            n.push('_');
        }
        new.push(Var { ty: Ty::of(if whole { &vector } else { kind }), name: n.clone(), init: None, storage: String::new() });
        vectors.insert(*k, n);
    }
    let want: BTreeSet<i64> = b.stores.iter().filter_map(|s| if let Place::Member(k) = s.to { Some(k) } else { None }).collect();
    let (_, before) = set_and_read(&d.body);
    let mut body = std::mem::take(&mut d.body);
    let done = replace(&mut body, &want, b.size, &d, &|pointer| {
        let names = Names { members: members.clone(), slots: slots.clone(), pointer: cast(Ty::to(&record), id(pointer)), vectors: vectors.clone() };
        let order = ordered(b, &names, last)?;
        let mut stored: BTreeMap<Place, usize> = BTreeMap::new();
        Some(order.into_iter().map(|k| {
            let s = &b.stores[k];
            let n = stored.entry(s.to.clone()).or_default();
            let to = Box::new(names.place(&s.to));
            let e = match &s.value {
                V::Op(op @ ("+" | "-"), a, x) if **a == V::Leaf(s.to.clone(), *n) => E::Asg(if *op == "+" { "+=" } else { "-=" }, to, Box::new(names.value(x))),
                v => E::Asg("=", to, Box::new(names.value(v))),
            };
            *n += 1;
            S::Expr(e)
        }).collect())
    });
    if !done {
        return None;
    }
    // a local the run set and something outside it reads
    let (set, after) = set_and_read(&body);
    if before.keys().any(|n| d.locals.iter().any(|v| v.name == *n) && after.contains_key(n) && !set.contains(n) && set_and_read(&d.func.body).0.contains(n)) {
        return None;
    }
    unused(&mut body, &after);
    d.body = body;
    d.locals.extend(new);
    d.above.push(format!("typedef struct {{\n    {kind} x, y, z;\n}} {vector};"));
    let mut out = "typedef struct {\n".to_string();
    let mut end = 0;
    for k in &at[0] {
        let size = match members.get(k) {
            Some((_, j)) if *j > 0 => continue,
            Some(_) => 3 * b.size,
            None => b.size,
        };
        if *k > end {
            out.push_str(&format!("    u8 pad{end:X}[0x{:X}];\n", k - end));
        }
        out.push_str(&if size > b.size { format!("    {vector} v{k:X};\n") } else { format!("    {kind} m{k:X};\n") });
        end = k + size;
    }
    d.above.push(format!("{out}}} {record};"));
    Some(render(source, &d))
}

/// The vector a statement stores a component of, and which.
fn component(s: &S) -> Option<(&E, usize)> {
    let S::Expr(E::Asg(_, a, _)) = s else { return None };
    let E::Mem(v, m, false) = &**a else { return None };
    PART.iter().position(|p| p == m).map(|k| (&**v, k))
}

/// The vector the three statements at `k` store.
fn vector_at(list: &[S], k: usize) -> Option<&E> {
    let all: Vec<_> = list.get(k..k + 3)?.iter().map(component).collect::<Option<_>>()?;
    all.iter().enumerate().all(|(j, c)| c.1 == j && c.0 == all[0].0).then_some(all[0].0)
}

fn mentions(list: &[S], v: &E) -> bool {
    let mut any = false;
    each_expr(list, &mut |e| any |= e == v || matches!(e, E::Un("*", _) | E::Index(..) | E::Call(..)));
    any
}

/// The `n`th swap of the body, counted down.
fn swapped(list: &mut Vec<S>, n: &mut usize) -> bool {
    for k in 0..list.len() {
        if let (Some(a), Some(b)) = (vector_at(list, k), vector_at(list, k + 3)) {
            // members of one kind of place only: two names of one vector would hide in a pointer's
            if !mentions(&list[k..k + 3], b) && !mentions(&list[k + 3..k + 6], a) {
                if *n == 0 {
                    list[k..k + 6].rotate_left(3);
                    return true;
                }
                *n -= 1;
            }
        }
        if bodies_mut(&mut list[k]).into_iter().any(|b| swapped(b, n)) {
            return true;
        }
    }
    false
}

fn swaps(source: &[char], name: &str, header: &[char]) -> Vec<(Text, Text)> {
    let Some((unit, func)) = super::c_tree::read(source, header, name) else { return vec![] };
    (0..SWAPS).map_while(|k| {
        let mut body = func.body.clone();
        swapped(&mut body, &mut { k }).then(|| (cs(SWAP), super::c_tree::rewritten(source, &unit, &func, &body)))
    }).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let mut out: Vec<(Text, Text)> = vec![];
    for b in blocks(&listing) {
        for last in [false, true] {
            if let Some(made) = written(source, header, &n, &b, last).filter(|m| m != source && !out.iter().any(|o| o.1 == *m)) {
                out.push((cs(FAMILY), made));
            }
        }
    }
    out.extend(swaps(source, &n, header));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "vector_block_from_target.variants" {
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

    const DRAFT: &str = "extern f64 D_80001000;\nvoid move(s8 *arg0, s32 arg1) {\n    f64 sp18;\n    f64 t;\n\n    if (arg1 != 0) {\n        t = *(f64 *) (arg0 + 0x10) - *(f64 *) (arg0 + 0x28);\n        do { *(f64 *) (arg0 + 0) = *(f64 *) (arg0 + 0) + sp18; } while (0);\n        *(f64 *) (arg0 + 8) = *(f64 *) (arg0 + 8) + *(f64 *) (arg0 + 0x20);\n        *(f64 *) (arg0 + 0x10) = t;\n        *(f64 *) (arg0 + 0x40) = *(f64 *) (arg0 + 0) * D_80001000;\n        *(f64 *) (arg0 + 0x48) = *(f64 *) (arg0 + 8) * D_80001000;\n        *(f64 *) (arg0 + 0x50) = *(f64 *) (arg0 + 0x10) * D_80001000;\n    }\n}\n";
    const ASM: &str = "glabel move\nldc1 $ft5, %lo(D_80001000)($at)\nbeqz $a1, .L1\nnop\nldc1 $fv0, 0x0($a0)\nldc1 $fv1, 0x18($a0)\nadd.d $fv0, $fv0, $fv1\nldc1 $ft0, 0x8($a0)\nldc1 $fv1, 0x20($a0)\nsdc1 $fv0, 0x0($a0)\nmul.d $fv0, $fv0, $ft5\nadd.d $ft0, $ft0, $fv1\nsdc1 $fv0, 0x40($a0)\nsdc1 $ft0, 0x8($a0)\nldc1 $ft1, 0x10($a0)\nldc1 $fv1, 0x28($a0)\nmul.d $ft0, $ft0, $ft5\nadd.d $ft1, $ft1, $fv1\nsdc1 $ft1, 0x10($a0)\nmul.d $ft1, $ft1, $ft5\nsdc1 $ft0, 0x48($a0)\nsdc1 $ft1, 0x50($a0)\n.L1:\njr $ra\nnop\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("move"), &[], &cs(asm)).into_iter().filter(|v| v.0 == cs(FAMILY)).map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn interleaved_components_are_vector_statements_as_the_target_computes_them() {
        let one = all(DRAFT, ASM).remove(0);
        let r = "((BlockRecord *) arg0)->";
        let want = ["v0.x += R v18.x;", "v0.y += R v18.y;", "v0.z += R v18.z;", "v40.x = R v0.x * D_80001000;", "v40.y = R v0.y * D_80001000;", "v40.z = R v0.z * D_80001000;"];
        let want: String = want.iter().map(|w| format!("        {r}{}\n", w.replace("R ", r))).collect();
        assert!(one.contains(&want), "{one}");
        assert!(one.contains("    BlockVecf64 v0;\n    BlockVecf64 v18;\n    u8 pad30[0x10];\n    BlockVecf64 v40;\n} BlockRecord;"), "{one}");
        assert!(!one.contains("sp18") && !one.contains(" t;"), "{one}");
    }

    #[test]
    fn the_other_child_stands_in_the_order_of_the_last_stores() {
        let sum = |k: i64| format!("ldc1 $fv0, {k}($a0)\nldc1 $fv1, {}($a0)\nadd.d $fv0, $fv0, $fv1\nsdc1 $fv0, {k}($a0)\n", k + 0x18);
        let copy = |k: i64| format!("ldc1 $fv0, {}($a0)\nsdc1 $fv0, {k}($a0)\n", k + 0x20);
        let asm = format!("glabel move\nbeqz $a1, .L1\nnop\n{}{}{}{}{}{}.L1:\njr $ra\nnop\n", sum(0), copy(0x40), copy(0x48), copy(0x50), sum(8), sum(0x10));
        let two = all(DRAFT, &asm);
        assert_eq!(two.len(), 2);
        assert!(two[0].find("v0.z +=") < two[0].find("v40.x ="), "{}", two[0]);
        assert!(two[1].find("v40.z =") < two[1].find("v0.x +="), "{}", two[1]);
    }

    #[test]
    fn a_draft_that_stores_elsewhere_or_a_block_with_two_pointers_stays() {
        assert!(all(&DRAFT.replace("arg0 + 0x50", "arg0 + 0x58"), ASM).is_empty());
        assert!(all(DRAFT, &ASM.replace("0x28($a0)", "0x28($a1)")).is_empty());
    }

    #[test]
    fn a_vector_that_would_read_a_changed_member_is_not_written() {
        // the product reads the member before its sum is stored
        let asm = ASM.replace("mul.d $fv0, $fv0, $ft5\n", "ldc1 $fv0, 0x8($a0)\nmul.d $fv0, $fv0, $ft5\n");
        assert!(all(DRAFT, &asm).is_empty());
    }

    #[test]
    fn neighbouring_vector_statements_swap_only_when_apart() {
        let text = |c: &str| format!("typedef struct {{ f64 x, y, z; }} V;\ntypedef struct {{ V a; V b; V c; V d; }} R;\nvoid move(R *r) {{\n    r->a.x = r->d.x;\n    r->a.y = r->d.y;\n    r->a.z = r->d.z;\n    r->b.x = r->{c}.x;\n    r->b.y = r->{c}.y;\n    r->b.z = r->{c}.z;\n}}\n");
        let out = variants(&cs(&text("c")), &cs("move"), &[], &[]);
        assert_eq!(out.len(), 1);
        let one: String = out[0].1.iter().collect();
        assert!(one.find("r->b.z =") < one.find("r->a.x ="), "{one}");
        // the second reads what the first stores
        assert!(variants(&cs(&text("a")), &cs("move"), &[], &[]).is_empty());
    }
}
