//! symbol_low_half_offset.py: an offset that is the low half of the symbol's own address, written as 0.
//! Returns `None` (`"ni"`) when `int(..., 0)` in Python raises `ValueError` on a leading-zero decimal literal (e.g. `010`,
//! `-010`, `08`) or overflows `i128`, preserving Python's short-circuit order (`_is_low_half` before `_seen_raw`, and early
//! exit on `%hi(symbol)` absence or the first matching `_RAW` access).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{contains, digit_value, finditer, group, py_int, re, Edit};
use super::wave10_p_util::{gn, gspan};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "symbol_low_half_offset";
const LIMIT: usize = 6;
const NUMBER: &str = r"(?P<k>-?\s*(?:0[xX][0-9A-Fa-f]+|\d+))";
const SYMBOL: &str = r"(?P<symbol>[A-Za-z_]\w*)";

fn int0_chars(t: &[char]) -> Option<i128> {
    let clean: Vec<char> = t.iter().copied().filter(|&c| !py_isspace(c)).collect();
    if clean.is_empty() {
        return None;
    }
    let body = if clean[0] == '-' { &clean[1..] } else { &clean[..] };
    if body.len() > 1 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') {
        return py_int(&clean, 16);
    }
    if body.len() > 1 && digit_value(body[0]) == Some(0) && body.iter().any(|&c| digit_value(c) != Some(0)) {
        return None;
    }
    py_int(&clean, 10)
}

fn is_low_half(offset: i128, address: u32) -> bool {
    let low = (address & 0xFFFF) as i128;
    let signed_low = if (low & 0x8000) != 0 { low - 0x10000 } else { low };
    offset != 0 && (offset == low || offset == signed_low)
}

fn seen_raw(asm: &[char], symbol: &[char], offset: i128) -> Option<bool> {
    let sym_str: String = symbol.iter().collect();
    if !contains(asm, &format!("%hi({sym_str})")) {
        return Some(false);
    }
    let raw_re = re(r"\b(?:l[bhw]u?|s[bhw]|[ls][wd]c1)\s+\$\w+\s*,\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))\(\$\w+\)");
    for hit in raw_re.find_all(asm) {
        let val = int0_chars(group(asm, &hit, 1))?;
        if (val & 0xFFFF) == (offset & 0xFFFF) {
            return Some(true);
        }
    }
    Some(false)
}

/// A global the user renamed carries no address: the listing proves the offset when the register that holds
/// `%hi(symbol)` serves a `%lo(symbol)` access and later a raw `K($r)` one, without being written in between.
fn held_raw(asm: &[char], symbol: &[char], offset: i128) -> bool {
    let sym: String = symbol.iter().collect();
    let asm: String = asm.iter().collect();
    let comments = re(r"/\*.*?\*/");
    let mut held: Vec<(String, bool)> = Vec::new();
    for line in asm.lines() {
        let line: Vec<char> = line.chars().collect();
        let line: String = super::csource::sub(&comments, &line, &cs(" ")).iter().collect();
        let mut words = line.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty());
        let Some(op) = words.next() else { continue };
        let operands: Vec<&str> = words.collect();
        let access = matches!(op, "lb" | "lbu" | "lh" | "lhu" | "lw" | "lwc1" | "ldc1" | "sb" | "sh" | "sw" | "swc1" | "sdc1");
        let rest = operands.get(1..).map(|r| r.join("")).unwrap_or_default();
        if access {
            if let Some(open) = rest.rfind('(') {
                let base = rest[open + 1..].trim_end_matches(')');
                let value = &rest[..open];
                if let Some(entry) = held.iter_mut().find(|h| h.0 == base) {
                    if value == format!("%lo({sym})") {
                        entry.1 = true;
                    } else if entry.1 {
                        let chars: Vec<char> = value.chars().collect();
                        if int0_chars(&chars).is_some_and(|v| (v & 0xFFFF) == (offset & 0xFFFF)) {
                            return true;
                        }
                    }
                }
            }
            if op.starts_with('s') {
                continue;
            }
        }
        // anything else that names a register first writes it
        if let Some(first) = operands.first() {
            held.retain(|h| h.0 != *first);
            if op == "lui" && operands.get(1) == Some(&format!("%hi({sym})").as_str()) {
                held.push((first.to_string(), false));
            }
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let field_re = re(&format!(r"(?<!\w)M2C_FIELD\(\s*&\s*{SYMBOL}\s*,[^,;()]*\*\s*,\s*{NUMBER}\s*\)"));
    let cast_re = re(&format!(r"\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&\s*{SYMBOL}\s*\+\s*{NUMBER}(?=\s*\))"));
    let mut uses: Vec<Edit> = Vec::new();
    for pattern in [&field_re, &cast_re] {
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let k_text = gn(&part.clean, &hit, pattern, "k");
            let offset = int0_chars(&k_text)?;
            let symbol = gn(&part.clean, &hit, pattern, "symbol");
            let spelled: String = symbol.iter().collect();
            let address = spelled
                .strip_prefix("D_")
                .filter(|a| a.len() == 8)
                .and_then(|a| u32::from_str_radix(a, 16).ok());
            let proven = match address {
                Some(address) => is_low_half(offset, address) && (asm.is_empty() || seen_raw(asm, &symbol, offset)?),
                None => offset != 0 && held_raw(asm, &symbol, offset),
            };
            if !proven {
                continue;
            }
            let (ks, ke) = gspan(&hit, pattern, "k").unwrap();
            uses.push((ks, ke, cs("0")));
        }
    }
    if uses.is_empty() {
        return Some(vec![]);
    }
    uses.sort();
    let mut choices: Vec<Vec<Edit>> = Vec::new();
    choices.push(uses.clone());
    if uses.len() > 1 {
        for u in uses {
            choices.push(vec![u]);
        }
    }
    choices.truncate(LIMIT);
    Some(choices.into_iter().map(|c| (FAMILY.to_string(), edit(source, &c))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_low_half_offset.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod renamed_tests {
    use super::*;

    #[test]
    fn a_renamed_global_is_proven_by_the_register_holding_its_hi() {
        let source = cs("void f(void) {\n    M2C_FIELD(&gState, s32 *, 0x6114) = 1;\n}\n");
        let asm = cs("lui $a3, %hi(gState)\nlw $v1, %lo(gState)($a3)\nsw $v1, 0x6114($a3)\n");
        let out = variants(&source, &cs("f"), &asm).unwrap();
        assert!(out[0].1.iter().collect::<String>().contains("M2C_FIELD(&gState, s32 *, 0) = 1;"));
        let rewritten = cs("lui $a3, %hi(gState)\nlw $v1, %lo(gState)($a3)\naddiu $a3, $a3, 4\nsw $v1, 0x6114($a3)\n");
        assert!(variants(&source, &cs("f"), &rewritten).unwrap().is_empty());
    }
}
