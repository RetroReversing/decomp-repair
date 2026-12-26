//! path_stack_arguments: the stack arguments m2c lost where arms share a call or part of its arguments, computed as the target does.
//!
//! ```text
//! if (i != 0) {                                    if (i != 0) {
//!     text(ctx, 4, 1, 0x51, D_80076364);               text(ctx, 4, 1, 0x51, (s16) (y + 4), D_80076364);
//! } else {                                   ->    } else {
//!     text(ctx, 4, 1, 0x51, D_8007635C);               text(ctx, 4, 1, 0x51, (s16) (y + 4), D_8007635C);
//! }                                                }
//! ..                                               ..
//! text(ctx, 4, 0, 0x88);                           text(ctx, 4, 0, 0x88, sp94 >> 0x10, *(u8 *) sp8C * 0x5C + names);
//! ```
//!
//! The call is one `jal` with one store of what the arms have in common in front of the branch, and m2c keeps only what each arm
//! stores last. Every way from the call before into the `jal` is followed register by register: what it leaves at `0x10($sp)` and on is
//! a sum of locals (by the register or the stack slot in their names), symbols and loads, its halfword or its high half.
//! A draft's call takes the words of the next way with the same register arguments and the same known stack arguments. Calls of
//! a callee with a prototype stay.
//!
//! Next to `joined_call_stack_arguments`, which pairs whole calls of arms with frame slots, constants and parameters: here the values are
//! computed ones, and an arm has part of its words already.
//!
//! Why no rule: the arguments are read from the target's paths, which the draft does not hold.
use super::c_tree::{bin, cast, id, map_body, map_kids, num, un, Ty, E};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "path_stack_arguments";
/// Ways into one call, and blocks on one of them.
const WAYS: usize = 8;
const DEEP: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Code = (String, Vec<String>);

#[derive(Clone, PartialEq, Debug)]
enum At {
    Reg(String),
    /// What a frame slot holds, and its address.
    Slot(i64),
    Frame(i64),
    Sym(String),
    Load(&'static str, Box<Sum>),
    /// `(s16)` of a sum, and `>> 16` of one.
    Half(Box<Sum>),
    High(Box<Sum>),
}

#[derive(Clone, PartialEq, Debug, Default)]
struct Sum {
    t: Vec<(At, i64)>,
    c: i64,
}

impl Sum {
    fn of(a: At) -> Sum {
        Sum { t: vec![(a, 1)], c: 0 }
    }
    fn num(c: i64) -> Sum {
        Sum { t: vec![], c }
    }
    fn plus(mut self, o: &Sum, by: i64) -> Sum {
        for (a, k) in &o.t {
            match self.t.iter_mut().find(|x| x.0 == *a) {
                Some(x) => x.1 += k * by,
                None => self.t.push((a.clone(), k * by)),
            }
        }
        self.t.retain(|x| x.1 != 0);
        self.c += o.c * by;
        self
    }
    fn times(mut self, by: i64) -> Sum {
        self.t.iter_mut().for_each(|x| x.1 *= by);
        self.c *= by;
        self
    }
    fn only(&self) -> Option<&At> {
        match &self.t[..] {
            [(a, 1)] if self.c == 0 => Some(a),
            _ => None,
        }
    }
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim_start_matches('(').trim_end_matches(')');
    if let Some((a, b)) = t.split_once(">>") {
        return Some(number(a.trim())? >> number(b.trim())?);
    }
    let (minus, t) = t.strip_prefix('-').map_or((false, t), |t| (true, t));
    let v = t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
    Some(if minus { -v } else { v })
}

/// Blocks of the listing: where each starts, its instructions with the delay slot, and the blocks before it.
struct Flow {
    blocks: Vec<Vec<Code>>,
    before: Vec<Vec<usize>>,
}

fn flow(asm: &str) -> Flow {
    let mut blocks: Vec<Vec<Code>> = vec![vec![]];
    let mut labels: BTreeMap<String, usize> = BTreeMap::new();
    let mut ends: Vec<(usize, String, bool)> = vec![];
    let mut closing: Option<(String, bool)> = None;
    let mut stop = vec![];
    for line in asm.lines() {
        let text = line.rsplit_once("*/").map_or(line, |s| s.1).trim();
        if text.is_empty() || text.contains("label ") {
            continue;
        }
        if let Some(l) = text.strip_suffix(':') {
            if !blocks.last().unwrap().is_empty() {
                blocks.push(vec![]);
            }
            labels.insert(l.to_string(), blocks.len() - 1);
            continue;
        }
        let (op, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let args: Vec<String> = rest.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
        let jump = (op.starts_with('b') && op != "break" || op == "j").then(|| (args.last().cloned().unwrap_or_default(), op != "j" && op != "b"));
        let out = op == "jr";
        blocks.last_mut().unwrap().push((op.to_string(), args));
        if let Some((to, falls)) = closing.take() {
            let at = blocks.len() - 1;
            if to.is_empty() {
                stop.push(at);
            } else {
                ends.push((at, to, falls));
            }
            blocks.push(vec![]);
        }
        if out {
            closing = Some((String::new(), false));
        } else if jump.is_some() {
            closing = jump;
        }
    }
    let mut before = vec![vec![]; blocks.len()];
    for k in 0..blocks.len() {
        match ends.iter().find(|e| e.0 == k) {
            Some((_, to, falls)) => {
                if *falls && k + 1 < blocks.len() {
                    before[k + 1].push(k);
                }
                if let Some(&t) = labels.get(to) {
                    before[t].push(k);
                }
            }
            None if !stop.contains(&k) && k + 1 < blocks.len() => before[k + 1].push(k),
            None => {}
        }
    }
    before.iter_mut().for_each(|b: &mut Vec<usize>| b.sort());
    Flow { blocks, before }
}

/// The instructions of a block behind its last call (and that one's delay slot), and whether they reach back to its head.
fn behind_calls(b: &[Code]) -> (&[Code], bool) {
    match b.iter().rposition(|c| c.0 == "jal" || c.0 == "jalr") {
        Some(k) => (&b[(k + 2).min(b.len())..], false),
        None => (b, true),
    }
}

fn ways(f: &Flow, block: usize, tail: Vec<Code>, deep: usize, out: &mut Vec<Vec<Code>>) {
    if deep == 0 || f.before[block].is_empty() {
        out.push(tail);
        return;
    }
    for &p in &f.before[block] {
        if out.len() > WAYS {
            return;
        }
        let (part, whole) = behind_calls(&f.blocks[p]);
        let all: Vec<Code> = part.iter().cloned().chain(tail.iter().cloned()).collect();
        if whole && p < block {
            ways(f, p, all, deep - 1, out);
        } else {
            out.push(all);
        }
    }
}

struct Way {
    call: usize,
    registers: Vec<Option<Sum>>,
    words: Vec<Option<Sum>>,
}

/// Every way into every call of `callee`, with what it leaves in the argument registers and on the stack.
fn calls(f: &Flow, callee: &str) -> Vec<Way> {
    let mut out = vec![];
    let mut call = 0;
    for (k, b) in f.blocks.iter().enumerate() {
        for (at, c) in b.iter().enumerate() {
            if c.0 != "jal" || c.1.first().map_or(true, |t| t != callee) {
                continue;
            }
            call += 1;
            let slot: Vec<Code> = b.get(at + 1).cloned().into_iter().collect();
            let (part, whole) = behind_calls(&b[..at]);
            let tail: Vec<Code> = part.iter().cloned().chain(slot).collect();
            let mut found = vec![];
            if whole {
                ways(f, k, tail, DEEP, &mut found);
            } else {
                found.push(tail);
            }
            if found.len() <= WAYS {
                let mut seen: Vec<Way> = vec![];
                for w in found {
                    let w = follow(&w, call);
                    if !seen.iter().any(|s| s.registers == w.registers && s.words == w.words) {
                        seen.push(w);
                    }
                }
                out.extend(seen);
            }
        }
    }
    out
}

fn indirect(t: &str) -> Option<(&str, &str)> {
    let (k, base) = t.strip_suffix(')')?.rsplit_once('(')?;
    Some((k, base))
}

fn follow(way: &[Code], call: usize) -> Way {
    let mut regs: BTreeMap<String, Option<Sum>> = BTreeMap::new();
    let mut words: BTreeMap<i64, Option<Sum>> = BTreeMap::new();
    let symbol = |t: &str| t.strip_prefix("%lo(").and_then(|t| t.strip_suffix(')')).filter(|n| !n.contains(['+', '-', ' '])).map(str::to_string);
    for (op, a) in way {
        let get = |r: &str| match r {
            "$zero" => Some(Sum::num(0)),
            r => regs.get(r).cloned().unwrap_or_else(|| Some(Sum::of(At::Reg(r[1..].to_string())))),
        };
        let place = |t: &str| -> Option<Sum> {
            let (k, base) = indirect(t)?;
            if let Some(n) = symbol(k) {
                return Some(Sum::of(At::Sym(n)));
            }
            let k = if k.is_empty() { 0 } else { number(k)? };
            Some(if base == "$sp" { Sum::of(At::Frame(k)) } else { get(base)?.plus(&Sum::num(k), 1) })
        };
        if matches!(op.as_str(), "sw" | "sh" | "sb" | "sd" | "swc1" | "sdc1") {
            if let Some(At::Frame(k)) = place(&a[1]).as_ref().and_then(|p| p.only().cloned()) {
                words.insert(k, if op == "sw" { get(&a[0]) } else { None });
            }
            continue;
        }
        if op.starts_with('b') || op == "j" || op == "nop" || a.len() < 2 {
            continue;
        }
        let load = |kind: &'static str| -> Option<Sum> {
            let p = place(&a[1])?;
            Some(match p.only() {
                Some(At::Frame(k)) if kind == "s32" => match words.get(k) {
                    Some(w) => w.clone()?,
                    None => Sum::of(At::Slot(*k)),
                },
                _ => Sum::of(At::Load(kind, Box::new(p))),
            })
        };
        let v = match op.as_str() {
            "lui" => match number(&a[1]) {
                Some(k) => Some(Sum::num(((k & 0xFFFF) << 16) as i32 as i64)),
                None => None,
            },
            "addiu" if a.len() == 3 => match symbol(&a[2]) {
                Some(n) => Some(Sum::of(At::Sym(n))),
                None if a[1] == "$sp" => number(&a[2]).map(|k| Sum::of(At::Frame(k))),
                None => get(&a[1]).and_then(|v| Some(v.plus(&Sum::num(number(&a[2])?), 1))),
            },
            "ori" if a.len() == 3 => get(&a[1]).filter(|v| v.t.is_empty()).and_then(|v| Some(Sum::num(v.c | number(&a[2])?))),
            "move" => get(&a[1]),
            "addu" | "subu" if a.len() == 3 => get(&a[1]).zip(get(&a[2])).map(|(x, y)| x.plus(&y, if op == "addu" { 1 } else { -1 })),
            "sll" if a.len() == 3 => get(&a[1]).zip(number(&a[2])).map(|(v, k)| v.times(1 << k)),
            "sra" if a.len() == 3 && number(&a[2]) == Some(16) => get(&a[1]).map(|v| {
                let even = !v.t.is_empty() && v.c % 0x10000 == 0 && v.t.iter().all(|t| t.1 % 0x10000 == 0);
                if v.t.is_empty() {
                    Sum::num(v.c as i32 as i64 >> 16)
                } else if even {
                    Sum::of(At::Half(Box::new(Sum { t: v.t.iter().map(|(a, k)| (a.clone(), k / 0x10000)).collect(), c: v.c / 0x10000 })))
                } else {
                    Sum::of(At::High(Box::new(v)))
                }
            }),
            "lw" => load("s32"),
            "lbu" => load("u8"),
            "lb" => load("s8"),
            "lhu" => load("u16"),
            "lh" => load("s16"),
            _ => None,
        };
        regs.insert(a[0].clone(), v);
    }
    let registers = ["$a0", "$a1", "$a2", "$a3"].iter().map(|r| regs.get(*r).cloned().unwrap_or(None)).collect();
    let mut list = vec![];
    while let Some(w) = words.get(&(0x10 + 4 * list.len() as i64)) {
        list.push(w.clone());
    }
    Way { call, registers, words: list }
}

/// The register an m2c local stands for: `s3` of `var_s3` and `temp_s3_2`.
fn register(n: &str) -> Option<&str> {
    let r = n.strip_prefix("var_").or_else(|| n.strip_prefix("temp_"))?.split('_').next()?;
    let known = r == "fp" || r.len() == 2 && r.starts_with(['a', 's', 't', 'v']) && r.as_bytes()[1].is_ascii_digit();
    known.then_some(r)
}

/// The locals as they stand at a call: which one a register holds.
type Held = BTreeMap<String, String>;

fn written(s: &Sum, d: &Draft, held: &Held) -> Option<E> {
    let atom = |a: &At| -> Option<E> {
        Some(match a {
            At::Reg(r) => id(held.get(r)?),
            At::Slot(k) => {
                let n = format!("sp{k:X}");
                d.cx.vars.get(&n).filter(|t| t.dims.is_empty())?;
                id(&n)
            }
            At::Frame(k) => {
                let n = format!("sp{k:X}");
                if d.cx.vars.get(&n)?.dims.is_empty() { un("&", id(&n)) } else { id(&n) }
            }
            At::Sym(n) => {
                let t = d.cx.unit.globals.get(n)?;
                let bytes = !t.dims.is_empty() && t.dims.len() == 1 && d.cx.unit.size(&Ty { dims: vec![], ..t.clone() }) == Some(1);
                if bytes { id(n) } else if t.dims.is_empty() { cast(Ty::of("s32"), un("&", id(n))) } else { cast(Ty::of("s32"), id(n)) }
            }
            At::Load(kind, p) => match p.only() {
                Some(At::Sym(n)) if d.cx.unit.globals.get(n).is_some_and(|t| t.dims.is_empty() && t.ptr == 0 && t.base == *kind) => id(n),
                _ => un("*", cast(Ty::of(kind).pointer(), written(p, d, held)?)),
            },
            At::Half(p) => cast(Ty::of("s16"), written(p, d, held)?),
            At::High(p) => bin(">>", written(p, d, held)?, num(16)),
        })
    };
    let mut out: Option<E> = None;
    for (a, k) in &s.t {
        let e = atom(a)?;
        let (minus, k) = (*k < 0, k.abs());
        let e = if k == 1 { e } else { bin("*", e, num(k)) };
        out = Some(match out {
            None if minus => un("-", e),
            None => e,
            Some(o) => bin(if minus { "-" } else { "+" }, o, e),
        });
    }
    Some(match out {
        None => num(s.c),
        Some(o) if s.c > 0 => bin("+", o, num(s.c)),
        Some(o) if s.c < 0 => bin("-", o, num(-s.c)),
        Some(o) => o,
    })
}

fn plain(e: &E) -> &E {
    let mut e = e;
    while let E::Cast(_, a) = e {
        e = a;
    }
    e
}

/// Whether the draft's argument can be the target's value: `None` when nothing says so either way.
fn same(e: &E, v: &Option<Sum>, d: &Draft, held: &Held) -> Option<bool> {
    let e = plain(e);
    // one call with what its arms differ in as `c ? a : b`: either arm's way
    if let E::Tern(_, a, b) = e {
        return match (same(a, v, d, held), same(b, v, d, held)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
    }
    let v = v.as_ref()?;
    let global = |n: &str| !d.cx.is_local(n);
    match (e, v.only()) {
        (E::Num(k, _), None) if v.t.is_empty() => Some(*k as i32 == v.c as i32),
        (E::Num(..), Some(_)) => Some(false),
        (E::Id(n), Some(At::Sym(s))) if global(n) => Some(n == s),
        (E::Un("&", g), Some(At::Sym(s))) if matches!(&**g, E::Id(n) if global(n)) => Some(super::c_tree::show(g) == *s),
        (E::Id(n), Some(At::Slot(k) | At::Frame(k))) => Some(*n == format!("sp{k:X}")).filter(|y| *y || n.starts_with("sp")),
        (E::Id(n), Some(At::Reg(r))) => Some(held.get(r) == Some(n)),
        (E::Id(n), Some(_)) if global(n) => Some(false),
        (e, _) => written(v, d, held).filter(|w| w == e).map(|_| true),
    }
}

fn visit(e: E, f: &mut dyn FnMut(E) -> E) -> E {
    let e = map_kids(e, &mut |k| visit(k, f));
    f(e)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let flow = flow(&listing);
    let above: String = header.iter().chain(&source[..d.func.start]).collect();
    // a prototype says how many arguments there are
    let bare = |f: &str| {
        let mut any = false;
        let mut open = true;
        for (k, _) in above.match_indices(f) {
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            let rest = above[k + f.len()..].trim_start();
            if !word(above[..k].chars().last()) && rest.starts_with('(') {
                any = true;
                open &= rest[1..].trim_start().starts_with(')');
            }
        }
        !any || open
    };
    let mut at: BTreeMap<String, (Vec<Way>, usize)> = BTreeMap::new();
    let mut held = Held::new();
    for v in &d.locals {
        if let Some(r) = register(&v.name) {
            held.entry(r.to_string()).or_insert_with(|| v.name.clone());
        }
    }
    let mut body = std::mem::take(&mut d.body);
    let mut done = 0;
    map_body(&mut body, &mut |e| visit(e, &mut |e| {
        if let E::Asg(_, a, _) = &e {
            if let E::Id(n) = &**a {
                if let Some(r) = register(n) {
                    held.insert(r.to_string(), n.clone());
                }
            }
        }
        let E::Call(f, args) = &e else { return e };
        let E::Id(callee) = &**f else { return e };
        if args.len() < 4 || d.cx.is_local(callee) {
            return e;
        }
        let (ways, from) = at.entry(callee.clone()).or_insert_with(|| (if bare(callee) { calls(&flow, callee) } else { vec![] }, 0));
        for k in 0..ways.len() {
            let w = &ways[k];
            if w.call < *from || w.words.len() + 4 < args.len() || (0..4).any(|j| same(&args[j], &w.registers[j], &d, &held) == Some(false)) {
                continue;
            }
            // the known words in their order, the rest as computed; with all of them there only a contradiction speaks against it
            let whole = w.words.len() + 4 == args.len();
            let mut known = args[4..].iter().peekable();
            let mut new = args[..4].to_vec();
            let mut good = true;
            for v in &w.words {
                match known.peek() {
                    Some(e) if whole || same(e, v, &d, &held) == Some(true) => {
                        good &= same(e, v, &d, &held) != Some(false);
                        new.push(known.next().unwrap().clone());
                    }
                    _ => match v.as_ref().and_then(|v| written(v, &d, &held)) {
                        Some(e) => new.push(e),
                        None => good = false,
                    },
                }
            }
            if !good || known.next().is_some() {
                continue;
            }
            *from = w.call;
            let call = w.call;
            ways.remove(k);
            if args[4..].iter().any(|a| matches!(plain(a), E::Tern(..))) {
                ways.retain(|w| w.call != call);
            }
            if whole {
                return e;
            }
            done += 1;
            return E::Call(f.clone(), new);
        }
        e
    }));
    if done == 0 {
        return vec![];
    }
    d.body = body;
    let made = render(source, &d);
    if made == source { vec![] } else { vec![(cs(FAMILY), made)] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "path_stack_arguments.variants" {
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

    const DRAFT: &str = "extern char D_80001000[];\nextern char D_80002000[];\nextern char names[];\ns32 put();\nvoid rows(s32 arg0) {\n    s16 var_s3;\n    s32 sp94;\n    u8 *sp8C;\n\n    if (arg0 != 0) {\n        put(1, 4, 1, 0x51, D_80001000);\n    } else {\n        put(1, 4, 1, 0x51, D_80002000);\n    }\n    put(2, 4, 0, 0x88);\n}\n";
    const ASM: &str = "glabel rows\naddiu $v0, $s3, 0x4\nsll $v0, $v0, 16\nsra $v0, $v0, 16\nbnez $s0, .L1\nsw $v0, 0x10($sp)\nlui $v0, %hi(D_80002000)\nj .L2\naddiu $v0, $v0, %lo(D_80002000)\n.L1:\nlui $v0, %hi(D_80001000)\naddiu $v0, $v0, %lo(D_80001000)\n.L2:\naddiu $a0, $zero, 0x1\naddiu $a1, $zero, 0x4\naddiu $a2, $zero, 0x1\naddiu $a3, $zero, 0x51\njal put\nsw $v0, 0x14($sp)\naddiu $a0, $zero, 0x2\naddiu $a1, $zero, 0x4\naddu $a2, $zero, $zero\naddiu $a3, $zero, 0x88\nlw $t0, 0x94($sp)\nlw $t1, 0x8C($sp)\nsra $v0, $t0, 16\nlbu $v1, 0x0($t1)\nlui $t1, %hi(names)\naddiu $t1, $t1, %lo(names)\nsw $v0, 0x10($sp)\nsll $v0, $v1, 1\naddu $v0, $v0, $v1\nsll $v0, $v0, 2\naddu $v0, $v0, $t1\njal put\nsw $v0, 0x14($sp)\njr $ra\nnop\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("rows"), &[], &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn what_the_arms_share_and_a_straight_calls_words_are_written() {
        let one = all(DRAFT, ASM).remove(0);
        assert!(one.contains("put(1, 4, 1, 0x51, (s16) (var_s3 + 4), D_80001000);"), "{one}");
        assert!(one.contains("put(1, 4, 1, 0x51, (s16) (var_s3 + 4), D_80002000);"), "{one}");
        assert!(one.contains("put(2, 4, 0, 0x88, sp94 >> 0x10, *(u8 *) sp8C * 0xC + names);"), "{one}");
    }

    #[test]
    fn a_call_whose_arms_are_one_ternary_takes_the_shared_word() {
        let a = DRAFT.find("    if (").unwrap();
        let b = DRAFT.find("    put(2").unwrap();
        let one = all(&format!("{}    put(1, 4, 1, 0x51, (void *) (arg0 != 0 ? D_80001000 : D_80002000));\n{}", &DRAFT[..a], &DRAFT[b..]), ASM).remove(0);
        assert!(one.contains("0x51, (s16) (var_s3 + 4), (void *) (arg0 != 0 ? D_80001000 : D_80002000));"), "{one}");
        assert!(one.contains("0x88, sp94 >> 0x10, "), "{one}");
    }

    #[test]
    fn a_prototype_other_registers_and_a_value_without_a_name_stay() {
        assert!(all(&DRAFT.replace("s32 put();", "s32 put(s32, s32, s32, s32, void *);"), ASM).is_empty());
        assert!(all(DRAFT, &ASM.replace("$zero, 0x51", "$zero, 0x52").replace("$zero, 0x88", "$zero, 0x89")).is_empty());
        let one = all(DRAFT, &ASM.replace("0x94($sp)", "0x98($sp)")).remove(0);
        assert!(one.contains("put(2, 4, 0, 0x88);"), "{one}");
    }
}
