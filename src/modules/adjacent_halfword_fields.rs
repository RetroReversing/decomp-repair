//! adjacent_halfword_fields.py: a word read narrowed to a halfword, next to a halfword read of the same offset.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re};

const FAMILY: &str = "adjacent_halfword_fields_narrow";
const PAIR: &str = "adjacent_halfword_fields_pair";
const OFFSET: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

/// `int(text, 0)` for an `OFFSET` or `NUMBER` spelling. `None`: Python raises (a `u`/`l` suffix, a leading zero on a
/// nonzero decimal) or the value does not fit, so the caller keeps the Python.
pub fn int_base0(text: &[char]) -> Option<i128> {
    if text.len() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        return if text[2..].iter().all(|c| c.is_ascii_hexdigit()) { py_int(&text[2..], 16) } else { None };
    }
    if !text.iter().all(|c| c.is_ascii_digit()) || text.is_empty() {
        return None;
    }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(text, 10)
}

fn spell(like: &[char], v: i128) -> Vec<char> {
    if like.len() >= 2 && like[0] == '0' && (like[1] == 'x' || like[1] == 'X') {
        cs(&format!("0x{v:X}"))
    } else {
        cs(&v.to_string())
    }
}

fn field(p: &[char], t: &str, n: &[char]) -> Vec<char> {
    let mut out = cs("M2C_FIELD(");
    out.extend_from_slice(p);
    out.extend(cs(&format!(", {t} *, ")));
    out.extend_from_slice(n);
    out.push(')');
    out
}

/// `variants(source, name)`; `None` when Python raises (an offset `int(text, 0)` cannot read).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let narrowed_re = re(&format!(r"\(s16\)\s*M2C_FIELD\(({IDENT}),\s*s32 \*,\s*({OFFSET})\)"));
    let halfword_re = re(&format!(r"M2C_FIELD\(({IDENT}),\s*([su]16) \*,\s*({OFFSET})\)"));
    let mut out = vec![];
    for narrowed in finditer(&narrowed_re, clean, part.opening, part.end) {
        let (np, nn) = (group(clean, &narrowed, 1), group(clean, &narrowed, 2));
        let offset = int_base0(nn)?;
        if offset % 4 != 0 {
            continue;
        }
        let word = field(np, "s16", &spell(nn, offset + 2));
        let mut twins = vec![];
        for h in finditer(&halfword_re, clean, part.opening, part.end) {
            if group(clean, &h, 1) == np && int_base0(group(clean, &h, 3))? == offset {
                twins.push(h);
            }
        }
        if twins.is_empty() {
            continue;
        }
        let (ns, ne) = (narrowed[0].unwrap(), narrowed[1].unwrap());
        out.push((cs(FAMILY), edit(source, &[(ns, ne, word)])));
        for twin in &twins {
            let neighbour = field(group(clean, twin, 1), &group(clean, twin, 2).iter().collect::<String>(), &spell(nn, offset + 2));
            let first = field(np, "s16", nn);
            out.push((cs(PAIR), edit(source, &[(ns, ne, first), (twin[0].unwrap(), twin[1].unwrap(), neighbour)])));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_halfword_fields.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
