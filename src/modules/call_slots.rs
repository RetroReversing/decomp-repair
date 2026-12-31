//! What the target passes at each call, for every repair that takes an argument away.
//!
//! A rewrite that drops an argument the target passes scores lower (one instruction fewer to differ) and is saved as a
//! function's best although it calls its callee wrongly: a constant in `$a2` and a fifth argument's stack word went
//! that way. So an argument may go only where the target's code shows it cannot be one: on every MIPS O32 call to
//! that callee its register or stack word is either not set on some way there since the last call (a compiler sets every
//! argument on every way), or nothing sets it at all and what the source passes there is not the function's own
//! parameter of that place (no other value can be in an untouched register). Anything else, a value the code also reads
//! on the way (a temporary, or an argument used twice), keeps the argument: in matched code four such values in five
//! are arguments.
//!
//! The walk follows branches with their delay slots (a likely branch runs its slot only when taken); a jump table's
//! cases are reached from the state at its `jr`. Float arguments take `$f12`/`$f14` in the first two places.
//! A callee the listing does not call by that name, and a variadic one, keep every argument.
//!
//! The same reading holds a repair that gives a call an argument (`gains_fit`): no call may pass more than the target
//! may pass there. A value left over from an earlier call, or a register nothing sets, was never an argument.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, slice, span};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;
type Calls = BTreeMap<String, Vec<Vec<String>>>;

const ARGS: [&str; 4] = ["a0", "a1", "a2", "a3"];
const FA: [&str; 2] = ["f12", "f14"];
const FA_NAMED: [&str; 2] = ["fa0", "fa1"]; // (spimdisasm's names for the two)
const FIRST_STACK: usize = 6;
const WORDS: usize = 12; // stack words 0x10..0x3c
const SLOTS: usize = FIRST_STACK + WORDS;
const ENTRY: u8 = 1;
const CLOBBERED: u8 = 2;
const WRITTEN: u8 = 4;
const READ: u8 = 8; // (a written slot the code also reads before the call)
const INDIRECT: &str = "<indirect>";
const STORES: [&str; 16] = ["sb", "sh", "sw", "sd", "sc", "scd", "swl", "swr", "sdl", "sdr", "swc1", "sdc1", "swc2", "sdc2", "s.s", "s.d"];
const LIKELY: [&str; 12] = ["beql", "bnel", "beqzl", "bnezl", "blezl", "bgtzl", "bltzl", "bgezl", "bc1tl", "bc1fl", "bltzall", "bgezall"];

type State = [u8; SLOTS];

struct Instruction {
    op: String,
    args: Vec<String>,
}

fn register(word: &str) -> Option<&str> {
    let at = word.find('$')?;
    let rest = &word[at + 1..];
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    Some(&rest[..end])
}

fn number(t: &str) -> Option<i64> {
    let (sign, t) = t.strip_prefix('-').map_or((1, t), |t| (-1, t));
    let v = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => t.parse().ok()?,
    };
    Some(sign * v)
}

/// The instructions, and where each label stands with whether it is a jump table's.
fn parse(asm: &[char]) -> (Vec<Instruction>, BTreeMap<String, (usize, bool)>) {
    let (mut code, mut labels, mut pending): (Vec<Instruction>, BTreeMap<String, (usize, bool)>, Vec<(String, bool)>) =
        (vec![], BTreeMap::new(), vec![]);
    let text: String = asm.iter().collect();
    for line in text.lines() {
        let mut l = line.trim();
        while let Some(start) = l.find("/*") {
            match l[start..].find("*/") {
                Some(end) if start == 0 => l = l[end + 2..].trim(),
                _ => {
                    l = l[..start].trim();
                    break;
                }
            }
        }
        if l.is_empty() {
            continue;
        }
        let (op, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        if matches!(op, "glabel" | "jlabel" | "alabel" | "dlabel") {
            if let Some(name) = rest.split_whitespace().next() {
                pending.push((name.to_string(), op == "jlabel"));
            }
            continue;
        }
        if let Some(name) = l.strip_suffix(':') {
            pending.push((name.to_string(), false));
            continue;
        }
        if matches!(op, "endlabel" | "nonmatching") || op.starts_with('.') {
            continue;
        }
        for (name, table) in pending.drain(..) {
            labels.insert(name, (code.len(), table));
        }
        let args = if rest.trim().is_empty() { vec![] } else { rest.split(',').map(|a| a.trim().to_string()).collect() };
        code.push(Instruction { op: op.to_string(), args });
    }
    (code, labels)
}

/// The register an instruction writes, and the stack words (offset, bytes) it stores with the register stored.
fn effect(ins: &Instruction) -> (Option<&str>, Option<(i64, i64, &str)>) {
    let op = ins.op.as_str();
    let first = ins.args.first().and_then(|a| register(a));
    if STORES.contains(&op) {
        let stored = ins.args.last().and_then(|a| a.strip_suffix("($sp)")).and_then(number);
        let wide = if matches!(op, "sd" | "sdc1" | "s.d") { 8 } else { 4 };
        return (None, stored.map(|o| (o, wide, first.unwrap_or(""))));
    }
    if matches!(op, "mtc1" | "dmtc1" | "ctc1" | "mtc0") {
        return (ins.args.get(1).and_then(|a| register(a)), None);
    }
    let none = op.starts_with('b') && op != "break"
        || matches!(op, "j" | "jr" | "jal" | "jalr" | "nop" | "break" | "syscall" | "teq" | "tne" | "mult" | "multu" | "dmult" | "dmultu" | "mthi" | "mtlo")
        || op.starts_with("c.")
        || matches!(op, "div" | "divu" | "ddiv" | "ddivu") && (ins.args.len() == 2 || first == Some("zero"));
    (first.filter(|r| !none && *r != "zero"), None)
}

struct Walk<'a> {
    code: &'a [Instruction],
    saves: Vec<bool>,
}

impl Walk<'_> {
    fn step(&self, i: usize, mut state: State) -> State {
        let Some(ins) = self.code.get(i) else { return state };
        let (write, store) = effect(ins);
        // (every register an operand names, but the one written first, is read)
        for a in ins.args.iter().skip(write.is_some() as usize) {
            if let Some(k) = register(a).and_then(|r| ARGS.iter().position(|x| *x == r)) {
                if state[k] & WRITTEN != 0 {
                    state[k] |= READ;
                }
            }
        }
        if let Some(w) = write {
            if let Some(k) = ARGS.iter().position(|a| *a == w) {
                state[k] = WRITTEN;
            }
            if let Some(k) = FA.iter().position(|a| *a == w).or_else(|| FA_NAMED.iter().position(|a| *a == w)) {
                state[4 + k] = WRITTEN;
            }
        }
        if let Some((offset, width, _)) = store {
            if !self.saves[i] {
                for o in (offset..offset + width).step_by(4) {
                    if (0x10..0x10 + 4 * WORDS as i64).contains(&o) && o % 4 == 0 {
                        state[FIRST_STACK + (o as usize - 0x10) / 4] = WRITTEN;
                    }
                }
            }
        }
        state
    }
}

/// Each call's callee and the state of every slot when it is made.
fn calls(asm: &[char]) -> Vec<(String, State)> {
    let (code, labels) = parse(asm);
    let n = code.len();
    // a register saved before anything sets it is not an argument
    let (mut saves, mut set) = (vec![false; n], std::collections::BTreeSet::new());
    for (i, ins) in code.iter().enumerate() {
        let (write, store) = effect(ins);
        if let Some((_, _, r)) = store {
            let saved = r == "ra" || r == "fp" || r == "gp" || r.len() == 2 && r.starts_with('s') && r != "sp"
                || r.starts_with("fs")
                || r.starts_with('f') && r[1..].parse::<u32>().is_ok_and(|v| v >= 20);
            saves[i] = saved && !set.contains(r);
        }
        if let Some(w) = write {
            set.insert(w.to_string());
        }
    }
    let walk = Walk { code: &code, saves };
    let tables: Vec<usize> = labels.values().filter(|l| l.1).map(|l| l.0).collect();
    let target = |a: &str| labels.get(a).map(|l| l.0);
    let mut seen: Vec<Option<State>> = vec![None; n];
    let mut found: BTreeMap<usize, (String, State)> = BTreeMap::new();
    let mut work: Vec<usize> = vec![];
    let merge = |seen: &mut Vec<Option<State>>, work: &mut Vec<usize>, at: usize, state: State| {
        if at >= n {
            return;
        }
        let new = match seen[at] {
            Some(old) => std::array::from_fn(|k| old[k] | state[k]),
            None => state,
        };
        if seen[at] != Some(new) {
            seen[at] = Some(new);
            work.push(at);
        }
    };
    let clobbered = [CLOBBERED; SLOTS];
    merge(&mut seen, &mut work, 0, [ENTRY; SLOTS]);
    let mut rounds = 0usize;
    let mut at_jr: Option<State> = None;
    loop {
        let Some(i) = work.pop() else {
            // a jump table's case with no label of its own: nothing else leads to the code after a jump
            let missed = (2..n).find(|&i| seen[i].is_none() && code[i].op != "nop" && matches!(code[i - 2].op.as_str(), "j" | "b" | "jr"));
            let (Some(at), Some(state)) = (missed, at_jr) else { break };
            merge(&mut seen, &mut work, at, state);
            continue;
        };
        rounds += 1;
        if rounds > 100_000 {
            return vec![];
        }
        let state = seen[i].unwrap_or([0; SLOTS]);
        let ins = &code[i];
        let op = ins.op.as_str();
        let first = ins.args.first().map(String::as_str).unwrap_or("");
        match op {
            "jal" | "jalr" => {
                let callee = if op == "jal" { first.split('+').next().unwrap_or("").to_string() } else { INDIRECT.to_string() };
                found.insert(i, (callee, walk.step(i + 1, state)));
                merge(&mut seen, &mut work, i + 2, clobbered);
            }
            "j" | "b" => {
                let after = walk.step(i + 1, state);
                match target(first) {
                    Some(t) => merge(&mut seen, &mut work, t, after),
                    None => {
                        found.insert(i, (first.to_string(), after));
                    }
                }
            }
            "jr" => {
                let after = walk.step(i + 1, state);
                if first != "$ra" {
                    at_jr = Some(at_jr.map_or(after, |old| std::array::from_fn(|k| old[k] | after[k])));
                    for &t in &tables {
                        merge(&mut seen, &mut work, t, after);
                    }
                }
            }
            _ if op.starts_with('b') && op != "break" => {
                let to = ins.args.last().and_then(|a| target(a));
                if LIKELY.contains(&op) {
                    if let Some(t) = to {
                        merge(&mut seen, &mut work, t, walk.step(i + 1, state));
                    }
                    merge(&mut seen, &mut work, i + 2, state);
                } else {
                    let after = walk.step(i + 1, state);
                    if let Some(t) = to {
                        merge(&mut seen, &mut work, t, after);
                    }
                    merge(&mut seen, &mut work, i + 2, after);
                }
            }
            _ => merge(&mut seen, &mut work, i + 1, walk.step(i, state)),
        }
    }
    found.into_values().collect()
}

/// The top-level arguments of the call whose parenthesis opens at `open`, and where it closes.
fn arguments(clean: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let (mut depth, mut start, mut spans) = (0i64, open + 1, vec![]);
    for (i, &c) in clean.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    if clean[start..i].iter().any(|c| !c.is_whitespace()) || !spans.is_empty() {
                        spans.push((start, i));
                    }
                    return Some((spans, i));
                }
            }
            ',' if depth == 1 => {
                spans.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}

/// The argument in each word the call passes: an 8-byte one takes two.
fn words(clean: &[char], spans: &[(usize, usize)]) -> Vec<String> {
    let wide = re(r"^\s*\(\s*(?:f64|s64|u64|double|long\s+long)\s*\)");
    spans
        .iter()
        .flat_map(|&(a, b)| {
            let text: String = slice(clean, a, b).iter().collect();
            vec![text; 1 + wide.match_at(slice(clean, a, b), 0).is_some() as usize]
        })
        .collect()
}

const NOT_CALLS: [&str; 13] = ["if", "while", "for", "switch", "return", "sizeof", "M2C_FIELD", "M2C_ERROR", "M2C_BITWISE", "M2C_BITS_F32", "M2C_PTR_FROM_F32", "__attribute__", "do"];

/// What a call through a pointer is known by: the object and offset `M2C_FIELD` reads it from, so that a call a
/// child takes out of another's arguments is not mistaken for that one; a cast says nothing of the pointer.
fn pointer(clean: &[char], from: usize, close: usize) -> String {
    let field = re(r"M2C_FIELD\s*\($");
    if field.search(slice(clean, 0, from + 1), from.saturating_sub(12)).is_some() {
        if let Some((spans, _)) = arguments(clean, from).filter(|(s, end)| s.len() == 3 && *end == close) {
            let part = |k: usize| clean[spans[k].0..spans[k].1].iter().filter(|c| !c.is_whitespace()).collect::<String>();
            return format!("{INDIRECT}:{}:{}", part(0), part(2));
        }
    }
    INDIRECT.to_string()
}

/// The arguments each call of the function passes, word by word, by callee, in order: names, and `INDIRECT` for calls through pointers.
fn passes(text: &[char], name: &[char]) -> Option<Calls> {
    let clean = blank(text);
    let (start, end) = find(text, name)?;
    let open = start + slice(&clean, start, end).iter().position(|&c| c == '{')?;
    let mut out = Calls::new();
    for m in finditer(&re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\("), &clean, open, end) {
        let callee: String = slice(&clean, span(&m, 1).0, span(&m, 1).1).iter().collect();
        if !NOT_CALLS.contains(&callee.as_str()) {
            if let Some((spans, _)) = arguments(&clean, span(&m, 0).1 - 1) {
                out.entry(callee).or_default().push(words(&clean, &spans));
            }
        }
    }
    // `((void (*)(s32))p)(a)` and `M2C_FIELD(p, s32 (**)(s32), 4)(a)`
    let mut opened: Vec<usize> = vec![];
    for i in open..end.min(clean.len()) {
        match clean[i] {
            '(' => opened.push(i),
            ')' => {
                let Some(from) = opened.pop() else { continue };
                let next = (i + 1..clean.len()).find(|&j| !clean[j].is_whitespace());
                let Some(next) = next.filter(|&j| clean[j] == '(') else { continue };
                let inside: String = clean[from..i].iter().filter(|c| !c.is_whitespace()).collect();
                if inside.contains("(*") {
                    if let Some((spans, _)) = arguments(&clean, next) {
                        out.entry(pointer(&clean, from, i)).or_default().push(words(&clean, &spans));
                    }
                }
            }
            _ => {}
        }
    }
    Some(out)
}

/// The function's own parameter in each word (empty for a name that cannot be read), and whether any is a float.
fn parameters(text: &[char], name: &[char]) -> (Vec<String>, bool) {
    let clean = blank(text);
    let header = re(&format!(r"\b{}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*\{{", escape(name).iter().collect::<String>()));
    let Some(m) = header.search(&clean, 0) else { return (vec![String::new(); 4], true) };
    let list: String = slice(&clean, span(&m, 1).0, span(&m, 1).1).iter().collect();
    let each: Vec<&str> = list.split(',').map(str::trim).filter(|p| !p.is_empty() && *p != "void").collect();
    let spelled = |p: &str, names: &[&str]| !p.contains('*') && p.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| names.contains(&w));
    let called = |p: &str| {
        let simple = !p.contains(['(', '[']);
        let last = p.rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or("");
        if simple { last.to_string() } else { String::new() }
    };
    let names = each.iter().flat_map(|p| vec![called(p); 1 + spelled(p, &["f64", "s64", "u64", "double", "long"]) as usize]);
    (names.collect(), each.iter().any(|p| spelled(p, &["f32", "f64", "float", "double"])))
}

/// Whether `argument` may be the value the function was handed in `parameter`: its name, cast or not, or a local set to it.
fn hands_on(argument: &str, parameter: &str, source: &str) -> bool {
    if parameter.is_empty() {
        return true;
    }
    let mut bare = argument.trim();
    while bare.starts_with('(') {
        let Some(end) = bare.find(')') else { break };
        bare = bare[end + 1..].trim();
    }
    bare == parameter
        || !bare.is_empty()
            && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && re(&format!(r"\b{bare}\s*=\s*(?:\([^();]*\)\s*)?{parameter}\s*;")).search(&cs(source), 0).is_some()
}

/// The words a call to a callee may take, by the state at one of its calls: the places filled from the first on.
fn needed(state: &State, hands: [bool; 4], floats: bool, wide: bool) -> usize {
    let maybe = |k: usize| {
        let forwards = k < 4 && hands[k] || (4..6).contains(&k) && floats;
        state[k] != 0 && state[k] & CLOBBERED == 0 && (state[k] & ENTRY == 0 || forwards)
    };
    // The places filled from the first on. A register set for the call and read by nothing before it shows the ones
    // before it are passed too, whatever they look like. The first two may be floats, in `$f12` and `$f14`, when the
    // first is no integer.
    let filled = |k: usize| maybe(k) || k < 2 && !maybe(0) && maybe(4 + k);
    let mut run = 0;
    while run < 4 && (filled(run) || wide && (run == 1 || run == 3) && run + 1 < 4 && filled(run + 1)) {
        run += 1;
    }
    let proven = (0..4).filter(|&k| state[k] == WRITTEN).map(|k| k + 1).max().unwrap_or(0);
    // Two outgoing words in a row, set and unread, are a fifth and sixth argument: all four registers come before them.
    let stacked = state[FIRST_STACK] == WRITTEN && state[FIRST_STACK + 1] == WRITTEN;
    let registers = if stacked { 4 } else { run.max(proven) };
    // Stack words count from the fifth on, unbroken (a local's store looks the same): after a full set of registers, or
    // one short of it where an 8-byte argument leaves a place free.
    let mut count = registers;
    if registers == 4 || wide && registers == 3 {
        for word in 0..WORDS {
            if !maybe(FIRST_STACK + word) {
                break;
            }
            count = 5 + word;
        }
    }
    count
}

fn same_function(listed: &str, written: &str) -> bool {
    // (an overlay's copy carries a suffix in one of the two)
    listed == written || listed.strip_prefix(written).is_some_and(|r| r.starts_with('_')) || written.strip_prefix(listed).is_some_and(|r| r.starts_with('_'))
}

/// How many words each call passes, in ascending order.
fn sorted(calls: &[Vec<String>]) -> Vec<usize> {
    let mut lengths: Vec<usize> = calls.iter().map(Vec::len).collect();
    lengths.sort_unstable();
    lengths
}

thread_local! {
    // what `keeps` refuses on this thread while `refused_by` runs
    static REFUSED: std::cell::RefCell<Option<Vec<Text>>> = const { std::cell::RefCell::new(None) };
}

/// Run `work` and also give back the children `keeps` refused meanwhile, on this thread. They are never proposals: the
/// listing cannot always show that a register is no argument, so one of them may still be byte-exact, which is right by
/// definition. A caller may judge them for that alone, and must drop every one that is not exact.
pub fn refused_by<T>(work: impl FnOnce() -> T) -> (T, Vec<Text>) {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            REFUSED.with(|r| *r.borrow_mut() = None);
        }
    }
    let _clear = Clear; // (also when `work` panics: the library's workers live on)
    REFUSED.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let done = work();
    (done, REFUSED.with(|r| r.borrow_mut().take()).unwrap_or_default())
}

/// Whether `child` passes every function it calls at least what the target may pass it, wherever it passes fewer than
/// `source` did. A call `child` no longer makes is not this check's.
/// A listing with no `$` register is another processor's: not this check's.
pub fn keeps(source: &[char], child: &[char], name: &[char], asm: &[char]) -> bool {
    let kept = passes_enough(source, child, name, asm);
    if !kept {
        REFUSED.with(|r| r.borrow_mut().as_mut().map(|refused| refused.push(child.to_vec())));
    }
    kept
}

fn passes_enough(source: &[char], child: &[char], name: &[char], asm: &[char]) -> bool {
    if !asm.contains(&'$') {
        return true;
    }
    let (Some(before), Some(after)) = (passes(source, name), passes(child, name)) else { return false };
    let fewer: Vec<(&String, usize)> = before
        .iter()
        .filter_map(|(callee, was)| {
            let now = after.get(callee)?;
            // (calls a child only puts in another order pass what they passed)
            if sorted(was) == sorted(now) {
                return None;
            }
            let dropped = if was.len() == now.len() {
                was.iter().zip(now).filter(|(w, n)| n.len() < w.len()).map(|(_, n)| n.len()).min()
            } else {
                now.iter().map(Vec::len).min().filter(|n| *n < was.iter().map(Vec::len).min().unwrap_or(0))
            };
            Some((callee, dropped?))
        })
        .collect();
    if fewer.is_empty() {
        return true;
    }
    let sites = calls(asm);
    let own = parameters(source, name);
    let clean: String = blank(source).iter().collect();
    let wide = re(r"\b(?:f64|s64|u64|double)\b").search(&cs(&clean), 0).is_some();
    fewer.into_iter().all(|(callee, now)| {
        let e: String = escape(&cs(callee)).iter().collect();
        let indirect = callee.starts_with(INDIRECT);
        if !indirect && re(&format!(r"\b{e}\s*\([^;{{}}]*\.\.\.")).search(&cs(&clean), 0).is_some() {
            return false;
        }
        // (a name the listing does not call may be a pointer the source calls: then every call through a register)
        let mut theirs: Vec<&State> = sites.iter().filter(|(c, _)| same_function(c, callee)).map(|(_, s)| s).collect();
        // (a pointer's own call starts a line as a prototype does, so its declaration is asked for too)
        let pointed = re(&format!(r"\(\s*\*\s*{e}\s*\)\s*\(")).search(&cs(&clean), 0).is_some();
        if theirs.is_empty() && (indirect || pointed || !re(&format!(r"(?m)^[\w \t*]+\b{e}\s*\(")).search(&cs(&clean), 0).is_some()) {
            theirs = sites.iter().filter(|(c, _)| c == INDIRECT).map(|(_, s)| s).collect();
        }
        let hands: [bool; 4] = std::array::from_fn(|k| {
            own.0.get(k).is_some_and(|p| before[callee].iter().any(|call| call.get(k).is_some_and(|a| hands_on(a, p, &clean))))
        });
        !theirs.is_empty() && theirs.iter().all(|s| needed(s, hands, own.1, wide) <= now)
    })
}

/// The words a call may take at most: `needed`, and the two cases it undercounts, where the first arguments are floats
/// in `$f12`/`$f14` (the integer registers after them are no gap, and a double takes two words).
fn may_take(state: &State, hands: [bool; 4], floats: bool, wide: bool) -> usize {
    let mut may = needed(state, hands, floats, wide);
    let float = |k: usize| state[4 + k] != 0 && state[4 + k] & CLOBBERED == 0 && (state[4 + k] & ENTRY == 0 || floats);
    if float(0) || float(1) {
        let mut run = 0;
        while run < 4 && (state[run] != 0 && state[run] & CLOBBERED == 0 && (state[run] & ENTRY == 0 || hands[run]) || run < 2 && float(run) || wide && float(run / 2)) {
            run += 1;
        }
        may = may.max(run);
        if may == 4 {
            for word in 0..WORDS {
                let at = state[FIRST_STACK + word];
                if at == 0 || at & (CLOBBERED | ENTRY) != 0 {
                    break;
                }
                may = may.max(5 + word);
            }
        }
    }
    // A word stored at `0x10($sp)` for the call and read by nothing is a fifth argument (and so on), whatever the
    // registers before it show: they may be the caller's own, handed on.
    let stacked = (0..WORDS).take_while(|&w| state[FIRST_STACK + w] == WRITTEN).count();
    if stacked > 0 {
        may = may.max(4 + stacked);
    }
    may
}

/// Whether `child` passes no call more than the target may pass it, wherever it passes more than `source` did. A repair
/// that gives a call an argument the target never sets (a register left over from an earlier call, or one nothing sets)
/// writes another program, which can score lower and replace a right one. A callee the listing does not call keeps what
/// the child gives it, and a listing with no `$` register is another processor's: not this check's.
pub fn gains_fit(source: &[char], child: &[char], name: &[char], asm: &[char]) -> bool {
    if !asm.contains(&'$') {
        return true;
    }
    let (Some(before), Some(after)) = (passes(source, name), passes(child, name)) else { return true };
    let grown: Vec<(&String, usize)> = after
        .iter()
        .filter_map(|(callee, now)| {
            let (was, now) = (sorted(before.get(callee)?), sorted(now));
            let most = if was.len() == now.len() {
                was.iter().zip(&now).filter(|(w, n)| n > w).map(|(_, &n)| n).max()
            } else {
                now.last().copied().filter(|&n| n > was.last().copied().unwrap_or(0))
            };
            Some((callee, most?))
        })
        .collect();
    if grown.is_empty() {
        return true;
    }
    let sites = calls(asm);
    let own = parameters(child, name); // (a parameter the child adds, to hand it on, counts)
    let clean: String = blank(child).iter().collect();
    let wide = re(r"\b(?:f64|s64|u64|double)\b").search(&cs(&clean), 0).is_some();
    grown.into_iter().all(|(callee, most)| {
        let e: String = escape(&cs(callee)).iter().collect();
        let mut theirs: Vec<&State> = sites.iter().filter(|(c, _)| same_function(c, callee)).map(|(_, s)| s).collect();
        // (a pointer the source calls by name is not in the listing by it: then every call through a register)
        let pointed = re(&format!(r"\(\s*\*\s*{e}\s*\)\s*\(")).search(&cs(&clean), 0).is_some();
        if theirs.is_empty() && (callee.starts_with(INDIRECT) || pointed || re(&format!(r"(?m)^[\w \t*]+\b{e}\s*\(")).search(&cs(&clean), 0).is_none()) {
            theirs = sites.iter().filter(|(c, _)| c == INDIRECT).map(|(_, s)| s).collect();
        }
        let hands: [bool; 4] = std::array::from_fn(|k| {
            own.0.get(k).is_some_and(|p| after[callee].iter().any(|call| call.get(k).is_some_and(|a| hands_on(a, p, &clean))))
        });
        theirs.is_empty() || theirs.iter().any(|s| may_take(s, hands, own.1, wide) >= most)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(source: &str, child: &str, asm: &str) -> bool {
        keeps(&cs(source), &cs(child), &cs("f"), &cs(asm))
    }

    const THREE: &str = "s32 g(s32, s32, s32);\nvoid f(s32 arg0) {\n    g(arg0, 1, 1);\n}\n";
    const TWO: &str = "s32 g(s32, s32);\nvoid f(s32 arg0) {\n    g(arg0, 1);\n}\n";

    fn fits(source: &str, child: &str, asm: &str) -> bool {
        gains_fit(&cs(source), &cs(child), &cs("f"), &cs(asm))
    }

    #[test]
    fn an_argument_the_target_sets_may_be_added() {
        let asm = "jal h\n nop\n or $a0, $s0, $zero\n addiu $a1, $zero, 0x1\n jal g\n addiu $a2, $zero, 0x1\n";
        assert!(fits(TWO, THREE, asm));
    }

    #[test]
    fn an_argument_the_target_never_sets_is_not_added() {
        // nothing writes $a2 since the last call: what it holds is that callee's leftover
        let asm = "addiu $a2, $zero, 0x1\n jal h\n nop\n jal g\n addiu $a1, $zero, 0x1\n";
        assert!(!fits(TWO, THREE, asm));
        // and nothing writes it at all, where the source hands on no parameter of that place
        assert!(!fits(TWO, THREE, "addiu $a1, $zero, 0x1\n jal g\n nop\n"));
        // the callee by another processor's listing, or one the listing does not call, is not this check's
        assert!(fits(TWO, THREE, "bl g\n nop\n"));
        assert!(fits(TWO, THREE, "jal other\n nop\n"));
    }

    #[test]
    fn a_parameter_handed_on_in_its_own_place_may_be_added() {
        let two = "void f(s32 arg0, s32 arg1) {\n    g(arg0);\n}\n";
        let asm = "jal g\n move $s0, $zero\n";
        assert!(fits(two, "void f(s32 arg0, s32 arg1) {\n    g(arg0, arg1);\n}\n", asm));
        // the parameter may be one the child adds
        assert!(fits("void f(s32 arg0) {\n    g(arg0);\n}\n", "void f(s32 arg0, s32 arg1) {\n    g(arg0, arg1);\n}\n", asm));
        // in another place it is not there
        assert!(!fits(two, "void f(s32 arg0, s32 arg1) {\n    g(arg1, arg0);\n}\n", "jal h\n move $s0, $zero\n jal g\n nop\n"));
    }

    #[test]
    fn a_stack_word_set_for_the_call_shows_the_places_before_it() {
        let child = "void f(s32 arg0, s32 arg1) {\n    g(arg0, arg1, 2, D, 0);\n}\n";
        assert!(fits("void f(s32 arg0, s32 arg1) {\n    g(arg1, 2, 0);\n}\n", child, "addiu $a2, $zero, 2\n jal g\n sw $zero, 0x10($sp)\n"));
    }

    #[test]
    fn integers_after_floats_and_doubles_may_be_added() {
        let one = "void f(f32 arg0) {\n    g(arg0);\n}\n";
        assert!(fits(one, "void f(f32 arg0) {\n    g(arg0, D);\n}\n", "lwc1 $fa1, 0x0($a1)\n jal g\n nop\n"));
        let asm = "cvt.d.s $fa1, $ft1\n jal g\n cvt.d.s $fa0, $ft0\n";
        assert!(fits("void f(void) {\n    g((f64) a);\n}\n", "void f(void) {\n    g((f64) a, (f64) b);\n}\n", asm));
    }

    #[test]
    fn a_constant_the_target_sets_stays() {
        assert!(!kept(THREE, TWO, "jal h\n nop\n or $a0, $s0, $zero\n addiu $a1, $zero, 0x1\n jal g\n addiu $a2, $zero, 0x1\n"));
    }

    #[test]
    fn a_register_left_over_from_an_earlier_call_goes() {
        assert!(kept(THREE, TWO, "addiu $a2, $zero, 0x1\n jal h\n nop\n jal g\n addiu $a1, $zero, 0x1\n"));
    }

    #[test]
    fn a_register_nothing_sets_goes_unless_a_parameter_is_handed_on() {
        let asm = "addiu $a1, $zero, 0x1\n jal g\n nop\n";
        assert!(kept(THREE, TWO, asm));
        let three = "void f(s32 arg0, s32 arg1, s32 arg2) {\n    g(arg0, 1, arg2);\n}\n";
        let two = "void f(s32 arg0, s32 arg1, s32 arg2) {\n    g(arg0, 1);\n}\n";
        assert!(!kept(three, two, asm));
        assert!(!kept(&three.replace("1, arg2", "1, (s32) arg2"), two, asm));
        let copied = "void f(s32 arg0, s32 arg1, s32 arg2) {\n    s32 t;\n    t = arg2;\n    g(arg0, 1, t);\n}\n";
        assert!(!kept(copied, two, asm));
        // an untouched register holds the parameter or nothing: any other value there was never passed
        assert!(kept(&three.replace("1, arg2", "1, arg1"), two, asm));
    }

    #[test]
    fn a_temporary_keeps_the_argument() {
        assert!(!kept(THREE, TWO, "addiu $a1, $zero, 0x1\n lui $a2, 0x8000\n jal g\n lw $a0, 0x4($a2)\n"));
    }

    #[test]
    fn a_fifth_argument_s_stack_word_stays() {
        let five = "void f(void) {\n    g(1, 2, 3, 4, &D);\n}\n";
        let four = "void f(void) {\n    g(1, 2, 3, 4);\n}\n";
        let registers = "addiu $a0, $zero, 1\n addiu $a1, $zero, 2\n addiu $a2, $zero, 3\n addiu $a3, $zero, 4\n";
        assert!(!kept(five, four, &format!("{registers} jal g\n sw $v0, 0x10($sp)\n")));
        // the word is a saved register, not an argument
        assert!(kept(five, four, &format!("sw $s0, 0x10($sp)\n {registers} jal g\n nop\n")));
    }

    #[test]
    fn set_before_a_branch_for_calls_in_both_arms() {
        let source = "void f(s32 arg0) {\n    if (arg0) {\n        g(1, 2);\n    } else {\n        g(1, 2);\n    }\n}\n";
        let child = source.replacen("g(1, 2)", "g(1)", 2);
        let asm = "addiu $a1, $zero, 2\n beqz $a0, .L1\n addiu $a0, $zero, 1\n jal g\n nop\n b .L2\n nop\n.L1:\n jal g\n nop\n.L2:\n jr $ra\n nop\n";
        assert!(!kept(source, &child, asm));
    }

    #[test]
    fn a_likely_branch_runs_its_slot_only_when_taken() {
        // the slot sets $a1 on the taken way alone, and the call is on the other: left over from nothing there
        let asm = "jal h\n nop\n bnel $v0, $zero, .L1\n addiu $a1, $zero, 2\n jal g\n addiu $a0, $zero, 1\n.L1:\n jr $ra\n nop\n";
        assert!(kept("void f(void) {\n    g(1, 2);\n}\n", "void f(void) {\n    g(1);\n}\n", asm));
        let plain = asm.replace("bnel", "bne");
        assert!(!kept("void f(void) {\n    g(1, 2);\n}\n", "void f(void) {\n    g(1);\n}\n", &plain));
    }

    #[test]
    fn floats_in_the_float_registers_stay() {
        let source = "void f(void) {\n    g(1.0f, 2.0f);\n}\n";
        let child = "void f(void) {\n    g(1.0f);\n}\n";
        assert!(!kept(source, child, "jal h\n nop\n mtc1 $zero, $f12\n mtc1 $zero, $f14\n jal g\n nop\n"));
    }

    #[test]
    fn float_registers_by_their_names_keep_the_stack_words_after_them() {
        let source = "void f(void *p) {\n    g(a, b, c, &x, &y);\n}\n";
        let child = "void f(void *p) {\n    g(a, b, c);\n}\n";
        let asm = "jal h\n nop\n lwc1 $fa0, 0x0($s2)\n lwc1 $fa1, 0x4($s2)\n lw $a2, 0x8($s2)\n addiu $a3, $sp, 0x20\n jal g\n sw $v0, 0x10($sp)\n";
        assert!(!kept(source, child, asm));
    }

    #[test]
    fn a_call_taken_out_of_a_pointer_call_s_arguments_does_not_hide_the_one_dropped() {
        let source = "void f(void *p) {\n    M2C_FIELD(p, void (**)(s32, s32), 4)(1, M2C_FIELD(p, s32 (**)(s32), 8)(2));\n}\n";
        let child = "void f(void *p) {\n    M2C_FIELD(p, void (**)(s32), 4)(1);\n}\n";
        let asm = "lw $v0, 0x8($a0)\n jalr $v0\n addiu $a0, $zero, 2\n lw $v0, 0x4($s0)\n or $a1, $v0, $zero\n jalr $v0\n addiu $a0, $zero, 1\n";
        assert!(!kept(source, child, asm));
    }

    #[test]
    fn a_register_set_for_the_call_keeps_the_places_before_it() {
        // $a0 is the caller's own, which the source spells wrongly; $a1 and $a2 are set
        let source = "void f(s32 arg0) {\n    g(t, u);\n}\n";
        let child = "void f(s32 arg0) {\n    g(t);\n}\n";
        assert!(!kept(source, child, "addu $a1, $s0, $zero\n jal g\n addu $a2, $s1, $zero\n"));
    }

    #[test]
    fn a_temporary_above_a_gap_shows_nothing_of_the_places_before_it() {
        let source = "void f(void) {\n    g(&D);\n}\n";
        let asm = "jal h\n nop\n lui $a2, %hi(E)\n lw $v0, %lo(E)($a2)\n jal g\n nop\n";
        assert!(kept(source, &source.replace("g(&D)", "g()"), asm));
    }

    #[test]
    fn a_jump_table_s_cases_without_labels_are_walked() {
        let asm = "jr $v0\n nop\n lui $a1, %hi(D)\n lw $a1, %lo(D)($a1)\n j .L1\n nop\n nop\n.L1:\n jal g\n addiu $a0, $zero, 1\n jr $ra\n nop\n";
        assert!(!kept("void f(void) {\n    g(1, D);\n}\n", "void f(void) {\n    g(1);\n}\n", asm));
    }

    #[test]
    fn two_stack_words_show_that_four_registers_come_before_them() {
        let source = "void f(void) {\n    g(x, y, z, w, a, b);\n}\n";
        let asm = "swc1 $fa0, 0x10($sp)\n jal g\n sw $v0, 0x14($sp)\n";
        assert!(!kept(source, &source.replace("x, y, z, w, a, b", "x"), asm));
    }

    #[test]
    fn a_callee_the_listing_does_not_name_and_a_variadic_one_keep_everything() {
        assert!(!kept(THREE, TWO, "jal other\n addiu $a0, $zero, 1\n"));
        assert!(kept(THREE, TWO, "bl other\n nop\n")); // (another processor's listing)
        let source = "s32 g(s32, ...);\nvoid f(void) {\n    g(1, 2);\n}\n";
        assert!(!kept(source, &source.replace("g(1, 2)", "g(1)"), "jal g\n addiu $a0, $zero, 1\n"));
    }

    #[test]
    fn a_pointer_called_by_its_name_is_read_off_the_calls_through_a_register() {
        let source = "extern s32 (*D_hook)(s32);\nvoid f(void) {\n    D_hook((s32) D_hook);\n}\n";
        let child = "extern void (*D_hook)(void);\nvoid f(void) {\n    D_hook();\n}\n";
        assert!(kept(source, child, "lw $v0, %lo(D_hook)($v0)\n jalr $v0\n nop\n"));
        assert!(!kept(source, child, "lw $v0, %lo(D_hook)($v0)\n jalr $v0\n addiu $a0, $zero, 1\n"));
    }

    #[test]
    fn calls_put_in_another_order_drop_nothing() {
        let source = "void f(s32 a) {\n    if (a) {\n        g(0, 0);\n    }\n    g();\n}\n";
        let child = "void f(s32 a) {\n    if (!a) {\n        g();\n    } else {\n        g(0, 0);\n    }\n}\n";
        assert!(kept(source, child, "addiu $a1, $zero, 0\n jal g\n addiu $a0, $zero, 0\n"));
    }

    #[test]
    fn a_call_through_a_pointer() {
        let source = "void f(void *arg0) {\n    M2C_FIELD(arg0, void (**)(s32, s32), 4)(1, 2);\n}\n";
        let child = "void f(void *arg0) {\n    M2C_FIELD(arg0, void (**)(s32), 4)(1);\n}\n";
        assert!(!kept(source, child, "lw $t9, 0x4($a0)\n addiu $a1, $zero, 2\n jalr $t9\n addiu $a0, $zero, 1\n"));
        assert!(kept(source, child, "lw $t9, 0x4($a0)\n jalr $t9\n addiu $a0, $zero, 1\n"));
    }
}
