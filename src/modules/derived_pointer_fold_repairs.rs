//! derived_pointer_fold_repairs.py: a pointer kept beside another at a fixed distance, written as offsets from the one pointer.
//! `variants(source, name)`: `None` (keep the Python) where Python raises: a decimal literal with a leading zero or a
//! non-ASCII digit (`int(text, 0)`), a number past 2^100, or an assignment line with no newline after it (`str.index`).
use super::csource::grp;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, lstrip, Edit};
use super::wave3_m_util::int0;
use super::wave5_l_util::{answer, esc, Text};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "derived_pointer_fold";

fn size_of(t: &[char]) -> Option<i128> {
    match t.iter().collect::<String>().as_str() {
        "u8" | "s8" | "char" | "void" => Some(1),
        "u16" | "s16" | "short" => Some(2),
        "u32" | "s32" | "int" | "f32" | "float" => Some(4),
        _ => None,
    }
}

/// `_declaration(clean, base, end, name)`: `(start, end, last word of the type)`, offsets into `clean`.
fn declaration(body: &[char], base: usize, name: &[char]) -> Option<(usize, usize, Text)> {
    let m = re_m(&format!(r"^([ \t]*)((?:unsigned\s+)?{IDENT})[ \t]*\*[ \t]*{}[ \t]*;[ \t]*\n", esc(name))).search(body, 0)?;
    let ty = grp(body, &m, 2).unwrap();
    let words: Vec<&[char]> = ty.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    Some((base + m[0].unwrap(), base + m[1].unwrap(), words.last().unwrap().to_vec()))
}

/// `_number(text)`: `int(text, 0)` with an optional leading `-`.
fn number(t: &[char]) -> Option<i128> {
    let (neg, digits) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match int0(digits) {
        Ok(Some(v)) if v <= 1u128 << 100 => Some(if neg { -(v as i128) } else { v as i128 }),
        _ => None,
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end);
    let body = &clean[base.min(clean.len())..end.min(clean.len())];
    let mut result: Vec<(Text, Text)> = vec![];
    let derived_re = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\+[ \t]*(0[xX][0-9A-Fa-f]+|\d+)[ \t]*;[ \t]*\n"
    ));
    for derived in derived_re.find_all(body) {
        let (low, start, lit) = (grp(body, &derived, 1).unwrap(), grp(body, &derived, 2).unwrap(), grp(body, &derived, 3).unwrap());
        let bump = number(lit)?;
        if low == start || result.iter().any(|(b, _)| b.as_slice() == low) {
            continue;
        }
        let (Some(low_decl), Some(start_decl)) = (declaration(body, base, low), declaration(body, base, start)) else { continue };
        let Some(size) = size_of(&start_decl.2) else { continue };
        if low_decl.2 != start_decl.2 {
            continue;
        }
        let (l, s, k): (String, String, String) = (low.iter().collect(), start.iter().collect(), lit.iter().collect());
        let assignments = re(&format!(r"(?<![\w.>*]){l}[ \t]*(?:[-+*/|&^]|<<|>>)?=(?!=)[^;]*;")).find_all(body);
        let whole = re(&format!(r"{l}[ \t]*=[ \t]*{s}[ \t]*\+[ \t]*{k}[ \t]*;\Z"));
        if assignments.is_empty() || assignments.iter().any(|a| whole.match_at(&body[a[0].unwrap()..a[1].unwrap()], 0).is_none()) {
            continue;
        }
        let first = assignments[0][0].unwrap();
        let steps = re(&format!(
            r"(?<![\w.>*])(?:{s}[ \t]*(?:[-+*/|&^]|<<|>>)?=(?!=)[^;]*;|(?:\+\+|--){s}\b[^;]*;|{s}(?:\+\+|--)[^;]*;)"
        ))
        .find_all(body);
        let follow = re(&format!(r"{l}[ \t]*=[ \t]*{s}[ \t]*\+[ \t]*{k}[ \t]*;"));
        let mut bad = false;
        for step in &steps {
            if step[0].unwrap() <= first {
                continue;
            }
            let from = base + step[1].unwrap();
            let stop = (from + 160).min(clean.len());
            let after = if from < stop { lstrip(&clean[from..stop]) } else { &[][..] };
            if follow.match_at(after, 0).is_none() {
                bad = true;
                break;
            }
        }
        if bad || re(&format!(r"(?&)\s*{l}\b|(?&)\s*{s}\b")).search(body, 0).is_some() {
            continue;
        }
        let uses = re(&format!(r"M2C_FIELD\(\s*{l}\s*,\s*([^,()]+?)\s*,\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)")).find_all(body);
        let mentions = re(&format!(r"(?<![\w.>]){l}\b")).find_all(body).len();
        if mentions as i64 - 1 != (assignments.len() + uses.len()) as i64 {
            continue;
        }
        let scaled = bump * size;
        let mut edits: Vec<Edit> = vec![];
        for u in &uses {
            let offset = number(grp(body, u, 2).unwrap())? + scaled;
            let mag = offset.abs();
            let shown = format!("{}{}", if offset < 0 { "-" } else { "" }, if mag >= 10 { format!("0x{mag:X}") } else { mag.to_string() });
            let mut r = cs(&format!("M2C_FIELD({s}, "));
            r.extend_from_slice(grp(body, u, 1).unwrap());
            r.extend(cs(&format!(", {shown})")));
            edits.push((base + u[0].unwrap(), base + u[1].unwrap(), r));
        }
        for a in &assignments {
            let line_start = clean[..base + a[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line_end = clean[base + a[1].unwrap()..].iter().position(|&c| c == '\n')? + base + a[1].unwrap() + 1;
            edits.push((line_start, line_end, vec![]));
        }
        edits.push((low_decl.0, low_decl.1, vec![]));
        result.push((low.to_vec(), edit(source, &edits)));
    }
    Some(result.into_iter().map(|(_, t)| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "derived_pointer_fold_repairs.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
