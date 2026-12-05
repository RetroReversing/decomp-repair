//! call_pointer_argument_precompute.py: a call's `base + offset` pointer argument computed before the `if` that sets another argument.
//! `None` (keep the Python): an offset Python's `int(text, 0)` rejects (leading zero) or one past 128 bits, and a call
//! within the first 5 characters of the file (a negative slice start in Python).
use super::csource::{blank, find};
use super::wave3_m_util::{find_sub, finditer, grp, int0, rstrip, span, find_ch};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "call_pointer_argument_precompute";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn st(t: &[char]) -> String { t.iter().collect() }

struct Call { start: usize, end: usize, indent: Text, func: Text, base: Text, off: Text, rest: Text }

fn apply(source: &[char], hits: &[(&Call, usize, Text)]) -> Text {
    let mut text = source.to_vec();
    let mut sorted: Vec<&(&Call, usize, Text)> = hits.iter().collect();
    sorted.sort_by(|a, b| b.0.start.cmp(&a.0.start));
    for (h, if_at, name) in sorted {
        let mut call = h.indent.clone();
        call.extend_from_slice(&h.func);
        call.push('(');
        call.extend_from_slice(name);
        call.extend_from_slice(&h.rest);
        call.extend(cs(");"));
        let mut n = text[..h.start].to_vec();
        n.extend(call);
        n.extend_from_slice(&text[h.end..]);
        text = n;
        let line = text[..(*if_at).min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut ins = h.indent.clone();
        ins.extend_from_slice(name);
        ins.extend(cs(" = "));
        ins.extend_from_slice(&h.base);
        ins.extend(cs(" + "));
        ins.extend_from_slice(&h.off);
        ins.extend(cs(";\n"));
        let mut n = text[..line].to_vec();
        n.extend(ins);
        n.extend_from_slice(&text[line..]);
        text = n;
    }
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_.0, span_.1) else { return Some(vec![]) };
    let call_re = re(&format!(r"^([ \t]*)({IDENT})\s*\(\s*({IDENT})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*((?:,[^;{{}}]*)?)\)\s*;"), MULTILINE);
    let call_ident = re(&format!(r"{IDENT}\s*\("), 0);
    let if1 = re(r"\bif\s*\([^{};]*\)\s*$", 0);
    let if2 = re(r"\bif\s*\((?:[^{};]|\([^{}]*\))*\)\s*$", 0);
    let else_re = re(r"\s*else\b", 0);
    let limit = &clean[..span_.1.min(clean.len())];
    let mut found: Vec<(Call, usize, Text)> = vec![];
    for m in finditer(&call_re, &clean, opening, span_.1) {
        let (hs, he) = span(&m, 0);
        let base = grp(limit, &m, 3).unwrap().to_vec();
        let rest = grp(limit, &m, 5).unwrap().to_vec();
        let lo = if opening > 400 { opening - 400 } else { 0 };
        let ptr = re(&format!(r"\bvoid\s*\*\s*{}\b", st(&escape(&base))), 0);
        if ptr.search(&clean[lo..span_.1.min(clean.len())], 0).is_none() || call_ident.search(&rest, 0).is_some() { continue; }
        let before = rstrip(&clean[opening..hs]);
        if before.last() != Some(&'}') { continue; }
        let mut depth = 0i64;
        let mut at = before.len() - 1;
        for pos in (0..before.len()).rev() {
            if before[pos] == '}' { depth += 1 } else if before[pos] == '{' { depth -= 1 }
            if depth == 0 { at = pos; break; }
        }
        let head = rstrip(&before[..at]);
        let Some(branch) = if1.search(head, 0).or_else(|| if2.search(head, 0)) else { continue };
        let body = &before[at..];
        let base_re = re(&format!(r"\b{}\b", st(&escape(&base))), 0);
        if hs < 5 { return None; }
        if base_re.search(body, 0).is_some() || else_re.match_at(&clean[hs - 5..hs], 0).is_some() { continue; }
        let if_at = opening + branch[0].unwrap();
        let off = grp(limit, &m, 4).unwrap().to_vec();
        let v = match int0(&off) { Ok(Some(v)) => v, _ => return None };
        let mut nm = base.clone();
        nm.extend(cs(&format!("_plus_{:X}", v)));
        found.push((Call { start: hs, end: he, indent: grp(limit, &m, 1).unwrap().to_vec(), func: grp(limit, &m, 2).unwrap().to_vec(), base, off, rest }, if_at, nm));
    }
    let refs: Vec<(&Call, usize, Text)> = found.iter().map(|(c, a, n)| (c, *a, n.clone())).collect();
    let mut out: Vec<Text> = refs.iter().map(|item| apply(source, &[item.clone()])).collect();
    if refs.len() > 1 { out.push(apply(source, &refs)); }
    let mut declared: Vec<Text> = vec![];
    for text in &out {
        let mut names: Vec<Text> = vec![];
        for (_, _, n) in &refs {
            let mut probe = n.clone();
            probe.extend(cs(" ="));
            if find_sub(text, &probe, 0).is_some() && !names.contains(n) { names.push(n.clone()); }
        }
        names.sort();
        let brace = find_ch(text, '{', span_.0, text.len())?;
        let nl = find_ch(text, '\n', brace, text.len());
        let body_at = nl.map_or(0, |p| p + 1);
        let mut indent: Text = text[body_at..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        if indent.is_empty() { indent = cs("  "); }
        let mut n = text[..body_at].to_vec();
        for nm in &names {
            n.extend_from_slice(&indent);
            n.extend(cs("void *"));
            n.extend_from_slice(nm);
            n.extend(cs(";\n"));
        }
        n.extend_from_slice(&text[body_at..]);
        if !declared.contains(&n) { declared.push(n); }
    }
    declared.truncate(LIMIT);
    Some(declared.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pointer_argument_precompute.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
