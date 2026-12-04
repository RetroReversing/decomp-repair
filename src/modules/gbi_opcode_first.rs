//! gbi_opcode_first.py: a display-list word whose opcode constant is written last, written first as the Gbi macro writes it.
use super::c_scan::close;
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;

const LIMIT: usize = 8;

/// `_top_ors(expr)`: the top-level operands of an `|` chain (no `||`), or `None`.
pub fn top_ors(expr: &[char]) -> Option<Vec<Text>> {
    let mut parts: Vec<Text> = vec![];
    let mut at = 0usize;
    let mut i = 0usize;
    while i < expr.len() {
        let c = expr[i];
        if c == '(' {
            // a `close` of -1 (no match) or a `None` (opening < 0, impossible here) both end the walk
            let cl = close(expr, i as isize, &['('], &[')'])?;
            if cl < 0 { return None; }
            i = cl as usize + 1;
            continue;
        }
        if c == '?' || c == ':' { return None; }
        if c == '|' {
            if expr.get(i + 1) == Some(&'|') || (i > 0 && expr[i - 1] == '|') { return None; }
            parts.push(strip(sl(expr, at, i)).to_vec());
            at = i + 1;
        }
        i += 1;
    }
    parts.push(strip(from(expr, at)).to_vec());
    if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty()) { Some(parts) } else { None }
}

/// The hex value of a text that fully matches `OPCODE`, `None` when it does not match.
fn opcode_value(t: &[char]) -> Option<u128> {
    let m = re(r"0[xX]0*([0-9A-Fa-f]{7,8})[uUlL]*\Z", 0).match_at(t, 0)?;
    let digits = g(t, &m, 1);
    let mut v: u128 = 0;
    for c in digits { v = v * 16 + c.to_digit(16).unwrap() as u128; }
    Some(v)
}

pub fn rewrites(source: &[char], name: &[char]) -> Vec<Text> {
    let sp = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', sp.0, sp.1);
    if opening < 0 { return vec![]; }
    let store = re(r"(?m)^([ \t]*[^;{}\n=]*[^=!<>+\-*/%&|^\s]\s*=\s*)([^;{}\n]+);", 0);
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&store, &clean, opening as usize, sp.1) {
        let (a, b) = span(&hit, 2);
        let expr = &source[a..b];
        let parts = match top_ors(expr) { Some(p) => p, None => continue };
        let last = parts.last().unwrap();
        match opcode_value(last) { Some(v) if v >= 0x01000000 => {} _ => continue }
        let lead = &expr[..expr.iter().take_while(|&&c| crate::scan::py_isspace(c)).count()];
        let mut joined: Vec<Text> = vec![last.clone()];
        joined.extend(parts[..parts.len() - 1].iter().cloned());
        let body: Text = joined.join(&cs(" | ")[..]);
        sites.push((a, b, cat(&[lead, &body])));
    }
    let mut result: Vec<Text> = vec![];
    for site in &sites {
        let text = cat(&[sl(source, 0, site.0), &site.2, from(source, site.1)]);
        if !result.contains(&text) { result.push(text); }
    }
    if sites.len() > 1 {
        let mut text = source.to_vec();
        for (a, b, new) in sites.iter().rev() {
            text = cat(&[sl(&text, 0, *a), new, from(&text, *b)]);
        }
        result.push(text);
    }
    if result.len() > LIMIT {
        let last = result.last().unwrap().clone();
        let mut r: Vec<Text> = result[..LIMIT - 1].to_vec();
        r.push(last);
        r
    } else {
        result
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    rewrites(source, name).into_iter().map(|t| (cs("gbi_opcode_first"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_opcode_first.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "gbi_opcode_first.rewrites" => Some(list(&rewrites(&text(a[0]), &text(a[1])), |t| s(t))),
        "gbi_opcode_first._top_ors" => Some(opt(top_ors(&text(a[0])), |v| list(&v, |t| s(t)))),
        _ => None,
    }
}
