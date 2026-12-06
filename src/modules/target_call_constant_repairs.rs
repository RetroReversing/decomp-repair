//! target_call_constant_repairs.py: a repeated literal first argument corrected when the target proves its value.
//! Public: [`variants`]`(source, name, asm)`. Complete. `None` (`ni`) only where the Python raises (a non-ASCII digit in a
//! literal that `int` still reads).
use super::csource::{blank, find, splitlines, strip};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Option<T>;

const FAMILY: &str = "target_call_constant";
const IDENT: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"(?<![\w.])(?<![eE][-+])(0[xX][0-9a-fA-F]+|\d+)([uUlL]*)(?![\w.])";
const SET: [&str; 3] = ["addiu", "ori", "daddiu"];
const BRANCH: [&str; 8] = ["beq", "bne", "beqz", "bnez", "blez", "bgtz", "bltz", "bgez"];
const STRAIGHT: [&str; 20] = ["nop", "lui", "addu", "daddu", "or", "move", "sll", "addiu", "andi", "ori", "lw", "lbu", "lb", "lh", "lhu", "ld", "sw", "sb", "sh", "sd"];

type Code = Vec<(String, Text)>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn straight(op: &str) -> bool {
    STRAIGHT.contains(&op)
}
fn mentions_a0(t: &[char]) -> bool {
    re(r"\$a0\b").search(t, 0).is_some()
}
fn last_operand(t: &[char]) -> Text {
    strip(t.split(|&c| c == ',').last().unwrap()).to_vec()
}

/// `_code(asm)`: the instructions `(op, args)` and the label -> instruction-index map.
pub(crate) fn code_of(asm: &[char]) -> (Code, BTreeMap<Text, usize>) {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let (mut instructions, mut labels): (Code, BTreeMap<Text, usize>) = (vec![], BTreeMap::new());
    for line in splitlines(asm) {
        if let Some(l) = fullmatch(r"\s*([.\w]+):\s*", line) {
            labels.insert(group(line, &l, 1).to_vec(), instructions.len());
        } else if let Some(m) = line_re.match_at(line, 0) {
            let op = st(group(line, &m, 1));
            if op != "glabel" && op != "endlabel" {
                instructions.push((op, strip(group(line, &m, 2)).to_vec()));
            }
        }
    }
    (instructions, labels)
}

/// `_value(instruction)`.
fn value_of(ins: &(String, Text)) -> Option<i128> {
    let (op, args) = ins;
    if !SET.contains(&op.as_str()) {
        return None;
    }
    let hit = fullmatch(r"\$a0,\s*\$zero,\s*(-?(?:0x[0-9a-fA-F]+|[0-9]+))", args)?;
    let text = st(group(args, &hit, 1));
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, &text[..]),
    };
    let magnitude = match digits.strip_prefix("0x") {
        Some(h) => i128::from_str_radix(h, 16).ok(),
        None => digits.parse::<i128>().ok(),
    };
    let Some(m) = magnitude else { return None }; // beyond an i128: far outside 0..=32767 either way
    let v = if neg { -m } else { m };
    (0..=32767).contains(&v).then_some(v)
}

/// `_diamond(code, labels, call)`: both paths reach one call with the immediate from the branch's common slot.
fn diamond(code: &Code, labels: &BTreeMap<Text, usize>, call: usize) -> Option<i128> {
    let (delay_op, delay_args) = &code[call + 1];
    if !straight(delay_op) || mentions_a0(delay_args) {
        return None;
    }
    if code.iter().any(|(op, operands)| op == "jr" && operands[..] != cs("$ra")[..]) {
        return None;
    }
    for branch in call.saturating_sub(20)..call.saturating_sub(4) {
        let (op, args) = &code[branch];
        if !BRANCH.contains(&op.as_str()) {
            continue;
        }
        let arm: isize = labels.get(&last_operand(args)).map_or(-1, |&v| v as isize);
        if !((branch as isize + 3) < arm && arm < call as isize) || code[arm as usize - 2].0 != "j" {
            continue;
        }
        let arm = arm as usize;
        if labels.get(&code[arm - 2].1) != Some(&call) {
            continue;
        }
        let between: BTreeSet<usize> = labels.values().copied().filter(|v| *v > branch && *v < call).collect();
        if between != BTreeSet::from([arm]) {
            continue;
        }
        let entries: BTreeSet<Text> = labels.iter().filter(|(_, &at)| at == arm || at == call).map(|(l, _)| l.clone()).collect();
        if code.iter().enumerate().any(|(index, (mnemonic, operands))| {
            index != branch && index != arm - 2 && !straight(mnemonic) && entries.contains(&last_operand(operands))
        }) {
            continue;
        }
        let paths: Vec<&(String, Text)> = code[branch + 2..arm - 2].iter().chain(code[arm - 1..call].iter()).collect();
        if paths.iter().all(|(m, o)| straight(m) && !mentions_a0(o)) {
            return value_of(&code[branch + 1]);
        }
    }
    None
}

/// `int(literal, 16 if 0x-prefixed else 10) == value`, `None` where `int` raises.
fn literal_is(literal: &[char], value: i128) -> R<bool> {
    let s = st(literal);
    if !s.is_ascii() {
        return None;
    }
    let parsed = if s.to_lowercase().starts_with("0x") { i128::from_str_radix(&s[2..], 16).ok() } else { s.parse::<i128>().ok() };
    Some(parsed == Some(value))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() || re_m(r"^\s*(?:/\*.*?\*/\s*)?\.(?:word|short|byte)\b").search(asm, 0).is_some() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let (code, labels) = code_of(asm);
    let mut calls: Vec<(Text, Vec<usize>)> = vec![];
    for (index, (op, callee)) in code.iter().enumerate().take(code.len().saturating_sub(1)) {
        if op == "jal" && fullmatch(IDENT, callee).is_some() {
            match calls.iter_mut().find(|(c, _)| c == callee) {
                Some(e) => e.1.push(index),
                None => calls.push((callee.clone(), vec![index])),
            }
        }
    }
    let region = slice(&clean, opening, end);
    let pattern = re(&format!(r"\s*({LITERAL})\s*[,)]"));
    let mut result: Vec<(String, Text)> = vec![];
    for (callee, sites) in &calls {
        let refs = finditer(&re(&format!(r"(?<![.>\w]){}\s*\(", st(&escape(callee)))), region, 0, region.len());
        if refs.len() != 2 || !(sites.len() == 1 || sites.len() == 2) {
            continue;
        }
        let mut values: Vec<Option<i128>> = sites.iter().map(|&i| if straight(&code[i + 1].0) { value_of(&code[i + 1]) } else { None }).collect();
        if sites.len() == 1 && values[0].is_none() {
            values = vec![diamond(&code, &labels, sites[0])];
        }
        let distinct: BTreeSet<Option<i128>> = values.iter().copied().collect();
        let Some(value) = values[0] else { continue };
        if distinct.len() != 1 {
            continue;
        }
        let hits: Vec<Option<Vec<Option<usize>>>> = refs.iter().map(|r| pattern.match_at(&clean, opening + r[1].unwrap())).collect();
        if !hits.iter().all(|h| h.is_some()) {
            continue;
        }
        let hits: Vec<Vec<Option<usize>>> = hits.into_iter().map(|h| h.unwrap()).collect();
        if group(&clean, &hits[0], 1) != group(&clean, &hits[1], 1) {
            continue;
        }
        if literal_is(group(&clean, &hits[0], 2), value)? {
            continue;
        }
        let mut replacement = cs(&value.to_string());
        replacement.extend_from_slice(group(&clean, &hits[0], 3));
        let edits: Vec<(usize, usize, Text)> = hits.iter().map(|h| (h[2].unwrap(), h[3].unwrap(), replacement.clone())).collect();
        result.push((FAMILY.to_string(), edit(source, &edits)));
        if result.len() == 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_call_constant_repairs.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
