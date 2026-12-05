//! masked_reads_narrow.py: a word local only ever read masked (`x & 0xFF`, `(u8)x`) and stepped or reset, declared narrow.
//! `variants` is `None` ("keep the Python") where Python's `int(text, 0)` raises (a decimal mask or stored value with a
//! leading zero such as `007`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, lstrip as strip_start, re, rstrip as rstrip_ws, slice, slice_from};
use super::wave3_m_util::{grp, int0, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "masked_reads_narrow";
const LIMIT: usize = 6;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn ends(t: &[char], any: &[&str]) -> bool {
    any.iter().any(|p| { let p = cs(p); t.len() >= p.len() && t[t.len() - p.len()..] == p[..] })
}
fn starts(t: &[char], any: &[&str]) -> bool {
    any.iter().any(|p| { let p = cs(p); t.len() >= p.len() && t[..p.len()] == p[..] })
}

fn header_write(before: &[char], after: &[char], limit: u128) -> Result<bool, ()> {
    let alone = ends(before, &["(", ";", ","]);
    if alone {
        if let Some(st) = re(&format!(r"\s*=\s*({NUMBER})\s*[;,]")).match_at(after, 0) {
            let k = grp(after, &st, 1).unwrap();
            return Ok(int0(k)?.map_or(false, |v| v <= limit));
        }
    }
    if ends(before, &["++", "--"]) {
        return Ok(ends(rstrip_ws(&before[..before.len() - 2]), &["(", ";", ","])
            && starts(strip_start(after), &[";", ",", ")"]));
    }
    Ok(alone && re(&format!(r"\s*(?:\+\+|--|[-+]=\s*{NUMBER})\s*[;,)]")).match_at(after, 0).is_some())
}

/// `_uses(clean, var, start, end, decl)`: `Ok(Some((kind, reads)))`, `Ok(None)` for Python's None, `Err` for a ValueError.
fn uses(clean: &[char], var: &str, start: usize, end: usize, decl: (usize, usize)) -> Result<Option<(&'static str, Vec<(usize, usize)>)>, ()> {
    let mut kinds: Vec<&'static str> = vec![];
    let mut reads = vec![];
    let masked = re(&format!(r"(?<![\w.>])(?:{var}\s*&\s*({NUMBER})[uU]?(?!\w)|\(\s*(u8|u16)\s*\)\s*{var}\b)"));
    let plain_eq = re(r"(?<![=!<>+\-*/%&|^])=$");
    for hit in finditer(&masked, clean, start, end) {
        let (hs, he) = span(&hit, 0);
        let kind: Option<&'static str> = if let Some(mask) = grp(clean, &hit, 1) {
            let kind = match int0(mask)? { Some(0xFF) => Some("u8"), Some(0xFFFF) => Some("u16"), _ => None };
            let before = rstrip_ws(slice(clean, start, hs));
            let after = strip_start(slice(clean, he, end));
            let plain = ends(before, &["(", ",", "{", ";", "["]) || plain_eq.search(before, 0).is_some();
            if !plain || !starts(after, &[")", ",", ";", "]"]) { return Ok(None); }
            kind
        } else if grp(clean, &hit, 2).unwrap() == cs("u8").as_slice() { Some("u8") } else { Some("u16") };
        let Some(kind) = kind else { return Ok(None) };
        if !kinds.contains(&kind) { kinds.push(kind); }
        reads.push((hs, he));
    }
    if kinds.len() != 1 { return Ok(None); }
    let kind = kinds[0];
    let limit: u128 = if kind == "u8" { 0xFF } else { 0xFFFF };
    let mut headers: Vec<(usize, usize)> = vec![];
    for lp in finditer(&re(r"(?<![\w.>])for\s*\("), clean, 0, end) {
        let (ls, le) = span(&lp, 0);
        if ls >= start {
            if let Some(after_paren) = close(clean, le - 1, '(', ')') {
                if after_paren > 0 {
                    headers.push((le, after_paren - 1));
                }
            }
        }
    }
    let mut writes = 0;
    let stepped_re = re(&format!(r"\s*(?:\+\+|--|[-+]=\s*{NUMBER}\s*(?=[;,)]))"));
    let stored_re = re(&format!(r"\s*=\s*({NUMBER})\s*;"));
    let stmt_ends = [";", "{", "}", ")", ":"];
    for hit in finditer(&re(&format!(r"(?<![\w.>]){var}\b")), clean, 0, end) {
        let (at, hend) = span(&hit, 0);
        if at < start || (decl.0 <= at && at < decl.1) || reads.iter().any(|&(a, b)| a <= at && at < b) { continue; }
        let before = rstrip_ws(slice(clean, start, at));
        let after = slice(clean, hend, end);
        if headers.iter().any(|&(a, b)| a <= at && at < b) {
            if header_write(before, after, limit)? {
                writes += 1;
                continue;
            }
            return Ok(None);
        }
        let stepped = stepped_re.match_at(after, 0);
        let prefixed = ends(before, &["++", "--"]);
        let stored = stored_re.match_at(after, 0);
        let mut statement = ends(before, &stmt_ends) || ends(before, &["else"]);
        if prefixed {
            statement = ends(rstrip_ws(&before[..before.len() - 2]), &stmt_ends);
            let rest = strip_start(after);
            if statement && starts(rest, &[";", ")"]) { writes += 1; continue; }
            return Ok(None);
        }
        if statement && stepped.as_ref().map_or(false, |s| starts(strip_start(slice_from(slice(clean, hend, end), s[1].unwrap())), &[";", ")"])) {
            writes += 1;
        } else if statement && stored.is_some() && {
            let k = grp(after, stored.as_ref().unwrap(), 1).unwrap();
            int0(k)?.map_or(false, |v| v <= limit)
        } {
            writes += 1;
        } else {
            return Ok(None);
        }
    }
    Ok(if !reads.is_empty() && writes > 0 { Some((kind, reads)) } else { None })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((lo, hi)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[..hi.min(clean.len())].iter().enumerate().skip(lo).find(|(_, &c)| c == '{').map(|(i, _)| i) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    if slice(&clean, opening, end).contains(&'#') { return Some(vec![]); }
    let mut plans: Vec<Vec<(usize, usize, Text)>> = vec![];
    let mut seen: Vec<Text> = vec![];
    let decl_re = re(r"(?<=[;{}])(\s*)(s32|int|signed\s+int|long)\s+([A-Za-z_]\w*)\s*;");
    for decl in finditer(&decl_re, &clean, opening, end) {
        let var = grp(&clean, &decl, 3).unwrap().to_vec();
        let v: String = var.iter().collect();
        if seen.contains(&var) || re(&format!(r"(?<![&\w\])])&\s*{v}\b")).search(slice(&clean, opening, end), 0).is_some() { continue; }
        seen.push(var.clone());
        if let Some((kind, reads)) = uses(&clean, &v, opening + 1, end, span(&decl, 0)).ok()? {
            let mut plan = vec![(decl[4].unwrap(), decl[5].unwrap(), cs(kind))];
            plan.extend(reads.into_iter().map(|(a, b)| (a, b, var.clone())));
            plans.push(plan);
        }
    }
    let apply = |edits: &[(usize, usize, Text)]| -> Text {
        let mut text = source.to_vec();
        let mut sorted = edits.to_vec();
        sorted.sort();
        for (a, b, new) in sorted.into_iter().rev() {
            let mut t = text[..a.min(text.len())].to_vec();
            t.extend(new);
            t.extend_from_slice(slice_from(&text, b));
            text = t;
        }
        text
    };
    let mut out: Vec<Text> = vec![];
    if plans.len() > 1 { out.push(apply(&plans.iter().flatten().cloned().collect::<Vec<_>>())); }
    for p in &plans { out.push(apply(p)); }
    let mut uniq: Vec<Text> = vec![];
    for t in out { if !uniq.contains(&t) { uniq.push(t); } }
    Some(uniq.into_iter().filter(|t| t != source).take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_reads_narrow.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
