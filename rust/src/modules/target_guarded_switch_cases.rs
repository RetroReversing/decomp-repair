//! target_guarded_switch_cases.py: recover a guarded selector switch with its no-op controller cases.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::volatile_read_inline_repairs::int0;
use super::{cs, escape, rx};
use crate::pyre::{DOTALL, IGNORECASE};

const FAMILY: &str = "target_guarded_switch_cases";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_witness(asm)`: the target compares against 20, 28 and 92.
pub fn witness(asm: &[char]) -> bool {
    let lines = super::csource::sub(&re(r"/\*.*?\*/"), asm, &[]);
    [20, 28, 92].iter().all(|n| {
        let p = format!(r"\bsltiu?\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:0x{:x}|{})\b", n, n);
        rx(&[&cs(&p)], IGNORECASE).search(&lines, 0).is_some()
    })
}

/// `_block(clean, opening, end)`.
fn block(clean: &[char], opening: usize, end: usize) -> Option<usize> {
    if opening >= end || clean.get(opening) != Some(&'{') { return None; }
    close(clean, opening, '{', '}').filter(|&f| f <= end)
}

fn fullmatch_s(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(&format!(r"(?:{p})\Z"))], DOTALL).match_at(t, 0)
}

/// `variants(source, name, asm, header='')`; outer `None`: Python's `int(label, 0)` would raise (a decimal case label
/// with a leading zero).
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !witness(asm) || re(r"\b(?:goto|volatile|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let pattern = re(&format!(r"\bif\s*\(\s*({IDENT})\s*<\s*(?:0x1[cC]|28)\s*\)\s*\{{"));
    let clean = &part.clean;
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let var = group(clean, &m, 1).to_vec();
        let v = esc(&var);
        let mut context = source.to_vec();
        context.push('\n');
        context.extend_from_slice(header);
        let before = slice(clean, part.opening, ms);
        let Some(declaration) = re_m(&format!(r"^\s*(s32|int|u8|u32)\s+{v}\s*;")).search(before, 0) else { continue };
        let dt = esc(group(before, &declaration, 1));
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{v}|{dt})\b")).search(&context, 0).is_some() { continue; }
        if re(&format!(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b{dt}\s*;")).search(&context, 0).is_some() { continue; }
        let left_open = me - 1;
        let Some(left_end) = block(clean, left_open, part.end) else { continue };
        let inner = slice(clean, left_open + 1, left_end - 1);
        let Some(low) = fullmatch_s(&format!(r"\s*if\s*\(\s*{v}\s*<\s*(?:0x14|20)\s*\)\s*switch\s*\(\s*{v}\s*\)\s*\{{(.*)\}}\s*"), inner) else { continue };
        let low_body = group(inner, &low, 1);
        if re(r"\bdefault\s*:").search(low_body, 0).is_some() { continue; }
        let labels = re(r"\bcase\s+(0[xX][0-9a-fA-F]+|\d+)\s*:").find_all(low_body);
        let mut set: Vec<i128> = vec![];
        for l in &labels {
            let n = int0(group(low_body, l, 1)).ok()?;
            if !set.contains(&n) { set.push(n); }
        }
        set.sort();
        if set != [7, 10, 16] || labels.len() != 3 { continue; }
        let Some(nxt) = re(&format!(r"\s*else\s+if\s*\(\s*{v}\s*!=\s*(?:0x5[bB]|91)\s*\)\s*\{{")).match_at(slice(clean, left_end, part.end), 0) else { continue };
        let high_open = left_end + nxt[1].unwrap() - 1;
        let Some(high_end) = block(clean, high_open, part.end) else { continue };
        let hinner = slice(clean, high_open + 1, high_end - 1);
        let branch = fullmatch_s(&format!(r"\s*if\s*\(\s*{v}\s*==\s*(?:0x40|64)\s*\)\s*\{{(.*)\}}\s*"), hinner);
        let tail = re(r"\s*else\s*\{").match_at(slice(clean, high_end, part.end), 0);
        let (Some(branch), Some(tail)) = (branch, tail) else { continue };
        let last_open = high_end + tail[1].unwrap() - 1;
        let Some(last_end) = block(clean, last_open, part.end) else { continue };
        let mut both = group(hinner, &branch, 1).to_vec();
        both.extend_from_slice(slice(clean, last_open + 1, last_end - 1));
        if re(r"\b(?:break|continue|case|default)\b").search(&both, 0).is_some() { continue; }
        let low_base = left_open + 1 + low[2].unwrap();
        let low_text = slice(source, low_base, low_base + low_body.len()).to_vec();
        let branch_base = high_open + 1 + branch[2].unwrap();
        let branch_text = slice(source, branch_base, branch_base + group(hinner, &branch, 1).len()).to_vec();
        let last_text = slice(source, last_open + 1, last_end - 1).to_vec();
        let line_start = (rfind_char(source, '\n', ms) + 1) as usize;
        let ind: String = slice(source, line_start, ms).iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        for include_93 in [false, true] {
            let mut numbers: Vec<i32> = (20..28).collect();
            if include_93 { numbers.push(93); }
            let labels: String = numbers.iter().map(|n| format!("{ind}    case {n}:\n")).collect();
            let mut text = cs("switch (");
            text.extend_from_slice(&var);
            text.extend(cs(") {"));
            text.extend_from_slice(&low_text);
            text.extend(cs(&format!("{labels}{ind}        break;\n{ind}    case 0x40: {{")));
            text.extend_from_slice(&branch_text);
            text.extend(cs(&format!("{ind}    }} break;\n{ind}    case 0x5B: {{")));
            text.extend_from_slice(&last_text);
            text.extend(cs(&format!("{ind}    }} break;\n{ind}}}")));
            result.push((FAMILY.to_string(), edit(source, &[(ms, last_end, text)])));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_guarded_switch_cases.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        "target_guarded_switch_cases._witness" => Some(b(witness(&text(a[0])))),
        _ => None,
    }
}
