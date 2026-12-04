//! cancelled_constant_local.py: an integer local that only adds a provable zero to a masked byte is removed.
//! Public Python-named function: `variants(source, name, header='')`; `Err(Ni)` where Python raises (a flow nested too deep,
//! a decimal literal with a leading zero that `int(text, 0)` rejects, or a value past 128 bits).
use super::integer_repair_support::{edit, view, IDENT};
use super::join_tail_arm_split_repairs::{items, Ni};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice};
use super::escape;

type Text = Vec<char>;

pub const FAMILY: &str = "cancelled_constant_local";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(text, 0)` for the literals `NUM` matches; `Err(Ni)` where Python raises or the value is too big.
fn literal(t: &[char]) -> Result<i128, Ni> {
    if t.len() > 1 && t[0] == '0' && !(t[1] == 'x' || t[1] == 'X') && t.iter().any(|&c| c != '0') {
        return Err(Ni);
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16).ok_or(Ni);
    }
    py_int(t, 10).ok_or(Ni)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    if re(r"\b(?:goto|volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s32|s8|u8)\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+(?:s32|s8|u8)\b").search(&macros, 0).is_some()
    {
        return Ok(vec![]);
    }
    let Some(closing) = part.clean[part.opening..part.end.min(part.clean.len())].iter().rposition(|&c| c == '}').map(|i| i + part.opening) else {
        return Ok(vec![]);
    };
    let Some(stmts) = items(&part.clean, part.opening + 1, closing)? else { return Ok(vec![]) };
    let mut out: Vec<(&'static str, Text)> = vec![];
    let decl_re = re_m(&format!(r"^[ \t]*s32\s+({IDENT})\s*;[ \t]*\n"));
    for decl in finditer(&decl_re, &part.clean, part.opening + 1, closing) {
        let local = group(&part.clean, &decl, 1).to_vec();
        let local_text = esc(&local);
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{local_text}\b")).search(&macros, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{local_text}\b")).find_all(part.body()).len() != 3 {
            continue;
        }
        let assign = re(&format!(r"(?:\s*{local_text}\s*=\s*({NUM})\s*;\s*)\Z"));
        let assignments: Vec<(usize, usize, Text)> = stmts
            .iter()
            .filter_map(|&(a, b)| {
                let text = slice(&part.clean, a, b);
                assign.match_at(text, 0).map(|m| (a, b, group(text, &m, 1).to_vec()))
            })
            .collect();
        if assignments.len() != 1 {
            continue;
        }
        let (first, last, number) = &assignments[0];
        let constant = literal(number)?;
        let pattern = re(&format!(r"(\(\s*({IDENT})\s*&\s*{NUM}\s*\))\s*\+\s*\(\s*{local_text}\s*-\s*({NUM})\s*\)"));
        let uses = finditer(&pattern, &part.clean, *last, closing);
        if uses.len() != 1 || literal(group(&part.clean, &uses[0], 3))? != constant {
            continue;
        }
        let hit = &uses[0];
        let byte = group(&part.clean, hit, 2);
        let byte_text = esc(byte);
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if re(&format!(r"\b(?:u8|s8)\s+{byte_text}\s*;")).find_all(part.body()).len() != 1
            || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{byte_text}\b")).search(&macros, 0).is_some()
            || re(r"/[*/]|#").search(slice(source, hs, he), 0).is_some()
        {
            continue;
        }
        let (ms, me) = (hit[2].unwrap(), hit[3].unwrap());
        out.push((
            FAMILY,
            edit(source, &[(decl[0].unwrap(), decl[1].unwrap(), vec![]), (*first, *last, vec![]), (hs, he, source[ms..me].to_vec())]),
        ));
    }
    out.truncate(8);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if !(2..=3).contains(&a.len()) || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let header = a.get(2).map_or(vec![], |h| text(h));
    match name {
        "cancelled_constant_local.variants" => Some(match variants(&text(a[0]), &text(a[1]), &header) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&crate::modules::cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
