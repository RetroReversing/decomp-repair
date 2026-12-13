//! argument_passthrough_to_callees.py: the caller's own arguments passed on to every callee that receives them untouched.
//! Public Python-named functions: `incoming_calls`, `incoming_sites`, `variants`. `Err`/`None` ("keep the Python") only where
//! the Python raises (an `asm` with no instruction at all reaches `state[0]`).
use super::cs;
use super::csource::{blank, splitlines, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, finditer, group, re, slice, Edit};
use super::escape;
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "argument_passthrough_to_callees";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const REGISTERS: [&str; 4] = ["$a0", "$a1", "$a2", "$a3"];
pub const STORES: [&str; 12] = ["sb", "sh", "sw", "sd", "swl", "swr", "sdl", "sdr", "swc1", "sdc1", "sc", "scd"];
pub const NO_WRITE_EXTRA: [&str; 17] = ["nop", "mult", "multu", "div", "divu", "dmult", "dmultu", "ddiv", "ddivu", "mtlo", "mthi", "mtc1", "dmtc1", "ctc1", "teq", "tne", "break"];
pub const NO_WRITE_EXTRA2: [&str; 3] = ["syscall", "cache", "sync"];

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn conditional(op: &str) -> bool {
    re(r"b(?:eq|ne|lez|gtz|ltz|gez|eqz|nez|c1t|c1f)l?$").match_at(&ch(op), 0).is_some()
}

pub fn program(asm: &[char]) -> (Vec<(String, String)>, BTreeMap<String, usize>) {
    let mut instructions = vec![];
    let mut labels = BTreeMap::new();
    let label_re = re(r"\s*([.\w$]+):\s*$");
    let line_re = re(r"\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    for line in splitlines(asm) {
        if let Some(l) = label_re.match_at(line, 0) {
            labels.insert(st(group(line, &l, 1)), instructions.len());
            continue;
        }
        if let Some(f) = line_re.match_at(line, 0) {
            let s = st(strip(line));
            if !(s.starts_with('.') || s.starts_with("glabel") || s.starts_with("endlabel")) {
                instructions.push((st(group(line, &f, 1)), st(strip(group(line, &f, 2)))));
            }
        }
    }
    (instructions, labels)
}

/// The argument registers `op` writes itself, as a bit set over `$a0..$a3`.
pub fn kills(op: &str, operands: &str) -> u8 {
    if op == "jal" || op == "jalr" || STORES.contains(&op) || NO_WRITE_EXTRA.contains(&op) || NO_WRITE_EXTRA2.contains(&op)
        || conditional(op) || op == "b" || op == "j" || op == "jr"
    {
        return 0;
    }
    let first = st(strip(&ch(operands.split(',').next().unwrap())));
    REGISTERS.iter().position(|r| *r == first).map_or(0, |i| 1u8 << i)
}

/// `incoming_sites(asm)`: `{callee: [{argument index}, ...]}` in insertion order, each set a bit mask; `Err`: the Python raises.
pub fn incoming_sites(asm: &[char]) -> R<Vec<(String, Vec<u8>)>> {
    let (instructions, labels) = program(asm);
    let count = instructions.len();
    let mut successors: Vec<Vec<usize>> = (0..count).map(|i| if i + 1 < count { vec![i + 1] } else { vec![] }).collect();
    for index in 0..count {
        let (op, operands) = &instructions[index];
        if index + 1 >= count {
            continue;
        }
        let target = st(strip(&ch(operands.split(',').last().unwrap())));
        if ["bltzal", "bgezal", "bltzall", "bgezall"].contains(&op.as_str()) {
            return Ok(vec![]);
        }
        if op == "j" || op == "b" || conditional(op) {
            let Some(&to) = labels.get(&target) else { return Ok(vec![]) };
            if conditional(op) && op.ends_with('l') && index + 2 < count {
                successors[index] = vec![index + 1, index + 2];
                successors[index + 1] = vec![to];
                continue;
            }
            let mut next = vec![to];
            if op != "j" && op != "b" && index + 2 < count {
                next.push(index + 2);
            }
            successors[index + 1] = next;
        } else if op == "jr" {
            if st(strip(&ch(operands))) != "$ra" {
                return Ok(vec![]);
            }
            successors[index + 1] = vec![];
        }
    }
    if count == 0 {
        return Err(());
    }
    let mut state: Vec<Option<u8>> = vec![None; count];
    state[0] = Some(0b1111);
    let mut seen: BTreeMap<usize, u8> = BTreeMap::new();
    let mut work = vec![0usize];
    while let Some(index) = work.pop() {
        let (op, operands) = &instructions[index];
        let mut after = state[index].unwrap() & !kills(op, operands);
        if index >= 1 && (instructions[index - 1].0 == "jal" || instructions[index - 1].0 == "jalr") {
            if instructions[index - 1].0 == "jal" {
                seen.insert(index - 1, after);
            }
            after = 0;
        }
        for &following in &successors[index] {
            if following >= count {
                return Err(()); // a label past the last instruction: the Python's `state[following]` raises
            }
            let merged = match state[following] {
                None => after,
                Some(s) => s & after,
            };
            if Some(merged) != state[following] {
                state[following] = Some(merged);
                work.push(following);
            }
        }
    }
    let mut sites: Vec<(String, Vec<u8>)> = vec![];
    for (&index, &regs) in &seen {
        let callee = &instructions[index].1;
        match sites.iter_mut().find(|s| &s.0 == callee) {
            Some(s) => s.1.push(regs),
            None => sites.push((callee.clone(), vec![regs])),
        }
    }
    let callees: Vec<&String> = instructions.iter().filter(|(op, _)| op == "jal").map(|(_, o)| o).collect();
    Ok(sites.into_iter().filter(|(c, found)| found.len() == callees.iter().filter(|x| **x == c).count()).collect())
}

/// `incoming_calls(asm)`: `{callee: {argument index}}` for each callee `jal`ed exactly once (bit masks).
pub fn incoming_calls(asm: &[char]) -> R<Vec<(String, u8)>> {
    Ok(incoming_sites(asm)?.into_iter().filter(|(_, s)| s.len() == 1).map(|(c, s)| (c, s[0])).collect())
}

pub fn parameters(part: &View) -> Option<Vec<(Text, usize)>> {
    let head = &part.clean[..part.opening];
    let open = head.iter().rposition(|&c| c == '(')?;
    let closing = head.iter().rposition(|&c| c == ')')?;
    let signature = strip(slice(&part.source, open + 1, closing)).to_vec();
    if signature.is_empty() || signature == ch("void") {
        return Some(vec![]);
    }
    let mut out: Vec<(Text, usize)> = vec![];
    let param = re(r"([\w\s]+?[\s*]+)(arg([0-3]))$");
    let integer = re(r"(?:(?:un)?signed\s+)?(?:[su](?:8|16|32)|char|short|int|long|M2C_UNK(?:8|16|32)?)$");
    for piece in signature.split(|&c| c == ',') {
        let squashed = collapse(strip(piece));
        let Some(found) = param.match_at(&squashed, 0) else { return None };
        let kind = strip(group(&squashed, &found, 1)).to_vec();
        if !kind.contains(&'*') && integer.match_at(&kind, 0).is_none() {
            return None;
        }
        out.push((kind, (group(&squashed, &found, 3)[0] as u8 - b'0') as usize));
    }
    let indexes: Vec<usize> = out.iter().map(|x| x.1).collect();
    let mut sorted = indexes.clone();
    sorted.sort();
    sorted.dedup();
    if indexes != sorted {
        return None;
    }
    Some(out)
}

fn collapse(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `_written(body, parameter)`.
pub fn written(body: &[char], parameter: &[char]) -> bool {
    let n = esc(parameter);
    re(&format!(r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(body, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)")).search(body, 0).is_some()
        || re(&format!(r"(?&)\s*{n}\b")).search(body, 0).is_some()
}

pub fn prototyped(callee: &[char], text: &[char]) -> bool {
    re(&format!(r"\b{}\s*\(([^()]*)\)\s*;", esc(callee))).find_all(text).iter().any(|f| !strip(group(text, f, 1)).is_empty())
}

/// `variants(source, name, asm=None, arch=None, header='')`; `Err`: keep the Python.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>, arch: Option<&[char]>, header: &[char]) -> R<Vec<(String, Text)>> {
    if let Some(a) = arch {
        if a != &ch("mips")[..] {
            return Ok(vec![]);
        }
    }
    let asm = match asm {
        Some(a) if !a.is_empty() => a,
        _ => return Ok(vec![]),
    };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(parameters) = parameters(&part) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body_at = part.opening + 1;
    let body = slice(clean, body_at, part.end - 1);
    if parameters.iter().any(|(_, i)| written(body, &ch(&format!("arg{i}")))) {
        return Ok(vec![]);
    }
    let incoming = incoming_calls(asm)?;
    let mut outside = blank(header);
    outside.push('\n');
    outside.extend_from_slice(&clean[..part.opening]);
    outside.extend_from_slice(&clean[part.end.min(clean.len())..]);
    let mut sites: Vec<(String, usize, usize)> = vec![];
    for hit in re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(body) {
        let callee = group(body, &hit, 1);
        let opening = body_at + hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '(', ')').filter(|&e| e != 0) else { continue };
        let cs_ = st(callee);
        if !strip(slice(clean, opening + 1, end - 1)).is_empty() || ["if", "while", "for", "switch", "return", "sizeof"].contains(&cs_.as_str()) {
            continue;
        }
        if !incoming.iter().any(|(c, _)| *c == cs_) || prototyped(callee, &outside) {
            continue;
        }
        sites.push((cs_, opening + 1, end - 1));
    }
    if sites.is_empty() {
        return Ok(vec![]);
    }
    let regs_of = |c: &str| incoming.iter().find(|(x, _)| x == c).unwrap().1;
    let mut reach = 0usize;
    while reach < REGISTERS.len() && sites.iter().all(|(c, _, _)| regs_of(c) & (1 << reach) != 0) {
        reach += 1;
    }
    let lowest = parameters.iter().map(|(_, i)| i + 1).max().unwrap_or(1);
    let head = &part.clean[..part.opening];
    let sig_at = head.iter().rposition(|&c| c == '(').unwrap() + 1;
    let sig_end = head.iter().rposition(|&c| c == ')').unwrap();
    let mut kinds: BTreeMap<usize, Text> = BTreeMap::new();
    for (k, i) in &parameters {
        kinds.insert(*i, k.clone());
    }
    let mut out: Vec<Text> = vec![];
    for count in lowest..=reach {
        let declare = |index: usize| -> String {
            let kind = kinds.get(&index).cloned().unwrap_or_else(|| ch("s32"));
            format!("{}{}arg{index}", st(&kind), if kind.last() == Some(&'*') { "" } else { " " })
        };
        let names = (0..count).map(|i| format!("arg{i}")).collect::<Vec<_>>().join(", ");
        let mut changes: Vec<Edit> = vec![(sig_at, sig_end, ch(&(0..count).map(declare).collect::<Vec<_>>().join(", ")))];
        for (_, start, stop) in &sites {
            changes.push((*start, *stop, ch(&names)));
        }
        let text = edit(source, &changes);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out.truncate(LIMIT);
    Ok(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_passthrough_to_callees.variants" => {
            let asm = if a[2] == "none" { None } else { Some(text(a[2])) };
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = variants(&text(a[0]), &text(a[1]), asm.as_deref(), arch.as_deref(), &text(a[4])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
