//! source_variable_reuse_repairs.py: a value computed from a variable that is never read again, kept in that variable
//! instead of m2c's new temporary.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, re, re_m, slice, slice_from};
use super::integer_repair_support::IDENT;
use super::wave3_m_util::{finditer, fullmatch, grp, span, strip, sub};
use super::escape;

const FAMILY: &str = "source_variable_reuse";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_mentions(text, name)`: every whole-word use of `name` not behind a `.`, `>` or word character.
fn mentions(text: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).search(text, 0).is_some()
}

/// `_python_block_end(clean, at, end)`: the closing brace of the block `at` is inside, `end` when there is none.
fn block_end(clean: &[char], at: usize, end: usize) -> usize {
    let mut depth = 0i64;
    for i in at..end {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth < 0 {
            return i;
        }
    }
    end
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean.get(sp.0..sp.1.min(clean.len())).and_then(|r| r.iter().position(|c| *c == '{')).map(|p| p + sp.0) else {
        return vec![];
    };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let body = slice(&clean, opening, end);
    let decl_rx = re_m(&format!(r"^[ \t]*((?:unsigned\s+|signed\s+)?\w+)[ \t]+({IDENT})\s*;"));
    let mut declared: Vec<(Vec<char>, Vec<char>)> = vec![];
    for m in decl_rx.find_all(body) {
        let (t, v) = (grp(body, &m, 1).unwrap().to_vec(), grp(body, &m, 2).unwrap().to_vec());
        if let Some(e) = declared.iter_mut().find(|e| e.0 == v) {
            e.1 = t;
        } else {
            declared.push((v, t));
        }
    }
    let decl = |v: &[char]| declared.iter().find(|e| e.0 == v).map(|e| e.1.clone());
    let assign = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<temp>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}]*);[ \t]*\n"));
    let (g_indent, g_temp, g_value) = (assign.names["indent"], assign.names["temp"], assign.names["value"]);
    let ident_use = re(&format!(r"(?<![\w.>])({IDENT})\b"));
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mask_rx = [r"\s*\((?P<inner>.*)\)\s*&\s*(?P<m>0[xX][0-9a-fA-F]+|\d+)[uU]?\s*"];
    let mask_names = re(mask_rx[0]).names.clone();
    let mut result: Vec<(String, Vec<char>)> = vec![];
    for hit in finditer(&assign, &clean, opening + 1, end) {
        let (temp, value) = (grp(&clean, &hit, g_temp).unwrap().to_vec(), grp(&clean, &hit, g_value).unwrap().to_vec());
        let (h0, h1) = span(&hit, 0);
        if decl(&temp).is_none() {
            continue;
        }
        let assigned = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&temp)));
        if assigned.find_all(body).len() != 1 {
            continue;
        }
        let mut sources: Vec<Vec<char>> = vec![];
        for m in ident_use.find_all(&value) {
            let v = grp(&value, &m, 1).unwrap().to_vec();
            if !sources.contains(&v) {
                sources.push(v);
            }
        }
        sources.retain(|v| decl(v).is_some());
        if sources.len() != 1 || sources[0] == temp || call.search(&value, 0).is_some() {
            continue;
        }
        let var = sources[0].clone();
        if decl(&var) != decl(&temp) {
            continue;
        }
        let after = slice(&clean, h1, end);
        if mentions(after, &var) || re(&format!(r"(?&)\s*{}\b", esc(&var))).search(body, 0).is_some() {
            continue;
        }
        let bend = block_end(&clean, h1, end);
        if mentions(slice(&clean, bend, end), &temp) {
            continue;
        }
        let (t0, t1) = span(&hit, g_temp);
        let renamed = sub(&re(&format!(r"(?<![\w.>]){}\b", esc(&temp))), &var, slice(source, h1, bend), 0);
        let mut rewritten = slice(source, 0, t0).to_vec();
        rewritten.extend_from_slice(&var);
        rewritten.extend_from_slice(slice(source, t1, h1));
        rewritten.extend_from_slice(&renamed);
        rewritten.extend_from_slice(slice_from(source, bend));
        result.push((FAMILY.to_string(), rewritten.clone()));
        let rest = blank(&rewritten);
        let nl = rest.iter().skip(h0).position(|c| *c == '\n').map(|p| p + h0);
        let from = nl.map_or(0, |p| p + 1);
        if let Some(nxt) = assign.match_at(&rest, from) {
            let nvalue = grp(&rest, &nxt, g_value).unwrap().to_vec();
            let mask = fullmatch(&[&re_pattern(mask_rx[0])], 0, &nvalue);
            if let Some(mk) = mask {
                let inner_v = grp(&nvalue, &mk, mask_names["inner"]).unwrap();
                let ntemp = grp(&rest, &nxt, g_temp).unwrap().to_vec();
                let open_at = nvalue.iter().position(|c| *c == '(').unwrap();
                let last_close = nvalue.iter().rposition(|c| *c == ')').unwrap();
                if mentions(inner_v, &var) && ntemp != var && close_paren(&nvalue, open_at) == Some(last_close + 1) {
                    let (v0, v1) = span(&nxt, g_value);
                    let full = slice(&rewritten, v0, v1);
                    let o = full.iter().position(|c| *c == '(').unwrap();
                    let c = full.iter().rposition(|c| *c == ')').unwrap();
                    let inner = strip(slice(full, o + 1, c));
                    let ind = grp(&rest, &nxt, g_indent).unwrap();
                    let (n0, n1) = span(&nxt, 0);
                    let mut split = slice(&rewritten, 0, n0).to_vec();
                    for part in [ind, &var, &[' ', '=', ' '][..], inner, &[';', '\n'][..], ind, &ntemp, &[' ', '=', ' '][..], &var, &[' ', '&', ' '][..], grp(&nvalue, &mk, mask_names["m"]).unwrap(), &[';', '\n'][..]] {
                        split.extend_from_slice(part);
                    }
                    split.extend_from_slice(slice_from(&rewritten, n1));
                    result.push((FAMILY.to_string(), split));
                }
            }
        }
        if result.len() >= 4 {
            break;
        }
    }
    result
}

fn re_pattern(p: &str) -> Vec<char> {
    p.chars().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "source_variable_reuse_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
