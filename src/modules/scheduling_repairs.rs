//! scheduling_repairs.py: small scheduling shapes seen in captured matches (chained local order, a void tail call,
//! an empty polling loop guard, a terminal conjunction spelled as ordered guards).
use super::csource::strip;
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren};
use super::wave3_m_util::{finditer, fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}
fn rstrip(t: &[char]) -> &[char] {
    let n = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |i| i + 1);
    &t[..n]
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
/// `while condition.startswith('(') and close(condition, 0) == len(condition): condition = condition[1:-1].strip()`
fn peel(mut c: Text) -> Text {
    while c.first() == Some(&'(') && close_paren(&c, 0) == Some(c.len()) {
        c = strip(&c[1..c.len() - 1]).to_vec();
    }
    c
}

/// `variants(source, name)`: at most eight `(family, new_source)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(mut part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    part.end = rstrip(&part.clean[..part.end.min(part.clean.len())]).len();
    let mut result: Vec<(String, Text)> = vec![];
    let o = part.opening;
    // Reversing equal-type local stores keeps both values but changes register preference.
    let mut declarations: Vec<(Text, (usize, Text))> = vec![]; // name -> (end, type)
    for d in locals_for(&part) {
        let entry = (d.end, d.type_(&part).to_vec());
        match declarations.iter_mut().find(|(n, _)| n == d.name(&part)) {
            Some(e) => e.1 = entry,
            None => declarations.push((d.name(&part).to_vec(), entry)),
        }
    }
    let body = part.body().to_vec();
    let chained = re(&format!(r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*=\s*({NUMBER})\s*\)\s*;"));
    for hit in chained.find_all(&body) {
        let (a, b, value) = (grp(&body, &hit, 1).unwrap(), grp(&body, &hit, 2).unwrap(), grp(&body, &hit, 3).unwrap());
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let prefix = rstrip(&body[..hs]);
        let (da, db) = (declarations.iter().find(|(n, _)| n == a), declarations.iter().find(|(n, _)| n == b));
        let (Some(da), Some(db)) = (da, db) else { continue };
        if a == b || da.1 .1 != db.1 .1 || da.1 .0 > o + 1 + hs || db.1 .0 > o + 1 + hs {
            continue;
        }
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let text = format!("{} = ({} = {});", string(b), string(a), string(value));
        result.push(("chained_local_order".to_string(), edit(source, &[(o + 1 + hs, o + 1 + he, cs(&text))])));
    }
    // Only a true void definition may return a discarded call. Leave unbraced guards alone.
    let signature = &part.clean[..o];
    if re(&format!(r"\bvoid\s+{}\s*\([^;{{}}]*\)\s*$", string(&escape(name)))).search(signature, 0).is_none() {
        result.truncate(8);
        return result;
    }
    if let Some(hit) = re(&format!(r"\b({IDENT})\s*\([^;{{}}]*\)\s*;\s*$")).search(&body, 0) {
        let callee = string(grp(&body, &hit, 1).unwrap());
        if !["if", "while", "switch", "return"].contains(&callee.as_str()) {
            let prefix = rstrip(&body[..hit[0].unwrap()]);
            if (prefix.is_empty() || ";}".contains(*prefix.last().unwrap())) && count(prefix, '{') == count(prefix, '}') {
                let start = o + 1 + hit[0].unwrap();
                result.push(("void_tail_call".to_string(), edit(source, &[(start, start, cs("\nreturn (void)"))])));
            }
        }
    }
    // Empty polling loops can use an explicit entry guard.
    let tail = result.iter().find(|(f, _)| f == "void_tail_call").map(|(_, t)| t.clone());
    let empty_arm = re(r"\s*\{\s*\}");
    for wait in re(r"\bwhile\s*\(").find_all(&body) {
        let (ws, we) = (wait[0].unwrap(), wait[1].unwrap());
        let start = o + 1 + ws;
        let cond_end = close_paren(&part.clean, o + 1 + we - 1);
        let arm = cond_end.and_then(|c| empty_arm.match_at(&part.clean[c.min(part.clean.len())..], 0));
        let prefix = rstrip(&part.clean[o + 1..start]);
        let bad_prefix = prefix.last().map_or(false, |l| !";{}".contains(*l));
        let Some(arm) = arm else { continue };
        if bad_prefix {
            continue;
        }
        let cond_end = cond_end.unwrap();
        let end = cond_end + arm[1].unwrap();
        let condition = string(&source[o + 1 + we..cond_end - 1]);
        let replacement = cs(&format!("if ({condition}) do {{}} while ({condition});"));
        result.push(("empty_wait_guard".to_string(), edit(source, &[(start, end, replacement.clone())])));
        if let Some(t) = &tail {
            result.push(("empty_wait_tail_call".to_string(), edit(t, &[(start, end, replacement)])));
        }
        break;
    }
    // A terminal conjunction can be spelled as ordered guards.
    let open_arm = re(r"\s*\{");
    let term_re = format!(r"{IDENT}\s*(?:<=|>=|==|!=|<|>)\s*-?\s*{NUMBER}");
    let banned = re(r"\b(?:goto|case|default|break|continue)\b|(?<!:):(?!:)");
    for hit in re(r"\bif\s*\(").find_all(&body) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let start = o + 1 + hs;
        let before = &part.clean[o + 1..start];
        if count(before, '{') != count(before, '}') || rstrip(before).last().map_or(false, |l| !";}".contains(*l)) {
            continue;
        }
        let cond_end = close_paren(&part.clean, o + 1 + he - 1);
        let arm = cond_end.and_then(|c| open_arm.match_at(&part.clean[c.min(part.clean.len())..], 0));
        let opening2 = match (cond_end, &arm) {
            (Some(c), Some(a)) => Some(c + a[1].unwrap() - 1),
            _ => None,
        };
        let end = opening2.and_then(|p| close(&part.clean, p, '{', '}'));
        let Some(end) = end.filter(|&e| e != 0) else { continue };
        let opening2 = opening2.unwrap();
        let tail_text = if end < part.end.saturating_sub(1) { &part.clean[end..part.end - 1] } else { &part.clean[..0] };
        if !strip(tail_text).is_empty() {
            continue;
        }
        let cond_end = cond_end.unwrap();
        let condition = peel(strip(&part.clean[o + 1 + he..cond_end - 1]).to_vec());
        let terms: Vec<&[char]> = split_and(&condition);
        if !(2..=6).contains(&terms.len()) {
            continue;
        }
        let mut valid = true;
        for term in &terms {
            let t = peel(strip(term).to_vec());
            if fullmatch(&[&cs(&term_re)], 0, &t).is_none() {
                valid = false;
            }
        }
        if !valid || banned.search(&part.clean[opening2 + 1..end - 1], 0).is_some() {
            continue;
        }
        let mut guards: Text = vec![];
        for term in &terms {
            guards.extend(cs("if (!("));
            guards.extend_from_slice(strip(term));
            guards.extend(cs(")) return;\n"));
        }
        let repl = cat(&[&guards, &source[opening2..end.min(source.len())]]);
        result.push(("terminal_bounds_guards".to_string(), edit(source, &[(start, end, repl)])));
    }
    let _ = (finditer, span);
    result.truncate(8);
    result
}

/// `text.split('&&')`.
fn split_and(t: &[char]) -> Vec<&[char]> {
    let mut parts = vec![];
    let (mut last, mut i) = (0, 0);
    while i + 1 < t.len() {
        if t[i] == '&' && t[i + 1] == '&' {
            parts.push(&t[last..i]);
            i += 2;
            last = i;
        } else {
            i += 1;
        }
    }
    parts.push(&t[last..]);
    parts
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scheduling_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
