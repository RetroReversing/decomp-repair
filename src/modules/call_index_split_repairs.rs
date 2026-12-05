//! call_index_split_repairs.py: a table element's index computed before a call, the element itself read through the table
//! after it. Texts are `&[char]`, every index a code-point offset. Outer `None` of `variants`: a decimal multiplier
//! with leading zeros (`04`), where Python's `int(text, 0)` raises, or a function span without `{` (keep the Python).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "pointer_index_after_call";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn size_of(elem: &[char]) -> Option<u128> {
    let e: String = elem.iter().collect();
    Some(match e.as_str() {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn assigned(name: &str, text: &[char]) -> bool {
    re(&format!(
        r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)"
    )).search(text, 0).is_some()
}

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `int(text, 0)` for `\d+` or `0x...`; `None`: Python raises (leading zeros) or the number is huge.
fn int0(t: &[char]) -> Option<u128> {
    let v: String = t.iter().collect();
    if v.len() > 1 && (v.starts_with("0x") || v.starts_with("0X")) { return u128::from_str_radix(&v[2..], 16).ok(); }
    if v.len() > 1 && v.starts_with('0') && v.chars().any(|c| c != '0') { return None; }
    v.parse().ok()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    if clean.windows(14).any(|w| w == &cs("__repair_index")[..]) { return Some(vec![]); }
    let decl_re = re_m(&format!(r"^[ \t]*(?:(?:unsigned|signed)\s+)?({IDENT})\s*\*\s*({IDENT})\s*;[ \t]*\n"));
    let region = slice(&clean, opening, end);
    let mut result = vec![];
    for decl in finditer(&decl_re, region, 0, region.len()) {
        let elem = group(region, &decl, 1).to_vec();
        let ptr: String = group(region, &decl, 2).iter().collect();
        let Some(size) = size_of(&elem) else { continue };
        let assign_re = re_m(&format!(
            r"^([ \t]*){ptr}\s*=\s*\(\s*\(([^;]*?)\)\s*\*\s*(\d+|0x[0-9a-fA-F]+)\s*\)\s*\+\s*({IDENT})\s*;[ \t]*\n"));
        let Some(assign) = assign_re.search(&clean[..end], opening) else { continue };
        let k = int0(group(&clean, &assign, 3))?;
        let ptr_assigns = re(&format!(r"(?<![\w*.>]){ptr}\s*=(?!=)")).find_all(region).len();
        if k != size || ptr_assigns != 1 { continue; }
        let (a0, a1) = span(&assign, 0);
        let after = slice(&clean, a1, end);
        let uses = re(&format!(r"(?<![\w.>]){ptr}\b")).find_all(after);
        if uses.is_empty() || uses.iter().any(|m| after[m[0].unwrap().saturating_sub(1)] != '*') { continue; }
        let first = a1 + uses[0][0].unwrap();
        if re(&format!(r"{IDENT}\s*\(")).search(slice(&clean, a1, first), 0).is_none() { continue; }
        let (is, ie) = span(&assign, 2);
        let index = slice(source, is, ie).to_vec();
        let stripped = sub(&re(r"\b0[xX][0-9a-fA-F]+\b"), &index, &[]);
        let names: BTreeSet<Text> = re(&format!(r"(?<![\w.]){IDENT}")).find_all(&stripped).iter().map(|m| group(&stripped, m, 0).to_vec()).collect();
        if re(&format!(r"{IDENT}\s*\(|\+\+|--")).search(&index, 0).is_some()
            || names.iter().any(|n| assigned(&n.iter().collect::<String>(), after)) { continue; }
        let sym = group(&clean, &assign, 4);
        let element = join(&[&cs("(("), &elem, &cs(" *) "), sym, &cs(")[__repair_index]")]);
        let tail = sub(&re(&format!(r"\*\s*{ptr}\b")), slice(source, a1, end), &element);
        let (d0, d1) = span(&decl, 0);
        let indent: Text = region[d0..d1].iter().take_while(|c| crate::scan::py_isspace(**c)).copied().collect();
        let text = join(&[
            slice(source, 0, opening + d0), &indent, &cs("s32 __repair_index;\n"), slice(source, opening + d1, a0),
            group(&clean, &assign, 1), &cs("__repair_index = "), &index, &cs(";\n"), &tail, slice(source, end, source.len()),
        ]);
        result.push((FAMILY.to_string(), text));
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_index_split_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
