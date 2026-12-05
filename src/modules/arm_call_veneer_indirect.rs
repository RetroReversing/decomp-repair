//! Rust-only repair: a call the target makes through libgcc's `_call_via_rN` thunk, written as a call through the pointer.
//!
//! agbcc and old_agbcc compile `callback(self)` for a Thumb function as `bl _call_via_rN`, where the thunk is one
//! `bx rN`. A disassembler that names a branch target after its address writes `bl sub_08020D3C`, so the decompiler
//! drafts a direct call to a function of that name and the pointer is only tested, stored or passed along.
//!
//! The pointer is never guessed: it is the value the target holds in rN at that call. The register is followed back
//! through the target to what put it there (a word load, a word store of the same register, a literal, a parameter),
//! and a C expression is only called through when its offset, address or parameter is that value. For a callee the
//! assembly spells `_call_via_rN`, N is the name's. For a `sub_X` callee the target has to show a thunk: right before
//! the call (argument setup below rN aside) either rN is compared with zero and branched on, or a code address in rN
//! is stored as a word. The compared value is a parameter or a word read (read for the test, in r4 and up), not a
//! high register copied down to compare it. A byte or halfword is never a pointer, a name without that evidence is an
//! ordinary call, and so is a callee whose matched C is known. An ordinary `if (a->x) f(a);` looks the same as a
//! thunk call in the target, so such a child is a hypothesis the judge decides.
//!
//! The arguments are what the draft passed below rN (the pointer taken out when the draft passes it as argument N), or,
//! for a call with none, the parameters that are still in r0.. at the call, offered before the call without arguments.
//!
//! A GBA game (old_agbcc, `-mthumb-interwork -O2`): functions of 8 to 26 instructions, saved at 10 to 285, are exact
//! with `if (self->cb != 0) { sub_08020D3C(self); }` written as `((void (*)()) (self->cb))(self);`.
//!
//! The call may sit inside `do { } while (0)` fences, its result may be assigned (`r = sub_X(p);`), and the tested
//! pointer may be the last test of an `a && b`. A thunk through r0 is accepted only for a word just read from a
//! global and compared with zero. In the same game, after `fixed_address_indexed_array` a 55-instruction dispatch
//! loop saved at 425 (two guarded callbacks, one stored result, one `&&`) is exact.
//!
//! One child writes every such call through its best pointer with the arguments above; then without the added
//! arguments, through the next pointer that holds the same value, and each call on its own.
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_call_veneer_indirect",
    families: &["arm_call_veneer_indirect"],
    needs: &["source", "name", "asm", "callees"],
    order: 21,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_call_veneer_indirect";
const LIMIT: usize = 12;
/// Assignments before a call that are read as pointers.
const STORED: usize = 4;
/// Pointers offered per call.
const CHOICES: usize = 3;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

struct Insn {
    op: String,
    args: Vec<String>,
    /// the literal a pool load puts in its register
    literal: Option<String>,
    /// a label precedes it: control may arrive from elsewhere
    joined: bool,
}

/// What a register holds.
#[derive(Clone, PartialEq, Debug)]
enum Origin {
    Param(usize),
    /// a word read at base + offset
    Load(Box<Origin>, i64),
    Literal(String),
    /// a byte or halfword: never a pointer
    Narrow,
    Unknown,
}

fn register(word: &str) -> Option<usize> {
    let word = word.trim_matches(|c| matches!(c, '[' | ']' | '{' | '}' | '!'));
    match word {
        "sb" => Some(9),
        "sl" => Some(10),
        "fp" => Some(11),
        "ip" => Some(12),
        "sp" => Some(13),
        "lr" => Some(14),
        "pc" => Some(15),
        _ => word.strip_prefix('r')?.parse().ok().filter(|&n| n < 16),
    }
}

fn number(word: &str) -> Option<i64> {
    let word = word.trim().trim_start_matches('#').trim_end_matches([']', 'u', 'U', 'l', 'L']);
    let (sign, word) = word.strip_prefix('-').map_or((1, word), |w| (-1, w));
    let value = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => word.parse().ok()?,
    };
    Some(sign * value)
}

fn parse(asm: &[char]) -> Vec<Insn> {
    let text = s(asm);
    let mut pool: Vec<(String, String)> = vec![];
    for line in text.lines() {
        if let Some((label, value)) = line.split_once(": .4byte") {
            pool.push((label.trim().to_string(), value.split('@').next().unwrap_or("").trim().to_string()));
        }
    }
    let mut out: Vec<Insn> = vec![];
    let mut joined = false;
    for line in text.lines() {
        let (code, comment) = line.split_once('@').unwrap_or((line, ""));
        let mut words: Vec<String> = code.replace(',', " ").split_whitespace().map(str::to_string).collect();
        if words.first().is_some_and(|w| w.ends_with(':')) {
            words.remove(0);
            // the function's own label, before any instruction, is not a join; a pool word is not code
            joined |= !out.is_empty() && !words.first().is_some_and(|w| w.starts_with('.'));
        }
        if words.is_empty() || words[0].starts_with('.') || words[0].contains("func_start") {
            continue;
        }
        let op = words.remove(0);
        let mut literal = None;
        if op == "ldr" && words.len() == 2 && !words[1].starts_with('[') {
            let value = comment.trim().strip_prefix('=').or_else(|| words[1].strip_prefix('='));
            literal = value
                .map(|v| v.trim().to_string())
                .or_else(|| pool.iter().find(|(l, _)| *l == words[1]).map(|(_, v)| v.clone()));
        }
        out.push(Insn { op, args: words, literal, joined });
        joined = false;
    }
    out
}

fn is_branch(op: &str) -> bool {
    matches!(
        op,
        "b" | "bx" | "beq" | "bne" | "bcs" | "bcc" | "bhs" | "blo" | "bmi" | "bpl" | "bvs" | "bvc" | "bhi" | "bls" | "bge" | "blt" | "bgt" | "ble" | "bal"
    )
}

fn writes(i: &Insn, r: usize) -> bool {
    let op = i.op.as_str();
    if op == "bl" || op == "blx" {
        return r < 4 || r == 12 || r == 14;
    }
    if op.starts_with("str") || matches!(op, "cmp" | "cmn" | "tst" | "nop" | "push") || is_branch(op) {
        return false;
    }
    if op.starts_with("pop") || op.starts_with("ldm") {
        return i.args.iter().any(|a| register(a) == Some(r));
    }
    i.args.first().and_then(|a| register(a)) == Some(r)
}

/// `[rB, #off]`: the base register and the offset.
fn address(args: &[String]) -> Option<(usize, i64)> {
    let base = register(args.get(1)?)?;
    match args.get(2) {
        None => Some((base, 0)),
        Some(off) => Some((base, number(off)?)),
    }
}

/// What the instruction at `k`, which writes `r`, puts there.
fn result(insns: &[Insn], k: usize, r: usize, depth: usize) -> Origin {
    let i = &insns[k];
    match i.op.as_str() {
        "ldr" => match (&i.literal, address(&i.args)) {
            (Some(v), _) => Origin::Literal(v.clone()),
            (None, Some((base, off))) if base < 13 => Origin::Load(Box::new(origin(insns, k, base, depth + 1)), off),
            _ => Origin::Unknown,
        },
        "ldrb" | "ldrh" | "ldsb" | "ldsh" | "ldrsb" | "ldrsh" => Origin::Narrow,
        "mov" | "movs" | "add" | "adds" => {
            let copied = i.args.get(1).and_then(|a| register(a));
            let zero = i.args.get(2).is_none_or(|a| number(a) == Some(0));
            match copied {
                Some(from) if zero && from != r && from < 13 => origin(insns, k, from, depth + 1),
                _ => Origin::Unknown,
            }
        }
        _ => Origin::Unknown,
    }
}

/// What register `r` holds just before instruction `at`.
fn origin(insns: &[Insn], at: usize, r: usize, depth: usize) -> Origin {
    if depth > 8 {
        return Origin::Unknown;
    }
    let mut k = at;
    while k > 0 && !insns.get(k).is_some_and(|i| i.joined) {
        k -= 1;
        if writes(&insns[k], r) {
            return if insns[k].op.starts_with('b') && !insns[k].op.starts_with("bic") { Origin::Unknown } else { result(insns, k, r, depth) };
        }
    }
    // the start, or a join: still the entry value if nothing before wrote it, and a saved register written once keeps it
    let writers: Vec<usize> = (0..at).filter(|&j| writes(&insns[j], r)).collect();
    match writers[..] {
        [] if r < 4 => Origin::Param(r),
        [one] if (4..12).contains(&r) => result(insns, one, r, depth),
        _ => Origin::Unknown,
    }
}

/// The words rN was stored to since it was last written: (base, offset), nearest first.
fn stores(insns: &[Insn], at: usize, r: usize) -> Vec<(Origin, i64)> {
    let mut out = vec![];
    let mut k = at;
    while k > 0 && !insns.get(k).is_some_and(|i| i.joined) {
        k -= 1;
        let i = &insns[k];
        if writes(i, r) {
            break;
        }
        if i.op == "str" && i.args.first().and_then(|a| register(a)) == Some(r) {
            if let Some((base, off)) = address(&i.args) {
                if base < 13 {
                    out.push((origin(insns, k, base, 0), off));
                }
            }
        }
    }
    out
}

fn code_address(value: &str) -> bool {
    if ["sub_", "func_", "_08"].iter().any(|p| value.starts_with(p)) {
        return true;
    }
    number(value).is_some_and(|n| n & 1 == 1 && (0x0200_0000..0x0A00_0000).contains(&n))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Evidence {
    Guard,
    Stored,
}

/// The register a `bl` at `at` to an unnamed callee shows to be its pointer, and how.
fn thunk_evidence(insns: &[Insn], at: usize) -> Option<(usize, Evidence)> {
    let mut written: Vec<usize> = vec![];
    let mut k = at;
    while k > 0 && !insns[k].joined {
        k -= 1;
        let i = &insns[k];
        let op = i.op.as_str();
        if op == "str" {
            let r = register(i.args.first()?)?;
            let code = matches!(origin(insns, k, r, 0), Origin::Literal(v) if code_address(&v));
            return (code && r > 0 && written.iter().all(|&w| w < r)).then_some((r, Evidence::Stored));
        }
        if matches!(op, "beq" | "bne") {
            let test = &insns[k.checked_sub(1)?];
            if test.op != "cmp" || test.args.len() != 2 || number(&test.args[1]) != Some(0) {
                return None;
            }
            let r = register(&test.args[0])?;
            // a parameter or a word read; a high register copied down only to be compared is not the call's
            let pointer = matches!(origin(insns, k - 1, r, 0), Origin::Param(_) | Origin::Load(..) | Origin::Literal(_));
            let defined = (0..k - 1).rev().take_while(|&j| !insns[j + 1].joined).find(|&j| writes(&insns[j], r));
            let from_high = defined.is_some_and(|j| insns[j].op.starts_with("mov") && insns[j].args.get(1).and_then(|a| register(a)).is_some_and(|m| m >= 8));
            // a saved register carries a thunk's pointer when it was read for the test; a long-lived one is a variable
            let fresh = r < 4 || (k >= 2 && insns[k - 2].op == "ldr" && writes(&insns[k - 2], r));
            // r0 carries a thunk's pointer only when it is a word read from a global with nothing set up after the
            // test: a tested parameter or object is far more often the argument of an ordinary call
            let global = matches!(origin(insns, k - 1, r, 0), Origin::Load(base, _) if matches!(*base, Origin::Literal(_)));
            let carries = r > 0 && written.iter().all(|&w| w < r) || r == 0 && global && written.is_empty();
            return (pointer && !from_high && fresh && carries).then_some((r, Evidence::Guard));
        }
        if op.starts_with("str") || op == "bl" || is_branch(op) {
            return None;
        }
        written.extend((0..16).filter(|&r| writes(i, r)));
    }
    None
}

/// One call in the target to a thunk: what its register holds.
#[derive(Clone, Debug)]
struct Call {
    at: usize,
    register: usize,
    value: Origin,
    stored: Vec<(Origin, i64)>,
    evidence: Option<Evidence>,
}

fn named_register(callee: &str) -> Option<usize> {
    let rest = callee.strip_prefix("_call_via_")?;
    register(rest.split('_').next()?).filter(|&r| r < 13)
}

/// Whether the callees' matched C defines `name`: a function with a body is no thunk.
fn defined(callees: &str, name: &str) -> bool {
    re(&format!(r"\b{}\s*\([^(){{}};]*\)\s*\{{", escape(&cs(name)).iter().collect::<String>())).search(&cs(callees), 0).is_some()
}

/// The thunks the target calls: name -> its calls, in order.
fn thunk_calls(insns: &[Insn], callees: &str) -> Vec<(String, Vec<Call>)> {
    let mut names: Vec<String> = vec![];
    for i in insns {
        if i.op == "bl" && i.args.len() == 1 && !names.contains(&i.args[0]) {
            names.push(i.args[0].clone());
        }
    }
    let mut out = vec![];
    for name in names {
        let sites: Vec<usize> = (0..insns.len()).filter(|&k| insns[k].op == "bl" && insns[k].args == [name.clone()]).collect();
        let shown: Vec<Option<(usize, Evidence)>> = sites.iter().map(|&k| thunk_evidence(insns, k)).collect();
        let r = match named_register(&name) {
            Some(r) => r,
            None if defined(callees, &name) => continue,
            None => {
                // one thunk has one register: calls that disagree are ordinary calls
                let mut found: Vec<usize> = shown.iter().flatten().map(|(r, _)| *r).collect();
                found.dedup();
                match found[..] {
                    [r] => r,
                    _ => continue,
                }
            }
        };
        let calls = sites
            .iter()
            .zip(&shown)
            .map(|(&at, e)| Call {
                at,
                register: r,
                value: origin(insns, at, r, 0),
                stored: stores(insns, at, r),
                evidence: e.filter(|(found, _)| *found == r).map(|(_, e)| e),
            })
            .filter(|c| c.value != Origin::Narrow)
            .collect::<Vec<_>>();
        if !calls.is_empty() {
            out.push((name, calls));
        }
    }
    out
}

/// What a C expression reads.
#[derive(Debug, PartialEq)]
enum Read {
    Parameter(usize),
    /// a word at an offset from a base expression
    Offset(String, i64),
    Address(i64),
    Symbol,
    /// a call's result: not a value a register held before the call
    Result,
    Unknown,
}

fn unwrapped(mut e: &str) -> &str {
    loop {
        e = e.trim();
        let Some(inner) = e.strip_prefix('(').and_then(|x| x.strip_suffix(')')) else { return e };
        let mut depth = 0i64;
        for c in inner.chars() {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            if depth < 0 {
                return e;
            }
        }
        e = inner;
    }
}

/// The top-level comma-separated pieces of an argument list.
fn arguments(t: &[char]) -> Vec<String> {
    split_args(t).iter().map(|&(a, b)| s(&t[a..b]).trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// `e` without the casts in front of it.
fn uncast(mut e: &str) -> &str {
    let cast = re(r"^\(\s*(?:const\s+|volatile\s+|struct\s+|unsigned\s+|signed\s+)*[A-Za-z_]\w*[\s*]*\)\s*(?=[A-Za-z_(0-9*&])");
    loop {
        e = unwrapped(e);
        let t = cs(e);
        match cast.search(&t, 0) {
            Some(m) => e = &e[t[..m[1].unwrap_or(0)].iter().map(|c| c.len_utf8()).sum::<usize>()..],
            None => return e,
        }
    }
}

fn read(expression: &str, names: &[String]) -> Read {
    let e = uncast(expression);
    if let Some(i) = names.iter().position(|n| n == e) {
        return Read::Parameter(i);
    }
    let t = cs(e);
    let calls = re(r"(?<![\w.>])(?!M2C_FIELD\b|sizeof\b)[A-Za-z_]\w*\s*\(|\)\s*\)\s*\(");
    if calls.search(&t, 0).is_some() {
        return Read::Result;
    }
    if let Some(inner) = e.strip_prefix("M2C_FIELD(").and_then(|x| x.strip_suffix(')')) {
        let parts = arguments(&cs(inner));
        if let [base, _, off] = &parts[..] {
            return number(off).map_or(Read::Unknown, |k| Read::Offset(base.clone(), k));
        }
        return Read::Unknown;
    }
    let member = re(r"(?s)^(?P<base>.*?)(?:->|\.)\s*(?:m|unk_?)(?P<off>[0-9A-F]+)$");
    if let Some(m) = member.search(&t, 0) {
        if let Ok(k) = i64::from_str_radix(&s(group(&t, &m, 2)), 16) {
            return Read::Offset(s(group(&t, &m, 1)), k);
        }
    }
    if let Some(rest) = e.strip_prefix('*') {
        let inner = uncast(rest);
        if let Some(k) = number(inner) {
            return Read::Address(k);
        }
        let bytes = cs(inner);
        let sum = re(r"^\(\s*(?:u8|s8|char|unsigned\s+char)\s*\*\s*\)\s*(?P<base>[A-Za-z_]\w*)\s*\+\s*(?P<off>0[xX][0-9A-Fa-f]+|\d+)$");
        if let Some(m) = sum.search(&bytes, 0) {
            if let Some(k) = number(&s(group(&bytes, &m, 2))) {
                return Read::Offset(s(group(&bytes, &m, 1)), k);
            }
        }
        // only a parameter's place is known: a local may point anywhere into the object
        if names.iter().any(|n| n == inner) {
            return Read::Offset(inner.to_string(), 0);
        }
        return Read::Unknown;
    }
    if e.starts_with('&') || number(e).is_some() {
        return Read::Symbol;
    }
    Read::Unknown
}

/// The value last assigned to the local `name` before `end`.
fn assigned(t: &[char], top: usize, end: usize, name: &str) -> Option<String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let set = re(&format!(r"(?<![\w.>*]){name}\s*=(?!=)\s*(?P<v>[^;{{}}]+);"));
    let hit = set.find_all(&t[top..end]).pop()?;
    Some(s(group(&t[top..end], &hit, 1)).trim().to_string())
}

/// Whether calling through `expression` calls what the register held. `primary`: it is the expression the evidence
/// itself points at (the tested condition, the stored field, argument N), accepted when its place can't be read.
fn holds(expression: &str, call: &Call, names: &[String], t: &[char], top: usize, site: usize, primary: bool) -> bool {
    let mut what = read(expression, names);
    if what == Read::Unknown {
        if let Some(value) = assigned(t, top, site, uncast(expression)) {
            what = read(&value, names);
        }
    }
    let places: Vec<(&Origin, i64)> = match &call.value {
        Origin::Load(base, off) => std::iter::once((base.as_ref(), *off)).chain(call.stored.iter().map(|(b, o)| (b, *o))).collect(),
        _ => call.stored.iter().map(|(b, o)| (b, *o)).collect(),
    };
    match what {
        Read::Parameter(i) => call.value == Origin::Param(i),
        Read::Offset(base, k) => {
            let own = names.iter().position(|n| n == uncast(&base));
            places.iter().any(|(b, off)| {
                *off == k
                    && match (own, b) {
                        (Some(i), Origin::Param(j)) => i == *j,
                        _ => true,
                    }
            })
        }
        Read::Address(a) => places.iter().any(|(b, off)| matches!(b, Origin::Literal(v) if number(v).is_some_and(|n| n + off == a))),
        Read::Symbol => matches!(call.value, Origin::Literal(_)),
        Read::Result => false,
        Read::Unknown => primary && !matches!(call.value, Origin::Param(_)),
    }
}

/// The parameters' names, read from the definition's list; stops at one that can't be named.
fn parameters(t: &[char], opening: usize) -> Vec<String> {
    let Some(close) = (0..opening).rev().find(|&i| t[i] == ')') else { return vec![] };
    let Some(open) = opener(t, close, 0, ('(', ')')) else { return vec![] };
    let mut names = vec![];
    for piece in arguments(&t[open + 1..close]) {
        // a function pointer is named inside `(*name)`
        let word = match piece.split_once("(*") {
            Some((_, rest)) => rest.split(')').next().unwrap_or("").trim(),
            None => piece.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or(""),
        };
        if word.is_empty() || word == "void" {
            break;
        }
        names.push(word.to_string());
    }
    names
}

/// The index of the bracket that opens the one closed at `close`.
fn opener(t: &[char], close: usize, from: usize, pair: (char, char)) -> Option<usize> {
    let mut depth = 0i64;
    for i in (from..=close).rev() {
        if t[i] == pair.1 {
            depth += 1;
        } else if t[i] == pair.0 {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn back_space(t: &[char], mut at: usize) -> usize {
    while at > 0 && t[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// `at` moved back over the `do {` openers of fences before it, which hold no code.
fn before_fences(t: &[char], top: usize, mut at: usize) -> usize {
    loop {
        at = back_space(t, at);
        if at <= top || t[at - 1] != '{' {
            return at;
        }
        let keyword = back_space(t, at - 1);
        if keyword < top + 2 || s(&t[keyword - 2..keyword]) != "do" {
            return at;
        }
        at = keyword - 2;
    }
}

/// Where the statement that holds `call` starts: before `x = ` and a cast of the result.
fn statement_head(t: &[char], top: usize, call: usize) -> usize {
    let assigned = re(r"(?<![\w.>*])[A-Za-z_]\w*\s*=\s*(?:\(\s*\w+[\s*]*\)\s*)?$");
    assigned.search(&t[top..call], 0).map_or(call, |m| top + m[0].unwrap_or(0))
}

/// The last test of `a && b && c`: the one the target branches on right before the call. `None` with a `||`.
fn last_test(condition: &str) -> Option<&str> {
    let (mut depth, mut from) = (0i64, 0);
    let bytes = condition.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'|' if depth == 0 && bytes.get(i + 1) == Some(&b'|') => return None,
            b'&' if depth == 0 && bytes.get(i + 1) == Some(&b'&') => from = i + 2,
            _ => {}
        }
    }
    Some(if from == 0 { condition.trim() } else { unwrapped(&condition[from..]) })
}

/// The condition's pointer when `call` is the first statement of an `if` (braced or not), its result stored or not.
fn guard_pointer(t: &[char], top: usize, call: usize) -> Option<String> {
    let mut at = before_fences(t, top, statement_head(t, top, call));
    if at > top && t[at - 1] == '{' {
        at = back_space(t, at - 1);
    }
    if at <= top || t[at - 1] != ')' {
        return None;
    }
    let open = opener(t, at - 1, top, ('(', ')'))?;
    let keyword = back_space(t, open);
    if keyword < top + 2 || s(&t[keyword - 2..keyword]) != "if" {
        return None;
    }
    let whole = s(&t[open + 1..at - 1]);
    let condition = last_test(&whole)?;
    let mut value = condition;
    for tail in ["!=", "=="] {
        if let Some((left, right)) = condition.rsplit_once(tail) {
            let right = right.trim();
            if tail == "!=" && matches!(right, "0" | "NULL" | "0U") {
                value = left.trim();
            } else {
                return None;
            }
        }
    }
    (!value.is_empty() && !value.starts_with('!')).then(|| value.to_string())
}

/// `end` moved back over fences: `do {` openers and `} while (0);` closers.
fn through_fences(t: &[char], top: usize, mut end: usize) -> usize {
    let closer = re(r"\}\s*while\s*\(\s*0\s*\)\s*;$");
    loop {
        end = before_fences(t, top, end);
        match closer.search(&t[top..end], 0) {
            Some(m) => end = top + m[0].unwrap_or(0),
            None => return end,
        }
    }
}

/// What the statements just before `call` (in its block) assigned, nearest first.
fn stored_pointers(t: &[char], top: usize, call: usize) -> Vec<String> {
    let plain = re(r"(?s)^\s*(?P<left>[^=;{}]*?[^=!<>+\-*/%&|^\s])\s*=(?!=)\s*[^;{}]+$");
    let mut out = vec![];
    let mut end = through_fences(t, top, statement_head(t, top, call));
    while out.len() < STORED && end > top && t[end - 1] == ';' {
        let mut start = end - 1;
        let mut depth = 0i64;
        while start > top {
            match t[start - 1] {
                ')' => depth += 1,
                '(' => depth -= 1,
                ';' | '{' | '}' if depth == 0 => break,
                _ => {}
            }
            start -= 1;
        }
        let statement = &t[start..end - 1];
        let Some(found) = plain.search(statement, 0) else { break };
        let left = s(group(statement, &found, 1)).trim().to_string();
        // A declaration with an initialiser names a type and a variable; the variable is its last word.
        let simple = left.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ' ' || c == '*');
        let left = if simple && !left.starts_with('*') {
            left.rsplit([' ', '*']).next().unwrap_or("").to_string()
        } else {
            left
        };
        if !left.is_empty() && !out.contains(&left) {
            out.push(left);
        }
        end = through_fences(t, top, start);
    }
    out
}

struct Site {
    start: usize,
    end: usize,
    /// argument lists to offer, the best first
    arguments: Vec<String>,
    pointers: Vec<String>,
    used: bool,
}

fn written(site: &Site, choice: usize, list: usize) -> Edit {
    let pointer = &site.pointers[choice.min(site.pointers.len() - 1)];
    let kind = if site.used { "s32" } else { "void" };
    let arguments = &site.arguments[list.min(site.arguments.len() - 1)];
    (site.start, site.end, cs(&format!("(({kind} (*)()) ({pointer}))({arguments})")))
}

/// The pointers and argument lists for one call in the source, from the target calls it may be.
fn site(source: &[char], t: &[char], top: usize, names: &[String], insns: &[Insn], calls: &[&Call], start: usize, open: usize, close: usize) -> Option<Site> {
    let inside = &source[open + 1..close];
    let passed = arguments(inside);
    for call in calls {
        let n = call.register;
        let mut pointers: Vec<String> = vec![];
        let mut offer = |e: String, primary: bool| {
            if !pointers.contains(&e) && holds(&e, call, names, t, top, start, primary) {
                pointers.push(e);
            }
        };
        if passed.len() == n + 1 {
            offer(passed[n].clone(), true);
        }
        if let Some(condition) = guard_pointer(t, top, start) {
            offer(condition, call.evidence == Some(Evidence::Guard) || call.evidence.is_none() && call.stored.is_empty());
        }
        for (k, stored) in stored_pointers(t, top, start).into_iter().enumerate() {
            offer(stored, k == 0 && call.evidence == Some(Evidence::Stored));
        }
        if let Origin::Param(i) = call.value {
            if let Some(p) = names.get(i) {
                offer(p.clone(), true);
            }
        }
        pointers.truncate(CHOICES);
        if pointers.is_empty() {
            continue;
        }
        // thunks below r4 take every argument in a register under the pointer's
        let mut arguments = vec![];
        if passed.is_empty() {
            let held: Vec<&str> = (0..n.min(4))
                .map_while(|r| match origin(insns, call.at, r, 0) {
                    Origin::Param(i) => names.get(i).map(String::as_str),
                    _ => None,
                })
                .collect();
            for count in (1..=held.len()).rev() {
                arguments.push(held[..count].join(", "));
            }
            arguments.push(String::new());
        } else if n < 4 && passed.len() > n {
            arguments.push(passed[..n].join(", "));
        } else if n >= 4 && passed.len() == n + 1 && pointers.first() == Some(&passed[n]) {
            arguments.push(passed[..n].join(", "));
        } else {
            arguments.push(s(inside).trim().to_string());
        }
        let before = before_fences(t, top, start);
        let statement = before > 0 && matches!(t[before - 1], ';' | '{' | '}' | ')' | ':');
        return Some(Site { start, end: close + 1, arguments, pointers, used: !statement });
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char], callees: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening, part.end.saturating_sub(1));
    let names = parameters(t, part.opening);
    let own = s(name);
    let insns = parse(asm);
    let mut sites: Vec<Site> = vec![];
    for (callee, calls) in thunk_calls(&insns, &s(callees)) {
        if callee == own {
            continue;
        }
        let call = re_m(&format!(r"(?<![\w.>])\b{}\s*\(", escape(&cs(&callee)).iter().collect::<String>()));
        let hits: Vec<(usize, usize, usize)> = call
            .find_all(&t[top..end])
            .iter()
            .filter_map(|hit| {
                let start = top + hit[0].unwrap_or(0);
                let open = top + hit[1].unwrap_or(0) - 1;
                let mut depth = 0i64;
                let close = (open..end).find(|&i| {
                    match t[i] {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })?;
                Some((start, open, close))
            })
            .collect();
        for (k, &(start, open, close)) in hits.iter().enumerate() {
            // as many calls in the source as in the target: they pair in order
            let candidates: Vec<&Call> = if hits.len() == calls.len() { vec![&calls[k]] } else { calls.iter().collect() };
            sites.extend(site(source, t, top, &names, &insns, &candidates, start, open, close));
        }
    }
    sites.sort_by_key(|x| x.start);
    let mut out: Vec<(Text, Text)> = vec![];
    if sites.is_empty() {
        return out;
    }
    let mut add = |edits: Vec<Edit>| {
        let next = edit(source, &edits);
        if out.len() < LIMIT && out.iter().all(|(_, other)| other != &next) {
            out.push((cs(FAMILY), next));
        }
    };
    let lists = sites.iter().map(|x| x.arguments.len()).max().unwrap_or(1);
    let choices = sites.iter().map(|x| x.pointers.len()).max().unwrap_or(1);
    for choice in 0..choices {
        // the held arguments first, then the call without them, then the shorter prefixes
        let order = [0, lists - 1].into_iter().chain(1..lists.saturating_sub(1));
        for list in order {
            add(sites.iter().map(|x| written(x, choice, list)).collect());
        }
    }
    if sites.len() > 1 {
        for one in &sites {
            for list in [0, one.arguments.len() - 1] {
                add(vec![written(one, 0, list)]);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_call_veneer_indirect.variants" => {
            let callees = a.get(3).map(|c| text(c)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &callees);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUARDED: &str = "push {lr}\n\tldr r1, [r0, #0x24]\n\tcmp r1, #0x00\n\tbeq _0800726C\n\tbl sub_08020D3C\n_0800726C:\n\tpop {r0}\n";

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm), &[]).iter().map(|(_, t)| s(t)).collect()
    }

    #[test]
    fn calls_the_tested_pointer_passing_what_r0_holds_first() {
        let src = "M2C_UNK sub_08020D3C();\n\nvoid f(void *arg0) {\n    if (M2C_FIELD(arg0, s32 *, 0x24) != 0) {\n        sub_08020D3C();\n    }\n}\n";
        let out = children(src, GUARDED);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], src.replace("        sub_08020D3C();", "        ((void (*)()) (M2C_FIELD(arg0, s32 *, 0x24)))(arg0);"));
        assert_eq!(out[1], src.replace("        sub_08020D3C();", "        ((void (*)()) (M2C_FIELD(arg0, s32 *, 0x24)))();"));
    }

    #[test]
    fn takes_the_pointer_the_draft_passes_as_argument_n() {
        let src = "s32 f(void *arg0) {\n    s32 temp_r1 = M2C_FIELD(arg0, s32 *, 0x20);\n\n    if (temp_r1 != 0) {\n        sub_08020D3C(arg0, temp_r1);\n    }\n    return -1;\n}\n";
        let asm = "ldr r1, [r0, #0x20]\n\tcmp r1, #0x00\n\tbeq _1\n\tbl sub_08020D3C\n_1:\n";
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(arg0, temp_r1)", "((void (*)()) (temp_r1))(arg0)")]);
        let three = "void f(Obj *self, s32 a, s32 b) {\n    if (self->unk8 != 0) {\n        sub_08020D44(self, a, b, self->unk8);\n    }\n}\n";
        let asm = "ldr r3, [r0, #0x8]\n\tcmp r3, #0\n\tbeq _1\n\tbl sub_08020D44\n_1:\n";
        assert_eq!(children(three, asm), [three.replace("sub_08020D44(self, a, b, self->unk8)", "((void (*)()) (self->unk8))(self, a, b)")]);
        // spelled by the thunk's name, a plain load is enough
        let src = "void f(Obj *self) {\n    _call_via_r1(self, self->unk4);\n}\n";
        let out = children(src, "push {lr}\n\tldr r1, [r0, #0x4]\n\tbl _call_via_r1\n");
        assert_eq!(out, [src.replace("_call_via_r1(self, self->unk4)", "((void (*)()) (self->unk4))(self)")]);
    }

    #[test]
    fn calls_only_through_what_the_register_holds() {
        // two fields stored from r1 one after the other: the call is through the second, never the first or a guard
        let src = "void f(void *arg0) {\n    if (g() != 0) {\n        M2C_FIELD(arg0, s32 *, 0x24) = &sub_0800BD7C;\n        M2C_FIELD(arg0, s32 *, 0x20) = &sub_08009A10;\n        sub_08020D3C(arg0);\n    }\n}\n";
        let asm = "push {r4, lr}\n\tadds r4, r0, #0x0\n\tbl g\n\tcmp r0, #0x00\n\tbeq _2\n\tldr r0, _3 @ =0x0800BD7D\n\tstr r0, [r4, #0x24]\n\tldr r1, _4 @ =0x08009A11\n\tstr r1, [r4, #0x20]\n\tadds r0, r4, #0x0\n\tbl sub_08020D3C\n_2:\n";
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(arg0)", "((void (*)()) (M2C_FIELD(arg0, s32 *, 0x20)))(arg0)")]);
        // the condition tests another field than the register holds
        let other = "void f(void *arg0) {\n    if (M2C_FIELD(arg0, s32 *, 0x28) != 0) {\n        sub_08020D3C(arg0);\n    }\n}\n";
        assert!(children(other, GUARDED).is_empty());
    }

    #[test]
    fn calls_what_the_statement_before_stored() {
        let src = "void f(Rec *self) {\n    if (g() != 0) {\n        self->a = &x;\n        self->b = &y;\n        sub_08020D3C(self);\n    }\n}\n";
        let asm = "adds r4, r0, #0\n\tbl g\n\tcmp r0, #0x00\n\tbeq _1\n\tstr r0, [r4, #0x24]\n\tldr r1, =sub_08000100\n\tstr r1, [r4, #0x20]\n\tadds r0, r4, #0x0\n\tbl sub_08020D3C\n_1:\n";
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(self)", "((void (*)()) (self->b))(self)")]);
    }

    #[test]
    fn reads_through_fences_assigned_results_and_compound_tests() {
        // the pointer stored before a fence, the call inside it
        let src = "void f(void *arg0) {\n    do { M2C_FIELD(arg0, s32 *, 0x20) = &sub_08009A10; } while (0);\n    do { do { sub_08020D3C(arg0); } while (0); } while (0);\n}\n";
        let asm = "adds r4, r0, #0\n\tldr r1, _4 @ =0x08009A11\n\tstr r1, [r4, #0x20]\n\tadds r0, r4, #0x0\n\tbl sub_08020D3C\n";
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(arg0)", "((void (*)()) (M2C_FIELD(arg0, s32 *, 0x20)))(arg0)")]);
        // a result stored by the first statement of the guard
        let src = "void f(void *p) {\n    s32 r = 0;\n    if (T[M2C_FIELD(p, u8 *, 1)][0] != 0) {\n        r = sub_08020D3C(p);\n    }\n    g(r);\n}\n";
        let asm = "adds r4, r0, #0\n\tldr r1, [r0]\n\tcmp r1, #0x00\n\tbeq _1\n\tadds r0, r4, #0x0\n\tbl sub_08020D3C\n_1:\n";
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(p)", "((s32 (*)()) (T[M2C_FIELD(p, u8 *, 1)][0]))(p)")]);
        // the pointer is the last of two tests
        let src = "void f(s32 a) {\n    if ((a == 0) && (*(s32 *)0x03002C5C != 0)) {\n        sub_08020D38();\n    }\n}\n";
        let asm = "ldr r0, _1 @ =0x03002C5C\n\tldr r0, [r0, #0x00]\n\tcmp r0, #0x00\n\tbeq _2\n\tbl sub_08020D38\n_2:\n";
        assert_eq!(children(src, asm)[0], src.replace("sub_08020D38()", "((void (*)()) (*(s32 *)0x03002C5C))()"));
        let either = src.replace("&&", "||");
        assert!(children(&either, asm).is_empty());
    }

    #[test]
    fn leaves_ordinary_calls_alone() {
        let src = "void f(Rec *self) {\n    self->m10 = 8;\n    sub_08000200(self);\n}\n";
        assert!(children(src, "movs r1, #8\n\tstrb r1, [r0, #0x10]\n\tbl sub_08000200\n").is_empty());
        // a word that is no code address, copied from field to field
        assert!(children(src, "ldr r1, [r0, #4]\n\tstr r1, [r0, #0x10]\n\tbl sub_08000200\n").is_empty());
        // a byte tested before the call
        assert!(children(src, "ldrb r1, [r0, #4]\n\tcmp r1, #0\n\tbeq _1\n\tbl sub_08000200\n_1:\n").is_empty());
        let plain = "adds r0, r4, #0x0\n\tbl sub_08000200\n";
        assert!(children(src, plain).is_empty());
        let overwritten = "ldr r0, [r4]\n\tcmp r0, #0\n\tbeq _1\n\tadds r0, r4, #0x0\n\tbl sub_08000200\n_1:\n";
        assert!(children(src, overwritten).is_empty());
    }

    #[test]
    fn tells_a_guarded_ordinary_call_from_a_guarded_thunk() {
        let src = "void f(void *arg0) {\n    if (arg0 != 0) {\n        sub_08000200(arg0, 0x38);\n    }\n}\n";
        // a variable kept in a saved register, a high register copied down to compare, a shifted bit
        assert!(children(src, "adds r4, r0, #0\n\tcmp r4, #0\n\tbeq _1\n\tmovs r1, #0x38\n\tbl sub_08000200\n_1:\n").is_empty());
        assert!(children(src, "mov r1, r8\n\tcmp r1, #0\n\tbeq _1\n\tbl sub_08000200\n_1:\n").is_empty());
        assert!(children(src, "lsls r3, r3, #0x1f\n\tcmp r3, #0\n\tbeq _1\n\tbl sub_08000200\n_1:\n").is_empty());
        // a saved register read for the test carries the pointer
        let four = "void f(Obj *self) {\n    if (self->unk0 != 0) {\n        sub_08020D48(self);\n    }\n}\n";
        let asm = "adds r5, r0, #0\n\tldr r4, [r5, #0]\n\tcmp r4, #0\n\tbeq _1\n\tadds r0, r5, #0\n\tbl sub_08020D48\n_1:\n";
        assert_eq!(children(four, asm), [four.replace("sub_08020D48(self)", "((void (*)()) (self->unk0))(self)")]);
        // a callee whose matched C is known is a function, whatever stands before the call
        let src = "void f(void *arg0) {\n    M2C_FIELD(arg0, s32 *, 0x20) = &sub_08007244;\n    sub_08002D34();\n}\n";
        let asm = "ldr r1, _2 @ =0x08007245\n\tstr r1, [r0, #0x20]\n\tbl sub_08002D34\n";
        assert!(!children(src, asm).is_empty());
        assert!(variants(&cs(src), &cs("f"), &cs(asm), &cs("void sub_08002D34(void) {\n}")).is_empty());
    }

    #[test]
    fn keeps_a_used_result_and_reads_a_fixed_address() {
        let src = "s32 f(void *p) {\n    s32 r = 0;\n    if (*(s32 *)0x03000B40 != 0) {\n        r = sub_08020D3C(p);\n    }\n    return r;\n}\n";
        let asm = "ldr r1, _2 @ =0x03000B40\n\tldr r1, [r1, #0x00]\n\tcmp r1, #0\n\tbeq _1\n\tbl sub_08020D3C\n_1:\n";
        // the stored result is still the first thing the `if` does
        assert_eq!(children(src, asm), [src.replace("sub_08020D3C(p)", "((s32 (*)()) (*(s32 *)0x03000B40))(p)")]);
        let first = "void f(void *p) {\n    if (*(s32 *)0x03000B40 != 0) {\n        sub_08020D3C(p);\n    }\n}\n";
        assert_eq!(children(first, asm), [first.replace("sub_08020D3C(p)", "((void (*)()) (*(s32 *)0x03000B40))(p)")]);
        // a callback parameter in r0
        let src = "s32 f(void (*cb)(void)) {\n    return _call_via_r0(cb);\n}\n";
        assert_eq!(children(src, "push {lr}\n\tbl _call_via_r0\n"), [src.replace("_call_via_r0(cb)", "((s32 (*)()) (cb))()")]);
    }
}
