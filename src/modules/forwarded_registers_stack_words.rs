//! Rust-only repair: argument registers a function only forwards, before a call that also takes stack words.
//!
//! m2c names a parameter by the argument register the function reads. A function that hands `$a1`..`$a3` (or all
//! four) on to a callee unread is declared without them, and where that call also takes words on the stack m2c lists
//! only the stack words, which then stand in register positions: `g((s32) a0->f56)` for
//! `g(arg0, arg1, arg2, arg3, (s32) arg0->f56)`, `g(&sp2C, arg4, arg5, arg6)` for `g(&sp2C, arg1, arg2, arg3, arg4,
//! arg5, arg6)`. `passthrough_param_gap` restores one register in a gap of the signature; this restores every
//! forwarded register of a call at once, proved from the target: the entry value of the register reaches every `jal`
//! of the callee, the words stored at 0x10, 0x14, .. before each `jal` are the same number, and the draft's arguments
//! plus the inserted registers are exactly four plus those words. Cases: N64 wrappers (KMC GCC 2.7.2 and IDO), an
//! 8-instruction one 169 -> 0 and a three-way dispatcher 2276 -> 0.
//!
//! The draft's arguments need not stand in the target's order (one listed a stack word first, and keeping the order
//! wrote another call), so the order is taken from the target too: what each register and stack word holds at the
//! `jal` (a constant, a stack or symbol address, an entry register, a load) is compared with what each argument says.
//! The child is offered only when one arrangement fits best; two arguments nothing tells apart give no child.
use super::aero_text::{split_top, text, trim_span};
use super::csource::blank;
use super::integer_repair_support::{calls, edit, view, View};
use super::passthrough_argument_repairs::entry_arguments_reach_site;
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "forwarded_registers_stack_words",
    families: &["forwarded_registers_stack_words"],
    needs: &["source", "name", "asm", "header", "callees"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "forwarded_registers_stack_words";
const MAX_CALLEES: usize = 4;

/// What the target shows for one callee: the registers every `jal` of it gets from the function's own entry, and the
/// number of stack words.
struct Evidence {
    forwarded: Vec<usize>,
    words: usize,
    /// per `jal`: what the four registers and then the stack words hold
    slots: Vec<Vec<Value>>,
}

/// What a register or stack word holds, as far as the listing says.
#[derive(Clone, PartialEq, Debug)]
enum Value {
    Unknown,
    Const(u32),
    Stack(u32),
    /// `%hi` of a symbol, waiting for its `%lo`
    High(String),
    Symbol(String),
    Entry(usize),
    Masked(usize, u32),
    Shifted(usize, u32),
    /// computed from these entry registers and nothing else
    From(u32),
    Load { offset: Option<u32>, symbol: Option<String>, stack: bool },
}

fn integer(s: &str) -> Option<u32> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    let (negative, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let v = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok()?,
        None if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok()?,
        None => return None,
    };
    Some(if negative { v.wrapping_neg() } else { v })
}

/// The values at each `jal` of `callee`, following the listing: a label forgets everything (paths join there), a call
/// forgets what it may change, and a branch-likely delay slot does not run on the way past it.
/// An operand splat writes out: `0x5000`, `(0x12345678 >> 16)`, `(0x12345678 & 0xFFFF)`.
fn operand(s: &str) -> Option<u32> {
    let t = s.trim().trim_start_matches('(').trim_end_matches(')');
    if let Some((v, n)) = t.split_once(">>") {
        return integer(v)?.checked_shr(integer(n)?);
    }
    if let Some((v, m)) = t.split_once('&') {
        return Some(integer(v)? & integer(m)?);
    }
    integer(t)
}

/// `D_1`, `D_1 + 0x2`: the symbol and what is added to it, written one way.
fn symbol_name(s: &str) -> String {
    match s.split_once('+') {
        Some((n, a)) => match integer(a) {
            Some(0) => n.trim().to_string(),
            Some(a) => format!("{}+{a}", n.trim()),
            None => s.trim().to_string(),
        },
        None => s.trim().to_string(),
    }
}

/// The entry registers a value is computed from, when it is computed from nothing else.
fn dependencies(values: &[Value]) -> Value {
    let mut mask = 0u32;
    for v in values {
        match v {
            Value::Entry(k) | Value::Masked(k, _) | Value::Shifted(k, _) if *k < 32 => mask |= 1 << k,
            Value::From(m) => mask |= m,
            Value::Const(_) => {}
            _ => return Value::Unknown,
        }
    }
    if mask == 0 { Value::Unknown } else { Value::From(mask) }
}

type State = std::collections::BTreeMap<String, Value>;
type Row = (String, Vec<String>);

fn get(state: &State, r: &str) -> Value {
    if r == "$zero" { Value::Const(0) } else if r == "$sp" { Value::Stack(0) } else { state.get(r).cloned().unwrap_or(Value::Unknown) }
}

/// One instruction that is no jump or branch. Stack words are kept under their offset.
fn step(state: &mut State, frame: u32, op: &str, a: &[String]) {
    let first = a.first().map(String::as_str).unwrap_or("");
    let low = |a: &str| a.strip_prefix("%lo(").and_then(|a| a.strip_suffix(')')).map(symbol_name);
    if matches!(op, "sw" | "swc1" | "sh" | "sb") {
        if let Some(offset) = a.get(1).and_then(|m| m.strip_suffix("($sp)")).and_then(integer) {
            let value = get(state, first);
            state.insert(offset.to_string(), value);
        }
        return;
    }
    if matches!(op, "swl" | "swr" | "sdc1" | "sd") {
        return;
    }
    // the value may cross a float register on its way to an argument register
    if op == "mtc1" {
        if let Some(to) = a.get(1) {
            let value = get(state, first);
            state.insert(to.clone(), value);
        }
        return;
    }
    if !first.starts_with('$') || matches!(op, "mult" | "multu" | "ctc1" | "mtc0") || (matches!(op, "div" | "divu") && first == "$zero") {
        return;
    }
    let second = a.get(1).map(String::as_str).unwrap_or("");
    let third = a.get(2).map(String::as_str).unwrap_or("");
    let computed = |state: &State| dependencies(&a[1..].iter().map(|r| if r.starts_with('$') { get(state, r) } else { operand(r).map_or(Value::Unknown, Value::Const) }).collect::<Vec<_>>());
    let value = match op {
        "lui" => match second.strip_prefix("%hi(").and_then(|s| s.strip_suffix(')')) {
            Some(s) => Value::High(symbol_name(s)),
            None => operand(second).map_or(Value::Unknown, |v| Value::Const(v << 16)),
        },
        "li" => integer(second).map_or(Value::Unknown, Value::Const),
        "move" | "mfc1" => get(state, second),
        // a narrow cast of a parameter is still that parameter
        "sll" => match (get(state, second), integer(third)) {
            (Value::Entry(k), Some(n @ (16 | 24))) => Value::Shifted(k, n),
            _ => computed(state),
        },
        "sra" | "srl" => match (get(state, second), integer(third)) {
            (Value::Shifted(k, n), Some(m)) if n == m => Value::Entry(k),
            _ => computed(state),
        },
        "addiu" | "ori" => match (low(third), operand(third), get(state, second)) {
            (Some(s), _, Value::High(h)) if h == s => Value::Symbol(s),
            (_, Some(n), Value::Const(c)) => Value::Const(if op == "ori" { c | n } else { c.wrapping_add(n) }),
            (_, Some(n), Value::Stack(o)) if op == "addiu" => Value::Stack(o.wrapping_add(n)),
            (None, Some(_), _) => computed(state),
            _ => Value::Unknown,
        },
        "addu" | "or" | "daddu" if third == "$zero" => get(state, second),
        "addu" | "or" | "daddu" if second == "$zero" => get(state, third),
        "andi" => match (get(state, second), integer(third)) {
            (Value::Entry(k), Some(m)) => Value::Masked(k, m),
            _ => computed(state),
        },
        "and" => match (get(state, second), get(state, third)) {
            (Value::Entry(k), Value::Const(m)) | (Value::Const(m), Value::Entry(k)) => Value::Masked(k, m),
            _ => computed(state),
        },
        "addu" | "subu" | "or" | "xor" | "nor" | "negu" | "not" | "sllv" | "srav" | "srlv" | "slt" | "sltu" | "slti" | "sltiu" | "xori" => computed(state),
        "lw" | "lh" | "lhu" | "lb" | "lbu" => {
            let (offset, base) = second.rsplit_once('(').unwrap_or((second, ""));
            let symbol = low(offset);
            let stack = base.trim_end_matches(')') == "$sp";
            match integer(offset) {
                Some(o) if stack && frame > 0 && o >= frame => Value::Entry(((o - frame) / 4) as usize),
                offset => Value::Load { offset, symbol, stack },
            }
        }
        _ => Value::Unknown,
    };
    state.insert(first.to_string(), value);
}

/// Paths join: only what every one of them holds stays.
fn meet(into: &mut Option<State>, from: &State) -> bool {
    match into {
        None => {
            *into = Some(from.clone());
            true
        }
        Some(held) => {
            let before = held.len();
            held.retain(|k, v| from.get(k) == Some(v));
            held.len() != before
        }
    }
}

/// The values at each `jal` of `callee`, following the listing through its branches: a call forgets what it may
/// change, a branch-likely delay slot runs only on the way taken, and a place only a table jumps to knows nothing.
fn values_at(asm: &[char], callee: &str, words: usize) -> Vec<Vec<Value>> {
    let line = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let mut rows: Vec<Row> = vec![];
    let mut labels = std::collections::BTreeMap::new();
    for l in super::csource::splitlines(asm) {
        let whole: String = l.iter().collect();
        let t = whole.trim();
        if let Some(name) = t.strip_suffix(':') {
            labels.insert(name.trim().to_string(), rows.len());
            continue;
        }
        if t.starts_with("jlabel") || t.starts_with("alabel") || t.starts_with("dlabel") {
            labels.insert(t.split_whitespace().nth(1).unwrap_or("").to_string(), rows.len());
            continue;
        }
        if t.starts_with('.') || t.starts_with("glabel") || t.starts_with("endlabel") {
            continue;
        }
        let Some(m) = line.match_at(l, 0) else { continue };
        let operands = text(l, m[4].unwrap(), m[5].unwrap());
        rows.push((text(l, m[2].unwrap(), m[3].unwrap()), operands.split(',').map(|a| a.trim().to_string()).collect()));
    }
    // the incoming arguments live above the frame: a load from there is that parameter (spilled, or passed on the stack)
    let frame = rows.iter().find(|(op, a)| op == "addiu" && a.len() == 3 && a[0] == "$sp" && a[1] == "$sp").and_then(|(_, a)| integer(&a[2])).map_or(0, u32::wrapping_neg);
    let transfers = |op: &str| op.starts_with('b') && op != "break" || matches!(op, "j" | "jr" | "jal" | "jalr");
    let mut leaders: BTreeSet<usize> = labels.values().copied().chain([0]).collect();
    for (i, (op, _)) in rows.iter().enumerate() {
        if transfers(op) {
            leaders.insert(i + 2);
        }
    }
    leaders.retain(|&i| i < rows.len());
    // one block: the states it hands on, and the calls of `callee` it makes
    let run = |from: usize, mut state: State, out: &mut Vec<(usize, Vec<Value>)>| -> Vec<(usize, State)> {
        let mut i = from;
        loop {
            let Some((op, a)) = rows.get(i) else { return vec![] };
            if i > from && leaders.contains(&i) {
                return vec![(i, state)];
            }
            if !transfers(op) {
                step(&mut state, frame, op, a);
                i += 1;
                continue;
            }
            let likely = op.starts_with('b') && op.ends_with('l') && !matches!(op.as_str(), "bal" | "bgezal" | "bltzal");
            let target = a.last().and_then(|t| labels.get(t)).copied();
            let mut taken = state.clone();
            if let Some((op, a)) = rows.get(i + 1) {
                step(&mut taken, frame, op, a);
            }
            if !likely {
                state = taken.clone();
            }
            match op.as_str() {
                "jal" | "jalr" => {
                    if op == "jal" && a.first().is_some_and(|c| c == callee) {
                        let mut slots: Vec<Value> = (0..4).map(|k| get(&state, &format!("$a{k}"))).collect();
                        slots.extend((0..words).map(|w| get(&state, &(0x10 + 4 * w).to_string())));
                        out.push((i, slots));
                    }
                    state.retain(|r, _| r.starts_with("$s") || r == "$fp");
                    return vec![(i + 2, state)];
                }
                "j" | "b" => return target.map(|t| (t, taken)).into_iter().collect(),
                "jr" => return vec![],
                _ => {
                    let mut next: Vec<(usize, State)> = target.map(|t| (t, taken)).into_iter().collect();
                    next.push((i + 2, state));
                    return next;
                }
            }
        }
    };
    let entry: State = (0..4).map(|k| (format!("$a{k}"), Value::Entry(k))).collect();
    let mut states: std::collections::BTreeMap<usize, Option<State>> = leaders.iter().map(|&l| (l, None)).collect();
    states.insert(0, Some(entry));
    let mut pending = vec![0];
    // a jump table may enter at any label, from a state the branches don't show
    if rows.iter().any(|(op, a)| op == "jr" && a.first().is_some_and(|r| r != "$ra" && r != "$31")) {
        for &l in labels.values().filter(|&&l| l > 0) {
            if states.contains_key(&l) {
                states.insert(l, Some(State::new()));
                pending.push(l);
            }
        }
    }
    let mut turns = 0;
    let mut unused = vec![];
    while let Some(at) = pending.pop() {
        turns += 1;
        if turns > 4000 {
            return vec![];
        }
        let Some(Some(state)) = states.get(&at).cloned() else { continue };
        for (to, next) in run(at, state, &mut unused) {
            if let Some(held) = states.get_mut(&to) {
                if meet(held, &next) && !pending.contains(&to) {
                    pending.push(to);
                }
            }
        }
    }
    let mut out = vec![];
    for (at, state) in states {
        run(at, state.unwrap_or_default(), &mut out);
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

/// What a draft argument says it is: `Value` where the text says it, `Unknown` otherwise, and for a field or a global a
/// pattern that only a load (or, for a global array, its address) fits.
#[derive(Clone, Debug)]
enum Claim {
    Is(Value),
    Field(u32),
    Local(u32),
    Global(String),
    /// an expression of these parameters and nothing else
    Of(u32),
}

fn claim(part: &View, argument: &str, depth: usize) -> Claim {
    let mut t = argument.trim().to_string();
    let mut mask = None;
    loop {
        if let Some(m) = re(r"\A\(\s*((?:unsigned\s+|signed\s+|struct\s+)?\w+[\s*]*)\)\s*(?=[\w&(*-])").match_at(&cs(&t), 0) {
            let chars = cs(&t);
            let kind = text(&chars, m[2].unwrap(), m[3].unwrap());
            if !kind.contains('*') {
                mask = match kind.trim() {
                    "u8" => Some(0xFF),
                    "u16" => Some(0xFFFF),
                    _ => mask,
                };
            }
            t = text(&chars, m[1].unwrap(), chars.len()).trim().to_string();
            continue;
        }
        if t.starts_with('(') && super::aero_text::match_close(&cs(&t), 0) == Some(t.chars().count() - 1) {
            t = t[1..t.len() - 1].trim().to_string();
            continue;
        }
        break;
    }
    let whole = |pattern: &str| {
        let chars = cs(&t);
        re(&format!(r"\A(?:{pattern})\Z")).match_at(&chars, 0).map(|m| (1..m.len() / 2).map(|g| match (m[2 * g], m[2 * g + 1]) { (Some(a), Some(b)) => text(&chars, a, b), _ => String::new() }).collect::<Vec<_>>())
    };
    if let Some(v) = integer(&t) {
        return Claim::Is(Value::Const(v));
    }
    if let Some(g) = whole(r"(-?[0-9]+\.[0-9]*(?:e-?[0-9]+)?)f") {
        return Claim::Is(g[0].parse::<f32>().map_or(Value::Unknown, |v| Value::Const(v.to_bits())));
    }
    if t == "NULL" {
        return Claim::Is(Value::Const(0));
    }
    if let Some(g) = whole(r"arg([0-9]+)") {
        let k = g[0].parse().unwrap_or(9);
        return Claim::Is(mask.map_or(Value::Entry(k), |m| Value::Masked(k, m)));
    }
    if let Some(g) = whole(r"arg([0-9]+)\s*&\s*(0x[0-9A-Fa-f]+|[0-9]+)") {
        return Claim::Is(Value::Masked(g[0].parse().unwrap_or(9), integer(&g[1]).unwrap_or(0)));
    }
    if let Some(g) = whole(r"(?&)\s*sp([0-9A-F]+)") {
        return u32::from_str_radix(&g[0], 16).map_or(Claim::Is(Value::Unknown), |o| Claim::Is(Value::Stack(o)));
    }
    // `sp20` is the word there, or the array that starts there
    if let Some(g) = whole(r"sp([0-9A-F]+)") {
        return u32::from_str_radix(&g[0], 16).map_or(Claim::Is(Value::Unknown), Claim::Local);
    }
    if let Some(g) = whole(r"(?&)\s*([A-Za-z_]\w*)(?:\[0\])?") {
        if !re(r"\A(?:sp|arg|var_|temp_|phi_)").match_at(&cs(&g[0]), 0).is_some() {
            return Claim::Is(Value::Symbol(g[0].clone()));
        }
    }
    if let Some(g) = whole(r"M2C_FIELD\(.*,\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)|[\w.>\-]+(?:->|\.)unk([0-9A-F]+)") {
        let offset = if g[0].is_empty() { u32::from_str_radix(&g[1], 16).ok() } else { integer(&g[0]) };
        return offset.map_or(Claim::Is(Value::Unknown), Claim::Field);
    }
    // a temporary set exactly once says what its one value says
    if depth == 0 && re(r"\A(?:temp_|var_|phi_)\w+\Z").match_at(&cs(&t), 0).is_some() {
        let set = re(&format!(r"\b{t}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{t}\b"));
        let found = finditer(&set, &part.clean, part.opening, part.end);
        if let [only] = found.as_slice() {
            let rest = text(&part.source, only[1].unwrap(), part.end);
            if text(&part.source, only[0].unwrap(), only[1].unwrap()).ends_with('=') && text(&part.source, only[0].unwrap(), only[1].unwrap()).trim_end_matches('=').trim_end() == t {
                if let Some(end) = rest.find(';') {
                    let value = claim(part, &rest[..end], 1);
                    if !matches!(value, Claim::Is(Value::Unknown)) {
                        return value;
                    }
                }
            }
        }
        return Claim::Is(Value::Unknown);
    }
    if whole(r"\*\s*arg[0-9]+").is_some() {
        return Claim::Field(0);
    }
    // a global, or something read through it: `D_1`, `D_1[i]`, `*(D_1 + i)`
    if let Some(g) = whole(r"((?:D_|B_)\w+|g[A-Z_]\w*)(?:\[[^\]]*\])?").or_else(|| whole(r"\*\s*\(\s*((?:D_|B_)\w+)\s*\+[^()]*\)")) {
        return Claim::Global(g[0].clone());
    }
    let chars = cs(&t);
    let symbols: BTreeSet<String> = re(r"\bD_\w+").find_all(&chars).iter().map(|m| text(&chars, m[0].unwrap(), m[1].unwrap())).collect();
    if t.starts_with('*') && symbols.len() == 1 {
        let name = symbols.into_iter().next().unwrap_or_default();
        let added = re(&format!(r"\b{name}\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\+")).search(&chars, 0).map(|m| text(&chars, m[2].unwrap(), m[3].unwrap()));
        return Claim::Global(added.map_or(name.clone(), |a| symbol_name(&format!("{name}+{a}"))));
    }
    // only parameters, numbers, casts and operators
    let words = re(r"\b[A-Za-z_]\w*").find_all(&chars).iter().map(|m| text(&chars, m[0].unwrap(), m[1].unwrap())).collect::<Vec<_>>();
    let mut mask = 0u32;
    for w in &words {
        match w.strip_prefix("arg").and_then(|k| k.parse::<u32>().ok()) {
            Some(k) if k < 32 => mask |= 1 << k,
            _ if matches!(w.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32") => {}
            _ => return Claim::Is(Value::Unknown),
        }
    }
    if mask != 0 {
        return Claim::Of(mask);
    }
    Claim::Is(Value::Unknown)
}

/// `None`: the listing contradicts the argument there. `Some(true)`: it shows it. `Some(false)`: it can't say.
fn fits(claim: &Claim, held: &Value) -> Option<bool> {
    use Value::*;
    let known = matches!(held, Const(_) | Stack(_) | Symbol(_) | Entry(_) | Masked(..) | From(_));
    match claim {
        Claim::Field(offset) => match held {
            Load { offset: Some(o), .. } => Some(o == offset),
            _ if known => None,
            _ => Some(false),
        },
        Claim::Local(offset) => match held {
            Load { offset: Some(o), stack: true, .. } => (o == offset).then_some(true),
            Stack(o) => (o == offset).then_some(true),
            _ if known => None,
            _ => Some(false),
        },
        Claim::Of(mask) => match held {
            From(m) => Some(m == mask),
            Entry(k) | Masked(k, _) => (*mask == 1 << (*k).min(31)).then_some(false),
            Load { stack: false, .. } | Const(_) | Stack(_) | Symbol(_) => None,
            _ => Some(false),
        },
        Claim::Global(name) => match held {
            Load { symbol: Some(s), .. } | Symbol(s) if s.split('+').next() == name.split('+').next() => Some(s == name),
            Load { symbol: Some(_), .. } | Symbol(_) => None,
            _ if known => None,
            _ => Some(false),
        },
        Claim::Is(value) => match (value, held) {
            (Unknown, _) => Some(false),
            (_, Unknown | High(_) | Shifted(..)) => Some(false),
            (Masked(k, _), From(m)) => (*m == 1 << (*k).min(31)).then_some(true),
            (Masked(k, a), Masked(j, b)) => (k == j).then_some(a == b),
            (Entry(k), From(m)) => (*m == 1 << (*k).min(31)).then_some(false),
            // a narrow parameter passed on is masked, and a spilled one is loaded back
            (Entry(k), Masked(j, _)) => (k == j).then_some(false),
            (Masked(k, _), Entry(j)) => (k == j).then_some(false),
            (Entry(_) | Masked(..), Load { stack: true, .. }) => Some(false),
            (Load { .. }, _) => (!known).then_some(false),
            (a, b) => (a == b).then_some(true),
        },
    }
}

const MAX_SLOTS: usize = 16;

/// The draft's arguments laid into the slots the target shows: `places[slot]` is the draft argument there, or `None`
/// for a forwarded register to insert. Only the arrangements that show the most are kept, and all of them must write
/// the same call.
fn arrange(claims: &[Claim], texts: &[String], proof: &Evidence) -> Option<Vec<Option<usize>>> {
    let want = 4 + proof.words;
    if claims.len() >= want || want > MAX_SLOTS {
        return None;
    }
    struct Search<'a> {
        claims: &'a [Claim],
        texts: &'a [String],
        forwarded: &'a [usize],
        values: &'a [Value],
        places: Vec<Option<usize>>,
        used: Vec<bool>,
        best: usize,
        found: Vec<(Vec<String>, Vec<Option<usize>>)>,
        steps: usize,
    }
    impl Search<'_> {
        fn go(&mut self, slot: usize, spare: usize, score: usize) {
            self.steps += 1;
            if self.steps > 100_000 {
                return;
            }
            if slot == self.values.len() {
                if score < self.best {
                    return;
                }
                if score > self.best {
                    self.best = score;
                    self.found.clear();
                }
                let call: Vec<String> = self.places.iter().enumerate().map(|(k, p)| p.map_or(format!("arg{k}"), |i| self.texts[i].clone())).collect();
                if self.found.len() < 2 && !self.found.iter().any(|f| f.0 == call) {
                    self.found.push((call, self.places.clone()));
                }
                return;
            }
            let forwarded = self.forwarded.contains(&slot);
            let held = if forwarded { Value::Entry(slot) } else { self.values[slot].clone() };
            for i in 0..self.claims.len() {
                // of two identical arguments the first goes first
                if self.used[i] || (0..i).any(|j| !self.used[j] && self.texts[j] == self.texts[i]) {
                    continue;
                }
                // a forwarded register keeps its entry value: only an argument shown to be that value stands there
                let Some(shown) = fits(&self.claims[i], &held) else { continue };
                if forwarded && !shown {
                    continue;
                }
                self.used[i] = true;
                self.places[slot] = Some(i);
                self.go(slot + 1, spare, score + usize::from(shown));
                self.places[slot] = None;
                self.used[i] = false;
            }
            if forwarded && spare > 0 {
                self.go(slot + 1, spare - 1, score);
            }
        }
    }
    let mut answer: Option<(Vec<String>, Vec<Option<usize>>)> = None;
    let mut best = 0;
    for values in &proof.slots {
        let mut search = Search { claims, texts, forwarded: &proof.forwarded, values, places: vec![None; want], used: vec![false; claims.len()], best: 0, found: vec![], steps: 0 };
        search.go(0, want - claims.len(), 0);
        if search.steps > 100_000 || search.found.len() > 1 {
            return None;
        }
        let Some(found) = search.found.pop() else { continue };
        // another `jal` of the callee may be the one this call stands for
        if answer.is_none() || search.best > best {
            best = search.best;
            answer = Some(found);
        } else if search.best == best && answer.as_ref().is_some_and(|a| a.0 != found.0) {
            return None;
        }
    }
    answer.map(|a| a.1)
}

/// The words stored at 0x10, 0x14, .. between the previous call and the `n`-th `jal` of `callee` (its delay slot
/// included). `None` when the offsets are not the outgoing area of an O32 call: something stored below 0x10, an address
/// taken at or below the last word, or one of them loaded again.
fn stack_words(rows: &[(String, Vec<char>)], at: usize) -> Option<usize> {
    let store = re(r"^\$(\w+),\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)$");
    let number = |s: &str| if let Some(h) = s.strip_prefix("0x") { usize::from_str_radix(h, 16).ok() } else { s.parse().ok() };
    let mut offsets = BTreeSet::new();
    let mut i = at + 1;
    loop {
        let (op, args) = rows.get(i)?;
        if i < at && matches!(op.as_str(), "jal" | "jalr") {
            break;
        }
        // a branch-likely delay slot does not run on the way past it
        let annulled = i > 0 && i < at && rows.get(i - 1).is_some_and(|(b, _)| b.starts_with('b') && b.ends_with('l') && !b.ends_with("al"));
        if !annulled && matches!(op.as_str(), "sw" | "swc1" | "sdc1" | "sh" | "sb") {
            if let Some(m) = store.match_at(args, 0) {
                let register = text(args, m[2]?, m[3]?);
                let offset = number(&text(args, m[4]?, m[5]?))?;
                // saved registers and the return address are the frame's own
                let saved = register == "ra" || register == "fp" || register.starts_with('s') || register.starts_with("fs");
                if !saved {
                    if offset < 0x10 || !matches!(op.as_str(), "sw" | "swc1") {
                        return None;
                    }
                    offsets.insert(offset);
                }
            }
        }
        if i == 0 {
            break;
        }
        // the delay slot first, then backwards from the instruction before the jal
        i = if i == at + 1 { at.checked_sub(1)? } else { i - 1 };
    }
    let mut words = 0;
    while offsets.contains(&(0x10 + 4 * words)) {
        words += 1;
    }
    if words == 0 {
        return None;
    }
    let top = 0x10 + 4 * words;
    let address = re(r"^\$\w+,\s*\$sp,\s*(0x[0-9A-Fa-f]+|\d+)$");
    let load = re(r"^\$\w+,\s*(0x[0-9A-Fa-f]+|\d+)\(\$sp\)$");
    for (op, args) in rows {
        let hit = match op.as_str() {
            "addiu" => address.match_at(args, 0),
            "lw" | "lh" | "lhu" | "lb" | "lbu" | "lwc1" => load.match_at(args, 0),
            _ => None,
        };
        if let Some(m) = hit {
            let offset = number(&text(args, m[2]?, m[3]?))?;
            if (0x10..top).contains(&offset) {
                return None;
            }
        }
    }
    Some(words)
}

fn evidence(asm: &[char], callee: &str) -> Option<Evidence> {
    let rows = instructions(asm);
    // a float in $f12 moves the integer registers, and a 64-bit `sd` is not an O32 frame
    if rows.iter().any(|(op, args)| {
        op == "sd" || (matches!(op.as_str(), "lwc1" | "ldc1" | "mov.s" | "mov.d" | "cvt.s.w" | "cvt.s.d" | "cvt.d.s" | "cvt.d.w" | "add.s" | "sub.s" | "mul.s" | "div.s" | "neg.s")
            && (text(args, 0, args.len()).starts_with("$f12") || text(args, 0, args.len()).starts_with("$fa0")))
            || (op == "mtc1" && (text(args, 0, args.len()).ends_with("$f12") || text(args, 0, args.len()).ends_with("$fa0")))
    }) {
        return None;
    }
    let sites: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, (op, args))| op == "jal" && text(args, 0, args.len()).trim() == callee)
        .map(|(i, _)| i)
        .collect();
    if sites.is_empty() || sites.len() > 8 {
        return None;
    }
    let mut found: Option<(Vec<usize>, usize)> = None;
    for (n, &at) in sites.iter().enumerate() {
        let words = stack_words(&rows, at)?;
        let forwarded: Vec<usize> =
            (0..4).filter(|&k| entry_arguments_reach_site(asm, &cs(callee), &[k], &[], Some(n)) == Ok(true)).collect();
        match &found {
            Some(e) if e.1 != words || e.0 != forwarded => return None,
            Some(_) => {}
            None => found = Some((forwarded, words)),
        }
    }
    let (forwarded, words) = found.filter(|e| !e.0.is_empty())?;
    let slots = values_at(asm, callee, words);
    (slots.len() == sites.len()).then_some(Evidence { forwarded, words, slots })
}

struct Signature {
    from: usize,
    to: usize,
    /// (slot, declaration)
    params: Vec<(usize, String)>,
}

/// The definition's parameters, each `.. argK` and none a float passed by value: anything else and the slots are unknown.
fn signature(part: &View, name: &str) -> Option<Signature> {
    let head = text(&part.clean, 0, part.opening);
    let found = finditer(&re(&format!(r"\b{name}\s*\(([^()]*)\)\s*\Z")), &part.clean, 0, head.chars().count());
    let (from, to) = span(found.last()?, 1);
    let mut params = vec![];
    let whole = text(&part.source, from, to);
    if whole.trim().is_empty() || whole.trim() == "void" {
        return Some(Signature { from, to, params });
    }
    for (a, b) in split_top(&part.clean, from, to, ",") {
        let declaration = text(&part.source, a, b).trim().to_string();
        let slot = declaration.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?.strip_prefix("arg")?.parse().ok()?;
        let float = declaration.split_whitespace().any(|w| matches!(w, "f32" | "f64" | "float" | "double")) && !declaration.contains('*');
        if float || params.last().is_some_and(|(k, _)| *k >= slot) {
            return None;
        }
        params.push((slot, declaration));
    }
    Some(Signature { from, to, params })
}

struct Fill {
    edits: Vec<Edit>,
    inserted: BTreeSet<usize>,
}

/// Every call of `callee` with the forwarded registers put in, and its prototype widened to match.
fn fill(part: &View, header: &[char], callees: &[char], callee: &str, proof: &Evidence) -> Option<Fill> {
    let want = 4 + proof.words;
    let sites = calls(part, &cs(callee));
    if sites.is_empty() {
        return None;
    }
    let float = re(r"\d\.\d|\b(?:f32|f64|float|double)\b(?!\s*\*)");
    let mut edits = vec![];
    let mut inserted = BTreeSet::new();
    // how the arguments moved in the first call that changed: the prototype's types move the same way
    let mut pattern: Option<(usize, Vec<Option<usize>>)> = None;
    for &(open, close) in &sites {
        let spans = if text(&part.clean, open, close).trim().is_empty() { vec![] } else { split_top(&part.clean, open, close, ",") };
        let old: Vec<String> = spans.iter().map(|&(a, b)| text(&part.source, a, b).trim().to_string()).collect();
        if old.len() == want {
            continue;
        }
        let claims: Vec<Claim> = old.iter().map(|a| claim(part, a, 0)).collect();
        let places = arrange(&claims, &old, proof)?;
        if places[0].is_some_and(|i| float.search(&cs(&old[i]), 0).is_some()) {
            return None;
        }
        let new: Vec<String> = places.iter().enumerate().map(|(k, p)| p.map_or(format!("arg{k}"), |i| old[i].clone())).collect();
        inserted.extend(proof.forwarded.iter().copied().filter(|&k| places[k].is_none() || new[k] == format!("arg{k}")));
        match &pattern {
            Some((count, p)) if *count != old.len() || *p != places => return None,
            Some(_) => {}
            None => pattern = Some((old.len(), places)),
        }
        edits.push((open, close, cs(&new.join(", "))));
    }
    let (count, places) = pattern?;
    // a contract in the header or the matched callees with another arity says the reading is wrong
    let evidence = blank(&[header, &['\n'][..], callees].concat());
    let declared = re_m(&format!(r"^[ \t]*(?:extern\s+)?[A-Za-z_][\w \t\*]*[ \t\*]{callee}\s*\(([^()]*)\)\s*[;{{]"));
    for m in finditer(&declared, &evidence, 0, evidence.len()) {
        let (a, b) = span(&m, 1);
        let params = text(&evidence, a, b);
        // a float first parameter travels in $f12, which nothing here follows when it is only passed on
        let first = params.split(',').next().unwrap_or("");
        if (re(r"\b(?:f32|f64|float|double)\b").search(&cs(first), 0).is_some() && !first.contains('*')) && proof.forwarded.contains(&0) {
            return None;
        }
        if !params.trim().is_empty() && (params.contains("...") || params.trim() == "void" || split_top(&evidence, a, b, ",").len() != want) {
            return None;
        }
    }
    for m in finditer(&declared, &part.clean, 0, part.opening) {
        let (a, b) = span(&m, 1);
        let params = text(&part.source, a, b).trim().to_string();
        if params.is_empty() {
            continue;
        }
        let list: Vec<String> = if params == "void" { vec![] } else { split_top(&part.clean, a, b, ",").iter().map(|&(x, y)| text(&part.source, x, y).trim().to_string()).collect() };
        if list.len() == want {
            continue;
        }
        if list.len() != count || params.contains("...") {
            return None;
        }
        let list: Vec<String> = places.iter().map(|p| p.map_or_else(|| "s32".to_string(), |i| list[i].clone())).collect();
        edits.push((a, b, cs(&list.join(", "))));
    }
    Some(Fill { edits, inserted })
}

fn child(part: &View, signature: &Signature, fills: &[&Fill]) -> Option<Vec<char>> {
    let inserted: BTreeSet<usize> = fills.iter().flat_map(|f| f.inserted.iter().copied()).collect();
    let mut params = signature.params.clone();
    let top = params.iter().map(|p| p.0).chain(inserted.iter().copied()).max()?;
    // C passes parameters by position: every slot below the last one is declared
    for k in 0..=top.min(3) {
        if !params.iter().any(|p| p.0 == k) {
            let name = format!("arg{k}");
            if !inserted.contains(&k) && re(&format!(r"\b{name}\b")).search(&part.clean, 0).is_some() {
                return None;
            }
            params.push((k, format!("s32 {name}")));
        }
    }
    params.sort_by_key(|p| p.0);
    if params.windows(2).any(|w| w[0].0 + 1 != w[1].0) {
        return None;
    }
    let mut edits: Vec<Edit> = fills.iter().flat_map(|f| f.edits.iter().cloned()).collect();
    if params != signature.params {
        let list = params.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(", ");
        edits.push((signature.from, signature.to, cs(&list)));
    }
    Some(edit(&part.source, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let fname = text(name, 0, name.len());
    let Some(signature) = signature(&part, &fname) else { return vec![] };
    // a prototype of the function itself would disagree with the widened definition
    if !finditer(&re(&format!(r"\b{fname}\s*\([^()]*\)\s*;")), &part.clean, 0, part.opening).is_empty() {
        return vec![];
    }
    // a call of itself in the draft would keep the old parameter list
    if re(&format!(r"\b{fname}\b")).search(&part.clean[part.opening..part.end], 0).is_some() {
        return vec![];
    }
    let mut targets: Vec<String> = vec![];
    for (op, args) in instructions(asm) {
        let callee = text(&args, 0, args.len()).trim().to_string();
        if op == "jal" && callee != fname && re(r"\A[A-Za-z_]\w*\Z").match_at(&cs(&callee), 0).is_some() && !targets.contains(&callee) {
            targets.push(callee);
        }
    }
    let mut fills = vec![];
    for callee in targets {
        if fills.len() == MAX_CALLEES {
            break;
        }
        if let Some(f) = evidence(asm, &callee).and_then(|proof| fill(&part, header, callees, &callee, &proof)) {
            fills.push(f);
        }
    }
    let mut out = vec![];
    let all: Vec<&Fill> = fills.iter().collect();
    if let Some(c) = (!all.is_empty()).then(|| child(&part, &signature, &all)).flatten() {
        out.push((cs(FAMILY), c));
    }
    if fills.len() > 1 {
        for f in &fills {
            if let Some(c) = child(&part, &signature, &[f]) {
                out.push((cs(FAMILY), c));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, tuple};
    match name {
        "forwarded_registers_stack_words.variants" => {
            let get = |i: usize| a.get(i).copied().map_or_else(Vec::new, super::fmt::text);
            let v = variants(&get(0), &get(1), &get(2), &get(3), &get(4));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The listing as splat writes it: the comment with the address on every instruction.
    fn listing(asm: &str) -> String {
        asm.lines().enumerate().map(|(i, l)| if l.starts_with("glabel") || l.ends_with(':') || l.is_empty() { format!("{l}\n") } else { format!("/* {:X} {:08X} 00000000 */  {l}\n", i * 4, 0x80000000u32 + i as u32 * 4) }).collect()
    }

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(&listing(asm)), &[], &[]).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const ONE: &str = "glabel f\naddiu $sp, $sp, -0x20\nsw $ra, 0x18($sp)\nlh $v0, 0x56($a0)\njal g\nsw $v0, 0x10($sp)\nlw $ra, 0x18($sp)\njr $ra\naddiu $sp, $sp, 0x20\n";

    #[test]
    fn a_stack_word_leaves_the_first_register_position() {
        let got = run("M2C_UNK g(s32); /* extern */\n\nvoid f(void *arg0) {\n    g((s32) M2C_FIELD(arg0, s16 *, 0x56));\n}\n", ONE);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("M2C_UNK g(s32, s32, s32, s32, s32);"), "{}", got[0]);
        assert!(got[0].contains("void f(void *arg0, s32 arg1, s32 arg2, s32 arg3) {"), "{}", got[0]);
        assert!(got[0].contains("g(arg0, arg1, arg2, arg3, (s32) M2C_FIELD(arg0, s16 *, 0x56));"), "{}", got[0]);
    }

    #[test]
    fn skipped_registers_go_before_the_stack_parameters() {
        let asm = "glabel f\naddiu $sp, $sp, -0x30\nsw $ra, 0x24($sp)\nlw $t0, 0x40($sp)\njal g\nsw $t0, 0x10($sp)\naddiu $a0, $zero, 1\njr $ra\nnop\n";
        // $a0 is written after the call only
        let got = run("void f(s32 arg0, s32 arg4) {\n    g(arg4);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3, s32 arg4) {"), "{}", got[0]);
        assert!(got[0].contains("g(arg0, arg1, arg2, arg3, arg4);"), "{}", got[0]);
    }

    #[test]
    fn declines_without_the_evidence() {
        let source = "void f(void *arg0) {\n    g(x);\n}\n";
        // no asm; a register written before the call leaves too few arguments; a local's address taken at the word;
        // the word read back; a float first argument; no stack word
        assert!(variants(&cs(source), &cs("f"), &[], &[], &[]).is_empty());
        assert!(!run(source, ONE).is_empty());
        assert!(run(source, &ONE.replace("lh $v0, 0x56($a0)", "lh $v0, 0x56($a0)\naddiu $a1, $zero, 2")).is_empty());
        assert!(run(source, &ONE.replace("jal g", "addiu $a2, $sp, 0x10\njal g")).is_empty());
        assert!(run(source, &ONE.replace("lw $ra, 0x18($sp)", "lw $v0, 0x10($sp)\nlw $ra, 0x18($sp)")).is_empty());
        assert!(run(source, &ONE.replace("jal g", "mtc1 $zero, $f12\njal g")).is_empty());
        assert!(run(source, &ONE.replace("sw $v0, 0x10($sp)", "nop")).is_empty());
        // the registers are another call's results after an earlier call
        assert!(run(source, &ONE.replace("jal g", "jal h\nnop\njal g")).is_empty());
        // two words stored, one argument drafted: the count does not add up
        assert_eq!(run(source, &ONE.replace("jal g", "sw $v0, 0x14($sp)\njal g")).len(), 0);
        // a prototype of another arity
        let header = "void g(s32 a, s32 b);\n";
        assert!(variants(&cs(source), &cs("f"), &cs(&listing(ONE)), &cs(header), &[]).is_empty());
        // a callee whose first parameter is a float takes it in $f12, not in $a0
        let header = "void g(f32 a, s32 b, s32 c, s32 d, s32 e);\n";
        assert!(variants(&cs(source), &cs("f"), &cs(&listing(ONE)), &cs(header), &[]).is_empty());
    }

    /// Words 7 then 9, `$a1` = 5, `$a2` = -1.
    const TWO: &str = "glabel f\naddiu $sp, $sp, -0x20\nsw $ra, 0x18($sp)\naddiu $v0, $zero, 9\naddiu $t0, $zero, 7\naddiu $a1, $zero, 5\naddiu $a2, $zero, -0x1\naddiu $a3, $zero, 3\nsw $t0, 0x10($sp)\njal g\nsw $v0, 0x14($sp)\njr $ra\nnop\n";

    #[test]
    fn the_order_comes_from_the_target() {
        // a stack word listed first, and the prototype's types follow their arguments
        let source = "void g(u8, s16, s32, u16, u32);\nvoid f(void) {\n    g(9, 5, -1, 3, 7);\n}\n";
        let got = run(source, TWO);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, 5, -1, 3, 7, 9);"), "{}", got[0]);
        assert!(got[0].contains("void g(s32, s16, s32, u16, u32, u8);"), "{}", got[0]);
        assert!(got[0].contains("void f(s32 arg0) {"), "{}", got[0]);
    }

    #[test]
    fn declines_when_the_order_cannot_be_told() {
        // two call results nothing distinguishes
        let asm = "glabel f\nsw $s0, 0x10($sp)\njal g\nsw $s1, 0x14($sp)\njr $ra\nnop\n";
        assert!(run("void f(void) {\n    s32 temp_s0 = h();\n    s32 temp_s1 = h();\n    g(temp_s0, temp_s1);\n}\n", asm).is_empty());
        // an argument the target passes nowhere
        assert!(run("void f(void) {\n    g(8, 5, -1, 3, 7);\n}\n", TWO).is_empty());
        // a call of itself would keep the old signature
        assert!(run("void f(void) {\n    g(9, 5, -1, 3, 7);\n    f();\n}\n", TWO).is_empty());
    }

    #[test]
    fn fields_and_addresses_find_their_slots() {
        let asm = "glabel f\naddiu $sp, $sp, -0x30\nlui $v0, %hi(D_1)\naddiu $v0, $v0, %lo(D_1)\nsw $v0, 0x14($sp)\nlh $v1, 0x56($a0)\naddiu $a1, $sp, 0x20\njal g\nsw $v1, 0x10($sp)\njr $ra\nnop\n";
        let got = run("void f(void *arg0) {\n    g(&D_1, &sp20, M2C_FIELD(arg0, s16 *, 0x56));\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, &sp20, arg2, arg3, M2C_FIELD(arg0, s16 *, 0x56), &D_1);"), "{}", got[0]);
    }

    #[test]
    fn a_branch_likely_delay_slot_stores_no_word_for_the_way_past_it() {
        let asm = "glabel f\naddiu $t0, $zero, 7\nbeql $a0, $zero, .L1\nsw $t0, 0x14($sp)\njal g\nsw $t0, 0x10($sp)\n.L1:\njr $ra\nnop\n";
        let got = run("void f(s32 arg0) {\n    g(7);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, arg1, arg2, arg3, 7);"), "{}", got[0]);
    }

    #[test]
    fn a_register_written_before_the_call_is_not_forwarded() {
        // `$a3` is a copy of the entry `$a2`, which is then overwritten
        let asm = "glabel f\naddu $a3, $a2, $zero\naddiu $a2, $zero, -0x1\njal g\nsw $zero, 0x10($sp)\njr $ra\nnop\n";
        let got = run("void f(s32 arg0, s32 arg1, s32 arg2) {\n    g(-1, arg2, 0);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, arg1, -1, arg2, 0);"), "{}", got[0]);
    }

    #[test]
    fn spilled_and_stacked_parameters_are_told_apart() {
        // `g(x, *arg0, 0, arg1, (s16)arg2, arg4)`: `$a2` goes to the stack through its home slot, `$a3` is the fifth
        let asm = "glabel f\naddiu $sp, $sp, -0x20\nsw $a2, 0x28($sp)\naddu $a3, $a1, $zero\nlw $a1, 0x0($a0)\nlh $t6, 0x2A($sp)\nlw $t7, 0x30($sp)\naddu $a2, $zero, $zero\nsw $t6, 0x10($sp)\njal g\nsw $t7, 0x14($sp)\njr $ra\nnop\n";
        let got = run("void f(void *arg0, s32 arg1, s16 arg2, s32 arg4) {\n    g(*arg0, 0, arg1, (s32) arg2, arg4);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, *arg0, 0, arg1, (s32) arg2, arg4);"), "{}", got[0]);
    }

    #[test]
    fn a_constant_built_in_two_halves_and_an_indexed_global() {
        let asm = "glabel f\nlui $a2, (0xCACACACA >> 16)\nori $a2, $a2, (0xCACACACA & 0xFFFF)\nlui $v0, %hi(D_1)\naddu $v0, $v0, $a0\nlbu $a1, %lo(D_1)($v0)\njal g\nsw $zero, 0x10($sp)\njr $ra\nnop\n";
        let got = run("void f(s32 arg0) {\n    g(0xCACACACA, D_1[arg0], 0);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0, D_1[arg0], 0xCACACACA, arg3, 0);"), "{}", got[0]);
    }

    #[test]
    fn computed_arguments_follow_their_parameters_across_a_branch() {
        // `$a0` and `$a1` are computed from their own parameters, before a path joins
        let asm = "glabel f\naddiu $sp, $sp, -0x20\nsra $v1, $a3, 1\nsubu $a1, $a1, $v1\nsra $v0, $a2, 1\nbnez $a0, .L1\nsubu $a0, $a0, $v0\nnop\n.L1:\nlw $v0, 0x30($sp)\njal g\nsw $v0, 0x10($sp)\njr $ra\nnop\n";
        let got = run("void f(s32 arg0, s32 arg1, s32 arg2, s32 arg3, s32 arg4) {\n    g(arg1 - (arg3 >> 1), arg0 - (arg2 >> 1), arg4);\n}\n", asm);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("g(arg0 - (arg2 >> 1), arg1 - (arg3 >> 1), arg2, arg3, arg4);"), "{}", got[0]);
    }

    #[test]
    fn calls_of_one_callee_must_agree() {
        let asm = "glabel f\nsw $zero, 0x10($sp)\njal g\naddiu $a0, $zero, 1\nsw $zero, 0x10($sp)\njal g\naddiu $a0, $zero, 2\njr $ra\nnop\n";
        // the second call has none of the entry registers left
        assert!(run("void f(void) {\n    g(1, 0);\n    g(2, 0);\n}\n", asm).is_empty());
        let asm = "glabel f\nsw $zero, 0x10($sp)\njal g\nnop\njr $ra\nnop\n";
        // two calls in the draft with different counts
        assert!(run("void f(void) {\n    g(0);\n    g(0, 0);\n}\n", asm).is_empty());
        assert_eq!(run("void f(void) {\n    g(0);\n}\n", asm).len(), 1);
    }

    #[test]
    fn a_label_a_jump_table_enters_knows_nothing() {
        let asm = "glabel f\njr $v0\nnop\naddiu $a1, $zero, 5\nL1:\nsw $zero, 0x10($sp)\njal g\nnop\njr $ra\nnop\n";
        let slots = values_at(&cs(&listing(asm)), "g", 1);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0][1], Value::Unknown);
    }
}
