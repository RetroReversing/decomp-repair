//! compare_load_sign.py: a narrow read the target loads with the other sign (`lh` where the source casts to `u16`).
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, re, slice, splice, Edit};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "compare_load_sign";
const LIMIT: usize = 6;
const COMPARE: &str = r"(?:==|!=|<=|>=|<|>)";

fn flip(kind: &str) -> Option<&'static str> {
    match kind {
        "u8" => Some("s8"),
        "u16" => Some("s16"),
        "s8" => Some("u8"),
        "s16" => Some("u16"),
        _ => None,
    }
}

fn width(kind: &str) -> char {
    if kind.ends_with('8') { 'b' } else { 'h' }
}

/// `_signs(asm)`: (byte signs, halfword signs) as (has 's', has 'u') pairs.
fn signs(asm: &[char]) -> [(bool, bool); 2] {
    let mut found = [(false, false); 2];
    for m in re(r"\b(lbu|lb|lhu|lh)\s+\$\w+\s*,").find_all(asm) {
        let op: String = group(asm, &m, 1).iter().collect();
        let k = if op.as_bytes()[1] == b'b' { 0 } else { 1 };
        if op.ends_with('u') { found[k].1 = true } else { found[k].0 = true }
    }
    found
}

type Where = (usize, usize);

fn read_end(clean: &[char], m: &[Option<usize>]) -> (Option<usize>, Option<Where>) {
    if let (Some(a), Some(b)) = (m[2], m[3]) {
        let mut at = m[1].unwrap();
        while at < clean.len() && py_isspace(clean[at]) {
            at += 1;
        }
        if clean.get(at) == Some(&'(') {
            let end = close_paren(clean, at).filter(|&e| e != 0);
            return (end, Some((a, b)));
        }
        let end = re(r"[\w.>-]+(?:\[[^\]]*\])?").match_at(clean, at).map(|m2| m2[1].unwrap());
        return (end, Some((a, b)));
    }
    let open = m[1].unwrap() - 1;
    let stop = close_paren(clean, open).filter(|&e| e != 0);
    let Some(stop) = stop else { return (None, None) };
    let inner = slice(clean, m[1].unwrap(), stop);
    let Some(typed) = re(r",\s*(?P<type>[su](?:8|16))\s*\*\s*,").search(inner, 0) else { return (None, None) };
    let base = m[1].unwrap();
    (Some(stop), Some((base + typed[2].unwrap(), base + typed[3].unwrap())))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some((body_start, body_end)) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let sg = signs(asm);
    let clean = blank(source);
    let mut sites: Vec<(usize, usize, Text, bool)> = vec![];
    let read = re(r"\*\s*\(\s*(?P<type>[su](?:8|16))\s*\*\s*\)|\bM2C_FIELD\s*\(");
    let after_re = re(&format!(r"\s*{COMPARE}"));
    let before_re = re(&format!(r"{COMPARE}\s*\(?\s*$"));
    for m in finditer(&read, &clean, body_start, body_end) {
        let (end, wh) = read_end(&clean, &m);
        let (Some(end), Some(wh)) = (end, wh) else { continue };
        let kind: String = slice(&clean, wh.0, wh.1).iter().collect();
        let ms = m[0].unwrap();
        let before = slice(&clean, body_start.max(ms.saturating_sub(6)).min(ms), ms);
        let after = slice(&clean, end, end + 6);
        if after_re.match_at(after, 0).is_none() && before_re.search(before, 0).is_none() {
            continue;
        }
        let have = sg[if width(&kind) == 'b' { 0 } else { 1 }];
        if !have.0 && !have.1 {
            continue;
        }
        let new = cs(flip(&kind).unwrap());
        let signed = kind.starts_with('u'); // SIGNED keys are the unsigned types
        let n = have.0 as u8 + have.1 as u8;
        if signed && !have.1 && have.0 {
            sites.push((wh.0, wh.1, new, true));
        } else if !signed && !have.0 && have.1 {
            sites.push((wh.0, wh.1, new, true));
        } else if n == 2 {
            sites.push((wh.0, wh.1, new, false));
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let apply = |chosen: &[(usize, usize, Text, bool)]| -> Text {
        let mut c = chosen.to_vec();
        c.sort();
        c.reverse();
        let edits: Vec<Edit> = c.into_iter().map(|(a, b, n, _)| (a, b, n)).collect();
        splice(source.to_vec(), &edits)
    };
    let certain: Vec<_> = sites.iter().filter(|s| s.3).cloned().collect();
    let mut result: Vec<Text> = if certain.is_empty() { vec![] } else { vec![apply(&certain)] };
    if sites.len() > 1 || certain.is_empty() {
        for s in sites.iter().take(LIMIT) {
            result.push(apply(std::slice::from_ref(s)));
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for t in result {
        if seen.contains(&t) {
            continue;
        }
        seen.push(t.clone());
        if t != source {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "compare_load_sign.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
