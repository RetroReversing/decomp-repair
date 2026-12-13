//! measured_byte_clamp.py: a byte-indexed inferred global and its clamp's return guard.
use super::csource::blank;
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave3_m_util::fullmatch;
use super::wave5_l_util::{answer, esc, rows, Text};
use super::cs;
use crate::pyre::DOTALL;

const FAMILY: &str = "measured_byte_clamp";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `variants(source, name, header, rows)`. `None`: `normalized_integer_lines` met a non-ASCII hex digit (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s8|u8|s32|u32|M2C_UNK)\s*;").search(header, 0).is_some()
    {
        return none;
    }
    let mut diff: Vec<Vec<Text>> = vec![];
    for (_, a, b) in rows {
        diff.push(normalized_integer_lines(&[a.clone(), b.clone()])?);
    }
    let sll = cs(r"sll (\$\w+), \1, 2");
    if !diff.iter().any(|d| fullmatch(&[&sll], 0, &d[1]).is_some() && d[0].is_empty())
        || !diff.iter().any(|d| starts(&d[0], "lhu ") && d[0] == d[1])
        || !diff.iter().any(|d| starts(&d[0], "lbu ") && starts(&d[1], "lbu "))
    {
        return none;
    }
    let decls = locals_for(&part);
    let decl_type = |n: &[char]| decls.iter().rev().find(|d| d.name(&part) == n).map(|d| d.type_(&part).to_vec());
    let tail = rx_s(&format!(
        r"(?P<result>{IDENT})\s*=\s*0\s*;\s*if\s*\(\s*(?P<value>{IDENT})\s*>=\s*(?P<minimum>{NUMBER})\s*\)\s*\{{(?P<body>.*?)\b(?P=result)\s*=\s*(?P<out>{IDENT})\s*&\s*(?P<mask>0[xX][fF][fF]|255)[uU]?\s*;\s*\}}\s*return\s+(?P=result)\s*;\s*\}}"
    ));
    let clean = &part.clean;
    let Some(m) = tail.search(&clean[..part.end.min(clean.len())], part.opening + 1) else { return none };
    let (ms, me) = span(&m, 0);
    let prefix = {
        let p = &clean[part.opening + 1..ms];
        super::pattern_repairs::rstrip(p)
    };
    let count = |t: &[char], c: char| t.iter().filter(|&&x| x == c).count();
    let closed = close(clean, part.opening, '{', '}');
    if prefix.is_empty() || !(prefix[prefix.len() - 1] == ';' || prefix[prefix.len() - 1] == '}')
        || count(prefix, '{') != count(prefix, '}')
        || closed != Some(me)
    {
        return none;
    }
    let (result, value, out) = (group(clean, &m, 1), group(clean, &m, 2), group(clean, &m, 5));
    let body_span = span(&m, 4);
    let ok_type = |t: Option<Text>, want: &[&str]| t.map_or(false, |t| want.iter().any(|w| t == cs(w)));
    if !ok_type(decl_type(result), &["s32", "int"])
        || !ok_type(decl_type(value), &["u32", "unsigned int"])
        || !ok_type(decl_type(out), &["u8"])
        || result == value
        || value == out
        || result == out
        || re(&format!(r"\b{}\b", esc(result))).find_all(part.body()).len() != 4
        || re(r"\b(?:return|break|continue)\b").search(&clean[body_span.0..body_span.1], 0).is_some()
    {
        return none;
    }
    if re(&format!(r"\b{}\s*=\s*{}\s*&\s*(?:0[xX][fF][fF]|255)[uU]?\s*;", esc(value), esc(out)))
        .search(&clean[part.opening..ms], 0)
        .is_none()
    {
        return none;
    }
    let address = re(&format!(
        r"(?&)(?P<base>{IDENT})\s*\+\s*(?P<offset>{NUMBER})\s*\+\s*M2C_FIELD\(\s*M2C_FIELD\(\s*&{IDENT}\s*,\s*void\s*\*\*\s*,\s*{NUMBER}\s*\)\s*,\s*u16\s*\*\s*,\s*{NUMBER}\s*\)"
    ));
    let hits = finditer(&address, clean, body_span.0, body_span.1);
    if hits.len() != 1 {
        return none;
    }
    let hit = &hits[0];
    let base = group(clean, hit, 1);
    if re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(base))).search(&clean[..part.opening], 0).is_none()
        || re(&format!(r"\b{}\b", esc(base))).search(&blank(header), 0).is_some()
        || re(r"/[*/]|#").search(&source[ms..me], 0).is_some()
    {
        return none;
    }
    let all = cat(&[source, &cs("\n"), header]);
    let names = format!("{}|{}|{}|{}", esc(result), esc(value), esc(out), esc(base));
    let pat = re(&format!(r"\b(?:{names})\b"));
    for line in re_m(r"^\s*#\s*define[^\n]*").find_all(&all) {
        if pat.search(&all[line[0].unwrap()..line[1].unwrap()], 0).is_some() {
            return none;
        }
    }
    let body = &source[body_span.0..body_span.1];
    let relative = span(hit, 0).0 - body_span.0;
    let body = cat(&[&body[..relative], &cs("(s8 *)"), &body[relative..]]);
    let (minimum, mask) = (group(clean, &m, 3), group(clean, &m, 6));
    let replacement = cat(&[
        &cs("if ("), value, &cs(" < "), minimum, &cs(") { return 0; }\n    {"), &body, &cs("return "), out, &cs(" & "), mask,
        &cs(";\n    }\n}"),
    ]);
    Some(vec![(FAMILY.to_string(), edit(source, &[(ms, me, replacement)]))])
}

fn rx_s(p: &str) -> crate::pyre::Regex {
    super::rx(&[&cs(p)], DOTALL)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_clamp.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])))),
        _ => None,
    }
}
