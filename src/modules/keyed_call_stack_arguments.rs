//! Rust-only repair: the stack arguments m2c lost from calls that keep their constant first arguments, when every way
//! the target has of making that call stores the same words.
//!
//! ```text
//! var_v0 = 0x12C;                          var_v0 = 0x12C;
//! if (G == 0) { var_v0 = 0xFA; }    ->     if (G == 0) { var_v0 = 0xFA; }
//! f(0x23, 0x23, p, c, var_v0, 4);          ((void (*)(s32, s32, void *, void *, s32, f32, s32, s32)) f)(0x23, 0x23, p, c,
//!                                              0x64, (f32) (s16) arg1, G != 0 ? 0x12C : 0xFA, 4);
//! ```
//!
//! The target is run forward along every path, keeping one state per distinct way of reaching an instruction: what each
//! register and each outgoing stack word holds. Each `jal` of the callee then reads the words its states
//! hold. A state also keeps which way each test of a loaded global went, so a word that differs only with that test is
//! `x != 0 ? A : B`. A draft call is matched to the states its literal arguments allow (an unknown register allows any
//! literal), and gets the words only when all those states hold the same ones, or differ only by such a test, all of them
//! known. Words stored before an earlier call are forgotten at that call, so nothing left over is passed.
//!
//! Only the outgoing area is read: it ends where the function first loads a stack slot or takes its address. Integer and
//! pointer words are simply appended (the draft's `f()` takes them). A float needs a prototype, or it would be promoted
//! to a double: the declaration gets one when every call of the callee is rewritten alike, else each call is cast.

use std::collections::{BTreeMap, BTreeSet};

use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "keyed_call_stack_arguments",
    families: &["keyed_call_stack_arguments"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "keyed_call_stack_arguments";
/// States kept apart at one instruction; past it they are joined into what they agree on.
const WAYS: usize = 128;
/// Instructions stepped before giving up.
const STEPS: usize = 400_000;
const WORDS: i64 = 8;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Val {
    Param(i64),
    Number(i64),
    Address(i64),
    Symbol(String, i64),
    /// (load, symbol, offset)
    Word(String, String, i64),
    /// a parameter's low halfword on its way through `sll 16`
    High(i64),
    /// a stack word stored with something not followed, or that the ways into here differ in: never passed on
    Unknown,
    /// (parameter, shift back): 16 is `(s16) p`, 15 is `(s16) p * 2`
    Half(i64, i64),
    /// an integer register's value moved to a float register, not converted
    Bits(Box<Val>),
    Float(Box<Val>),
}

#[derive(Clone, Debug, Default)]
struct Ins {
    op: String,
    args: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct State {
    regs: BTreeMap<String, Val>,
    words: BTreeMap<i64, Val>,
    /// loaded values branched on: whether each wasn't zero on this path
    tests: BTreeMap<Val, bool>,
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(inner) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        let (v, how) = inner.split_once(' ')?;
        let v = number(v)?;
        let (op, k) = how.split_once(' ')?;
        let k = number(k)?;
        return match op {
            ">>" => Some(v >> k),
            "&" => Some(v & k),
            _ => None,
        };
    }
    let (neg, d) = t.strip_prefix('-').map_or((false, t), |d| (true, d));
    let v = match d.strip_prefix("0x").or(d.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => d.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `0x10($sp)` as (offset, base).
fn place(t: &str) -> Option<(&str, &str)> {
    let at = t.rfind('(')?;
    Some((&t[..at], t[at + 1..].trim_end_matches(')')))
}

fn relocated(t: &str, which: &str) -> Option<(String, i64)> {
    let inner = t.strip_prefix(which)?.strip_suffix(')')?;
    match inner.split_once('+') {
        Some((s, k)) => Some((s.trim().to_string(), number(k)?)),
        None => Some((inner.trim().to_string(), 0)),
    }
}

fn likely(op: &str) -> bool {
    op.starts_with('b') && op.ends_with('l') && !matches!(op, "bal" | "bgezal" | "bltzal")
}

fn branches(op: &str) -> bool {
    op.starts_with('b') && !matches!(op, "break" | "bal" | "bgezal" | "bltzal")
}

fn parse(asm: &[char]) -> (Vec<Ins>, BTreeMap<String, usize>, Vec<usize>) {
    let comment = re(r"/\*.*?\*/");
    let (mut ins, mut labels, mut table): (Vec<Ins>, BTreeMap<String, usize>, Vec<usize>) = Default::default();
    let text: String = super::csource::sub(&comment, asm, &[' ']).into_iter().collect();
    for line in text.lines() {
        let t = line.trim();
        if let Some(name) = t.strip_suffix(':') {
            labels.insert(name.to_string(), ins.len());
            continue;
        }
        if let Some(name) = t.strip_prefix("jlabel ") {
            labels.insert(name.trim().to_string(), ins.len());
            table.push(ins.len());
            continue;
        }
        if t.is_empty() || t.starts_with('.') || ["glabel", "endlabel", "nonmatching", "dlabel", "enddlabel"].iter().any(|p| t.starts_with(p)) {
            continue;
        }
        let (op, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let args = if rest.trim().is_empty() { vec![] } else { rest.split(',').map(|x| x.trim().to_string()).collect() };
        ins.push(Ins { op: op.to_string(), args });
    }
    (ins, labels, table)
}

fn value(s: &State, r: &str) -> Option<Val> {
    if r == "$zero" {
        return Some(Val::Number(0));
    }
    s.regs.get(r).cloned()
}

fn set(s: &mut State, r: &str, v: Option<Val>) {
    match v {
        Some(v) => s.regs.insert(r.to_string(), v),
        None => s.regs.remove(r),
    };
}

fn step(i: &Ins, s: &mut State) {
    let a = &i.args;
    let op = i.op.as_str();
    if a.is_empty() || branches(op) || matches!(op, "j" | "b" | "jr" | "jal" | "jalr" | "nop" | "mult" | "multu" | "div" | "divu") && a.len() < 3 {
        return;
    }
    if matches!(op, "sw" | "swc1" | "sh" | "sb" | "sd" | "sdc1") {
        if let Some((k, "$sp")) = a.get(1).and_then(|x| place(x)) {
            if let Some(k) = number(k).filter(|&k| k >= 0x10 && k < 0x10 + 4 * WORDS) {
                let v = matches!(op, "sw" | "swc1").then(|| value(s, &a[0])).flatten();
                s.words.insert(k & !3, v.unwrap_or(Val::Unknown));
                if matches!(op, "sd" | "sdc1") {
                    s.words.insert((k & !3) + 4, Val::Unknown);
                }
            }
        } else {
            // a store elsewhere may write a tested global
            s.tests.clear();
        }
        return;
    }
    if op == "mtc1" && a.len() == 2 {
        let v = value(s, &a[0]).map(|v| Val::Bits(Box::new(v)));
        set(s, &a[1], v);
        return;
    }
    let new = match (op, a.len()) {
        ("move", 2) => value(s, &a[1]),
        ("addu" | "or" | "daddu", 3) if a[2] == "$zero" => value(s, &a[1]),
        ("addu" | "or" | "daddu", 3) if a[1] == "$zero" => value(s, &a[2]),
        ("li", 2) => number(&a[1]).map(Val::Number),
        ("lui", 2) => relocated(&a[1], "%hi(").map(|(n, k)| Val::Symbol(n, k)).or_else(|| number(&a[1]).map(|v| Val::Number(v << 16))),
        ("addiu" | "ori", 3) => {
            if let Some((n, k)) = relocated(&a[2], "%lo(") {
                Some(Val::Symbol(n, k))
            } else {
                number(&a[2]).and_then(|k| match (a[1].as_str(), value(s, &a[1])) {
                    ("$sp", _) => Some(Val::Address(k)),
                    (_, Some(Val::Number(v))) => Some(Val::Number(if op == "ori" { v | k } else { v + k })),
                    (_, Some(Val::Symbol(n, v))) if op == "addiu" => Some(Val::Symbol(n, v + k)),
                    _ => None,
                })
            }
        }
        ("sll", 3) => match (value(s, &a[1]), number(&a[2])) {
            (Some(Val::Param(p)), Some(16)) => Some(Val::High(p)),
            (Some(Val::Number(v)), Some(k)) => Some(Val::Number(i64::from((v as i32).wrapping_shl(k as u32)))),
            _ => None,
        },
        ("sra", 3) => match (value(s, &a[1]), number(&a[2])) {
            (Some(Val::High(p)), Some(k @ (15 | 16))) => Some(Val::Half(p, k)),
            (Some(Val::Number(v)), Some(k)) => Some(Val::Number(i64::from((v as i32) >> (k & 31)))),
            _ => None,
        },
        ("cvt.s.w", 2) => match value(s, &a[1]) {
            Some(Val::Bits(v)) if matches!(*v, Val::Param(_) | Val::Half(..) | Val::Number(_)) => Some(Val::Float(v)),
            _ => None,
        },
        ("lw" | "lh" | "lhu" | "lb" | "lbu", 2) => place(&a[1]).and_then(|(k, base)| {
            if let Some((n, o)) = relocated(k, "%lo(") {
                return Some(Val::Word(op.to_string(), n, o));
            }
            match value(s, base)? {
                Val::Symbol(n, o) => Some(Val::Word(op.to_string(), n, o + number(k)?)),
                _ => None,
            }
        }),
        _ => None,
    };
    set(s, &a[0], new);
}

/// Past a call: only the saved registers keep their values, and no argument is in place any more.
fn called(s: &mut State) {
    s.regs.retain(|r, _| r.starts_with("$s") || r == "$fp" || r.strip_prefix("$fs").is_some());
    s.words.clear();
    s.tests.clear();
}

fn join(into: &mut State, other: &State) {
    into.regs.retain(|k, v| other.regs.get(k) == Some(v));
    // a word only one way stored, or that two ways store differently, is still an argument: it just isn't known
    for (k, v) in &other.words {
        if into.words.get(k) != Some(v) {
            into.words.insert(*k, Val::Unknown);
        }
    }
    for (k, v) in &mut into.words {
        if !other.words.contains_key(k) {
            *v = Val::Unknown;
        }
    }
    into.tests.retain(|k, v| other.tests.get(k) == Some(v));
}

/// For each loop's head, the registers its body writes: what they hold there changes from one pass to the next.
fn varying(ins: &[Ins], labels: &BTreeMap<String, usize>) -> BTreeMap<usize, BTreeSet<String>> {
    let mut out: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    for (k, i) in ins.iter().enumerate() {
        if !branches(&i.op) && !matches!(i.op.as_str(), "j" | "b") {
            continue;
        }
        let Some(&top) = i.args.last().and_then(|l| labels.get(l)).filter(|&&top| top <= k) else { continue };
        let written = out.entry(top).or_default();
        for w in &ins[top..ins.len().min(k + 2)] {
            let stores = matches!(w.op.as_str(), "sw" | "swc1" | "sh" | "sb" | "sd" | "sdc1" | "swl" | "swr");
            if !stores && !branches(&w.op) && !matches!(w.op.as_str(), "j" | "jal" | "jalr" | "jr") {
                if let Some(d) = w.args.first() {
                    written.insert(d.clone());
                }
            }
        }
    }
    out
}

/// Where the outgoing arguments end: the caller never reads them back nor takes their address.
fn outgoing_end(ins: &[Ins]) -> i64 {
    ins.iter()
        .filter_map(|i| match (i.op.as_str(), i.args.len()) {
            ("lw" | "lh" | "lhu" | "lb" | "lbu" | "lwc1" | "ldc1" | "ld" | "lwl" | "lwr", 2) => place(&i.args[1]).filter(|p| p.1 == "$sp").and_then(|p| number(p.0)),
            ("addiu", 3) if i.args[1] == "$sp" && i.args[0] != "$sp" => number(&i.args[2]),
            _ => None,
        })
        .filter(|&k| k >= 0x10)
        .min()
        .unwrap_or(0x10 + 4 * WORDS)
}

/// The states at each `jal` of each callee, after its delay slot.
fn run(asm: &[char]) -> Option<BTreeMap<String, BTreeSet<State>>> {
    let (ins, labels, table) = parse(asm);
    if ins.is_empty() {
        return None;
    }
    let loops = varying(&ins, &labels);
    let end = outgoing_end(&ins);
    let mut leads: BTreeSet<usize> = labels.values().copied().collect();
    for (k, i) in ins.iter().enumerate() {
        if branches(&i.op) || matches!(i.op.as_str(), "j" | "b" | "jr" | "jal" | "jalr") {
            leads.insert(k + 2);
        }
    }
    let mut seen: BTreeMap<usize, BTreeSet<State>> = BTreeMap::new();
    let mut widened: BTreeMap<usize, State> = BTreeMap::new();
    let mut calls_at: BTreeMap<String, BTreeSet<State>> = BTreeMap::new();
    let start = State { regs: (0..4).map(|k| (format!("$a{k}"), Val::Param(k))).collect(), ..State::default() };
    let mut open = vec![(0usize, start)];
    let mut steps = 0;
    while let Some((top, mut state)) = open.pop() {
        if top >= ins.len() {
            continue;
        }
        if let Some(written) = loops.get(&top) {
            state.regs.retain(|r, _| !written.contains(r));
        }
        if let Some(one) = widened.get_mut(&top) {
            let before = one.clone();
            join(one, &state);
            if *one == before {
                continue;
            }
            state = one.clone();
        } else {
            let at = seen.entry(top).or_default();
            if !at.insert(state.clone()) {
                continue;
            }
            if at.len() > WAYS {
                let mut one = state.clone();
                for s in at.iter() {
                    join(&mut one, s);
                }
                state = one.clone();
                widened.insert(top, one);
            }
        }
        let mut k = top;
        loop {
            steps += 1;
            if steps > STEPS {
                return None;
            }
            let i = &ins[k];
            let slot = ins.get(k + 1);
            let target = i.args.last().and_then(|l| labels.get(l)).copied();
            if branches(&i.op) {
                let tested = matches!(i.op.as_str(), "beqz" | "bnez" | "beqzl" | "bnezl")
                    .then(|| i.args.first().and_then(|r| value(&state, r)))
                    .flatten()
                    .filter(|v| matches!(v, Val::Word(..)));
                let mut taken = state.clone();
                if let Some(s) = slot {
                    step(s, &mut taken);
                    if !likely(&i.op) {
                        step(s, &mut state);
                    }
                }
                // a path that already went the other way on the same value doesn't go this one
                let (mut jumps, mut falls) = (true, true);
                if let Some(v) = tested {
                    let nonzero = i.op.starts_with("bnez");
                    jumps = *taken.tests.entry(v.clone()).or_insert(nonzero) == nonzero;
                    falls = *state.tests.entry(v).or_insert(!nonzero) != nonzero;
                }
                if let Some(t) = target.filter(|_| jumps) {
                    open.push((t, taken));
                }
                if falls {
                    open.push((k + 2, state));
                }
                break;
            }
            if matches!(i.op.as_str(), "j" | "b" | "jr") {
                if let Some(s) = slot {
                    step(s, &mut state);
                }
                if i.op == "jr" {
                    if i.args.first().is_some_and(|r| r != "$ra") {
                        open.extend(table.iter().map(|&t| (t, state.clone())));
                    }
                } else if let Some(t) = target {
                    open.push((t, state));
                }
                break;
            }
            if matches!(i.op.as_str(), "jal" | "jalr") {
                if let Some(s) = slot {
                    step(s, &mut state);
                }
                let at = calls_at.entry(i.args.first().cloned().unwrap_or_default()).or_default();
                let mut here = state.clone();
                here.words.retain(|&k, _| k < end);
                at.insert(here);
                if at.len() > 4 * WAYS * WAYS {
                    return None;
                }
                called(&mut state);
                open.push((k + 2, state));
                break;
            }
            step(i, &mut state);
            k += 1;
            if k >= ins.len() {
                break;
            }
            if leads.contains(&k) {
                open.push((k, state));
                break;
            }
        }
    }
    Some(calls_at)
}

fn literal(t: &str) -> Option<i64> {
    let t = t.trim();
    if t == "NULL" {
        return Some(0);
    }
    number(t.trim_end_matches(['U', 'u']))
}

fn decimal(k: i64) -> String {
    if (-9..10).contains(&k) {
        k.to_string()
    } else if k < 0 {
        format!("-0x{:X}", -k)
    } else {
        format!("0x{k:X}")
    }
}

struct Draft<'a> {
    /// the parameters in order: (type, name)
    params: &'a [(String, String)],
    clean: &'a [char],
    body: String,
}

impl Draft<'_> {
    fn declared(&self, text: &str) -> bool {
        re(text).search(self.clean, 0).is_some()
    }

    fn word(&self, word: &Word, needs: &mut BTreeSet<String>) -> Option<(String, &'static str)> {
        match word {
            Word::Same(v) => self.named(v, needs),
            Word::Pick(test, yes, no) => {
                let (test, _) = self.named(test, needs)?;
                let (yes, kind) = self.named(yes, needs)?;
                let (no, other) = self.named(no, needs)?;
                (kind == other).then(|| (format!("{test} != 0 ? {yes} : {no}"), kind))
            }
        }
    }

    /// `value` in C, and the type a prototype takes for it; names it needs declared go into `needs`.
    fn named(&self, value: &Val, needs: &mut BTreeSet<String>) -> Option<(String, &'static str)> {
        // no float or 64-bit parameter before it: one register each
        let param = |k: i64| {
            let k = usize::try_from(k).ok()?;
            if self.params.iter().take(k + 1).any(|p| matches!(p.0.as_str(), "f32" | "f64" | "s64" | "u64" | "float" | "double")) {
                return None;
            }
            self.params.get(k)
        };
        Some(match value {
            Val::Param(k) => {
                let (ty, n) = param(*k)?;
                (n.clone(), if ty.ends_with('*') { "void *" } else { "s32" })
            }
            Val::Number(k) => (decimal(*k), "s32"),
            Val::Half(k, shift) => {
                let (_, n) = param(*k)?;
                (if *shift == 16 { format!("(s16) {n}") } else { format!("(s16) {n} * 2") }, "s32")
            }
            Val::Float(v) => {
                let (text, _) = self.named(v, needs)?;
                (if text.contains('?') || text.ends_with("* 2") { format!("(f32) ({text})") } else { format!("(f32) {text}") }, "f32")
            }
            Val::Address(k) => {
                let n = [format!("sp{k:X}"), format!("sp{k:x}")].into_iter().find(|n| re(&format!(r"\b{n}\b")).search(&cs(&self.body), 0).is_some())?;
                let array = re(&format!(r"\b{n}\s*\[[^\]=;]*\]\s*;")).search(&cs(&self.body), 0).is_some();
                (if array { n } else { format!("&{n}") }, "void *")
            }
            Val::Symbol(s, k) => {
                if !self.declared(&format!(r"\b{s}\b")) {
                    needs.insert(format!("extern u8 {s}[];"));
                }
                (if *k == 0 { format!("&{s}") } else { format!("(u8 *) &{s} + 0x{k:X}") }, "void *")
            }
            Val::Word(op, s, k) => {
                let ty = match op.as_str() {
                    "lw" => "s32",
                    "lh" => "s16",
                    "lhu" => "u16",
                    "lb" => "s8",
                    _ => "u8",
                };
                let known = self.declared(&format!(r"\b{s}\b"));
                if !known {
                    needs.insert(format!("extern {ty} {s};"));
                }
                let plain = *k == 0 && (!known || self.declared(&format!(r"(?m)^extern\s+{ty}\s+{s}\s*;")));
                let text = if plain {
                    s.clone()
                } else if *k == 0 {
                    format!("*({ty} *) &{s}")
                } else {
                    format!("*({ty} *) ((u8 *) &{s} + 0x{k:X})")
                };
                (text, "s32")
            }
            // a float constant moved over as its bits
            Val::Bits(v) => {
                let Val::Number(bits) = **v else { return None };
                let f = f32::from_bits(u32::try_from(bits & 0xFFFF_FFFF).ok()?);
                if !f.is_finite() || (f != 0.0 && (f.abs() < 1e-6 || f.abs() > 1e12)) {
                    return None;
                }
                (format!("{f:?}f"), "f32")
            }
            Val::High(_) | Val::Unknown => return None,
        })
    }
}

/// The words a state holds at `0x10($sp)` and on, up to the first it doesn't.
fn stored(s: &State) -> Vec<&Val> {
    (0..WORDS).map_while(|k| s.words.get(&(0x10 + 4 * k)).filter(|v| **v != Val::Unknown)).collect()
}

/// What one stack word is at a call.
#[derive(Debug, PartialEq)]
enum Word<'a> {
    Same(&'a Val),
    /// (tested value, when it isn't zero, when it is)
    Pick(&'a Val, &'a Val, &'a Val),
}

/// The one value `k` has over the states, or the two a test they all took tells apart.
fn merged<'a>(states: &[(&'a State, Vec<&'a Val>)], k: usize) -> Option<Word<'a>> {
    let first = states.first()?.1[k];
    if states.iter().all(|s| s.1[k] == first) {
        return Some(Word::Same(first));
    }
    states[0].0.tests.keys().find_map(|test| {
        let mut ways: [Option<&Val>; 2] = [None, None];
        for (s, words) in states {
            let way = usize::from(*s.tests.get(test)?);
            if *ways[way].get_or_insert(words[k]) != words[k] {
                return None;
            }
        }
        Some(Word::Pick(test, ways[1]?, ways[0]?))
    })
}

/// Whether the draft's own literals past the fourth are among these words, in order and ending with the last.
fn keeps(words: &[Word], extras: &[Option<i64>]) -> bool {
    let holds = |w: &Word, f: i64| match w {
        Word::Same(v) => **v == Val::Number(f),
        Word::Pick(_, a, b) => **a == Val::Number(f) || **b == Val::Number(f),
    };
    let mut left = words.len();
    extras.iter().enumerate().rev().all(|(k, extra)| {
        let Some(f) = extra else { return true };
        if k + 1 == extras.len() {
            left = words.len().saturating_sub(1);
            return words.last().is_some_and(|w| holds(w, *f));
        }
        match words[..left].iter().rposition(|w| holds(w, *f)) {
            Some(at) => {
                left = at;
                true
            }
            None => false,
        }
    })
}

/// The words every state the literal arguments allow holds, when they agree on all of them.
fn agreed<'a>(states: &'a BTreeSet<State>, fixed: &[Option<i64>], most: usize) -> Option<Vec<Word<'a>>> {
    let mut found = vec![];
    for s in states {
        let other = fixed.iter().take(4).enumerate().any(|(k, f)| match (f, s.regs.get(&format!("$a{k}"))) {
            (Some(f), Some(Val::Number(n))) => (n - f) & 0xFFFF != 0,
            // a constant the draft passes is one the target builds: a register holding anything else means the draft's
            // arguments don't stand where the registers do (m2c leaves out the ones passed straight through)
            (Some(_), _) => true,
            (None, _) => false,
        });
        if other {
            continue;
        }
        // the draft's own words past the fourth end with its last one
        if let (true, Some(Some(f)), Some(Val::Number(n))) = (fixed.len() > 4, fixed.last(), s.words.get(&(0x10 + 4 * (most as i64 - 1)))) {
            if f != n {
                continue;
            }
        }
        let words = stored(s);
        // every slot stored since the last call is an argument: with one of them unknown the list would be cut short
        if words.len() != most || s.words.len() != most {
            return None;
        }
        found.push((s, words));
    }
    (0..most).map(|k| merged(&found, k)).collect()
}

fn rewrite(source: &[char], name: &[char], callee: &str, states: &BTreeSet<State>) -> Option<Text> {
    let most = states.iter().map(|s| stored(s).len()).max().filter(|&n| n > 0)?;
    let part = view(source, name)?;
    let head = slice(&part.clean, 0, part.opening);
    // a callee with a parameter list keeps it: only one declared without is read
    let proto = re(&format!(r"(?m)^[ \t]*(?P<ret>(?:extern\s+)?{IDENT}(?:\s*\*+)?)\s*\b{callee}\s*\((?P<list>[^;{{}}]*)\)\s*;"));
    if let Some(m) = proto.search(&part.clean, 0) {
        if !slice(&part.clean, m[4]?, m[5]?).iter().all(|c| c.is_whitespace()) {
            return None;
        }
    }
    let n: String = name.iter().collect();
    let m = re(&format!(r"\b{n}\s*\(([^{{}};]*)\)\s*\Z")).search(head, 0)?;
    let list = &head[m[2]?..m[3]?];
    let params: Vec<(String, String)> = split_args(list)
        .into_iter()
        .filter_map(|(a, b)| {
            let one: String = list[a..b].iter().collect::<String>().trim().to_string();
            let c = cs(&one);
            let n = re(&format!(r"({IDENT})\s*\Z")).search(&c, 0)?;
            Some((c[..n[2]?].iter().collect::<String>().trim().to_string(), c[n[2]?..n[3]?].iter().collect()))
        })
        .collect();
    let draft = Draft { params: &params, clean: &part.clean, body: slice(&part.clean, part.opening, part.end).iter().collect() };
    let mut needs = BTreeSet::new();
    let mut found: Vec<Found> = vec![];
    let sites = calls(&part, &cs(callee));
    for &(a, b) in &sites {
        let args = slice(&part.clean, a, b);
        let spans = split_args(args);
        if spans.len() >= 4 + most {
            continue;
        }
        let texts: Vec<String> = spans.iter().map(|&(x, y)| source[a + x..a + y].iter().collect::<String>().trim().to_string()).collect();
        let fixed: Vec<Option<i64>> = spans.iter().map(|&(x, y)| literal(&args[x..y].iter().collect::<String>())).collect();
        // fewer than the four registers: the draft lost more than the stack words
        if spans.len() < 4 || fixed.iter().take(4).all(Option::is_none) {
            continue;
        }
        let Some(words) = agreed(states, &fixed, most).filter(|w| keeps(w, &fixed[4..])) else { continue };
        let mut here = BTreeSet::new();
        let Some(named) = words.iter().map(|w| draft.word(w, &mut here)).collect::<Option<Vec<_>>>() else { continue };
        needs.extend(here);
        found.push(Found { a, b, cut: a + spans[3].1, texts: texts[..4].to_vec(), words: named });
    }
    if found.is_empty() {
        return None;
    }
    let mut edits: Vec<Edit> = vec![];
    let float = |f: &Found| f.words.iter().any(|w| w.1 == "f32");
    if found.iter().any(float) {
        // a float register argument would be converted by the integer prototype
        let floating = |t: &String| {
            t.contains("M2C_BITS_F32") || t.contains("f32") || re(r"\d\.\d*f?\b").search(&cs(t), 0).is_some() || draft.declared(&format!(r"\b(?:f32|float|f64|double)\s+{}\b", regex_name(t)))
        };
        if found.iter().any(|f| f.texts.iter().any(floating)) {
            return None;
        }
    }
    let types = |f: &Found| -> Vec<&'static str> {
        let mut out: Vec<&'static str> = f.texts.iter().map(|t| if pointer(t) { "void *" } else { "s32" }).collect();
        out.extend(f.words.iter().map(|w| w.1));
        out
    };
    let shared = found.len() == sites.len() && found.iter().all(|f| types(f) == types(&found[0]));
    let declaration = proto.search(&part.clean, 0).and_then(|m| Some((m[4]?, m[5]?)));
    let prototyped = found.iter().any(float) && shared && declaration.is_some();
    if prototyped {
        let (x, y) = declaration?;
        edits.push((x, y, cs(&types(&found[0]).join(", "))));
    }
    for f in &found {
        let more: String = f.words.iter().map(|w| format!(", {}", w.0)).collect();
        if !float(f) || prototyped {
            edits.push((f.cut, f.b, cs(&more)));
            continue;
        }
        // the name before the parenthesis
        let mut open = f.a;
        while open > 0 && part.clean[open - 1] != '(' {
            open -= 1;
        }
        let mut start = open - 1;
        while start > 0 && part.clean[start - 1].is_whitespace() {
            start -= 1;
        }
        start -= callee.len();
        let before: String = part.clean[part.opening..start].iter().collect::<String>().trim_end().to_string();
        let ret = if before.ends_with(['{', '}', ';', ':', ')']) || before.ends_with("else") { "void" } else { "s32" };
        edits.push((start, f.b + 1, cs(&format!("(({ret} (*)({})) {callee})({}{more})", types(f).join(", "), f.texts.join(", ")))));
    }
    if !needs.is_empty() {
        let line = head.iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        edits.push((line, line, cs(&needs.iter().map(|d| format!("{d}\n")).collect::<String>())));
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// A call to rewrite: the span of its arguments, the four it keeps and the words it gets, each with its type.
struct Found {
    a: usize,
    b: usize,
    /// where the fourth argument ends: what the draft put after it is replaced
    cut: usize,
    texts: Vec<String>,
    words: Vec<(String, &'static str)>,
}

fn pointer(t: &str) -> bool {
    t.starts_with('&') || t == "NULL" || re(r"\Asp[0-9A-Fa-f]+\Z").search(&cs(t), 0).is_some()
}

/// `t` when it is a plain name, else something no declaration has.
fn regex_name(t: &str) -> &str {
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        t
    } else {
        "__none__"
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    if !asm.windows(9).any(|w| w.iter().copied().eq("0x10($sp)".chars())) {
        return vec![];
    }
    let Some(found) = run(asm) else { return vec![] };
    let mut all = source.to_vec();
    let mut hit = false;
    for (callee, states) in &found {
        if let Some(t) = rewrite(&all, name, callee, states) {
            all = t;
            hit = true;
        }
    }
    if hit {
        vec![(FAMILY, all)]
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "keyed_call_stack_arguments.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 g(); /* extern */\nextern s32 D_80000300;\nvoid f(s32 arg0, s16 arg1) {\n    s32 var_v0;\n\n    var_v0 = 0x12C;\n    if (D_80000300 == 0) {\n        var_v0 = 0xFA;\n    }\n    g(0x23, 0x23, arg0, 0, var_v0, 4);\n    g(0x24, 0x24, arg0, 0);\n}\n";
    // two ways into the first call, each storing the same words; two into the second, storing different ones
    const ASM: &str = "glabel f\n    addiu $sp, $sp, -0x30\n    addu $s0, $a1, $zero\n    beqz $a0, .L2\n     sll $v0, $s0, 16\n    sra $v0, $v0, 16\n    mtc1 $v0, $fv0\n    cvt.s.w $fv0, $fv0\n    swc1 $fv0, 0x14($sp)\n    j .L3\n     nop\n.L2:\n    sll $v0, $s0, 16\n    sra $v0, $v0, 16\n    mtc1 $v0, $fv0\n    cvt.s.w $fv0, $fv0\n    swc1 $fv0, 0x14($sp)\n.L3:\n    addiu $v0, $zero, 0x64\n    sw $v0, 0x10($sp)\n    lui $v0, %hi(D_80000300)\n    lw $v0, %lo(D_80000300)($v0)\n    bnez $v0, .L4\n     addiu $v0, $zero, 0x12C\n    addiu $v0, $zero, 0xFA\n.L4:\n    sw $v0, 0x18($sp)\n    addiu $v0, $zero, 0x4\n    sw $v0, 0x1C($sp)\n    addiu $a0, $zero, 0x23\n    addiu $a1, $zero, 0x23\n    addu $a3, $zero, $zero\n    jal g\n     addu $a2, $s0, $zero\n    beqz $s0, .L5\n     addiu $v0, $zero, 0x1\n    j .L6\n     sw $v0, 0x10($sp)\n.L5:\n    sw $zero, 0x10($sp)\n.L6:\n    addiu $a0, $zero, 0x24\n    addu $a3, $zero, $zero\n    jal g\n     addiu $a1, $zero, 0x24\n    jr $ra\n     addiu $sp, $sp, 0x30\n";

    fn out(source: &str, asm: &str) -> String {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect::<String>()).collect()
    }

    #[test]
    fn a_call_gets_the_words_every_way_stores() {
        let t = out(SOURCE, ASM);
        assert!(t.contains("((void (*)(s32, s32, s32, s32, s32, f32, s32, s32)) g)(0x23, 0x23, arg0, 0, 0x64, (f32) (s16) arg1, D_80000300 != 0 ? 0x12C : 0xFA, 4);"), "{t}");
        // the second call's ways disagree
        assert!(t.contains("g(0x24, 0x24, arg0, 0);"), "{t}");
        // the only call: the declaration takes the prototype
        let one = out(&SOURCE.replace("    g(0x24, 0x24, arg0, 0);\n", ""), ASM);
        assert!(one.contains("s32 g(s32, s32, s32, s32, s32, f32, s32, s32);") && one.contains("g(0x23, 0x23, arg0, 0, 0x64, (f32) (s16) arg1,"), "{one}");
        // integers are only appended
        let whole = ASM.replace("    swc1 $fv0, 0x14($sp)\n", "    sw $zero, 0x14($sp)\n");
        let t = out(SOURCE, &whole);
        assert!(t.contains("    g(0x23, 0x23, arg0, 0, 0x64, 0, D_80000300 != 0 ? 0x12C : 0xFA, 4);") && t.contains("s32 g();"), "{t}");
    }

    #[test]
    fn ways_that_disagree_or_words_left_from_an_earlier_call_are_declined() {
        let differ = ASM.replacen("sra $v0, $v0, 16", "sra $v0, $v0, 15", 1);
        assert_eq!(out(SOURCE, &differ), "");
        let unstored = ASM.replace("    sw $v0, 0x1C($sp)\n", "");
        assert_eq!(out(SOURCE, &unstored), "");
        // a slot the function reads back is its local, not an argument
        let local = ASM.replace("    jr $ra\n", "    lw $v1, 0x10($sp)\n    jr $ra\n");
        assert_eq!(out(SOURCE, &local), "");
        // the draft's own literal is not among the words
        assert_eq!(out(&SOURCE.replace("var_v0, 4);", "0x99, 4);"), ASM), "");
        // the draft's constant stands where the register holds something else: its list is shifted
        let shifted = ASM.replacen("addiu $a0, $zero, 0x23", "addu $a0, $s0, $zero", 1);
        assert_eq!(out(SOURCE, &shifted), "");
        // one more word, stored from a register that isn't followed: the list would be cut short
        let more = ASM.replace("    sw $v0, 0x1C($sp)\n", "    sw $v0, 0x1C($sp)\n    sw $t9, 0x20($sp)\n");
        assert_eq!(out(SOURCE, &more), "");
        // a prototype with parameters is the draft's own
        assert_eq!(out(&SOURCE.replace("s32 g();", "s32 g(s32, s32, s32, s32);"), ASM), "");
    }
}
