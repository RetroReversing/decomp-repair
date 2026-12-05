//! ternary_call_arms.py: a call whose argument is a `?:`, made in each arm of an `if`/`else` instead.
use super::c_scan;
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;

const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn split_args(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut at) = (vec![], 0i64, lo);
    for i in lo..hi {
        let c = clean[i];
        if "([{".contains(c) { depth += 1; } else if ")]}".contains(c) { depth -= 1; } else if c == ',' && depth == 0 {
            out.push((at, i));
            at = i + 1;
        }
    }
    out.push((at, hi));
    out
}

fn paren_closes_all(body: &[char]) -> bool {
    body.first() == Some(&'(') && c_scan::close(body, 0, &['('], &[')']) == Some(body.len() as isize - 1)
}

/// `_ternary(text)`: (condition, a, b) of a top-level `c ? a : b`.
fn ternary(text: &[char]) -> Option<(Vec<char>, Vec<char>, Vec<char>)> {
    let mut body = strip(text);
    while paren_closes_all(body) { body = strip(&body[1..body.len() - 1]); }
    let (mut depth, mut q) = (0i64, None);
    for (i, &c) in body.iter().enumerate() {
        if "([{".contains(c) { depth += 1; } else if ")]}".contains(c) { depth -= 1; } else if c == '?' && depth == 0 { q = Some(i); break; }
    }
    let q = q?;
    let (mut depth, mut nested) = (0i64, 0usize);
    for i in q + 1..body.len() {
        let c = body[i];
        if "([{".contains(c) { depth += 1; } else if ")]}".contains(c) { depth -= 1; } else if c == '?' && depth == 0 { nested += 1; } else if c == ':' && depth == 0 {
            if nested > 0 { nested -= 1; continue; }
            return Some((strip(&body[..q]).to_vec(), strip(&body[q + 1..i]).to_vec(), strip(&body[i + 1..]).to_vec()));
        }
    }
    None
}

fn plain(expr: &[char]) -> bool {
    let call = rx(&[&cs(IDENT), &cs(r"\s*\(")], 0);
    let asg = rx(&[&cs(r"(?<![=!<>])=(?!=)|\+\+|--")], 0);
    call.search(expr, 0).is_none() && asg.search(expr, 0).is_none()
}

fn idents(t: &[char]) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = vec![];
    for c in rx(&[&cs(IDENT)], 0).find_all(t) {
        let g = grp(t, &c, 0).unwrap().to_vec();
        if !out.contains(&g) { out.push(g); }
    }
    out
}

/// `rewrites(source, name)`.
pub fn rewrites(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    let call_re = rx(&[&cs(&format!(r"^([ \t]*)((?:{IDENT}\s*=\s*)?)({IDENT})\s*\("))], MULTILINE);
    let next_re = rx(&[&cs(&format!(r"[ \t]*{IDENT}\s*(?:[-+*/|&^]?=[^;{{}}=][^;{{}}]*|\+\+|--);[ \t]*\n"))], 0);
    let semi_re = rx(&[&cs(r"\s*;")], 0);
    let nl_re = rx(&[&cs(r"[ \t]*\n?")], 0);
    let ws_re = rx(&[&cs(r"\s*")], 0);
    let skip: Vec<Vec<char>> = ["if", "while", "for", "switch", "return", "sizeof"].iter().map(|s| cs(s)).collect();
    let mut result: Vec<Vec<char>> = vec![];
    for hit in finditer(&call_re, &clean, opening, end) {
        if skip.iter().any(|k| k.as_slice() == grp(&clean, &hit, 3).unwrap()) { continue; }
        let hit_start = hit[0].unwrap();
        let paren = hit[1].unwrap() - 1;
        let close = c_scan::close(&clean, paren as isize, &['('], &[')']).unwrap();
        if close < 0 || close as usize >= end || semi_re.match_at(&clean[close as usize + 1..], 0).is_none() { continue; }
        let close = close as usize;
        let h2 = hit[4].unwrap();
        let prev = rstrip(&clean[..h2]);
        if let Some(&l) = prev.last() { if !";{}".contains(l) { continue; } }
        let semi = close + clean[close..].iter().position(|&c| c == ';').unwrap();
        let args = split_args(&clean, paren + 1, close);
        let picks: Vec<(usize, _)> = args.iter().enumerate().filter_map(|(i, &(a, b))| ternary(&source[a..b]).map(|t| (i, t))).collect();
        if picks.len() != 1 { continue; }
        let (index, (cond, yes, no)) = picks.into_iter().next().unwrap();
        let mut cond = cond;
        if paren_closes_all(&cond) { cond = strip(&cond[1..cond.len() - 1]).to_vec(); }
        if !plain(&cond) || args.iter().enumerate().any(|(j, &(a, b))| j != index && ternary(&source[a..b]).is_some()) { continue; }
        let indent = grp(&clean, &hit, 1).unwrap();
        let (a, b) = args[index];
        let lead_end = ws_re.match_at(&source[a..b], 0).unwrap()[1].unwrap();
        let lead = &source[a..a + lead_end];
        let head = join(&[&source[h2..a], lead]);
        let tail = &source[b..semi + 1];
        let call = |value: &[char]| join(&[&head, value, tail]);
        let inner = join(&[indent, &cs("    ")]);
        let after = semi + 1 + nl_re.match_at(&source[semi + 1..], 0).unwrap()[1].unwrap();
        let nxt = next_re.match_at(&clean, after);
        let names = idents(&clean[h2..semi]);
        let movable = match &nxt {
            Some(n) => {
                let nt = &clean[n[0].unwrap()..n[1].unwrap()];
                rx(&[&cs(IDENT), &cs(r"\s*\(")], 0).search(nt, 0).is_none() && !idents(nt).iter().any(|w| names.contains(w))
            }
            None => false,
        };
        let neg = join(&[&cs("!("), &cond, &cs(")")]);
        for (test, first, second) in [(&cond, &yes, &no), (&neg, &no, &yes)] {
            let split = join(&[indent, &cs("if ("), test, &cs(") {\n"), &inner, &call(first), &cs("\n"), indent, &cs("} else {\n"),
                               &inner, &call(second), &cs("\n"), indent, &cs("}")]);
            let mut texts = vec![join(&[&source[..hit_start], &split, &source[semi + 1..]])];
            if movable {
                let ne = nxt.as_ref().unwrap()[1].unwrap();
                texts.push(join(&[&source[..hit_start], &source[after..ne], &split, &cs("\n"), &source[ne..]]));
            }
            for t in texts { if !result.contains(&t) { result.push(t); } }
        }
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    rewrites(source, name).into_iter().map(|t| (cs("ternary_call_arms"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_call_arms.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        "ternary_call_arms.rewrites" => {
            let r = rewrites(&text(a[0]), &text(a[1]));
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
