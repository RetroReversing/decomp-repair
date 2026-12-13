//! shifted_byte_lifetime.py: a byte-times-field product shifted down, plus a high byte shifted up, split into a block with a
//! named temporary.
use super::csource::{blank, find};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "shifted_byte_lifetime";
const IDENT: &str = r"[A-Za-z_]\w*";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='')`; `None` when a shift amount cannot be read as `int` (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let _ = name;
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(source, 0).is_some() || re_m(r"^\s*#").search(source, 0).is_some() {
        return Some(vec![]);
    }
    let vol = re(r"\bvolatile\b[^;{}]*;");
    let names_re = re(r"([A-Za-z_]\w*)\s*(?:\[[^]]*\])?\s*[,;]");
    for decl in vol.find_all(header) {
        let declaration = slice(header, decl[0].unwrap(), decl[1].unwrap());
        for m in names_re.find_all(declaration) {
            let n = group(declaration, &m, 1);
            if re(&format!(r"\b{}\b", esc(n))).search(source, 0).is_some() {
                return Some(vec![]);
            }
        }
    }
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    let byte = format!(r"\(\(u8\s*\*\)\s*(?P<array>{IDENT})\)\s*\[\s*(?P<index>\d+)\s*\]");
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<dst>{IDENT})\s*=\s*\(\(u32\)\s*\(\s*{byte}\s*\*\s*(?P<base>{IDENT})->(?P<factor>{IDENT})\s*\)\s*\)\s*>>\s*(?P<rshift>\d+)\s*;\s*\n[ \t]*(?P=dst)\s*\+=\s*\(\(u8\s*\*\)\s*(?P=array)\)\s*\[\s*(?P<high_index>\d+)\s*\]\s*<<\s*(?P<lshift>\d+)\s*;\s*\n[ \t]*(?P<other>{IDENT})\s*=\s*(?P=array)->(?P<field>{IDENT})\s*;"
    ));
    let local = chars("__repair_shifted_byte");
    let mut out = vec![];
    for m in finditer(&pattern, &clean, opening, end) {
        let g = |k: usize| group(&clean, &m, k);
        let (l, r) = (int0(g(9))?, int0(g(7))?);
        if !(0 < l && l < 24 && 0 < r && r < 32) {
            continue;
        }
        let (start, stop) = span(&m, 0);
        let body = slice(&clean, opening, start);
        let (dst, other) = (g(2), g(10));
        if ![dst, other].iter().all(|v| re(&format!(r"\bu32\s+{}\s*;", esc(v))).search(body, 0).is_some()) {
            continue;
        }
        let whole = slice(&clean, opening, end);
        let amp = format!(r"(?&)\s*\b(?:{}|{})\b", dst.iter().collect::<String>(), other.iter().collect::<String>());
        if dst == other || re(&amp).search(whole, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&local))).search(whole, 0).is_some() {
            continue;
        }
        let i = g(1);
        let (array, index, base, factor, high_index, field) = (g(3), g(4), g(5), g(6), g(8), g(11));
        let bytev = cat(&[&chars("((u8 *) "), array, &chars(")["), index, &chars("]")]);
        let high = cat(&[&chars("((u8 *) "), array, &chars(")["), high_index, &chars("]")]);
        let fieldv = cat(&[array, &chars("->"), field]);
        let lshift = g(9);
        let rshift = g(7);
        let rep = cat(&[
            i, &chars("{\n"), i, &chars("    u32 "), &local, &chars(" = "), &high, &chars(" << "), lshift, &chars(";\n"),
            i, &chars("    "), dst, &chars(" = ((u32) ("), base, &chars("->"), factor, &chars(" * "), &bytev, &chars(")) >> "), rshift, &chars(";\n"),
            i, &chars("    "), dst, &chars(" += "), &local, &chars(";\n"),
            i, &chars("    if ("), &local, &chars(" & 1) "), other, &chars(" = "), &fieldv, &chars(";\n"),
            i, &chars("    else "), other, &chars(" = "), &fieldv, &chars(";\n"), i, &chars("}"),
        ]);
        out.push((FAMILY.to_string(), cat(&[&source[..start], &rep, &source[stop.min(source.len())..]])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_byte_lifetime.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}
