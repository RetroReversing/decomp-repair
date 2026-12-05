//! volatile_access_pin.py: two neighbouring accesses through one base pointer, both made `volatile`.
//! `None` (keep the Python): an access offset spelled with leading zeros in decimal (`int('010', 0)` raises) or one
//! that does not fit 128 bits.
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

const LIMIT: usize = 24;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> { csource::grp(t, c, n) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn access_rx() -> Regex {
    re(&format!(
        r"\*\(\(\s*([A-Za-z_][\w ]*?)\s*\*\s*\)\s*\(\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*({ID})\s*\)\s*\+\s*({NUM})\s*\)\)|\*\(\s*([A-Za-z_][\w ]*?)\s*\*\s*\)\s*\(\(\s*(?:char|u8|s8)\s*\*\s*\)\s*({ID})\s*\+\s*({NUM})\s*\)"
    ), 0)
}

/// An access: (start, end, base, offset, compact).
type Access = (usize, usize, Text, u128, bool);

/// Python `int(text, 0)` for `0x..` or decimal digits; `None` when Python raises or the value is huge.
fn int0(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return None; }
    s.parse::<u128>().ok()
}

fn statements(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize, bool)> {
    let skip = re(r"\s*(?:if|else|while|for|do|switch|case|default|return|goto|break|continue|typedef)\b", 0);
    let (mut out, mut start, mut previous_end, mut depth) = (vec![], opening + 1, None::<usize>, 0i64);
    for at in opening + 1..closing {
        let ch = clean[at];
        if ch == '(' || ch == '[' { depth += 1; }
        else if ch == ')' || ch == ']' { depth -= 1; }
        else if depth == 0 && (ch == '{' || ch == '}' || ch == ':') { start = at + 1; previous_end = None; }
        else if depth == 0 && ch == ';' {
            let text = &clean[start..at];
            if !csource::strip(text).is_empty() && skip.match_at(text, 0).is_none() {
                let adjacent = previous_end.is_some_and(|p| csource::strip(csource::sl(clean, p, start)).is_empty());
                out.push((start, at + 1, adjacent));
            }
            start = at + 1; previous_end = Some(at + 1);
        }
    }
    out
}

fn accesses(clean: &[char], begin: usize, end: usize, rxa: &Regex) -> Option<Vec<Access>> {
    let limited = &clean[..end.min(clean.len())];
    let mut found = vec![];
    let mut pos = begin;
    while let Some(m) = rxa.search(limited, pos) {
        if m[0].unwrap() == m[1].unwrap() { return None; }
        let compact = m[2].is_none();
        let (base, off) = if compact { (g(limited, &m, 5)?, g(limited, &m, 6)?) } else { (g(limited, &m, 2)?, g(limited, &m, 3)?) };
        found.push((m[0].unwrap(), m[1].unwrap(), base.to_vec(), int0(off)?, compact));
        pos = m[1].unwrap();
    }
    Some(found)
}

fn is_store(clean: &[char], end: usize) -> bool {
    re(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)", 0).match_at(csource::sl(clean, end, end + 5), 0).is_some()
}

fn replace_all(t: &[char], pat: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(pat) { out.extend_from_slice(with); i += pat.len(); } else { out.push(t[i]); i += 1; }
    }
    out
}

fn mark(source: &[char], at: usize) -> Text {
    let after = re(r"\*\(\(?\s*", 0).match_at(source, at).unwrap()[1].unwrap();
    join(&[&source[..after], &cs("volatile "), &source[after..]])
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let opening = clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0);
    let closing = clean[..span.1].iter().rposition(|&c| c == '}');
    let (Some(opening), Some(closing)) = (opening, closing) else { return Some(vec![]) };
    if closing < opening || re(r"^\s*#", MULTILINE).search(&clean[span.0..span.1], 0).is_some() { return Some(vec![]); }
    let sts = statements(&clean, opening, closing);
    let rxa = access_rx();
    let effect = re(r"\+\+|--|\w\s*\(", 0);
    let vol = re(r"\bvolatile\b", 0);
    let mut pairs: Vec<(bool, usize, Access, Access)> = vec![];
    for w in sts.windows(2) {
        let ((a, b, _), (c, d, adjacent)) = (w[0], w[1]);
        if !adjacent { continue; }
        let first = accesses(&clean, a, b, &rxa)?;
        let second = accesses(&clean, c, d, &rxa)?;
        if first.len() != 1 || second.len() != 1 { continue; }
        let (x, y) = (&first[0], &second[0]);
        if effect.search(&replace_all(&clean[a..b], &clean[x.0..x.1], &[]), 0).is_some()
            || effect.search(&replace_all(&clean[c..d], &clean[y.0..y.1], &[]), 0).is_some() { continue; }
        if x.2 != y.2 || x.3 == y.3 || vol.search(&join(&[&clean[x.0..x.1], &clean[y.0..y.1]]), 0).is_some() { continue; }
        let (sf, ss) = (is_store(&clean, x.1), is_store(&clean, y.1));
        if sf && ss { continue; }
        pairs.push((!(sf && !ss), a, x.clone(), y.clone()));
    }
    pairs.sort_by_key(|p| (p.0, p.1));
    let (mut out, mut seen): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![]);
    for (_, _, x, y) in pairs {
        let mut new = source.to_vec();
        let mut two = [&x, &y];
        two.sort_by_key(|a| std::cmp::Reverse(a.0));
        for a in two { new = mark(&new, a.0); }
        if new != source && !seen.contains(&new) {
            seen.push(new.clone());
            out.push((cs("volatile_access_pin"), new));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_access_pin.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
