//! bitwise_condition_local.py: a `(a) & (b)` condition whose narrowed operand moves into a local and whose flag is tested first.
//! `variants` answers `None` (ni) where Python raises (`_insert_declaration` without an indented line).
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice};
use super::store_run_order::insert_declaration;
use super::wave3_i_util::delete;
use super::cs;
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY_LOCAL: &str = "bitwise_condition_local";
const FAMILY_SWAP: &str = "bitwise_condition_swap";

fn cast_re() -> crate::pyre::Regex {
    re(&format!(r"\(\s*\(\s*(?:s|u)(?:8|16)\s*\)\s*{IDENT}\s*\)|\(\s*(?:s|u)(?:8|16)\s*\)\s*{IDENT}"))
}

fn close(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += match text[i] { '(' => 1, ')' => -1, _ => 0 };
        if depth == 0 { return Some(i); }
    }
    None
}

fn single_and(cond: &[char]) -> Option<usize> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (i, &ch) in cond.iter().enumerate() {
        depth += match ch { '(' => 1, ')' => -1, _ => 0 };
        if ch == '&' && depth == 0 {
            if (i > 0 && cond[i - 1] == '&') || cond.get(i + 1) == Some(&'&') { return None; }
            found.push(i);
        }
    }
    if found.len() == 1 { Some(found[0]) } else { None }
}

fn block_end(clean: &[char], start: usize) -> Option<(usize, usize)> {
    let rest = &clean[start.min(clean.len())..];
    let lead = rest.len() - lstrip(rest).len();
    if lstrip(rest).first() != Some(&'{') { return None; }
    let mut depth = 0i64;
    for i in start + lead..clean.len() {
        depth += match clean[i] { '{' => 1, '}' => -1, _ => 0 };
        if depth == 0 { return Some((start + lead, i)); }
    }
    None
}

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }

fn join3(a: &[char], mid: &str, b: &[char]) -> Text {
    let mut o = a.to_vec();
    o.extend(mid.chars());
    o.extend_from_slice(b);
    o
}

/// `variants(source, name)`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(region, 0).is_some() { return Some(vec![]); }
    let declared: HashSet<Text> = re_m(&format!(r"^[ \t]*(?:{INTEGER})\s+({IDENT})\s*;")).find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    let words = re(IDENT).find_all(region);
    let used: HashSet<Text> = words.iter().map(|m| region[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let cast = cast_re();
    let effect = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|{IDENT}\s*\("));
    let assigned_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)"));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in re(r"\bif\s*\(").find_all(region) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let open_at = part.opening + he - 1;
        let Some(stop) = close(clean, open_at) else { continue };
        let cond = slice(clean, open_at + 1, stop);
        let Some(amp) = single_and(cond) else { continue };
        if effect.search(&delete(&cast, cond), 0).is_some() { continue; }
        let (left, right) = (&cond[..amp], &cond[amp + 1..]);
        let base = open_at + 1;
        let swapped = join3(strip_(right), " & ", strip_(left));
        out.push((FAMILY_SWAP.to_string(), edit(source, &[(base, stop, swapped)])));
        let at = part.opening + hs;
        let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead = &source[line..at];
        let before = rstrip(&clean[..line]);
        if !strip_(lead).is_empty() || !matches!(before.last(), Some(';') | Some('{') | Some('}')) { continue; }
        let block = block_end(clean, stop + 1);
        let mut assigned: Vec<Text> = vec![];
        if let Some((b0, b1)) = block {
            let r = slice(clean, b0, b1);
            for m in assigned_re.find_all(r) {
                let n = group(r, &m, 1).to_vec();
                if declared.contains(&n) { assigned.push(n); }
            }
        }
        for (text, offset) in [(left, 0usize), (right, amp + 1)] {
            let Some(c) = cast.search(text, 0) else { continue };
            let (cs0, ce0) = (c[0].unwrap(), c[1].unwrap());
            let expression = &text[cs0..ce0];
            let value: Text = if re(r"\(\s*\(").match_at(expression, 0).is_some() { strip_(&expression[1..expression.len() - 1]).to_vec() } else { expression.to_vec() };
            let local: Text = match assigned.first() {
                Some(a) => a.clone(),
                None => {
                    let ids = re(IDENT).find_all(&value);
                    let last = ids.last().unwrap();
                    join3(&cs("cond_"), "", &value[last[0].unwrap()..last[1].unwrap()])
                }
            };
            if assigned.is_empty() && used.contains(&local) { continue; }
            let edited = join3(&join3(&cond[..offset + cs0], "", &local), "", &cond[offset + ce0..]);
            let ls: String = local.iter().collect();
            let insert = (line, line, join3(lead, "", &cs(&format!("{ls} = {}", value.iter().collect::<String>()))).into_iter().chain(";\n".chars()).collect::<Text>());
            let mut children = vec![edit(source, &[(base, stop, edited.clone()), insert.clone()])];
            if let Some(halves) = single_and(&edited) {
                let flipped = join3(strip_(&edited[halves + 1..]), " & ", strip_(&edited[..halves]));
                children.insert(0, edit(source, &[(base, stop, flipped), insert.clone()]));
            }
            for child in children {
                if let Some(moved) = view(&child, name) {
                    let result = if !assigned.is_empty() { child } else {
                        match insert_declaration(&child, &moved, &format!("s32 {ls};")) { Ok(t) => t, Err(_) => return None }
                    };
                    out.push((FAMILY_LOCAL.to_string(), result));
                }
            }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out { if !seen.contains(&item) { seen.push(item); } }
    seen.truncate(12);
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bitwise_condition_local.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
