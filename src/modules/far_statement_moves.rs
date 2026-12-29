//! One assignment of a straight run moved past two or more others, where the target's stores say it goes.
//!
//! ```c
//! pm.kind = 4;                         tr.hit = 0;
//! tr.hit = 0;                          pm.off.x = 0.0f;
//! pm.off.x = 0.0f;               ->    pm.off.y = 140.0f;
//! pm.off.y = 140.0f;                   tr.list = g->list;
//! tr.list = g->list;                   pm.kind = 4;
//! ```
//!
//! A near-match whose declarations have just been put right (a table made `const`, whose reads then wait for no store)
//! was tuned to the old ones, so one statement has to pass several others, and every neighbour swap on the way scores
//! worse. `statement_slide` moves statements too, but reads them as text: a record behind `->`, or a local whose address
//! the run takes at its end, stops it for the whole run. Here a statement's reads and writes are places in the typed
//! records (`c_tree`, `loop_types`), a local can be reached through a pointer only after its address is first taken,
//! and `sqrt` and `fabs` are the calls that may be passed.
//!
//! A run of thirty statements has some 570 such moves. The stores of the target order them: each record's place in the
//! frame is the offset at which most of its members are stored, so a move's gain is how many pairs it puts into the
//! target's order. Every statement's best move comes first, then every one's second best.
//!
//! No JSON rule: the length of the run, the places and the order all come from types and from the target.
//! Measured on a 183-instruction N64 routine (SN GCC 2.8.1 -O2) whose table `const_extern_read_table` makes const
//! (382 -> 544): 544 -> 184 -> 84 -> 24, and 20 with a neighbour swap.

use super::c_tree::*;
use super::loop_types::Cx;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "far_statement_moves",
    families: &["far_statement_moves"],
    needs: &["source", "name", "header", "asm"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// What a place hangs off: a variable, or what a pointer expression points at.
#[derive(Clone, PartialEq, Debug)]
enum Root {
    Named(String),
    Behind(String, Base),
}

/// What the pointer of a [`Root::Behind`] is, when that says what it cannot reach.
#[derive(Clone, PartialEq, Debug)]
enum Base {
    Other,
    /// A variable through casts, and whether the place is a member (`p->m`) of what it points at.
    Var(String, bool),
    /// A constant address.
    Fixed(i64),
}

fn base(e: &E, member: bool) -> Base {
    match e {
        E::Cast(_, a) => base(a, member),
        E::Id(n) => Base::Var(n.clone(), member),
        E::Num(v, _) => Base::Fixed(*v),
        _ => Base::Other,
    }
}

fn behind(p: &E, member: bool) -> Root {
    Root::Behind(show(p), base(p, member))
}

#[derive(Clone, PartialEq, Debug)]
struct Place {
    root: Root,
    lo: i64,
    hi: i64,
}

#[derive(Default, Debug)]
struct Effects {
    reads: Vec<Place>,
    writes: Vec<Place>,
}

const LIMIT: usize = 64;
const FAR: i64 = 1 << 40;

fn whole(root: Root) -> Place {
    Place { root, lo: -FAR, hi: FAR }
}

fn sized(cx: &Cx, root: Root, e: &E) -> Option<Place> {
    let hi = cx.unit.size(&cx.ty(e)?)?;
    Some(Place { root, lo: 0, hi })
}

/// The bytes an lvalue names.
fn place(cx: &Cx, e: &E) -> Option<Place> {
    let part = |outer: Place, at: i64, size: i64| if outer.lo <= -FAR { outer } else { Place { root: outer.root, lo: outer.lo + at, hi: outer.lo + at + size } };
    match e {
        E::Id(n) => sized(cx, Root::Named(n.clone()), e).or_else(|| Some(whole(Root::Named(n.clone())))),
        E::Mem(a, m, arrow) => {
            let mut t = cx.ty(a)?;
            if *arrow {
                t = t.inner()?;
            }
            let member = cx.unit.record(&t)?.members.iter().find(|x| x.name == *m)?.clone();
            let size = cx.unit.size(&member.ty)?;
            let outer = if *arrow { Place { root: behind(a, true), lo: 0, hi: 0 } } else { place(cx, a)? };
            Some(part(outer, member.at, size))
        }
        E::Index(a, k) => {
            let size = cx.unit.size(&cx.ty(e)?)?;
            let outer = if cx.ty(a)?.dims.is_empty() { Place { root: behind(a, false), lo: 0, hi: 0 } } else { place(cx, a)? };
            Some(match fold(k, &cx.unit) {
                Some(k) => part(outer, k * size, size),
                None if cx.ty(a)?.dims.is_empty() => whole(outer.root),
                None => outer,
            })
        }
        E::Un("*", p) => sized(cx, behind(p, false), e),
        _ => None,
    }
}

/// What reading `e` as a value (or, with `address`, only as a place) reads. None when it does more than read.
fn reads(cx: &Cx, e: &E, address: bool, out: &mut Vec<Place>) -> Option<()> {
    match e {
        E::Num(..) | E::Flt(_) | E::Str(_) | E::SizeOf(_) => {}
        E::Id(_) | E::Mem(..) | E::Index(..) | E::Un("*", _) => {
            match e {
                E::Mem(a, _, arrow) => reads(cx, a, !*arrow, out)?,
                E::Index(a, k) => {
                    reads(cx, a, !cx.ty(a)?.dims.is_empty(), out)?;
                    reads(cx, k, false, out)?;
                }
                E::Un(_, a) => reads(cx, a, false, out)?,
                _ => {}
            }
            // an array is its address
            if !address && cx.ty(e)?.dims.is_empty() {
                out.push(place(cx, e)?);
            }
        }
        E::Un("&", a) => reads(cx, a, true, out)?,
        E::Un("++" | "--", _) | E::Post(..) | E::Asg(..) | E::Init(_) => return None,
        E::Call(f, args) => {
            if !matches!(&**f, E::Id(n) if matches!(n.as_str(), "sqrt" | "sqrtf" | "fabs" | "fabsf" | "__builtin_fabsf" | "__builtin_sqrtf" | "__builtin_fabs" | "__builtin_sqrt")) {
                return None;
            }
            for a in args {
                reads(cx, a, false, out)?;
            }
        }
        e => {
            for k in kids(e) {
                reads(cx, k, false, out)?;
            }
        }
    }
    Some(())
}

fn effects(cx: &Cx, s: &S) -> Option<Effects> {
    let S::Expr(e) = s else { return None };
    let mut quiet = !show(e).contains("volatile");
    walk(e, &mut |x| match x {
        E::Id(n) => quiet &= !cx.vars.get(n).or_else(|| cx.unit.globals.get(n)).is_some_and(|t| t.quals.contains("volatile")),
        E::Mem(..) => quiet &= !cx.ty(x).is_some_and(|t| t.quals.contains("volatile")),
        _ => {}
    });
    if !quiet {
        return None;
    }
    let mut out = Effects::default();
    let mut at = e;
    if !matches!(at, E::Asg(..)) {
        return None;
    }
    while let E::Asg(op, to, value) = at {
        reads(cx, to, *op == "=", &mut out.reads)?;
        out.writes.push(place(cx, to)?);
        at = value;
    }
    reads(cx, at, false, &mut out.reads)?;
    Some(out)
}

struct Scope<'a> {
    cx: &'a Cx,
    /// Where a local's address is first taken, counted in statements.
    taken: BTreeMap<String, usize>,
    /// The parameters that keep the value they came in with: never assigned, stepped or addressed.
    given: BTreeSet<String>,
    /// The constant addresses the target reads as a float pool, and never writes.
    pool: BTreeSet<i64>,
}

impl Scope<'_> {
    fn meet(&self, a: &Place, b: &Place, at: usize) -> bool {
        match (&a.root, &b.root) {
            (Root::Named(x), Root::Named(y)) => x == y && a.lo < b.hi && b.lo < a.hi,
            // a float the compiler pooled lies where no pointer handed in points at a record; GCC itself orders neither
            (Root::Behind(_, Base::Fixed(k)), Root::Behind(_, Base::Var(p, true))) | (Root::Behind(_, Base::Var(p, true)), Root::Behind(_, Base::Fixed(k)))
                if self.pool.contains(k) && self.given.contains(p) =>
            {
                false
            }
            (Root::Behind(x, _), Root::Behind(y, _)) => x != y || a.lo < b.hi && b.lo < a.hi,
            // what the caller handed in was made before this call's frame was
            (Root::Named(x), Root::Behind(_, Base::Var(p, _))) | (Root::Behind(_, Base::Var(p, _)), Root::Named(x)) if self.cx.is_local(x) && self.given.contains(p) => false,
            (Root::Named(x), _) | (_, Root::Named(x)) => !self.cx.is_local(x) || self.taken.get(x).is_some_and(|&t| t <= at),
        }
    }

    fn apart(&self, a: &Effects, b: &Effects, at: usize) -> bool {
        let clash = |x: &[Place], y: &[Place]| x.iter().any(|p| y.iter().any(|q| self.meet(p, q, at)));
        !clash(&a.writes, &b.writes) && !clash(&a.writes, &b.reads) && !clash(&a.reads, &b.writes)
    }
}

/// Every local whose address `s` itself takes: with `&`, or an array or record used whole.
fn taken(cx: &Cx, s: &S, out: &mut Vec<String>) {
    fn go(cx: &Cx, e: &E, inside: bool, out: &mut Vec<String>) {
        match e {
            E::Id(n) if cx.is_local(n) && !inside && cx.name_type(n).is_none_or(|t| !t.dims.is_empty()) => out.push(n.clone()),
            E::Un("&", a) => {
                let mut root = &**a;
                while let E::Mem(b, _, false) | E::Index(b, _) = root {
                    root = b;
                }
                if let E::Id(n) = root {
                    out.push(n.clone());
                }
                go(cx, a, true, out);
            }
            E::Mem(a, _, false) => go(cx, a, true, out),
            E::Index(a, k) => {
                // a row of a two-dimensional array is an address too
                go(cx, a, cx.ty(e).is_some_and(|t| t.dims.is_empty()), out);
                go(cx, k, false, out);
            }
            e => kids(e).into_iter().for_each(|k| go(cx, k, false, out)),
        }
    }
    own(s).into_iter().for_each(|e| go(cx, e, false, out));
}

/// A run of assignments in one statement list.
struct Run {
    items: Vec<Effects>,
    /// The number of the first statement.
    at: usize,
    /// Its number among the statements that end in a semicolon.
    simple: usize,
}

fn collect(cx: &Cx, body: &[S], looped: bool, count: &mut (usize, usize), out: &mut Vec<Run>) {
    let mut run: Option<Run> = None;
    for s in body {
        let (at, simple) = *count;
        count.0 += 1;
        count.1 += usize::from(matches!(s, S::Expr(_) | S::Decl(_) | S::Return(_) | S::Goto(_) | S::Break | S::Continue | S::Raw(_)));
        match effects(cx, s) {
            Some(e) => run.get_or_insert_with(|| Run { items: vec![], at: if looped { usize::MAX / 2 } else { at }, simple }).items.push(e),
            None => out.extend(run.take()),
        }
        let inner = looped || matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..));
        for block in bodies(s) {
            collect(cx, block, inner, count, out);
        }
        // `while (cond);` at a `do`'s end
        count.1 += usize::from(matches!(s, S::Do(..)));
    }
    out.extend(run);
}

/// The start of the line `at` opens, when it opens one.
fn line_start(clean: &[char], at: usize) -> Option<usize> {
    let start = clean[..at].iter().rposition(|&c| c == '\n')? + 1;
    clean[start..at].iter().all(|c| c.is_whitespace()).then_some(start)
}

/// Past the end of the line `at` closes, when it closes one.
fn line_end(clean: &[char], at: usize) -> Option<usize> {
    let end = at + clean[at..].iter().position(|&c| c == '\n')?;
    clean[at..end].iter().all(|c| c.is_whitespace()).then_some(end + 1)
}

/// The statements of the text that end in a semicolon, in order, each from its first character to past the semicolon.
fn semicolons(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut from, mut depth, mut i) = (opening + 1, 0, opening + 1);
    while i < end {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            // a record's members or an initialiser's values belong to the declaration around them
            '{' if clean[from..i].iter().any(|&c| c == '=') && !clean[from..i].contains(&'(') || re(r"\s*(?:typedef\s+)?(?:struct|union)\b[^;(]*$").match_at(slice(clean, 0, i), from).is_some() => {
                let mut inner = 0;
                while i < end {
                    inner += i32::from(clean[i] == '{') - i32::from(clean[i] == '}');
                    if inner == 0 {
                        break;
                    }
                    i += 1;
                }
            }
            '{' | '}' if depth == 0 => from = i + 1,
            ';' if depth == 0 => {
                let start = (from..=i).find(|&k| !clean[k].is_whitespace()).unwrap_or(i);
                out.push((start, i + 1));
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The target's stores: (base register, offset, bytes), in order.
fn stores(asm: &str) -> Vec<(String, i64, i64)> {
    let mut out = vec![];
    let code: Vec<String> = asm.lines().map(|line| line.rfind("*/").map_or(line, |i| &line[i + 2..]).split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    for line in &code {
        // a saved register is no store of the source's
        let saved = line.strip_prefix('s').is_some_and(|l| (l.contains(" $s") || l.contains(" $f") || l.contains(" $ra")) && l.ends_with("($sp)") && code.iter().any(|c| c.strip_prefix('l') == Some(l)));
        if saved {
            continue;
        }
        let Some((op, rest)) = line.split_once(char::is_whitespace) else { continue };
        let size = match op {
            "sb" => 1,
            "sh" => 2,
            "sw" | "swc1" => 4,
            "sd" | "sdc1" => 8,
            _ => continue,
        };
        let Some((at, base)) = rest.rsplit(',').next().and_then(|a| a.trim().trim_end_matches(')').split_once('(')) else { continue };
        let (minus, digits) = at.strip_prefix('-').map_or((1, at), |d| (-1, d));
        let value = digits.strip_prefix("0x").map_or_else(|| digits.parse().ok(), |h| i64::from_str_radix(h, 16).ok());
        if let Some(v) = value {
            out.push((base.to_string(), minus * v, size));
        }
    }
    out
}

/// Where in the target's stores each statement's store is, for the records whose place there the offsets tell: a local
/// one is somewhere in the frame, one behind a pointer at the start of a register.
fn ranks(cx: &Cx, items: &[Effects], target: &[(String, i64, i64)]) -> Vec<Option<usize>> {
    let mut members: Vec<(&Root, Vec<(i64, i64)>)> = vec![];
    for w in items.iter().filter_map(|i| i.writes.last()).filter(|w| w.lo >= 0) {
        match members.iter_mut().find(|m| *m.0 == w.root) {
            Some(m) => m.1.push((w.lo, w.hi - w.lo)),
            None => members.push((&w.root, vec![(w.lo, w.hi - w.lo)])),
        }
    }
    // the largest first: what it holds of the frame, a smaller one does not
    members.sort_by_key(|m| std::cmp::Reverse(m.1.len()));
    let mut found: Vec<(&Root, &str, i64)> = vec![];
    let mut held: Vec<i64> = vec![];
    for (root, at) in &members {
        let mut spots: Vec<(&str, i64)> = vec![];
        for (reg, offset, _) in target {
            match root {
                Root::Named(n) if cx.is_local(n) && reg == "$sp" => spots.extend(at.iter().map(|a| ("$sp", offset - a.0))),
                Root::Behind(..) if reg != "$sp" => spots.push((reg, 0)),
                _ => {}
            }
        }
        let score = |s: &(&str, i64)| at.iter().filter(|&&(a, size)| target.iter().any(|t| t.0 == s.0 && t.1 == a + s.1 && t.2 == size) && !(s.0 == "$sp" && held.contains(&(a + s.1)))).count();
        // the first of the best
        let best = spots.iter().rev().map(|s| (score(s), *s)).max_by_key(|s| s.0);
        if let Some((_, b)) = best.filter(|s| s.0 >= 2) {
            if b.0 == "$sp" {
                held.extend(at.iter().map(|a| a.0 + b.1));
            }
            found.push((root, b.0, b.1));
        }
    }
    items
        .iter()
        .map(|i| {
            let w = i.writes.last()?;
            let (_, reg, base) = found.iter().find(|f| *f.0 == w.root)?;
            target.iter().position(|t| t.0 == *reg && t.1 == w.lo + base)
        })
        .collect()
}

/// The constant addresses the listing loads into a float register through `$at` (`lui $at, hi` and `lwc1 $f, lo($at)`,
/// the way a compiler reads its own float constants) and never stores to.
fn pooled(asm: &str) -> BTreeSet<i64> {
    let number = |t: &str| {
        let (minus, d) = t.strip_prefix('-').map_or((1, t), |d| (-1, d));
        d.strip_prefix("0x").map_or_else(|| d.parse().ok(), |h| i64::from_str_radix(h, 16).ok()).map(|v: i64| minus * v)
    };
    let (mut read, mut written, mut high) = (BTreeSet::new(), BTreeSet::new(), None);
    for line in asm.lines() {
        let line = line.rfind("*/").map_or(line, |i| &line[i + 2..]);
        let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        let [op, reg, at] = words[..] else { continue };
        if op == "lui" && reg == "$at" {
            high = number(at);
            continue;
        }
        let Some((low, "$at)")) = at.split_once('(') else { continue };
        let Some(address) = high.zip(number(low)).map(|(h, l)| ((h << 16) + l) & 0xFFFF_FFFF) else { continue };
        match op {
            "lwc1" | "ldc1" => read.insert(address),
            o if o.starts_with('s') => written.insert(address),
            _ => continue,
        };
    }
    read.retain(|a| !written.contains(a));
    read
}

/// The parameters no statement assigns, steps or takes the address of, and no declaration hides.
fn given(func: &Func) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    fn go(e: &E, names: &mut BTreeSet<String>) {
        if let E::Asg(_, to, _) | E::Un("++" | "--" | "&", to) | E::Post(_, to) = e {
            let mut root = &**to;
            while let E::Mem(b, _, false) = root {
                root = b;
            }
            if let E::Id(n) = root {
                names.remove(n);
            }
        }
        kids(e).into_iter().for_each(|k| go(k, names));
    }
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            v.iter().for_each(|v| {
                names.remove(&v.name);
            });
        }
        own(s).into_iter().for_each(|e| go(e, &mut names));
    });
    names
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            vars.extend(v.iter().filter(|v| v.storage != "static").map(|v| (v.name.clone(), v.ty.clone())));
        }
    });
    let cx = Cx { unit, vars, func_params: vec![], little: false };
    let (mut first, mut count, mut jumps) = (BTreeMap::new(), 0, false);
    each(&func.body, &mut |s| {
        let mut names = vec![];
        taken(&cx, s, &mut names);
        for n in names {
            first.entry(n).or_insert(count);
        }
        jumps |= matches!(s, S::Label(_));
        count += 1;
    });
    let listing: String = asm.iter().collect();
    let scope = Scope { cx: &cx, taken: first, given: given(&func), pool: pooled(&listing) };
    let mut runs = vec![];
    let mut total = (0, 0);
    collect(&cx, &func.body, jumps, &mut total, &mut runs);
    let Some(part) = view(source, &cs(&name)) else { return vec![] };
    let texts = semicolons(&part.clean, part.opening, part.end - 1);
    if texts.len() != total.1 {
        return vec![];
    }
    let target = stores(&listing);
    // (statement pairs it puts in the target's order less those it takes out of it, how far, the child's place)
    let mut found: Vec<(i64, usize, usize, usize, usize)> = vec![];
    for (r, run) in runs.iter().enumerate() {
        let n = run.items.len();
        let ranks = ranks(&cx, &run.items, &target);
        for i in 0..n {
            for down in [true, false] {
                for step in 1..n {
                    let Some(to) = (if down { Some(i + step).filter(|&t| t < n) } else { i.checked_sub(step) }) else { break };
                    if !scope.apart(&run.items[i], &run.items[to], run.at + i.max(to)) {
                        break;
                    }
                    if step < 2 {
                        continue;
                    }
                    let gain: i64 = (i.min(to)..=i.max(to)).filter_map(|k| Some((ranks[i]?, ranks[k]?))).map(|(x, y)| if down { (y < x) as i64 - (y > x) as i64 } else { (y > x) as i64 - (y < x) as i64 }).sum();
                    found.push((gain, step, r, i, to));
                }
            }
        }
    }
    found.sort_by_key(|f| (-f.0, f.1));
    // every statement's best place, then every one's furthest down (a scheduler hoists a store far above where the
    // source wrote it, so the target's order says nothing against it), then every one's second best
    let mut furthest: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for &(_, _, r, i, to) in &found {
        let at = furthest.entry((r, i)).or_insert(0);
        *at = (*at).max(to);
    }
    let mut seen: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut turns: Vec<usize> = vec![];
    for f in &found {
        let turn = seen.entry((f.2, f.3)).or_insert(0);
        turns.push(if *turn == 0 { 0 } else if f.4 > f.3 && f.4 == furthest[&(f.2, f.3)] { 1 } else { *turn + 1 });
        *turn += 1;
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by_key(|&k| turns[k]);
    let mut out = vec![];
    for (_, _, r, i, to) in order.into_iter().take(LIMIT).map(|k| found[k]) {
        let run = &runs[r];
        let ((from, end), (first, last)) = (texts[run.simple + i], texts[run.simple + to]);
        // a label or a head on the statement's own line would go with it
        let Some(line) = line_start(&part.clean, from).filter(|_| line_start(&part.clean, first).is_some()) else { continue };
        let (Some(below), Some(after)) = (line_end(&part.clean, end), line_end(&part.clean, last)) else { continue };
        let at = if to > i { after } else { line_start(&part.clean, first).unwrap() };
        let moved = source[line..below].to_vec();
        let edits = if to > i { [(line, below, vec![]), (at, at, moved)] } else { [(at, at, moved), (line, below, vec![])] };
        out.push((cs("far_statement_moves"), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "far_statement_moves.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
typedef struct { f32 x, y, z; } Vec;
typedef struct { s32 list; s32 hit; void *params; } Trace;
typedef struct { Vec off; s16 kind; } Params;
typedef struct { s32 list; f32 v; } Actor;
extern Actor *g;
void use(Trace *);
void f(Actor *a) {
    Trace tr;
    Params pm;
    pm.kind = 4;
    tr.hit = 0;
    pm.off.x = 0.0f;
    pm.off.y = a->v;
    tr.list = g->list;
    tr.params = &pm;
    use(&tr);
}
";
    const TARGET: &str = "\
glabel f
/* 0 80000000 AFBF0034 */  sw         $ra, 0x34($sp)
/* 4 80000004 AFA00014 */  sw         $zero, 0x14($sp)
/* 8 80000008 E7A00020 */  swc1       $fv0, 0x20($sp)
/* C 8000000C E7A20024 */  swc1       $fv1, 0x24($sp)
/* 10 80000010 AFA20010 */  sw         $v0, 0x10($sp)
/* 14 80000014 A7A3002C */  sh         $v1, 0x2C($sp)
/* 18 80000018 AFA40018 */  sw         $a0, 0x18($sp)
/* 1C 8000001C 8FBF0034 */  lw         $ra, 0x34($sp)
";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(TARGET)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    fn order(text: &str) -> Vec<usize> {
        ["pm.kind", "tr.hit", "pm.off.x", "pm.off.y", "tr.list", "tr.params"].iter().map(|n| text.find(&format!("{n} =")).unwrap()).collect()
    }

    #[test]
    fn a_store_goes_to_its_place_in_the_target_first() {
        let out = made(FILE);
        let at = order(&out[0]);
        assert!(at[4] < at[0] && at[0] < at[5] && at[1] < at[2] && at[2] < at[3] && at[3] < at[4], "{}", out[0]);
        assert!(out.iter().all(|t| t.contains("use(&tr);\n}")));
    }

    const MATRIX: &str = "\
typedef struct { f32 a, b, c, d; } Mat;
void angles(f32 *);
void f(Mat *m, f32 k) {
    f32 s;
    f32 c;
    angles(&s);
    angles(&c);
    m->a = s * c;
    m->b = c;
    m->c = s;
    m->d = *(f32 *)0x13A4A4;
}
";
    const POOL: &str = "\
/* 0 80000000 3C010014 */  lui        $at, 0x14
/* 4 80000004 C420A4A4 */  lwc1       $f0, -0x5B5C($at)
/* 8 80000008 E6000004 */  swc1       $f2, 0x4($s0)
/* C 8000000C E6000008 */  swc1       $f4, 0x8($s0)
/* 10 80000010 E600000C */  swc1       $f0, 0xC($s0)
/* 14 80000014 E6000000 */  swc1       $f6, 0x0($s0)
";

    #[test]
    fn a_store_through_a_parameter_passes_frame_locals_and_pooled_floats() {
        let moved = |source: &str, asm: &str| {
            variants(&cs(source), &cs("f"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect::<String>()).any(|t| t.find("m->a =") > t.find("m->d ="))
        };
        assert!(moved(MATRIX, POOL));
        // no listing shows the address read as a pooled float, or the target writes it
        assert!(!moved(MATRIX, &POOL.replace("-0x5B5C", "-0x5B58")));
        assert!(!moved(MATRIX, &format!("{POOL}/* 18 80000018 3C010014 */  lui        $at, 0x14\n/* 1C 8000001C E420A4A4 */  swc1       $f0, -0x5B5C($at)\n")));
        // a pointer of this function's own may reach its locals
        let own = MATRIX.replace("Mat *m, f32 k) {", "Mat *q, f32 k) {\n    Mat *m;\n    m = q;");
        assert!(!moved(&own, POOL));
    }

    #[test]
    fn what_a_pointer_may_reach_is_not_passed() {
        // `&pm` is taken above the run: `g->v` may read `pm.kind` then, though what `a` was handed cannot
        let early = FILE.replace("    pm.kind = 4;", "    use((Trace *)&pm);\n    pm.kind = 4;").replace("pm.off.y = a->v", "pm.off.y = g->v");
        assert!(made(&early).iter().all(|t| order(t)[0] < order(t)[3]));
        // a value is not moved over the statement that sets it, nor a store over another to its place
        let same = "extern s32 k;\nvoid f(s32 a) {\n    s32 i;\n    s32 j;\n    s32 n;\n    i = a;\n    j = i;\n    n = j;\n    k = n;\n}\n";
        assert!(made(same).is_empty());
        assert!(made(&FILE.replace("extern Actor *g", "extern volatile Actor *g").replace("Trace tr;", "volatile Trace tr;")).is_empty());
    }
}
