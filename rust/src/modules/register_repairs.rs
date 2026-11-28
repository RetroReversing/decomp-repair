//! register_repairs.py: bounded register-allocation hypotheses (a dead temporary holding a repeated field comparison,
//! and byte-pointer table loads plus a byte offset spelled with an integer cast).
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close, close_paren};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn word(var: &[char]) -> Regex {
    re(&format!(r"\b{}\b", string(&escape(var))))
}

/// `unwrap(text)`: strip, then drop whole enclosing parentheses.
pub fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `variants(source, name, arch)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let s1c = s1.min(clean.len());
    let Some(opening) = clean[s0.min(s1c)..s1c].iter().position(|&c| c == '{').map(|p| p + s0) else { return vec![] };
    if clean[opening..s1c].contains(&'#') || re(r"\bvolatile\b").search(&clean, 0).is_some() {
        return vec![];
    }
    let body = &clean[opening..s1c];
    let original = &source[opening..s1c.min(source.len())];
    let mut result: Vec<(String, Text)> = vec![];
    let compare = re(&format!(r"\bif\s*\(\s*({IDENT}\s*(?:->|\.)\s*{IDENT})\s*(?:<|<=|>|>=)\s*{NUMBER}\s*\)"));
    let ws = re(r"\s+");
    let mut groups: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for m in compare.find_all(body) {
        let key = sub(&ws, grp(body, &m, 1).unwrap(), &[]);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(m),
            None => groups.push((key, vec![m])),
        }
    }
    let decl_re = re(&format!(r"\b(?:s32|u32|int|unsigned\s+int)\s+({IDENT})\s*;"));
    let gap_re = re(r"\b(?:while|for|goto|switch)\b|\w\s*\(");
    'outer: for (_, matches) in &groups {
        if matches.len() < 2 {
            continue;
        }
        let (first, last) = (&matches[0], &matches[matches.len() - 1]);
        let (fs, fe, ls, le) = (first[0].unwrap(), first[1].unwrap(), last[0].unwrap(), last[1].unwrap());
        let gap = if ls >= fe { &body[fe..ls] } else { &body[..0] };
        if gap_re.search(gap, 0).is_some() {
            continue;
        }
        for decl in decl_re.find_all(&body[..fs]) {
            let var = grp(body, &decl, 1).unwrap().to_vec();
            let de = decl[1].unwrap();
            let w = word(&var);
            let mid = if le >= de { &body[de..le] } else { &body[..0] };
            if w.search(mid, 0).is_some() {
                continue;
            }
            let tail = &body[le..];
            let Some(later) = w.search(tail, 0) else { continue };
            let after = &tail[later[1].unwrap()..];
            let Some(assignment) = re(r"\s*=(?!=)([^;{}]*);").match_at(after, 0) else { continue };
            if w.search(grp(after, &assignment, 1).unwrap(), 0).is_some() {
                continue;
            }
            for cast in ["unsigned int", "int"] {
                let mut changed = original.to_vec();
                for m in matches.iter().rev() {
                    let (a, b) = span(m, 1);
                    changed = cat(&[&changed[..a], &cs(&format!("({cast})")), &var, &changed[b..]]);
                }
                let (fa, fb) = span(first, 1);
                let head = cat(&[&source[opening + fa..opening + fb]]);
                changed = cat(&[&changed[..fs], &cs(&format!("{} = ", string(&var))), &head, &cs(";\n  "), &changed[fs..]]);
                result.push(("comparison_reuse".to_string(), cat(&[&source[..opening], &changed, &source[s1c..]])));
            }
            if result.len() >= 4 {
                break;
            }
        }
        if result.len() >= 4 {
            break 'outer;
        }
    }
    let a = string(arch);
    if !["mips", "ppc", "x86", "arm", "thumb"].contains(&a.as_str()) {
        return result;
    }
    let load = format!(r"\*\s*\(\s*\(\s*(?:u8|s8|char|unsigned\s+char)\s*\*\s*\*\s*\)\s*\(\s*{IDENT}\s*\+\s*{NUMBER}\s*\)\s*\)$");
    let mut address_groups: Vec<(Text, Vec<(usize, usize, Text)>)> = vec![];
    for start in 0..body.len() {
        if body[start] != '(' {
            continue;
        }
        let Some(end) = close(body, start, '(', ')') else { continue };
        let inner = &body[start + 1..end - 1];
        let mut depth = 0i64;
        for (pos, &token) in inner.iter().enumerate() {
            depth += (token == '(') as i64 - (token == ')') as i64;
            if token != '+' || depth != 0 {
                continue;
            }
            let lhs = strip(&inner[..pos]).to_vec();
            let rhs = strip(&inner[pos + 1..]).to_vec();
            if fullmatch(&[&cs(IDENT)], 0, &rhs).is_some() && fullmatch(&[&cs(&load)], 0, &unwrap(&lhs)).is_some() {
                match address_groups.iter_mut().find(|(k, _)| *k == rhs) {
                    Some((_, v)) => v.push((start, end, lhs)),
                    None => address_groups.push((rhs, vec![(start, end, lhs)])),
                }
            }
        }
    }
    for (index, edits) in address_groups.iter().take(2) {
        for cast in ["unsigned int", "int"] {
            let mut changed = original.to_vec();
            for (start, end, lhs) in edits.iter().rev() {
                changed = cat(&[&changed[..*start], &cs(&format!("({} + ({cast})", string(index))), lhs, &cs(")"), &changed[*end..]]);
            }
            result.push(("integer_address_order".to_string(), cat(&[&source[..opening], &changed, &source[s1c..]])));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "register_repairs.unwrap" => Some(s(&unwrap(&text(a[0])))),
        "register_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
