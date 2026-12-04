//! subtable_base_offset.py: `(T + K)[(e >> 7) + w]` written `(T + K + (e >> 7))[w]`. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::last_use_shift_in_place::{first_mention_is_assignment, loops, py_close};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isalnum;

type Text = Vec<char>;
const FAMILY: &str = "subtable_base_offset";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_split_plus(text)`.
fn split_plus(text: &[char]) -> Option<(Text, Text)> {
    let text = strip(text);
    if text.first() != Some(&'(') {
        return None;
    }
    let shut = py_close(text, 0, '(', ')')?;
    let rest = lstrip(&text[shut + 1..]);
    if rest.first() != Some(&'+') {
        return None;
    }
    let second = strip(&rest[1..]);
    let mut depth = 0i64;
    for &ch in second {
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        if depth < 0 {
            return None;
        }
        if depth == 0 && "+-,?:<>=|^&*/%".contains(ch) && second.first() != Some(&'(') {
            return None;
        }
    }
    if depth != 0 {
        return None;
    }
    if second.first() == Some(&'(') && py_close(second, 0, '(', ')') != Some(second.len() - 1) {
        return None;
    }
    Some((text[..shut + 1].to_vec(), second.to_vec()))
}

fn plain_shift(index: &[char], clean: &[char], stm: (usize, usize), hi: usize, loops: &[(usize, usize)]) -> Option<Text> {
    let found = re(r"\(\s*([A-Za-z_]\w*)\s*>>=\s*(\d+|0[xX][0-9a-fA-F]+)\s*\)").find_all(index);
    if found.len() != 1 {
        return None;
    }
    let f = &found[0];
    let var = st(group(index, f, 1));
    let later = slice(clean, stm.1, hi);
    if re(&format!(r"\b{var}\b")).search(later, 0).is_some() && !first_mention_is_assignment(later, &var) {
        return None;
    }
    for body in loops.iter().filter(|b| b.0 < stm.0 && stm.0 < b.1) {
        if !first_mention_is_assignment(slice(clean, body.0, body.1), &var) {
            return None;
        }
    }
    let mut out = index[..f[0].unwrap()].to_vec();
    out.extend(cs(&format!("({var} >> {})", st(group(index, f, 2)))));
    out.extend_from_slice(&index[f[1].unwrap()..]);
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end - 1);
    if re(r"\bvolatile\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let lps = loops(clean, lo, hi);
    let base_re = re(r"(\(\s*[A-Za-z_]\w*\s*[+-]\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)|\b[A-Za-z_]\w*)\s*\[");
    let stmt_re = re_m(r"^([ \t]*)([^;{}\n][^;{}]*;)");
    let _ = (IDENT, escape);
    let mut sites: Vec<(Edit, Option<Edit>)> = vec![];
    for statement in finditer(&stmt_re, clean, lo, hi) {
        let text = group(clean, &statement, 2);
        let (s2, stm) = (statement[4].unwrap(), (statement[0].unwrap(), statement[1].unwrap()));
        for base in base_re.find_all(text) {
            let bs = base[0].unwrap();
            if bs > 0 && (py_isalnum(text[bs - 1]) || "_.>".contains(text[bs - 1])) {
                continue;
            }
            let opening = base[1].unwrap() - 1;
            let Some(shut) = py_close(text, opening, '[', ']') else { continue };
            let Some((first, mut rest)) = split_plus(&text[opening + 1..shut]) else { continue };
            if rest.first() == Some(&'(') && py_close(&rest, 0, '(', ')') == Some(rest.len() - 1) {
                rest = strip(&rest[1..rest.len() - 1]).to_vec();
            }
            let b = group(text, &base, 1);
            let pointer = if b.first() == Some(&'(') {
                format!("({} + {})", st(strip(&b[1..b.len() - 1])), st(&first))
            } else {
                format!("({} + {})", st(b), st(&first))
            };
            let (at, end) = (s2 + bs, s2 + shut + 1);
            let plain = plain_shift(&rest, clean, stm, hi, &lps);
            let site = (at, end, cs(&format!("{pointer}[{}]", st(&rest))));
            let plain_site = plain.map(|p| (at, end, cs(&format!("{pointer}[{}]", st(&p)))));
            sites.push((site, plain_site));
        }
    }
    sites.truncate(LIMIT);
    let mut out: Vec<Text> = vec![];
    for (site, plain) in &sites {
        out.push(edit(source, &[site.clone()]));
        if let Some(p) = plain {
            out.push(edit(source, &[p.clone()]));
        }
    }
    if sites.len() > 1 {
        let all: Vec<Edit> = sites.iter().map(|s| s.0.clone()).collect();
        out.push(edit(source, &all));
        for (k, (_, plain)) in sites.iter().enumerate() {
            if let Some(p) = plain {
                let e: Vec<Edit> = sites.iter().enumerate().map(|(j, s)| if j == k { p.clone() } else { s.0.clone() }).collect();
                out.push(edit(source, &e));
            }
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for t in out {
        if t.as_slice() != source && !result.iter().any(|r| r.1 == t) {
            result.push((FAMILY.to_string(), t));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "subtable_base_offset.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
