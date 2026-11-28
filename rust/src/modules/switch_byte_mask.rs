//! switch_byte_mask.py: a switch on a byte read into a wider local, with and without the `& 0xFF`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "switch_byte_mask";
const WIDE: &str = r"(?:s32|u32|int|unsigned(?:\s+int)?|long|s16|u16|short)";
const BYTE_POINTER: &str = r"(?:u8|unsigned\s+char|M2C_UNK8)";

type Text = Vec<char>;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_byte_sources(text)`: names of the byte pointers and arrays declared.
fn byte_sources(text: &[char]) -> BTreeSet<Text> {
    let mut out = BTreeSet::new();
    for p in [format!(r"\b{BYTE_POINTER}\s*\*\s*({IDENT})"), format!(r"\b{BYTE_POINTER}\s+({IDENT})\s*\[")] {
        for m in re(&p).find_all(text) {
            out.insert(group(text, &m, 1).to_vec());
        }
    }
    out
}

fn byte_valued(variable: &[char], body: &[char], sources: &BTreeSet<Text>) -> bool {
    let name: String = escape(variable).iter().collect();
    let bad = re(&format!(
        r"(?<![\w.>]){name}\s*(?:[+\-*/%&|^]|<<|>>)=|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)"
    ));
    if bad.search(body, 0).is_some() {
        return false;
    }
    let assigned = re(&format!(r"(?<![\w.>])\s*{name}\s*=(?!=)\s*([^;]*);")).find_all(body);
    if assigned.is_empty() {
        return false;
    }
    let deref = re(&format!(r"(?:\*\s*({IDENT}))\Z"));
    let index = re(&format!(r"(?:({IDENT})\s*\[[^\[\];]+\])\Z"));
    let masked = re(r"(?:\(?[^;]*\)?\s*&\s*0[xX][fF][fF])\Z");
    let cast = re(&format!(r"(?:\(\s*{BYTE_POINTER}\s*\)\s*[^;]+)\Z"));
    for m in assigned {
        let value = strip(group(body, &m, 1));
        if let Some(g) = deref.match_at(value, 0) {
            if sources.contains(group(value, &g, 1)) {
                continue;
            }
        }
        if let Some(g) = index.match_at(value, 0) {
            if sources.contains(group(value, &g, 1)) {
                continue;
            }
        }
        if masked.match_at(value, 0).is_some() || cast.match_at(value, 0).is_some() {
            continue;
        }
        return false;
    }
    true
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let head = &source[..part.opening];
    let signature: &[char] = match head.iter().rposition(|&c| c == '(') {
        Some(at) => &head[at..part.opening],
        None => &[],
    };
    let body = slice(&part.clean, part.opening, part.end);
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(signature);
    all.push('\n');
    all.extend_from_slice(body);
    let sources = byte_sources(&all);
    let wide_rx = re_m(&format!(r"^[ \t]*{WIDE}\s+({IDENT})\s*;"));
    let wide: BTreeSet<Text> = wide_rx.find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let switch = re(&format!(r"\bswitch\s*\(\s*(?P<var>{IDENT})\s*(?P<mask>&\s*0[xX][fF][fF])?\s*\)"));
    let (g_var, g_mask) = (switch.names["var"], switch.names["mask"]);
    let mut found = vec![];
    for hit in finditer(&switch, body, 0, body.len()) {
        let variable = group(body, &hit, g_var);
        if !wide.contains(variable) || !byte_valued(variable, body, &sources) {
            continue;
        }
        let (s0, e0) = span(&hit, 0);
        let v: String = variable.iter().collect();
        let text = if hit[2 * g_mask].is_some() { format!("switch ({v})") } else { format!("switch ({v} & 0xFF)") };
        found.push((cs(FAMILY), edit(source, &[(part.opening + s0, part.opening + e0, cs(&text))])));
    }
    found.truncate(4);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_byte_mask.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
