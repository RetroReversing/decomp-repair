//! saved_register_argument_repairs.py: an argument the target passes from a saved register that holds a symbol's
//! address, added to the call.
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, close_paren, group, re, re_m, rstrip, slice};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Regs = Vec<(u32, Vec<char>)>;

fn put(m: &mut Regs, k: u32, v: Vec<char>) {
    match m.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => m.push((k, v)),
    }
}

fn drop_key(m: &mut Regs, k: u32) {
    m.retain(|e| e.0 != k);
}

type Text = Vec<char>;
const FAMILY: &str = "saved_register_argument";
const IDENT: &str = r"[A-Za-z_]\w*";

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `_instructions(asm)`: `(op, operands)` of each instruction line.
fn instructions(asm: &[char]) -> Vec<(Text, Vec<Text>)> {
    let insn = re(r"\s*(?:/\*.*?\*/\s*)?([a-z0-9.]+)\s*(.*?)\s*\Z");
    let mut out = vec![];
    for line in splitlines(asm) {
        let Some(m) = insn.match_at(line, 0) else { continue };
        let stripped = strip(line);
        if starts(stripped, "glabel") || starts(stripped, ".") || starts(stripped, "#") || rstrip(line).last() == Some(&':') {
            continue;
        }
        let (mut op, mut ops): (Text, Vec<Text>) = (group(line, &m, 1).to_vec(), vec![]);
        let raw = group(line, &m, 2);
        if !raw.is_empty() {
            ops = raw.split(|&c| c == ',').map(|o| strip(o).to_vec()).collect();
        }
        if ["addu", "daddu", "or"].iter().any(|x| op == cs(x)) && ops.len() == 3 && ops[2] == cs("$zero") {
            op = cs("move");
            ops.truncate(2);
        }
        out.push((op, ops));
    }
    out
}

/// `re.fullmatch(r'\$a[0-3]', text)`: the argument register number.
fn arg_reg(t: &[char]) -> Option<u32> {
    if t.len() == 3 && t[0] == '$' && t[1] == 'a' && ('0'..='3').contains(&t[2]) { Some(t[2] as u32 - '0' as u32) } else { None }
}

/// `passed(asm)`: for each `jal`, in order, the arguments copied from a saved register that holds a symbol's address
/// (callee in first-seen order).
pub fn passed(asm: &[char]) -> Vec<(Text, Vec<Regs>)> {
    let mut holds: BTreeMap<Text, Text> = BTreeMap::new();
    let mut found: Vec<(Text, Vec<Regs>)> = vec![];
    let mut setting: Regs = vec![];
    let insns = instructions(asm);
    let lo = re(&format!(r"%lo\(({IDENT})\)"));
    for (i, (op, ops)) in insns.iter().enumerate() {
        let opn: String = op.iter().collect();
        if opn == "addiu" && ops.len() == 3 && starts(&ops[0], "$s") && ops[0] == ops[1] {
            if let Some(m) = lo.match_at(&ops[2], 0) {
                holds.insert(ops[0].clone(), group(&ops[2], &m, 1).to_vec());
            }
        } else if ["move", "or", "addu"].contains(&opn.as_str()) && !ops.is_empty() && starts(&ops[0], "$s") {
            holds.remove(&ops[0]);
        }
        if opn == "move" && ops.len() == 2 && arg_reg(&ops[0]).is_some() && holds.contains_key(&ops[1]) {
            put(&mut setting, arg_reg(&ops[0]).unwrap(), holds[&ops[1]].clone());
        } else if !ops.is_empty() && arg_reg(&ops[0]).is_some() {
            drop_key(&mut setting, arg_reg(&ops[0]).unwrap());
        }
        if opn == "jal" && !ops.is_empty() {
            if i + 1 < insns.len() {
                let (d_op, d_ops) = &insns[i + 1];
                if *d_op == cs("move") && d_ops.len() == 2 && arg_reg(&d_ops[0]).is_some() && holds.contains_key(&d_ops[1]) {
                    put(&mut setting, arg_reg(&d_ops[0]).unwrap(), holds[&d_ops[1]].clone());
                }
            }
            match found.iter_mut().find(|f| f.0 == ops[0]) {
                Some(f) => f.1.push(setting.clone()),
                None => found.push((ops[0].clone(), vec![setting.clone()])),
            }
            setting.clear();
        } else if ["jalr", "jr", "j"].contains(&opn.as_str()) || opn.starts_with('b') {
            setting.clear();
        }
    }
    found
}

/// `_split(text)`: the pieces cut at top-level commas (always one more piece than commas).
fn split_count(text: &[char]) -> usize {
    let (mut depth, mut n) = (0i32, 1);
    for &c in text {
        if c == ',' && depth == 0 {
            n += 1;
            continue;
        }
        depth += "([{".contains(c) as i32 - ")]}".contains(c) as i32;
    }
    n
}

/// `variants(source, name, asm)`. `None`: the Python raises (an unclosed call parenthesis): left to the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut outside = clean[..sp.0].to_vec();
    outside.extend_from_slice(&clean[sp.1.min(clean.len())..]);
    let unproto: BTreeSet<Text> = re_m(&format!(r"^[ \t]*(?:extern\s+)?[\w ]+?[\s*]+({IDENT})\s*\(\s*\)\s*;"))
        .find_all(&outside)
        .iter()
        .map(|m| group(&outside, m, 1).to_vec())
        .collect();
    let targets = passed(asm);
    let body = slice(&clean, opening, end);
    let mut calls: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for m in re(&format!(r"\b({IDENT})\s*\(")).find_all(body) {
        let callee = group(body, &m, 1).to_vec();
        if unproto.contains(&callee) {
            match calls.iter_mut().find(|c| c.0 == callee) {
                Some(c) => c.1.push(m),
                None => calls.push((callee, vec![m])),
            }
        }
    }
    let mut edits: Vec<(usize, Text)> = vec![];
    for (callee, sites) in &calls {
        let empty = vec![];
        let seen = targets.iter().find(|t| t.0 == *callee).map_or(&empty, |t| &t.1);
        if seen.len() != sites.len() {
            continue;
        }
        for (site, regs) in sites.iter().zip(seen) {
            let paren = opening + site[1].unwrap() - 1;
            let closing = close_paren(&clean, paren)?;
            let inside = strip(slice(&clean, paren + 1, closing - 1));
            let count = if inside.is_empty() { 0 } else { split_count(inside) } as u32;
            let sorted: BTreeMap<u32, &Text> = regs.iter().map(|(k, v)| (*k, v)).collect();
            let extra: Vec<&Text> = sorted.iter().filter(|(k, _)| **k >= count).map(|(_, v)| *v).collect();
            let keys: Vec<u32> = sorted.keys().filter(|k| **k >= count).copied().collect();
            if extra.is_empty() || keys != (count..count + extra.len() as u32).collect::<Vec<_>>() {
                continue;
            }
            let mut words: Vec<Text> = vec![];
            for symbol in extra {
                let s: String = symbol.iter().collect();
                let bare = re(&format!(r"[(,]\s*{s}\s*[,)]")).search(body, 0).is_some();
                words.push(if bare { symbol.clone() } else { [&['&'][..], symbol].concat() });
            }
            let mut ins = if count > 0 { cs(", ") } else { vec![] };
            ins.extend(words.join(&cs(", ")[..]));
            edits.push((closing - 1, ins));
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort();
    let mut text = source.to_vec();
    for (at, insert) in edits.iter().rev() {
        let at = (*at).min(text.len());
        let mut t = text[..at].to_vec();
        t.extend_from_slice(insert);
        t.extend_from_slice(&text[at..]);
        text = t;
    }
    Some(vec![(FAMILY.to_string(), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "saved_register_argument_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        "saved_register_argument_repairs.passed" => Some(list(&passed(&text(a[0])), |(callee, runs)| {
            format!(
                "[{},{}]",
                s(callee),
                list(runs, |m| list(m, |(k, v)| format!("[{k},{}]", s(v))))
            )
        })),
        _ => None,
    }
}
