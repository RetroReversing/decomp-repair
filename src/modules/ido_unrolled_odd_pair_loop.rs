//! Folds IDO `-O2`'s two-way unroll of a multi-store loop back into one `for`: the odd-count arm (one whole pass, with
//! the counter's and accumulators' zeros folded in), then a `do { } while` doing two passes a turn, their stores
//! interleaved and partly written at negative offsets after the pointer has stepped. Case: a 241-instruction N64
//! vertex-grid builder (ido-5.3 -O2), 2254 -> 241.
//!
//! ```c
//! a = 0; t = 0;
//! if (n > 0) {
//!     if (n & 1) { *(s16 *)(p + 0x0) = 0; ...; p += S; t = 1; a = K; }
//!     if (t != n) { do { ... two passes ...; t += 2; } while (t != n); }
//! }
//! ```
//! becomes `a = 0; for (t = 0; t < n; t++) { one pass; p += S; a += K; }`. The pass is the odd arm's statements in its
//! order; each value comes from the pair loop, followed symbolically, so an offset written twice a turn must hold the
//! same value moved on by `K`, and the odd arm must hold that value at zero. Anything else: no child. An enclosing
//! guarded `do { ...; r++; ... } while (r != m);` becomes a `for` too, and a value set at its top (`yb = y + 0x1E;`)
//! and read only in the pass is written where it is used.
//!
//! Why not a JSON rule: the two passes are interleaved, so the stores are grouped by offset modulo the pass's stride
//! and their values unified; a rule's sites cannot follow values or compare a set of offsets.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_unrolled_odd_pair_loop",
    families: &["ido_unrolled_odd_pair_loop"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_unrolled_odd_pair_loop";

/// A value in one turn of the pair loop: an accumulator's value at the turn's start plus a constant, or text that
/// nothing in the loop assigns.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Step(String, i64),
    Fixed(String),
}

fn number(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('-') {
        return number(rest).map(|v| -v);
    }
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn hex(value: i64) -> String {
    if value.unsigned_abs() < 10 {
        value.to_string()
    } else if value < 0 {
        format!("-0x{:X}", value.unsigned_abs())
    } else {
        format!("0x{value:X}")
    }
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The places `word` stands as an identifier of its own (not a member).
fn uses(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(|&at| {
            let b = text.as_bytes();
            let before = at == 0 || (!is_word(b[at - 1]) && b[at - 1] != b'.' && !text[..at].ends_with("->"));
            before && b.get(at + word.len()).is_none_or(|&c| !is_word(c))
        })
        .collect()
}

struct Found {
    start: usize,
    end: usize,
    groups: Vec<String>,
}

fn search(pattern: &str, text: &str, from: usize) -> Option<Found> {
    let chars = cs(&text[from..]);
    let m = Regex::new(&cs(pattern), 0).ok()?.search(&chars, 0)?;
    let groups = (1..m.len() / 2)
        .map(|i| match (m[2 * i], m[2 * i + 1]) {
            (Some(a), Some(b)) => text[from + a..from + b].to_string(),
            _ => String::new(),
        })
        .collect();
    Some(Found { start: from + m[0]?, end: from + m[1]?, groups })
}

/// The `}` closing the block whose `{` is just before `from`.
fn block_end(text: &str, from: usize) -> Option<usize> {
    let mut depth = 1;
    for (at, c) in text[from..].bytes().enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(from + at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The statements of a block with no inner blocks, each without its `;`.
fn statements(text: &str) -> Option<Vec<&str>> {
    if text.contains(['{', '}']) {
        return None;
    }
    let mut out: Vec<&str> = text.split(';').map(str::trim).collect();
    out.pop().filter(|rest| rest.is_empty())?;
    Some(out)
}

/// `*(T *)(p + off) = value` as (T, p, off, value).
fn store(statement: &str) -> Option<(String, String, i64, String)> {
    let m = search(
        r"^\*\((\w+(?: \w+)*\s*\**)\s*\*\)\((\w+) \+ (-?(?:0[xX][0-9A-Fa-f]+|\d+))\)\s*=\s*([^=][\s\S]*)$",
        statement,
        0,
    )?;
    Some((m.groups[0].trim().to_string(), m.groups[1].clone(), number(&m.groups[2])?, m.groups[3].trim().to_string()))
}

/// One pass, as the fold writes it: the stores in the odd arm's order, then the pointer and accumulator steps.
struct Pass {
    stores: Vec<(String, i64, Value)>,
    pointer: String,
    stride: i64,
    steps: Vec<(String, i64)>,
}

fn pass(odd: &str, pair: &str, counter: &str, zeroed: &[String]) -> Option<Pass> {
    // the odd arm: stores, then `p += S; t = 1; a = K;`
    let (mut odd_stores, mut pointer, mut steps) = (vec![], None, BTreeMap::new());
    let mut counted = false;
    for statement in statements(odd)? {
        if let Some((ty, p, offset, value)) = store(statement) {
            if pointer.is_some() {
                return None;
            }
            odd_stores.push((ty, p, offset, value));
        } else if let Some(m) = search(r"^(\w+) \+= (\w+)$", statement, 0) {
            if pointer.replace((m.groups[0].clone(), number(&m.groups[1])?)).is_some() {
                return None;
            }
        } else {
            let m = search(r"^(\w+) = (\w+)$", statement, 0)?;
            let (name, value) = (m.groups[0].clone(), number(&m.groups[1])?);
            if name == counter {
                counted = value == 1;
            } else if !zeroed.contains(&name) || steps.insert(name, value).is_some() {
                return None;
            }
        }
    }
    let (pointer, stride) = pointer?;
    if !counted || stride <= 0 || odd_stores.is_empty() {
        return None;
    }

    // the pair loop, followed once
    let mut known: BTreeMap<String, Value> = steps.keys().map(|a| (a.clone(), Value::Step(a.clone(), 0))).collect();
    let mut assigned: BTreeSet<String> = steps.keys().cloned().collect();
    let lines = statements(pair)?;
    for statement in &lines {
        if let Some(m) = search(r"^(\w+) [+-]?= ", statement, 0) {
            assigned.insert(m.groups[0].clone());
        }
    }
    let (mut moved, mut turned) = (0, false);
    let mut written: BTreeMap<i64, (String, Value)> = BTreeMap::new();
    let value_of = |text: &str, known: &BTreeMap<String, Value>| -> Option<Value> {
        let sum = search(r"^(\w+) \+ (\w+)$", text, 0);
        let (name, add) = match &sum {
            Some(m) => (m.groups[0].as_str(), number(&m.groups[1])),
            None => (text, Some(0)),
        };
        match (known.get(name), add) {
            (Some(Value::Step(a, c)), Some(add)) => Some(Value::Step(a.clone(), c + add)),
            _ if assigned.iter().any(|a| !uses(text, a).is_empty()) => None,
            _ => Some(Value::Fixed(text.to_string())),
        }
    };
    for statement in lines {
        if let Some((ty, p, offset, value)) = store(statement) {
            if p != pointer || written.insert(moved + offset, (ty, value_of(&value, &known)?)).is_some() {
                return None;
            }
        } else if statement == format!("{counter} += 2") {
            turned = true;
        } else if let Some(m) = search(r"^(\w+) \+= (\w+)$", statement, 0) {
            let add = number(&m.groups[1])?;
            if m.groups[0] == pointer {
                moved += add;
            } else {
                let Value::Step(a, c) = known.get(&m.groups[0])?.clone() else { return None };
                known.insert(m.groups[0].clone(), Value::Step(a, c + add));
            }
        } else {
            let m = search(r"^(\w+) = ([\w +]+)$", statement, 0)?;
            let value = value_of(&m.groups[1], &known)?;
            if !matches!(value, Value::Step(..)) || m.groups[0] == counter {
                return None;
            }
            known.insert(m.groups[0].clone(), value);
        }
    }
    if !turned || moved != 2 * stride || written.len() != 2 * odd_stores.len() {
        return None;
    }
    for (a, k) in &steps {
        if known.get(a) != Some(&Value::Step(a.clone(), 2 * k)) {
            return None;
        }
    }

    // each offset: the second pass is the first moved on by K, and the odd arm is the first at zero
    let mut stores = vec![];
    for (ty, p, offset, odd_value) in &odd_stores {
        if *p != pointer || !(0..stride).contains(offset) {
            return None;
        }
        let (first_ty, first) = written.get(offset)?;
        let (second_ty, second) = written.get(&(offset + stride))?;
        let fits = first_ty == ty
            && second_ty == ty
            && match first {
                Value::Fixed(text) => second == first && odd_value == text,
                Value::Step(a, c) => *second == Value::Step(a.clone(), c + steps[a]) && number(odd_value) == Some(*c),
            };
        if !fits {
            return None;
        }
        stores.push((ty.clone(), *offset, first.clone()));
    }
    Some(Pass { stores, pointer, stride, steps: steps.into_iter().collect() })
}

/// The declaration line of a scalar `name`, when nothing else in `body` mentions it.
fn drop_declaration(body: &mut String, name: &str) {
    let at = uses(body, name);
    if at.len() != 1 {
        return;
    }
    let start = body[..at[0]].rfind('\n').map_or(0, |i| i + 1);
    let end = body[at[0]..].find('\n').map_or(body.len(), |i| at[0] + i + 1);
    if search(&format!(r"^[ \t]*(?:unsigned |signed )?\w+[ \t]+\**{name};[ \t]*\n$"), &body[start..end], 0).is_some() {
        body.replace_range(start..end, "");
    }
}

/// `text` moved so its first line starts at `indent`.
fn reindent(text: &str, indent: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let common = lines.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    lines.iter().map(|l| format!("{indent}{}\n", &l[common..])).collect()
}

/// The body with its first odd/pair loop folded, and with `outer` the loop around it written as a `for` too.
fn fold(body: &str, outer: bool) -> Option<String> {
    let odd_at = search(r"if \((\w+) & 1\) \{", body, 0)?;
    let count = odd_at.groups[0].clone();
    let odd_end = block_end(body, odd_at.end)?;
    // `if (n > 0) {` holds the two arms and nothing else
    let guard = search(&format!(r"if \({count} > 0\) \{{\s*$"), &body[..odd_at.start], 0)?;
    let guard_end = block_end(body, guard.end)?;
    let pair_at = search(&format!(r"^\s*if \((\w+) != {count}\) \{{\s*do \{{"), &body[odd_end + 1..], 0)?;
    let counter = pair_at.groups[0].clone();
    let pair_from = odd_end + 1 + pair_at.end;
    let pair_end = block_end(body, pair_from)?;
    let closing = search(&format!(r"^\}} while \({counter} != {count}\);\s*\}}\s*\}}"), &body[pair_end..], 0)?;
    if pair_end + closing.end != guard_end + 1 {
        return None;
    }
    // the zeroes set just before the guard: the counter and the accumulators
    let mut start = guard.start;
    let mut zeroed = vec![];
    while let Some(m) = search(r"(?<![\w.>])(\w+) = 0;\s*$", &body[..start], 0) {
        zeroed.push(m.groups[0].clone());
        start = m.start;
    }
    if !zeroed.contains(&counter) {
        return None;
    }
    let pass = pass(&body[odd_at.end..odd_end], &body[pair_from..pair_end], &counter, &zeroed)?;

    // the loop around: `r = 0; if (m > 0) { do { HEAD <this> TAIL r++; .. } while (r != m); }`
    let mut around = None;
    let mut inlined: Vec<(String, String)> = vec![];
    if outer {
        let mut head_start = start;
        let mut head = vec![];
        while let Some(m) = search(r"(?<![\w.>])(\w+) = (\w+(?: [+*-] \w+)?);\s*$", &body[..head_start], 0) {
            head.push((m.groups[0].clone(), m.groups[1].clone()));
            head_start = m.start;
        }
        let open = search(r"(?<![\w.>])(\w+) = 0;\s*if \((\w+) > 0\) \{\s*do \{\s*$", &body[..head_start], 0)?;
        let (index, limit) = (open.groups[0].clone(), open.groups[1].clone());
        let loop_end = block_end(body, open.end)?;
        let tail = &body[guard_end + 1..loop_end];
        let close = search(&format!(r"^\}} while \({index} != {limit}\);\s*\}}"), &body[loop_end..], 0)?;
        let mut kept = statements(tail)?;
        let step = format!("{index}++");
        let at = kept.iter().position(|s| *s == step)?;
        kept.remove(at);
        // a value set at the loop's top and read only inside the pass is written where it is read
        head.reverse();
        let mut stays = vec![];
        for (name, value) in head {
            let inside = uses(&body[start..guard_end], &name).len();
            let all = uses(body, &name).len();
            let moves_with_pass = pass.steps.iter().any(|(a, _)| !uses(&value, a).is_empty());
            if inside > 0 && all == inside + 2 && !moves_with_pass {
                inlined.push((name, value));
            } else {
                stays.push(format!("{name} = {value};"));
            }
        }
        let tail: Vec<String> = kept.iter().map(|s| format!("{s};")).collect();
        around = Some((index, limit, stays, tail, open.start, loop_end + close.end));
    }

    let from = around.as_ref().map_or(start, |a| a.4);
    let base = body[..from].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = body[base..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let step = if indent.starts_with('\t') { "\t" } else { "    " };

    let mut inner = String::new();
    for (name, _) in pass.steps.iter() {
        inner.push_str(&format!("{name} = 0;\n"));
    }
    inner.push_str(&format!("for ({counter} = 0; {counter} < {count}; {counter}++) {{\n"));
    for (ty, offset, value) in &pass.stores {
        let value = match value {
            Value::Step(a, 0) => a.clone(),
            Value::Step(a, c) => format!("{a} + {}", hex(*c)),
            Value::Fixed(text) => inlined.iter().find(|(n, _)| n == text).map_or_else(|| text.clone(), |(_, v)| v.clone()),
        };
        let offset = if *offset < 10 { format!("0x{offset:X}") } else { hex(*offset) };
        inner.push_str(&format!("{step}*({ty}{}*)({} + {offset}) = {value};\n", if ty.ends_with('*') { "" } else { " " }, pass.pointer));
    }
    inner.push_str(&format!("{step}{} += {};\n", pass.pointer, hex(pass.stride)));
    for (name, add) in &pass.steps {
        inner.push_str(&format!("{step}{name} += {};\n", hex(*add)));
    }
    inner.push_str("}\n");

    let mut out = body.to_string();
    match around {
        Some((index, limit, stays, tail, from, to)) => {
            let mut text = format!("for ({index} = 0; {index} < {limit}; {index}++) {{\n");
            for line in stays.iter().map(String::as_str).chain(inner.lines()).chain(tail.iter().map(String::as_str)) {
                text.push_str(&format!("{step}{line}\n"));
            }
            text.push_str("}\n");
            let block = reindent(&text, &indent);
            out.replace_range(from..to, block.trim());
            for (name, _) in &inlined {
                drop_declaration(&mut out, name);
            }
        }
        None => out.replace_range(start..guard_end + 1, reindent(&inner, &indent).trim()),
    }
    // the pair loop's temporaries have nothing left to hold
    let temporaries: BTreeSet<String> = statements(&body[pair_from..pair_end])?
        .iter()
        .filter_map(|s| search(r"^(\w+) = ", s, 0).map(|m| m.groups[0].clone()))
        .collect();
    for name in temporaries {
        drop_declaration(&mut out, &name);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if part.opening + 1 >= part.end {
        return vec![];
    }
    // comments inside the body are not kept: the loop they describe is rewritten whole
    let body: String = part.clean[part.opening..part.end].iter().collect();
    if !body.is_ascii() || body.contains(['"', '\'']) {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for outer in [true, false] {
        let Some(folded) = fold(&body, outer) else { continue };
        let mut child = part.source[..part.opening].to_vec();
        child.extend(folded.chars());
        child.extend_from_slice(&part.source[part.end..]);
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_odd_pair_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(u8 *p, s32 n, s32 m) {
    s32 y;
    s32 r;
    s32 a;
    s32 t;
    s32 x1;
    s32 yb;

    y = 0;
    r = 0;
    if (m > 0) {
        do {
            yb = y + 0x1E;
            a = 0;
            t = 0;
            if (n > 0) {
                if (n & 1) {
                    *(s16 *)(p + 0x0) = 0;
                    *(s16 *)(p + 0x2) = yb;
                    *(s16 *)(p + 0x4) = 0x40;
                    p += 0x8;
                    t = 1;
                    a = 0x40;
                }
                if (t != n) {
                    do {
                        x1 = a + 0x40;
                        *(s16 *)(p + 0x0) = a;
                        *(s16 *)(p + 0x4) = x1;
                        *(s16 *)(p + 0x8) = x1;
                        a = x1 + 0x40;
                        t += 2;
                        *(s16 *)(p + 0xC) = a;
                        *(s16 *)(p + 0x2) = yb;
                        p += 0x10;
                        *(s16 *)(p + -0x6) = yb;
                    } while (t != n);
                }
            }
            r++;
            y += 0x1E;
        } while (r != m);
    }
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn the_two_passes_fold_into_one_loop_and_the_outer_one_becomes_a_for() {
        let got = children(SOURCE);
        assert_eq!(got.len(), 2, "{got:?}");
        let expected = "void f(u8 *p, s32 n, s32 m) {
    s32 y;
    s32 r;
    s32 a;
    s32 t;

    y = 0;
    for (r = 0; r < m; r++) {
        a = 0;
        for (t = 0; t < n; t++) {
            *(s16 *)(p + 0x0) = a;
            *(s16 *)(p + 0x2) = y + 0x1E;
            *(s16 *)(p + 0x4) = a + 0x40;
            p += 8;
            a += 0x40;
        }
        y += 0x1E;
    }
}
";
        assert_eq!(got[0], expected);
        assert!(got[1].contains("do {\n            yb = y + 0x1E;\n            a = 0;\n            for (t = 0; t < n; t++) {"), "{}", got[1]);
    }

    #[test]
    fn a_pair_loop_that_is_not_two_of_the_odd_pass_gives_nothing() {
        // the second record's value is not the first's moved on
        assert!(children(&SOURCE.replace("*(s16 *)(p + 0x8) = x1;", "*(s16 *)(p + 0x8) = a;")).is_empty());
        // the odd arm holds something else than the pass at zero
        assert!(children(&SOURCE.replace("*(s16 *)(p + 0x4) = 0x40;", "*(s16 *)(p + 0x4) = 0x41;")).is_empty());
        // the pointer does not move two strides
        assert!(children(&SOURCE.replace("p += 0x10;", "p += 0x20;")).is_empty());
    }
}
