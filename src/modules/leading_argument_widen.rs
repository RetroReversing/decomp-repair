//! leading_argument_widen.py: a callee with a prototype, called from several places, that the target hands the caller's own
//! leading argument too. Complete; `None` ("keep the Python") only where the Python raises (an `asm` with no instruction).
use super::argument_passthrough_to_callees::{incoming_sites, kills, parameters, program, written};
use super::cs;
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, group, re, re_m, slice, Edit};
use super::escape;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "leading_argument_widen";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_split(text)`: top-level comma parts, each stripped; a trailing empty part is dropped.
fn split(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut current): (Vec<Text>, i64, Text) = (vec![], 0, vec![]);
    for &c in text {
        if c == ',' && depth == 0 {
            parts.push(strip(&current).to_vec());
            current = vec![];
            continue;
        }
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        current.push(c);
    }
    if !strip(&current).is_empty() {
        parts.push(strip(&current).to_vec());
    }
    parts
}

/// `_unwritten_sites(asm)`.
fn unwritten_sites(asm: &[char]) -> Vec<(String, Vec<u8>)> {
    let (instructions, _) = program(asm);
    if !instructions.iter().any(|(op, operands)| op == "jr" && operands.trim_matches(crate::scan::py_isspace) != "$ra") {
        return vec![];
    }
    let mut wrote = 0u8;
    for (op, operands) in &instructions {
        wrote |= kills(op, operands);
    }
    let kept = !wrote & 0xf;
    let mut sites: Vec<(String, Vec<u8>)> = vec![];
    for (op, operands) in &instructions {
        if op == "jal" {
            match sites.iter_mut().find(|(c, _)| c == operands) {
                Some(e) => e.1.push(kept),
                None => sites.push((operands.clone(), vec![kept])),
            }
        }
    }
    sites
}

/// `variants(source, name, asm=None, arch=None, header='')`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>, arch: Option<&[char]>, header: &[char]) -> R<Vec<(String, Text)>> {
    if let Some(a) = arch {
        if a != &cs("mips")[..] {
            return Ok(vec![]);
        }
    }
    let asm = match asm {
        Some(a) if !a.is_empty() => a,
        _ => return Ok(vec![]),
    };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(parameters) = parameters(&part) else { return Ok(vec![]) };
    if parameters.is_empty() || !parameters.iter().enumerate().all(|(i, p)| p.1 == i) {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end - 1);
    if parameters.iter().any(|(_, i)| written(body, &cs(&format!("arg{i}")))) {
        return Ok(vec![]);
    }
    let mut sites = incoming_sites(asm)?;
    if sites.is_empty() {
        sites = unwritten_sites(asm);
    }
    if sites.is_empty() {
        return Ok(vec![]);
    }
    let preamble = &clean[..part.opening];
    let outside_header = blank(header);
    let kinds: Vec<Text> = parameters.iter().map(|(k, _)| k.clone()).collect();
    let mut calls: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    for hit in re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(body) {
        let callee = group(body, &hit, 1).to_vec();
        if KEYWORDS.contains(&st(&callee).as_str()) || callee == name {
            continue;
        }
        let opening = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '(', ')').filter(|&e| e != 0) else { continue };
        match calls.iter_mut().find(|(c, _)| *c == callee) {
            Some(e) => e.1.push((opening + 1, end - 1)),
            None => calls.push((callee, vec![(opening + 1, end - 1)])),
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (callee, spots) in &calls {
        let Some(found) = sites.iter().find(|(c, _)| *c == st(callee)) else { continue };
        if found.1.len() > spots.len() {
            continue;
        }
        let e = st(&escape(callee));
        if re(&format!(r"\b{e}\s*\(([^()]*)\)\s*;")).find_all(&outside_header).iter().any(|f| !strip(group(&outside_header, f, 1)).is_empty()) {
            continue;
        }
        let protos = re_m(&format!(r"^[ \t]*(?:extern\s+)?[\w ]+?[\s*]+{e}\s*\(([^()]*)\)\s*;")).find_all(preamble);
        if protos.len() != 1 {
            continue;
        }
        let declared = strip(group(preamble, &protos[0], 1)).to_vec();
        if declared.is_empty() || declared == cs("void") || st(&declared).contains("...") {
            continue;
        }
        let count = split(&declared).len();
        if spots.iter().any(|&(a, b)| strip(slice(clean, a, b)).is_empty() || split(slice(clean, a, b)).len() != count) {
            continue;
        }
        if spots.iter().any(|&(a, b)| strip(slice(clean, a, b)).starts_with(&cs("arg0"))) {
            continue;
        }
        let mut reach = 0usize;
        while reach < kinds.len() && reach + count < 4 && found.1.iter().all(|m| m & (1 << reach) != 0) {
            reach += 1;
        }
        for lead in 1..=reach {
            let names: Vec<String> = (0..lead).map(|i| format!("arg{i}")).collect();
            let types: Vec<String> = kinds[..lead].iter().map(|k| st(k)).collect();
            let at = protos[0][2].unwrap();
            let mut changes: Vec<Edit> = vec![(at, at, cs(&format!("{}, ", types.join(", "))))];
            for &(start, _) in spots {
                changes.push((start, start, cs(&format!("{}, ", names.join(", ")))));
            }
            let item = (FAMILY.to_string(), edit(source, &changes));
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leading_argument_widen.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { Some(text(a[2])) } else { None };
            let arch = if a.len() > 3 && a[3] != "none" { Some(text(a[3])) } else { None };
            let header = if a.len() > 4 && a[4] != "none" { text(a[4]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), asm.as_deref(), arch.as_deref(), &header).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
