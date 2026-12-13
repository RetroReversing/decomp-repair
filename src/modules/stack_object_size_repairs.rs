//! stack_object_size_repairs.py: stack objects as big as the target's frame says they are. Public: `saved_floor`,
//! `variants`, `record_variants`. Complete for every argument except where Python's `int(text, 0)` raises (a decimal with
//! a leading zero) or a number exceeds an `i128`: those return `None` and dispatch hands back (`ni`).
use super::csource::{blank, find, splitlines, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, splice, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "stack_object_size";

fn t(x: &[char]) -> String { x.iter().collect() }

fn int0(text: &[char]) -> Option<i128> {
    if text.len() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') { return py_int(&text[2..], 16) }
    if !text.iter().all(|c| c.is_ascii_digit()) { return None }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') { return None }
    py_int(text, 10)
}

/// `saved_floor(asm)`: the lowest stack offset the prologue saves a register at; outer `None`: Python raises.
pub fn saved_floor(asm: &[char]) -> Option<Option<i128>> {
    let frame = re(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)");
    let saved = re(r"\b(?:sw|sd|sdc1)\s+\$(?:s\d|ra|fp|f2\d|f3\d)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)");
    let lines = splitlines(asm);
    for (i, line) in lines.iter().enumerate() {
        if let Some(f) = frame.search(line, 0) {
            let mut slots: Vec<i128> = vec![];
            for l in &lines[i..(i + 24).min(lines.len())] {
                if let Some(m) = saved.search(l, 0) { slots.push(int0(group(l, &m, 1))?) }
            }
            return Some(Some(match slots.iter().min() { Some(&m) => m, None => int0(group(line, &f, 1))? }));
        }
    }
    Some(None)
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let span = find(source, name);
    let floor = saved_floor(asm)?;
    let (Some(span), Some(floor)) = (span, floor) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e > 0 => e, _ => return Some(vec![]) };
    let body = &clean[opening..end];
    // dict by name: later matches override the value, the first position stays
    let decl_re = re_m(r"^[ \t]*([A-Za-z_][\w ]*?)\s+(sp([0-9A-Fa-f]+))\s*;[ \t]*\n");
    let mut declared: Vec<(Text, Vec<Option<usize>>)> = vec![];
    for m in decl_re.find_all(body) {
        let n = group(body, &m, 2).to_vec();
        match declared.iter_mut().find(|d| d.0 == n) { Some(d) => d.1 = m, None => declared.push((n, m)) }
    }
    if declared.is_empty() { return Some(vec![]) }
    let mut offsets: Vec<(i128, Text)> = vec![];
    for (n, m) in &declared { offsets.push((py_int(group(body, m, 3), 16)?, n.clone())) }
    offsets.sort();
    let mut edits: Vec<Edit> = vec![];
    for (i, (offset, local)) in offsets.iter().enumerate() {
        let bound = if i + 1 < offsets.len() { offsets[i + 1].0 } else { floor };
        let size = bound - offset;
        let le = t(local);
        let uses = re(&format!(r"((?&)\s*)?\b{le}\b")).find_all(body);
        if size <= 4 || uses.len() < 2 || uses[1..].iter().any(|u| u[2].is_none() || u[2] == u[3]) { continue }
        let decl = &declared.iter().find(|d| &d.0 == local).unwrap().1;
        edits.push((opening + decl[2].unwrap(), opening + decl[5].unwrap(), cs(&format!("u8 {le}[0x{size:X}]"))));
        for m in re(&format!(r"(?&)\s*{le}\b")).find_all(body) { edits.push((opening + m[0].unwrap(), opening + m[1].unwrap(), local.clone())) }
    }
    if edits.is_empty() { return Some(vec![]) }
    edits.sort();
    edits.reverse();
    let text = splice(source.to_vec(), &edits);
    let mut result = vec![(FAMILY.to_string(), text.clone())];
    let padding = re_m(r"^[ \t]*(?:/\*[^*]*\*/[ \t]*\n[ \t]*)?char\s+__repair_stack_padding\s*\[[^\]]*\]\s*;[ \t]*\n");
    let stripped = match padding.search(&text, 0) {
        Some(m) => { let mut o = text[..m[0].unwrap()].to_vec(); o.extend_from_slice(&text[m[1].unwrap()..]); o }
        None => text.clone(),
    };
    if stripped != text { result.insert(0, (FAMILY.to_string(), stripped)) }
    Some(result)
}

/// `record_variants(source, name, asm, header='')`.
pub fn record_variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    if asm.is_empty() { return Some(vec![]) }
    let mut addresses: BTreeSet<i128> = BTreeSet::new();
    for m in re(r"\baddiu\s+\$a[0-3]\s*,\s*\$sp\s*,\s*(0x[0-9a-fA-F]+|\d+)\b").find_all(asm) { addresses.insert(int0(group(asm, &m, 1))?); }
    if addresses.is_empty() { return Some(vec![]) }
    let floor = saved_floor(asm)?;
    let Some(floor) = floor else { return Some(vec![]) };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    for token in ["__repair_record_prefix", "__repair_record_bytes"] {
        if super::pattern_repairs::contains(&both, token) { return Some(vec![]) }
    }
    let start = part.opening + 1;
    let body = part.body();
    let mut result: Vec<(String, Text)> = vec![];
    let decl_re = re_m(r"^[ \t]*(s8|u8|s16|u16|s32|u32)[ \t]+(sp([0-9A-Fa-f]+));[ \t]*$");
    for decl in decl_re.find_all(body) {
        let offset = py_int(group(body, &decl, 3), 16)?;
        let kind = t(group(body, &decl, 1));
        let local = group(body, &decl, 2).to_vec();
        let width: i128 = match kind.as_str() { "s8" | "u8" => 1, "s16" | "u16" => 2, _ => 4 };
        if !addresses.contains(&offset) || offset >= floor || offset % width != 0 { continue }
        let previous = &body[..decl[0].unwrap()];
        if previous.iter().filter(|&&c| c == '{').count() != previous.iter().filter(|&&c| c == '}').count() { continue }
        let mut slots: BTreeSet<i128> = BTreeSet::new();
        for m in re(r"\bsp([0-9A-Fa-f]+)\b").find_all(body) { slots.insert(py_int(group(body, &m, 1), 16)?); }
        let stop = slots.iter().copied().filter(|&o| offset < o && o < floor).min().unwrap_or(floor);
        let size = stop - offset;
        if size % width != 0 || !(width < size && size <= 128) { continue }
        let ops = match width { 1 => "sb|lb|lbu", 2 => "sh|lh|lhu", _ => "sw|lw" };
        let access = re(&format!(r"\b(?:{ops})\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)"));
        let mut seen: BTreeSet<i128> = BTreeSet::new();
        for m in access.find_all(asm) { seen.insert(int0(group(asm, &m, 1))?); }
        if !seen.contains(&offset) { continue }
        let le = t(&escape(&local));
        let token = re(&format!(r"\b{le}\b"));
        let mut hay = header.to_vec();
        hay.push('\n');
        hay.extend_from_slice(&part.clean);
        if re_m(&format!(r"^\s*#\s*define\s+{le}\b")).search(&hay, 0).is_some() { continue }
        let uses = token.find_all(body);
        if uses.len() < 3 || re(&format!(r"(?&)\s*{le}\b")).search(body, 0).is_none() { continue }
        let member = re(r"(?:\.|->)\s*$");
        if uses.iter().any(|u| member.search(&body[..u[0].unwrap()], 0).is_some()) { continue }
        if re(&format!(r"\b[A-Za-z_]\w*\s+\**{le}\s*(?=[;=,\[])")).find_all(body).len() != 1 { continue }
        let new = format!("struct {{ {kind} __repair_record_prefix; u8 __repair_record_bytes[{}]; }} {};", size - width, t(&local));
        let mut edits: Vec<Edit> = vec![(start + decl[2].unwrap(), start + decl[1].unwrap(), cs(&new))];
        for u in &uses {
            if u[0].unwrap() != decl[4].unwrap() {
                edits.push((start + u[0].unwrap(), start + u[1].unwrap(), cs(&format!("{}.__repair_record_prefix", t(&local)))));
            }
        }
        result.push(("stack_record_extent".to_string(), edit(source, &edits)));
        if result.len() >= 4 { break }
    }
    let _ = (strip, finditer);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_object_size_repairs.saved_floor" => Some(match saved_floor(&text(a[0])) {
            None => "ni".to_string(),
            Some(v) => opt(v, |x| i(x)),
        }),
        "stack_object_size_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        "stack_object_size_repairs.record_variants" => Some(match record_variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}
