//! Rust-only repair: the function written from the Thumb target listing itself, one `u32` local per hardware register and
//! one statement per instruction.
//!
//! A long function of old_agbcc whose draft is hundreds or thousands of points away often needs an order of evaluation, a
//! copy or a reuse no spelling of the draft reaches. The listing has all of them: `ldrb r3, [r1, #0xC]` is
//! `v3 = *(u8 *)(v1 + 0xC);`, a branch is a `goto`. The compiler then undoes what it can see through (a constant copied, an
//! address derived from its neighbour, a value set and never read), so each such statement is followed by a test that is
//! never true, `if ((u16)v3 & 0x50000) v3 = 0;`: `cse` cannot see past it, and `combine` finds it false and drops it.
//!
//! What a test may read decides whether it goes without a trace:
//! - each test its own mask and its own reading of a value (`(u16)x`, `(u8)x`, `x >> 17`...), else `cse` shares it and it stays;
//! - a value set in the same block, else `gcse` moves the reading out of the loop. When a block has none, a value from outside
//!   of which no path meets the same reading twice. When there is none either, the statement goes without a test.
//!
//! What the arm sets says two more things. It must not be what the value is anyway (`v3 = 0; if (..) v3 = 0;` stops nothing).
//! And where the target keeps a value in a high register while low ones stand idle, the arm reads those: a register that
//! something lives in is not free to take. An address loaded before a loop and again behind it is loaded on one arm of a
//! test only, or `gcse` loads it in front of the loop.
//!
//! A call does not clobber a C variable: each scratch register gets a dead store of an odd constant after it, or a constant set
//! again after the call is dropped and the value kept over it. Two blocks that end alike and jump to one label are merged by
//! `cross_jump` where the target kept them; each gets its own copy of the first statement after the label, which folds back.
//!
//! What is left is the register order, which `fence_depths` solves (the locals are the target's registers, so its `v0` must
//! be allocated first). Measured on five functions of one GBA game (old_agbcc -mthumb-interwork -O2), draft -> this and the
//! fences: 680 -> 0 (90 instructions), 265 -> 0, 585 -> 0 (226), 1815 -> 0 (354), 4334 -> 2575 (602).
//!
//! It is for the last mile: the C is the machine's, not the author's, and a readable match is better when one is in reach.
//! A listing with anything unread (a jump table, a second epilogue, an instruction not known here) gets nothing.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "thumb_register_transcription",
    families: &["thumb_register_transcription"],
    needs: &["source", "name", "header", "asm"],
    order: 95,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const MAX_STATEMENTS: usize = 1500;
/// r0-r3 and r12: a call leaves nothing in them.
const CLOBBERED: u16 = 0x100F;
/// The ways a test reads a value; each is below bit 16 or so, whatever the value.
const READINGS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Label,
    Pool,
    Load,
    Store,
    /// A word stored for a call's fifth argument on.
    Argument,
    Branch,
    Goto,
    Call,
    Const,
    Copy,
    Shift,
    Op,
    Gone,
}

#[derive(Clone, Debug)]
struct Statement {
    text: String,
    sets: Option<usize>,
    uses: Vec<usize>,
    kind: Kind,
    /// The label a jump goes to, or the statement's own.
    label: String,
    /// The stack word of an `Argument`; the frame word of an address or a load.
    word: usize,
    constant: Option<String>,
    /// The registers read after it (bits).
    after: u16,
    call: Option<Call>,
}

#[derive(Clone, Debug)]
struct Call {
    callee: String,
    registers: Vec<String>,
    stack: Vec<String>,
    /// The first of the statements that store its stack arguments.
    first: Option<usize>,
}

fn has(set: u16, r: usize) -> bool {
    set >> r & 1 == 1
}

fn register(word: &str) -> Option<usize> {
    match word {
        "sb" => Some(9),
        "sl" => Some(10),
        "fp" => Some(11),
        "ip" => Some(12),
        _ => word.strip_prefix('r')?.parse().ok().filter(|&n| n < 13),
    }
}

fn number(word: &str) -> Option<i64> {
    let w = word.trim();
    let (sign, w) = w.strip_prefix('-').map_or((1, w), |w| (-1, w));
    let n = match w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => w.parse().ok()?,
    };
    Some(sign * n)
}

fn immediate(word: &str) -> Option<i64> {
    number(word.trim().strip_prefix('#')?)
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(t: &[char], word: &str) -> bool {
    re(&format!(r"(?<!\w){word}(?!\w)")).search(t, 0).is_some()
}

/// The listing's lines: a label (`name:`), or an instruction as its mnemonic and operands. Comments, directives and data gone.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Label(String),
    Instruction(String, Vec<String>),
}

struct Listing {
    lines: Vec<Line>,
    pools: HashMap<String, String>,
}

fn listing(asm: &str) -> Listing {
    let (mut lines, mut pools) = (vec![], HashMap::new());
    for raw in asm.lines() {
        let mut line = raw.split(" @").next().unwrap().split("//").next().unwrap().trim();
        if let Some((label, rest)) = line.split_once(':').filter(|(l, _)| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || "_.$".contains(c))) {
            let rest = rest.trim();
            if let Some(value) = rest.strip_prefix(".4byte").or_else(|| rest.strip_prefix(".word")) {
                pools.insert(label.to_string(), value.trim().to_string());
                continue;
            }
            lines.push(Line::Label(label.to_string()));
            line = rest;
        }
        let (op, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if op.is_empty() || op.starts_with('.') || op.contains("func") || op == "glabel" {
            continue;
        }
        let (mut operands, mut depth, mut word) = (vec![], 0, String::new());
        for c in rest.chars() {
            depth += match c {
                '[' | '{' => 1,
                ']' | '}' => -1,
                _ => 0,
            };
            if c == ',' && depth == 0 {
                operands.push(word.trim().to_string());
                word.clear();
            } else {
                word.push(c);
            }
        }
        if !word.trim().is_empty() {
            operands.push(word.trim().to_string());
        }
        lines.push(Line::Instruction(op.to_ascii_lowercase(), operands));
    }
    Listing { lines, pools }
}

/// `[base, offset]` as its two words.
fn memory(operand: &str) -> Option<(String, String)> {
    let inside = operand.strip_prefix('[')?.strip_suffix(']')?;
    let (base, offset) = inside.split_once(',').unwrap_or((inside, "#0"));
    Some((base.trim().to_string(), offset.trim().to_string()))
}

/// How many arguments each callee gets, by the registers and outgoing stack words set in the block before each call: the
/// fewest any of its calls has.
fn arguments(lines: &[Line]) -> HashMap<String, usize> {
    let mut read = HashSet::new();
    for line in lines {
        if let Line::Instruction(op, a) = line {
            if op.starts_with("ldr") {
                if let Some((_, o)) = a.get(1).and_then(|m| memory(m)).filter(|m| m.0 == "sp") {
                    read.insert(immediate(&o));
                }
            } else if op.starts_with("add") && a.len() == 3 && a[1] == "sp" {
                read.insert(immediate(&a[2]));
            }
        }
    }
    let (mut out, mut set, mut words): (HashMap<String, usize>, u16, HashSet<i64>) = (HashMap::new(), 0, HashSet::new());
    for line in lines {
        let Line::Instruction(op, a) = line else {
            (set, words) = (0, HashSet::new());
            continue;
        };
        if op == "bl" && !a.is_empty() {
            let mut n = (0..4).take_while(|&r| has(set, r)).count();
            while n >= 4 && words.contains(&(4 * (n as i64 - 4))) {
                n += 1;
            }
            let fewest = out.entry(a[0].clone()).or_insert(n);
            *fewest = n.min(*fewest);
            (set, words) = (0, HashSet::new());
        } else if op.starts_with("str") {
            if let Some(o) = a.get(1).and_then(|m| memory(m)).filter(|m| m.0 == "sp").and_then(|m| immediate(&m.1)) {
                if !read.contains(&Some(o)) {
                    words.insert(o);
                }
            }
        } else if !op.starts_with("cmp") && !op.starts_with("cmn") && !op.starts_with("tst") && (!op.starts_with('b') || op.starts_with("bic")) {
            if let Some(r) = a.first().and_then(|r| register(r)) {
                set |= 1 << r;
            }
        }
    }
    out
}

/// What the file says of the names the listing uses.
struct File<'a> {
    source: &'a [char],
    header: &'a [char],
    names: HashMap<String, String>,
    guess: HashMap<String, usize>,
    missing: BTreeSet<String>,
}

impl File<'_> {
    fn callee(&self, name: &str) -> String {
        self.names.get(name).cloned().unwrap_or_else(|| name.to_string())
    }

    /// The most arguments any mention of `name(` has.
    fn arity(&self, name: &str) -> usize {
        let mut most = 0;
        for t in [self.source, self.header] {
            for m in finditer(&re(&format!(r"(?<!\w){name}\s*\(")), t, 0, t.len()) {
                let (from, mut at, mut depth, mut commas) = (m[1].unwrap(), m[1].unwrap(), 1, 0);
                while at < t.len() && depth > 0 {
                    match t[at] {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        ',' if depth == 1 => commas += 1,
                        _ => {}
                    }
                    at += 1;
                }
                let inside = text(&t[from..at.max(from + 1) - 1]);
                if !matches!(inside.trim(), "" | "void") {
                    most = most.max(commas + 1);
                }
            }
        }
        most
    }

    fn count(&self, listed: &str) -> usize {
        match self.arity(&self.callee(listed)) {
            0 => self.guess.get(listed).copied().unwrap_or(0),
            n => n,
        }
    }

    /// The value of a literal pool word. An address `movs` and `lsls` could make must be a symbol's to be loaded.
    fn constant(&mut self, word: &str) -> Option<String> {
        let word = word.trim_start_matches('=').trim();
        if let Some(n) = number(word) {
            let n = n as u32;
            let symbol = format!("D_{n:08X}");
            if !matches!(n >> 24, 2 | 3 | 8 | 9) || [self.source, self.header].iter().any(|t| re(&format!(r"#\s*define\s+{symbol}(?!\w)")).search(t, 0).is_some()) {
                return Some(format!("0x{n:X}"));
            }
            self.missing.insert(symbol.clone());
            return Some(format!("(u32)&{symbol}"));
        }
        let (name, offset) = word.split_once('+').map_or((word, None), |(n, o)| (n.trim(), number(o)));
        if name.is_empty() || name.starts_with(['_', '.']) || !name.chars().all(|c| c.is_alphanumeric() || c == '_') || word.contains('+') && offset.is_none() {
            return None;
        }
        let name = self.callee(name);
        self.missing.insert(name.clone());
        Some(match offset {
            Some(o) => format!("(u32)&{name} + 0x{o:X}"),
            None => format!("(u32)&{name}"),
        })
    }
}

/// The function as statements, with the size of its frame and the registers it uses. `None`: something is not understood.
struct Function {
    statements: Vec<Statement>,
    frame: usize,
    outgoing: usize,
    used: u16,
}

fn condition(op: &str) -> Option<(&'static str, bool)> {
    Some(match op {
        "beq" => ("==", false),
        "bne" => ("!=", false),
        "bcc" | "blo" => ("<", false),
        "bcs" | "bhs" => (">=", false),
        "bhi" => (">", false),
        "bls" => ("<=", false),
        "blt" => ("<", true),
        "bge" => (">=", true),
        "bgt" => (">", true),
        "ble" => ("<=", true),
        _ => return None,
    })
}

fn push(s: &mut Vec<Statement>, text: String, sets: Option<usize>, uses: Vec<usize>, kind: Kind) {
    s.push(Statement { text, sets, uses, kind, label: String::new(), word: 0, constant: None, after: 0, call: None });
}

fn read(list: &Listing, file: &mut File, name: &str, parameters: &[String]) -> Option<Function> {
    let lines = &list.lines;
    let saves = |op: &str, a: &[String]| op == "mov" && a.len() == 2 && register(&a[0]).is_some_and(|r| (4..8).contains(&r)) && register(&a[1]).is_some_and(|r| r > 7);
    let (mut start, mut frame, mut pushed) = (0, 0usize, 0usize);
    for (i, line) in lines.iter().enumerate() {
        match line {
            Line::Label(l) if !l.starts_with('_') => start = i + 1,
            Line::Instruction(op, a) if op == "push" => {
                for part in a.join(",").trim_matches(['{', '}']).split(',') {
                    pushed += match part.trim().split_once('-') {
                        Some((from, to)) => register(to)?.checked_sub(register(from)?)? + 1,
                        None => 1,
                    };
                }
                start = i + 1;
            }
            Line::Instruction(op, a) if (op == "add" || op == "sub") && a.len() == 2 && a[0] == "sp" => {
                frame = immediate(&a[1])?.unsigned_abs() as usize;
                start = i + 1;
            }
            Line::Instruction(op, a) if saves(op, a) => {}
            _ => break,
        }
    }
    let outgoing = lines.iter().filter_map(|l| match l {
        Line::Instruction(op, a) if op == "bl" => Some(4 * file.count(a.first()?).saturating_sub(4)),
        _ => None,
    });
    let outgoing = outgoing.max().unwrap_or(0);
    let (mut s, mut compared, mut stack): (Vec<Statement>, Option<(usize, String, bool)>, HashMap<usize, usize>) = (vec![], None, HashMap::new());
    let mut leaving = false;
    for line in &lines[start..] {
        let (op, a) = match line {
            Line::Label(l) => {
                if leaving {
                    return None;
                }
                push(&mut s, format!("{l}:;"), None, vec![], Kind::Label);
                s.last_mut()?.label = l.clone();
                continue;
            }
            Line::Instruction(op, a) => (op.as_str(), a),
        };
        if op == "pop" || op == "bx" || op == "add" && a[0] == "sp" {
            leaving = true;
            continue;
        }
        if leaving {
            // the high registers put back
            if op == "mov" && register(&a[0]).is_some_and(|r| r > 7) {
                continue;
            }
            return None;
        }
        // a shifted operand or a write-back is ARM's
        if s.len() > MAX_STATEMENTS || a.len() > 3 || op.starts_with(['l', 's']) && a.last().is_some_and(|w| w.ends_with('!')) || a.len() == 3 && a[1].starts_with('[') {
            return None;
        }
        let reg = |i: usize| a.get(i).and_then(|w| register(w));
        // a register, or an immediate as it is written
        let value = |i: usize| -> Option<(String, Vec<usize>)> {
            let w = a.get(i)?;
            match immediate(w) {
                Some(n) => Some((if n < 0 { format!("{n}") } else { format!("0x{n:02X}") }, vec![])),
                None => register(w).map(|r| (format!("v{r}"), vec![r])),
            }
        };
        if let Some((test, signed)) = condition(op) {
            let (x, y, plain) = compared.clone()?;
            let cast = if signed { "(s32)" } else { "" };
            push(&mut s, format!("if ({cast}v{x} {test} {cast}{y}) goto {};", a.first()?), None, if plain { vec![x] } else { vec![x, register(&y.replace('v', "r"))?] }, Kind::Branch);
            s.last_mut()?.label = a[0].clone();
            continue;
        }
        let base = op.strip_suffix('s').filter(|b| matches!(*b, "mov" | "add" | "sub" | "and" | "orr" | "eor" | "bic" | "mul" | "mvn" | "neg" | "lsl" | "lsr" | "asr")).unwrap_or(op);
        match base {
            "nop" => {}
            "cmp" => {
                let (y, uses) = value(1)?;
                compared = Some((reg(0)?, y, uses.is_empty()));
            }
            "b" => {
                push(&mut s, format!("goto {};", a.first()?), None, vec![], Kind::Goto);
                s.last_mut()?.label = a[0].clone();
            }
            "bl" => {
                let listed = a.first()?;
                let count = file.count(listed);
                let through = listed.strip_prefix("_call_via_").or_else(|| listed.strip_prefix("bx_")).map(register);
                let callee = file.callee(listed);
                let mut uses: Vec<usize> = (0..count.min(4)).collect();
                let kept: Vec<Option<usize>> = (0..count.saturating_sub(4)).map(|q| stack.get(&(4 * q)).copied()).collect();
                let words: Option<Vec<usize>> = kept.iter().map(|&at| s.get(at?).map(|z| z.uses[0])).collect();
                let words = words?;
                uses.extend(&words);
                let (call, sets) = match through {
                    Some(r) => {
                        uses.push(r?);
                        (format!("((u32 (*)())v{})", r?), Some(0))
                    }
                    None if mentions(file.header, &callee) => (format!("((u32 (*)()){callee})"), Some(0)),
                    None => (callee.clone(), Some(0)),
                };
                push(&mut s, String::new(), sets, uses, Kind::Call);
                s.last_mut()?.call = Some(Call {
                    callee: call,
                    registers: (0..count.min(4)).map(|r| format!("v{r}")).collect(),
                    stack: words.iter().map(|r| format!("v{r}")).collect(),
                    first: kept.iter().flatten().min().copied(),
                });
            }
            "ldr" if memory(a.get(1)?).is_none() => {
                let r = reg(0)?;
                let word = list.pools.get(&a[1]).unwrap_or(&a[1]).clone();
                let c = file.constant(&word)?;
                push(&mut s, format!("v{r} = {c};"), Some(r), vec![], Kind::Pool);
                s.last_mut()?.constant = Some(c);
            }
            "ldr" | "ldrh" | "ldrb" | "ldrsh" | "ldrsb" | "str" | "strh" | "strb" => {
                let (r, (from, offset)) = (reg(0)?, memory(a.get(1)?)?);
                let loads = op.starts_with('l');
                if from == "sp" {
                    let o = immediate(&offset)? as usize;
                    if o >= frame + 4 * pushed && loads {
                        // the caller's stack arguments
                        let p = parameters.get(4 + (o - frame - 4 * pushed) / 4)?;
                        push(&mut s, format!("v{r} = (u32){p};"), Some(r), vec![], Kind::Load);
                    } else if o >= frame || base != "str" && base != "ldr" {
                        return None;
                    } else if o < outgoing && !loads {
                        push(&mut s, String::new(), None, vec![r], Kind::Argument);
                        s.last_mut()?.word = o;
                        stack.insert(o, s.len() - 1);
                    } else if o < outgoing {
                        return None;
                    } else {
                        let place = format!("*(u32 *)((u8 *)frame + {})", o - outgoing);
                        if loads {
                            push(&mut s, format!("v{r} = {place};"), Some(r), vec![], Kind::Load);
                        } else {
                            push(&mut s, format!("{place} = v{r};"), None, vec![r], Kind::Store);
                        }
                    }
                    continue;
                }
                let t = match base {
                    "ldrh" | "strh" => "u16",
                    "ldrb" | "strb" => "u8",
                    "ldrsh" => "s16",
                    "ldrsb" => "s8",
                    _ => "u32",
                };
                let b = register(&from)?;
                let (place, mut uses) = match (immediate(&offset), register(&offset)) {
                    (Some(0), _) => (format!("*({t} *)v{b}"), vec![b]),
                    (Some(n), _) => (format!("*({t} *)(v{b} + 0x{n:02X})"), vec![b]),
                    (_, Some(o)) => (format!("*({t} *)(v{b} + v{o})"), vec![b, o]),
                    _ => return None,
                };
                if loads {
                    push(&mut s, format!("v{r} = {place};"), Some(r), uses, Kind::Load);
                } else {
                    uses.push(r);
                    push(&mut s, format!("{place} = v{r};"), None, uses, Kind::Store);
                }
            }
            "mov" => {
                let (r, (v, uses)) = (reg(0)?, value(1)?);
                if uses.is_empty() {
                    push(&mut s, format!("v{r} = {v};"), Some(r), uses, Kind::Const);
                    s.last_mut()?.constant = Some(v);
                } else {
                    push(&mut s, format!("v{r} = {v};"), Some(r), uses, Kind::Copy);
                }
            }
            "add" if a.get(1).is_some_and(|w| w == "sp") => {
                let (r, o) = (reg(0)?, immediate(a.get(2)?)? as usize);
                if o < outgoing || o >= frame {
                    return None;
                }
                push(&mut s, format!("v{r} = (u32)((u8 *)frame + {});", o - outgoing), Some(r), vec![], Kind::Load);
                s.last_mut()?.word = o + 1;
            }
            "mvn" | "neg" => {
                let (r, x) = (reg(0)?, reg(a.len() - 1)?);
                push(&mut s, format!("v{r} = {}v{x};", if base == "neg" { "-" } else { "~" }), Some(r), vec![x], Kind::Op);
            }
            "add" | "sub" | "and" | "orr" | "eor" | "bic" | "mul" | "lsl" | "lsr" | "asr" => {
                let r = reg(0)?;
                let x = if a.len() == 3 { reg(1)? } else { r };
                let (y, more) = value(a.len() - 1)?;
                if base == "add" && a.len() == 3 && immediate(&a[2]) == Some(0) {
                    push(&mut s, format!("v{r} = v{x};"), Some(r), vec![x], Kind::Copy);
                    continue;
                }
                let sign = match base {
                    "add" => "+",
                    "sub" => "-",
                    "and" => "&",
                    "orr" => "|",
                    "eor" => "^",
                    "bic" => "& ~",
                    "mul" => "*",
                    "lsl" => "<<",
                    _ => ">>",
                };
                let own = more.first() == Some(&r);
                let line = match base {
                    "asr" => format!("v{r} = (s32)v{x} >> {y};"),
                    // regmove swaps the two of a commutative one unless a loop's note stands between
                    "and" | "orr" | "eor" if !more.is_empty() && (r == x || own) => format!("do {{ v{r} {sign}= {}; }} while (0);", if r == x { y } else { format!("v{x}") }),
                    "bic" if r == x => format!("v{r} &= ~{y};"),
                    _ if r == x => format!("v{r} {sign}= {y};"),
                    _ => format!("v{r} = v{x} {sign} {y};"),
                };
                let uses = [vec![x], more].concat();
                push(&mut s, line, Some(r), uses, if matches!(base, "lsl" | "lsr" | "asr") { Kind::Shift } else { Kind::Op });
            }
            _ => return None,
        }
    }
    let labels: HashSet<&str> = s.iter().filter(|q| q.kind == Kind::Label).map(|q| q.label.as_str()).collect();
    if s.is_empty() || s.iter().any(|q| matches!(q.kind, Kind::Branch | Kind::Goto) && !labels.contains(q.label.as_str())) || lines.iter().any(|l| *l == Line::Label(name.to_string()) && labels.contains(name)) {
        return None;
    }
    let used = s.iter().flat_map(|q| q.uses.iter().chain(&q.sets)).fold(0, |u, r| u | 1 << r);
    Some(Function { statements: s, frame, outgoing, used })
}

/// The words `v0`, `v1`... of a text.
fn registers(t: &str) -> Vec<usize> {
    let t = cs(t);
    finditer(&re(r"(?<!\w)v(\d+)(?!\w)"), &t, 0, t.len()).iter().map(|m| text(group(&t, m, 1)).parse().unwrap()).collect()
}

fn filled(t: &str, values: &BTreeMap<usize, String>) -> String {
    let t = cs(t);
    let (mut out, mut at) = (String::new(), 0);
    for m in finditer(&re(r"(?<!\w)v(\d+)(?!\w)"), &t, 0, t.len()) {
        out += &text(&t[at..m[0].unwrap()]);
        match values.get(&text(group(&t, &m, 1)).parse().unwrap()) {
            Some(v) => out += &format!("({v})"),
            None => out += &text(&t[m[0].unwrap()..m[1].unwrap()]),
        }
        at = m[1].unwrap();
    }
    out + &text(&t[at..])
}

/// Writes the calls. The compiler stores a call's stack arguments before it sets the registers, so what the target sets behind
/// the first of them is said in the call.
fn write_calls(s: &mut [Statement]) {
    let step = re(r"^(?:do \{ )?v([0-3]) (\S*)= (.*?);");
    for n in 0..s.len() {
        let Some(mut call) = s[n].call.clone() else { continue };
        if let Some(first) = call.first {
            let (mut values, mut words, mut plain) = (BTreeMap::new(), BTreeMap::new(), true);
            for z in &s[first..n] {
                if z.kind == Kind::Argument {
                    let r = z.uses[0];
                    words.insert(z.word, values.get(&r).cloned().unwrap_or(format!("v{r}")));
                    continue;
                }
                let t = cs(&z.text);
                let Some(m) = step.match_at(&t, 0).filter(|_| z.sets.is_some_and(|r| r < call.registers.len())) else {
                    plain = false;
                    break;
                };
                let r: usize = text(group(&t, &m, 1)).parse().unwrap();
                let (sign, right) = (text(group(&t, &m, 2)), filled(&text(group(&t, &m, 3)), &values));
                let old = values.get(&r).cloned().unwrap_or(format!("v{r}"));
                values.insert(r, if sign.is_empty() { right } else { format!("({old}) {sign} {right}") });
            }
            if plain && !values.is_empty() {
                for z in &mut s[first..n] {
                    (z.kind, z.sets) = (Kind::Gone, None);
                    z.text.clear();
                    z.uses.clear();
                }
                for (q, w) in call.stack.iter_mut().enumerate() {
                    if let Some(v) = words.get(&(4 * q)) {
                        *w = v.clone();
                    }
                }
                for (r, w) in call.registers.iter_mut().enumerate() {
                    if let Some(v) = values.get(&r) {
                        *w = v.clone();
                    }
                }
            }
        }
        let list = call.registers.iter().chain(&call.stack).cloned().collect::<Vec<_>>().join(", ");
        s[n].text = format!("{}{}({list});", if s[n].sets.is_some() { "v0 = (u32)" } else { "" }, call.callee);
        s[n].uses = registers(&format!("{} {list}", call.callee));
    }
}

fn ends(kind: Kind) -> bool {
    matches!(kind, Kind::Label | Kind::Goto | Kind::Branch)
}

/// Where each label is, and which statements may follow each.
fn flow(s: &[Statement]) -> Vec<Vec<usize>> {
    let at: HashMap<&str, usize> = s.iter().enumerate().filter(|(_, q)| q.kind == Kind::Label).map(|(n, q)| (q.label.as_str(), n)).collect();
    s.iter()
        .enumerate()
        .map(|(n, q)| {
            let mut next = if q.kind == Kind::Goto { vec![] } else { vec![n + 1] };
            if matches!(q.kind, Kind::Goto | Kind::Branch) {
                next.push(at[q.label.as_str()]);
            }
            next
        })
        .collect()
}

fn liveness(s: &mut [Statement], next: &[Vec<usize>], result: u16) {
    let mut live = vec![0u16; s.len() + 1];
    live[s.len()] = result;
    let mut changed = true;
    while changed {
        changed = false;
        for n in (0..s.len()).rev() {
            let q = &mut s[n];
            q.after = next[n].iter().fold(0, |a, &m| a | live[m]);
            let gone = q.sets.map_or(0, |r| 1 << r) | if q.kind == Kind::Call { CLOBBERED } else { 0 };
            let now = q.after & !gone | q.uses.iter().fold(0, |u, r| u | 1 << r);
            changed |= now != live[n];
            live[n] = now;
        }
    }
}

/// The never-true tests: what is known of each register while the statements are walked.
struct Tests<'a> {
    s: &'a [Statement],
    next: &'a [Vec<usize>],
    count: usize,
    /// The statements written behind each one, and the last of its block's reads of values the target never reads.
    behind: Vec<Vec<String>>,
    late: Vec<Vec<(usize, usize, usize)>>,
    /// What a statement is written as when a test behind it is not enough.
    instead: HashMap<usize, String>,
    /// The value each register holds (a copy has its source's; a frame address is negative), and which readings of it were tested.
    holds: HashMap<usize, i64>,
    values: i64,
    tested: HashSet<(i64, usize)>,
    constant: HashMap<usize, String>,
    /// The registers set since the last label, those that hold a shift's result, a copy of a value from outside the block.
    here: u16,
    shifted: u16,
    copied: HashMap<usize, usize>,
    recent: Vec<usize>,
    sites: HashMap<usize, Vec<(usize, usize)>>,
}

fn reading(x: usize, how: usize) -> String {
    match how {
        0 => format!("(u16)v{x}"),
        1 => format!("(u8)v{x}"),
        _ => format!("(v{x} >> {})", 13 + 2 * how),
    }
}

/// What a never-true arm sets a value to: not what it is, or the arm says nothing.
fn other(z: &Statement) -> &'static str {
    let zero = z.kind == Kind::Const && z.constant.as_deref().and_then(number) == Some(0);
    if zero { "1" } else { "0" }
}

impl Tests<'_> {
    fn free(&self, x: usize, order: [usize; READINGS]) -> Option<usize> {
        let held = self.holds.get(&x)?;
        order.into_iter().find(|&how| !self.tested.contains(&(*held, how)))
    }

    fn mask(&mut self) -> usize {
        self.count += 1;
        self.count << 16
    }

    /// The next test, written behind `n`: a reading of a value.
    fn test(&mut self, n: usize, (x, how): (usize, usize)) -> String {
        self.tested.insert((self.holds[&x], how));
        self.sites.entry(self.copied.get(&x).copied().unwrap_or(x)).or_default().push((n, how));
        let mask = self.mask();
        format!("{} & 0x{mask:X}", reading(x, how))
    }

    fn write(&mut self, n: usize, read: (usize, usize), v: usize, to: &str) {
        let test = self.test(n, read);
        self.behind[n].push(format!("if ({test}) v{v} = {to};"));
    }

    /// Whether statement `n` loads an address again that was loaded before a loop every way out of which leads to `n`: `gcse`
    /// would load it in front of that loop and keep it.
    fn hoisted(&self, n: usize) -> bool {
        let same = |m: &usize| self.s[*m].kind == Kind::Pool && self.s[*m].constant == self.s[n].constant;
        let Some(first) = (0..n).find(same) else { return false };
        (first..n).filter(|&m| matches!(self.s[m].kind, Kind::Goto | Kind::Branch)).any(|m| {
            let Some(&head) = self.next[m].iter().find(|&&h| h <= m && h > first) else { return false };
            let (mut seen, mut work) = (vec![false; self.s.len() + 1], vec![head]);
            while let Some(m) = work.pop() {
                if m == n || std::mem::replace(&mut seen[m], true) {
                    continue;
                }
                work.extend(self.next.get(m).into_iter().flatten());
            }
            !seen[self.s.len()]
        })
    }

    /// The low registers the target leaves unused all through the life of high register `h`, whose value statement `n` reads
    /// last: without a conflict the allocator takes one of them.
    fn idle(&self, h: usize, n: usize) -> Vec<usize> {
        if h < 8 || has(self.s[n].after, h) {
            return vec![];
        }
        let alive = |z: &&Statement| has(z.after, h) || z.uses.contains(&h);
        let busy = self.s.iter().filter(alive).fold(0, |b, z| b | z.after | z.sets.map_or(0, |r| 1 << r));
        (4..8).filter(|&r| !has(busy, r) && self.s.iter().any(|z| z.sets == Some(r))).collect()
    }

    /// The statements reachable from the end of `n` without `x` being set.
    fn reach(&self, n: usize, x: usize) -> Vec<bool> {
        let mut seen = vec![false; self.s.len() + 1];
        let mut work = self.next[n].clone();
        while let Some(m) = work.pop() {
            if seen[m] || m == self.s.len() {
                continue;
            }
            seen[m] = true;
            if self.s[m].sets != Some(x) && !(self.s[m].kind == Kind::Call && has(CLOBBERED, x)) {
                work.extend(&self.next[m]);
            }
        }
        seen
    }

    /// Whether a reading of `x`, set outside this block, meets no second one of its kind on any path, of `x` or a copy: `gcse`
    /// would move the two into one.
    fn safe(&self, n: usize, x: usize, how: usize) -> bool {
        let made = |r: usize| self.sites.get(&r).into_iter().flatten().filter(move |site| site.1 == how);
        let copies = self.s.iter().filter(|z| z.kind == Kind::Copy).filter_map(|z| match (z.sets?, z.uses[0]) {
            (to, from) if to == x => Some(from),
            (to, from) if from == x => Some(to),
            _ => None,
        });
        if copies.into_iter().any(|r| made(r).next().is_some()) {
            return false;
        }
        let from = self.reach(n, x);
        !from[n] && made(x).all(|&(z, _)| !from[z] && !self.reach(z, x)[n])
    }

    /// The value a test behind statement `n`, which sets `v`, can read.
    fn usable(&self, v: usize, n: usize) -> Option<(usize, usize)> {
        let out = self.s[n].after;
        let rest: Vec<usize> = self.recent.iter().rev().copied().filter(|&x| x != v).collect();
        let own = |t: &Self, x: usize| has(t.here, x) && !t.copied.contains_key(&x);
        let mut order: Vec<usize> = if self.copied.contains_key(&v) { vec![] } else { vec![v] };
        order.extend(rest.iter().filter(|&&x| own(self, x) && has(out, x)));
        order.extend(rest.iter().filter(|&&x| own(self, x) && !has(out, x)));
        order.push(v);
        order.extend(rest.iter().filter(|&&x| has(self.here, x)));
        order.extend(rest.iter().filter(|&&x| has(out, x)));
        order.into_iter().find_map(|x| {
            let open = self.holds.get(&x).is_some_and(|&h| h >= 0)
                && !self.constant.contains_key(&x)
                && !has(self.shifted, x)
                && (x == v || has(out | self.here, x));
            let root = self.copied.get(&x).copied().unwrap_or(x);
            let fits = |&how: &usize| !self.tested.contains(&(self.holds[&x], how)) && (own(self, x) || self.safe(n, root, how));
            open.then(|| (0..READINGS).find(fits)).flatten().map(|how| (x, how))
        })
    }

    fn fresh(&mut self) -> i64 {
        self.values += 1;
        self.values
    }

    /// A constant argument set before a computed one: `cse` would set it at the call instead.
    fn call_order(&mut self, n: usize) {
        let arguments = self.s[n].call.as_ref().map_or(0, |c| c.registers.len());
        let (mut done, mut later) = (0u16, None);
        for m in (0..n).rev().take_while(|&m| !ends(self.s[m].kind) && self.s[m].kind != Kind::Call) {
            let z = &self.s[m];
            let Some(r) = z.sets.filter(|&r| r < arguments && !has(done, r)) else { continue };
            done |= 1 << r;
            if !matches!(z.kind, Kind::Const | Kind::Pool) {
                later = z.uses.first().copied().or(later);
            } else if let (Kind::Const, Some(x), true) = (z.kind, later, self.behind[m].is_empty()) {
                if let Some(how) = self.free(x, [0, 1, 2, 3, 4]) {
                    self.write(m, (x, how), r, other(z));
                }
            }
        }
    }

    /// Whether `n` sets a constant and the only value left to test is about to be overwritten by another.
    fn last_chance(&self, v: usize, n: usize) -> bool {
        let known: Vec<usize> = (0..13)
            .filter(|&x| x != v && has(self.here, x) && !has(self.shifted, x) && !self.copied.contains_key(&x) && !self.constant.contains_key(&x) && self.holds.get(&x).is_some_and(|&h| h >= 0))
            .collect();
        let [x] = known[..] else { return false };
        self.s[n + 1..].iter().take_while(|z| !ends(z.kind) && z.kind != Kind::Call).find(|z| z.sets == Some(x)).is_some_and(|z| matches!(z.kind, Kind::Const | Kind::Pool))
    }

    /// Whether `n` sets what its block's branch compares another register with: behind the branch `cse` takes that one for it.
    fn compared(&self, n: usize) -> bool {
        let (z, end) = (&self.s[n], self.s[n + 1..].iter().find(|z| ends(z.kind)));
        z.kind == Kind::Const && end.is_some_and(|b| b.kind == Kind::Branch && b.uses.len() == 1 && z.sets != Some(b.uses[0]) && b.text.contains(&format!("= {}) goto", z.constant.as_deref().unwrap_or("?"))))
    }

    fn walk(&mut self) {
        let s = self.s;
        // what is computed and then only copied: without a test between, `combine` makes the two one
        let mut only_copied = HashSet::new();
        for (n, q) in s.iter().enumerate().filter(|(_, q)| q.kind == Kind::Copy && !has(q.after, q.uses[0])) {
            let from = (0..n).rev().take_while(|&m| !ends(s[m].kind) && s[m].kind != Kind::Call).find(|&m| s[m].sets == Some(q.uses[0]));
            only_copied.extend(from.filter(|&m| matches!(s[m].kind, Kind::Op | Kind::Shift | Kind::Const)));
        }
        let mut touched = 0u16;
        for (n, q) in s.iter().enumerate() {
            if q.kind == Kind::Label {
                self.here = 0;
                self.copied.clear();
                let held: Vec<usize> = self.holds.iter().filter(|(_, &h)| h >= 0).map(|(&r, _)| r).collect();
                for r in held {
                    let value = self.fresh();
                    self.holds.insert(r, value);
                }
            }
            if q.kind == Kind::Call {
                self.here &= !CLOBBERED;
                for r in (0..13).filter(|&r| has(CLOBBERED, r)) {
                    self.holds.remove(&r);
                    self.constant.remove(&r);
                    if has(touched, r) && q.sets != Some(r) {
                        let odd = 0x5A00_0000 + (self.mask() >> 16) * 0x101;
                        self.behind[n].push(format!("v{r} = 0x{odd:X};"));
                    }
                }
                touched = 0;
                self.call_order(n);
            }
            let Some(v) = q.sets else { continue };
            self.here |= 1 << v;
            // a copy of what this overwrites is a value of its own from here
            self.copied.retain(|&to, from| to != v && *from != v);
            if q.kind == Kind::Copy && !has(self.here, q.uses[0]) {
                self.copied.insert(v, q.uses[0]);
            }
            if has(CLOBBERED, v) && q.kind != Kind::Call {
                touched |= 1 << v;
            }
            let again = q.kind == Kind::Const && (0..13).any(|r| r != v && has(q.after, r) && self.constant.get(&r) == q.constant.as_ref());
            let value = self.fresh();
            let value = match q.kind {
                Kind::Copy => self.holds.get(&q.uses[0]).copied().unwrap_or(value),
                Kind::Load if q.word > 0 => -(q.word as i64),
                _ => value,
            };
            let constant = match q.kind {
                Kind::Const | Kind::Pool => q.constant.clone(),
                Kind::Copy => self.constant.get(&q.uses[0]).cloned(),
                Kind::Op | Kind::Shift if q.uses.iter().all(|r| self.constant.contains_key(r)) => Some("=".to_string()),
                _ => None,
            };
            let computed = constant.as_deref() == Some("=");
            self.holds.insert(v, value);
            match constant {
                Some(c) => self.constant.insert(v, c),
                None => self.constant.remove(&v),
            };
            self.shifted = self.shifted & !(1 << v) | if q.kind == Kind::Shift { 1 << v } else { 0 };
            self.recent.retain(|&r| r != v);
            self.recent.push(v);
            let dead = !has(q.after, v) && q.kind != Kind::Call;
            if matches!(q.kind, Kind::Pool | Kind::Load | Kind::Copy) || again || dead || computed || only_copied.contains(&n) || q.kind == Kind::Const && (self.last_chance(v, n) || self.compared(n)) {
                if let Some(read) = self.usable(v, n) {
                    let x = read.0;
                    let idle: Vec<String> = q.uses.iter().flat_map(|&h| self.idle(h, n)).map(|r| format!("v{r}")).collect();
                    if q.kind == Kind::Pool && x != v && self.hoisted(n) {
                        let test = self.test(n, read);
                        // two sets: `jump` turns an arm of one into the load and a skipped set, on every path again
                        self.instead.insert(n, format!("if ({test}) {{ v{v} = *(u32 *)v{x}; v{x} = v{v}; }} else {}", q.text));
                    } else if !idle.is_empty() {
                        self.write(n, read, v, &idle.join(" + "));
                    } else {
                        self.write(n, read, v, if again || dead && q.kind == Kind::Const { "1" } else { other(q) });
                    }
                    self.constant.remove(&v);
                    let value = self.fresh();
                    self.holds.insert(v, value);
                }
            }
            if dead {
                // the target never reads it: a test at the end of its block does
                let last = (n + 1..s.len()).take_while(|&m| !ends(s[m].kind) && s[m].sets != Some(v) && !(s[m].kind == Kind::Call && has(CLOBBERED, v))).last();
                if let Some(m) = last {
                    let kept = s[m].sets.filter(|&r| r != v && has(s[m].after, r)).or_else(|| self.recent.iter().rev().copied().find(|&r| r != v && has(s[m].after, r)));
                    if let Some(w) = kept {
                        let how = self.free(v, [1, 0, 2, 3, 4]).unwrap_or(1);
                        self.late[m].push((v, w, how));
                    }
                }
            }
        }
    }
}

/// Two blocks that end alike and go to one label: each its own copy of the statement behind it, and the jump past that.
fn unshared_ends(s: &mut [Statement]) -> HashMap<usize, String> {
    let mut alike: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for n in (2..s.len()).filter(|&n| s[n].kind == Kind::Goto) {
        alike.entry((s[n].label.clone(), format!("{}{}", s[n - 2].text, s[n - 1].text))).or_default().push(n);
    }
    let mut past = HashMap::new();
    for ((label, _), jumps) in alike.into_iter().filter(|(_, w)| w.len() > 1) {
        let Some(next) = s.iter().position(|q| q.kind == Kind::Label && q.label == label).map(|n| n + 1) else { continue };
        if next >= s.len() || ends(s[next].kind) || matches!(s[next].kind, Kind::Call | Kind::Gone | Kind::Argument) {
            continue;
        }
        let first = s[next].text.clone();
        for n in jumps {
            s[n].text = format!("{first} goto {label}_n;");
        }
        past.insert(next, format!("{label}_n:;"));
    }
    past
}

/// The body's statements as C, with the tests.
fn body(function: &Function, result: u16) -> Vec<String> {
    let mut s = function.statements.clone();
    write_calls(&mut s);
    let next = flow(&s);
    liveness(&mut s, &next, result);
    let mut tests = Tests {
        s: &s, next: &next, count: 0, behind: vec![vec![]; s.len()], late: vec![vec![]; s.len()], instead: HashMap::new(), holds: HashMap::new(), values: 0,
        tested: HashSet::new(), constant: HashMap::new(), here: 0, shifted: 0, copied: HashMap::new(), recent: vec![], sites: HashMap::new(),
    };
    tests.walk();
    let (behind, late, instead, mut count) = (tests.behind, tests.late, tests.instead, tests.count);
    let past = unshared_ends(&mut s);
    let mut out = vec![];
    for (n, q) in s.iter().enumerate() {
        if q.kind == Kind::Load && q.sets.is_some_and(|r| !has(q.after, r)) {
            // read for the reading's sake: a device's register
            out.push(q.text.replacen("*(u", "*(volatile u", 1));
        } else if let Some(whole) = instead.get(&n) {
            out.push(whole.clone());
        } else if !q.text.is_empty() {
            out.push(q.text.clone());
        }
        out.extend(behind[n].iter().cloned());
        out.extend(past.get(&n).cloned());
        for &(v, w, how) in &late[n] {
            count += 1;
            out.push(format!("if ({} & 0x{:X}) v{w} = 0;", reading(v, how), count << 16));
        }
    }
    out
}

/// The callees the draft's own body calls, in order.
fn called(source: &[char], body: &[char]) -> Vec<String> {
    let mut own: HashSet<String> = ["if", "while", "for", "switch", "return", "sizeof", "do", "M2C_FIELD"].iter().map(|w| w.to_string()).collect();
    for pattern in [r"\bstatic\b[^;{}()]*?(\w+)\s*\([^)]*\)\s*\{", r"#\s*define\s+(\w+)\("] {
        own.extend(finditer(&re(pattern), source, 0, source.len()).iter().map(|m| text(group(source, m, 1))));
    }
    let mut out: Vec<String> = vec![];
    for m in finditer(&re(r"(?<!\w)([A-Za-z_]\w*)\s*\("), body, 0, body.len()) {
        let word = text(group(body, &m, 1));
        if !own.contains(&word) && !out.contains(&word) && !matches!(word.as_str(), "u8" | "u16" | "u32" | "s8" | "s16" | "s32") {
            out.push(word);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    written(source, name, header, asm).unwrap_or_default()
}

fn written(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let part = view(source, name)?;
    let label = text(name);
    let list = listing(&text(asm));
    let opening = part.opening;
    let at = finditer(&re(&format!(r"(?<!\w){label}\s*\(")), &part.clean, 0, opening).last()?[0]?;
    let from = part.clean[..at].iter().rposition(|c| matches!(c, ';' | '}' | '\n')).map_or(0, |p| p + 1);
    let head = text(&part.clean[from..at]);
    let inside = text(&part.clean[at..opening]);
    let parameters: Option<Vec<String>> = inside[inside.find('(')? + 1..inside.rfind(')')?]
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "void")
        .map(|p| {
            let p = p.trim_end_matches("[]").trim_end();
            let word: String = p.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>().chars().rev().collect();
            (!word.is_empty() && word.len() < p.len()).then_some(word)
        })
        .collect();
    let parameters = parameters?;
    let returns = !(head.trim().ends_with("void"));
    // the listing's callees by the draft's names: the same, or in the same order when there are as many
    let mut listed: Vec<String> = vec![];
    for line in &list.lines {
        if let Line::Instruction(op, a) = line {
            if op == "bl" && !listed.contains(a.first()?) {
                listed.push(a[0].clone());
            }
        }
    }
    let drafted = called(&part.clean, part.body());
    let mut names = HashMap::new();
    if listed.len() == drafted.len() {
        names.extend(listed.iter().cloned().zip(drafted.iter().cloned()));
    }
    names.extend(listed.iter().filter(|n| drafted.contains(n)).map(|n| (n.clone(), n.clone())));
    let mut file = File { source: &part.clean, header, names, guess: arguments(&list.lines), missing: BTreeSet::new() };
    let function = read(&list, &mut file, &label, &parameters)?;
    // a callee's prototype with narrow types would widen the arguments again, a second time
    let callees: HashSet<String> = listed.iter().map(|n| file.callee(n)).collect();
    let prototype = re_m(r"^(?:extern )?(?:\w+[ *]+)+?(\w+)\([^;{}()]*\);");
    let (mut before, mut at) = (String::new(), 0);
    for m in finditer(&prototype, &part.clean, 0, from) {
        let callee = text(group(&part.clean, &m, 1));
        if callees.contains(&callee) && callee != label {
            before += &text(&source[at..m[0]?]);
            before += &format!("u32 {callee}();");
            at = m[1]?;
        }
    }
    before += &text(&source[at..from]);
    for symbol in &file.missing {
        if !mentions(&part.clean, symbol) && !mentions(header, symbol) {
            before += &format!("extern u8 {symbol};\n");
        }
    }
    let used: Vec<usize> = (0..13).filter(|&r| has(function.used, r)).collect();
    let mut start = String::new();
    if function.frame > function.outgoing {
        start += &format!("    u32 frame[{}];\n", (function.frame - function.outgoing) / 4);
    }
    start += &format!("    u32 {};\n", used.iter().map(|r| format!("v{r}")).collect::<Vec<_>>().join(", "));
    for (r, p) in parameters.iter().enumerate().take(4).filter(|(r, _)| used.contains(r)) {
        start += &format!("    v{r} = (u32){p};\n");
    }
    let closing = part.clean[..part.end].iter().rposition(|&c| c == '}')? + 1;
    let lines: String = body(&function, u16::from(returns)).iter().map(|l| format!("    {l}\n")).collect();
    let end = if returns { "    return v0;\n}" } else { "}" };
    let whole = format!("{before}{}{{\n{start}{lines}{end}{}", text(&source[from..opening]), text(&source[closing..]));
    Some(vec![(cs(REPAIR_META.families[0]), cs(&whole))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "thumb_register_transcription.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            Some(list(&variants(&get(0), &get(1), &get(2), &get(3)), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern u16 *make(u8, s32);\nextern void done(s32);\nvoid f(s32 n) {\n    make(n, 3);\n    done(0);\n}\n";
    const LISTING: &str = "\tthumb_func_start f\nf: @ 0x08000000\n\tpush {r4, lr}\n\tmovs r1, #0x03\n\tbl make\n\tadds r4, r0, #0x0\n\tldr r1, _0800001C @ =0x03000A00\n\tcmp r4, #0x00\n\tbeq _08000014\n\tldrh r0, [r4, #0x00]\n\tstr r0, [r1, #0x00]\n_08000014:\n\tmovs r0, #0x00\n\tbl done\n\tpop {r4}\n\tpop {r0}\n\tbx r0\n\t.align 2, 0\n_0800001C: .4byte 0x03000A00\n";

    fn run(source: &str, header: &str, asm: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &cs(header), &cs(asm)).into_iter().map(|(f, t)| (text(&f), text(&t))).collect()
    }

    #[test]
    fn writes_one_local_a_register_and_one_statement_an_instruction() {
        let out = run(DRAFT, "", LISTING);
        assert_eq!((out.len(), out[0].0.as_str()), (1, "thumb_register_transcription"));
        assert_eq!(
            out[0].1,
            "u32 make();\nu32 done();\nextern u8 D_03000A00;\nvoid f(s32 n) {\n    u32 v0, v1, v4;\n    v0 = (u32)n;\n    v1 = 0x03;\n    v0 = (u32)make(v0, v1);\n    v1 = 0x5A000101;\n    v4 = v0;\n    if ((u16)v4 & 0x20000) v4 = 0;\n    v1 = (u32)&D_03000A00;\n    if ((u16)v4 & 0x30000) v1 = 0;\n    if (v4 == 0x00) goto _08000014;\n    v0 = *(u16 *)v4;\n    if ((u16)v0 & 0x40000) v0 = 0;\n    *(u32 *)v1 = v0;\n    _08000014:;\n    v0 = 0x00;\n    v0 = (u32)done(v0);\n    v1 = 0x5A000505;\n}\n"
        );
    }

    #[test]
    fn no_two_tests_share_a_mask_or_a_reading_of_one_value() {
        for (_, c) in run(DRAFT, "", LISTING) {
            let masks: Vec<&str> = c.lines().filter_map(|l| l.trim().strip_prefix("if (")?.split_once(" & 0x")?.1.split(')').next()).collect();
            assert_eq!(masks.iter().collect::<HashSet<_>>().len(), masks.len());
        }
    }

    #[test]
    fn a_header_s_prototype_is_called_past_and_its_macro_address_is_a_number() {
        let out = run("void f(s32 n) {\n    make(n, 3);\n    done(0);\n}\n", "u16 *make(u8, s32);\nvoid done(s32);\n#define D_03000A00 (*(s32 *)0x03000A00)\n", LISTING);
        assert!(out[0].1.contains("v0 = (u32)((u32 (*)())make)(v0, v1);"), "{}", out[0].1);
        assert!(out[0].1.contains("v1 = 0x3000A00;") && !out[0].1.contains("extern"));
    }

    #[test]
    fn stack_arguments_are_stored_before_the_registers_are_set() {
        let asm = "f:\n\tpush {lr}\n\tsub sp, #0x008\n\tstr r1, [sp, #0x000]\n\tadds r3, r0, #0x1\n\tmovs r0, #0x05\n\tmovs r1, #0x00\n\tmovs r2, #0x08\n\tbl draw\n\tstr r0, [sp, #0x004]\n\tldr r0, [sp, #0x004]\n\tadd sp, #0x008\n\tpop {r1}\n\tbx r1\n";
        let out = run("s32 f(s32 a, s32 b) {\n    return draw(5, 0, 8, a + 1, b);\n}\n", "", asm);
        assert!(out[0].1.contains("v0 = (u32)draw(0x05, 0x00, 0x08, v0 + 0x01, v1);"), "{}", out[0].1);
        assert!(out[0].1.contains("u32 frame[1];") && out[0].1.contains("*(u32 *)((u8 *)frame + 0) = v0;") && out[0].1.ends_with("    return v0;\n}\n"));
    }

    #[test]
    fn a_value_set_and_never_read_is_read_at_the_end_of_its_block() {
        let asm = "f:\n\tldr r1, [r0, #0x00]\n\tmovs r2, #0x00\n\tmovs r3, #0x00\n\tstr r3, [r0, #0x04]\n\tldr r1, [r0, #0x08]\n\tadds r0, r1, #0x4\n\tbx lr\n";
        let out = run("s32 f(s32 *p) {\n    return p[2] + 4;\n}\n", "", asm);
        assert!(out[0].1.contains("v1 = *(volatile u32 *)v0;"), "{}", out[0].1);
        assert!(out[0].1.contains("    v2 = 0x00;\n    if ("), "{}", out[0].1);
        assert!(re(r"if \([^&]*v2[^&]*& 0x\w+\) v\d = 0;").search(&cs(&out[0].1), 0).is_some());
    }

    #[test]
    fn blocks_that_end_alike_keep_their_ends() {
        let block = |n: usize| format!("\tldrb r1, [r0, #0x{n:02X}]\n\tstrb r1, [r0, #0x01]\n\tadds r1, #0x7\n\tb _E\n");
        let asm = format!("f:\n\tcmp r1, #0x00\n\tbeq _A\n\tcmp r1, #0x01\n\tbeq _B\n\tmovs r1, #0x04\n\tb _E\n_A:\n{}_B:\n{}_E:\n\tstrb r1, [r0, #0x02]\n\tbx lr\n", block(3), block(4));
        let out = run("void f(u8 *p, s32 n) {\n    p[2] = 4;\n}\n", "", &asm);
        assert_eq!(out[0].1.matches("*(u8 *)(v0 + 0x02) = v1; goto _E_n;").count(), 2, "{}", out[0].1);
        assert_eq!((out[0].1.matches("goto _E;").count(), out[0].1.matches("_E_n:;").count()), (1, 1));
    }

    #[test]
    fn what_is_not_understood_gets_nothing() {
        for asm in [
            "f:\n\tpush {lr}\n\tldr r1, _T\n\tldr r0, [r1, r0]\n\tmov pc, r0\n_T: .4byte _Table\n",
            "f:\n\tcmp r0, #0x00\n\tbeq _A\n\tbx lr\n_A:\n\tmovs r0, #0x01\n\tbx lr\n",
            "f:\n\tswi 0x5\n\tbx lr\n",
            "",
        ] {
            assert!(run("s32 f(s32 n) {\n    return n;\n}\n", "", asm).is_empty(), "{asm}");
        }
        assert!(run("#define A 1\n", "", LISTING).is_empty());
    }

    #[test]
    fn an_arm_never_sets_the_value_its_statement_sets() {
        let asm = "f:\n\tldr r1, [r0, #0x00]\n\tmovs r2, #0x00\n\tmovs r3, #0x00\n\tstr r2, [r0, #0x04]\n\tstr r3, [r1, #0x04]\n\tbx lr\n";
        let out = run("void f(s32 *p) {\n    p[1] = 0;\n}\n", "", asm);
        assert!(re(r"v3 = 0x00;\n    if \(.*\) v3 = 1;").search(&cs(&out[0].1), 0).is_some(), "{}", out[0].1);
    }

    const LOOP: &str = "f:\n\tpush {r4, r5, r6, r7, lr}\n\tldr r1, _P @ =0x03000A00\n\tmov ip, r1\n\tldr r3, [r1, #0x00]\n\tmovs r2, #0x00\n_L:\n\tldr r0, [r3, #0x00]\n\tadds r3, r3, r0\n\tadds r2, #0x01\n\tcmp r2, #0x02\n\tbls _L\n\tmov r2, ip\n\tstr r3, [r2, #0x00]\n\tldr r1, _P @ =0x03000A00\n\tldr r7, [r1, #0x04]\n\tstr r7, [r1, #0x08]\n\tpop {r4, r5, r6, r7}\n\tpop {r0}\n\tbx r0\n_P: .4byte 0x03000A00\n";

    #[test]
    fn an_address_loaded_again_behind_a_loop_is_loaded_on_one_arm() {
        let out = run("void f(void) {\n    g();\n}\n", "", LOOP);
        assert!(re(r"if \(.*\) \{ v1 = \*\(u32 \*\)v(\d+); v\d+ = v1; \} else v1 = \(u32\)&D_03000A00;").search(&cs(&out[0].1), 0).is_some(), "{}", out[0].1);
        // the first load, with no loop before it, is a plain one
        assert!(out[0].1.contains("    v1 = (u32)&D_03000A00;\n"));
    }

    #[test]
    fn an_idle_low_register_is_read_where_a_high_one_dies() {
        let out = run("void f(void) {\n    g();\n}\n", "", LOOP);
        assert!(re(r"v2 = v12;\n    if \(.*\) v2 = v7;").search(&cs(&out[0].1), 0).is_some(), "{}", out[0].1);
    }
}
