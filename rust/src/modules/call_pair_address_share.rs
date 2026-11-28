//! call_pair_address_share.py: two consecutive calls that both take `&x` first, sharing one pointer local.
//! `variants` returns `None` where the Python raises (`find(text, name)` is `None` after a rewrite): keep the Python.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, group, re, re_m, rstrip, lstrip, slice, splice, Edit};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "call_pair_address_share";
const LOCAL: &str = "__repair_point";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
type Text = Vec<char>;

/// `_python_statements(clean, lo, hi)`: the `(start, end)` of each simple statement ending in `;`.
fn statements(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let (mut out, mut start, mut depth) = (vec![], None::<usize>, 0i64);
    let mut i = lo;
    while i < hi.min(clean.len()) {
        let c = clean[i];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && (c == '{' || c == '}') {
            start = None;
        } else if depth == 0 && c == ';' {
            if let Some(s) = start {
                out.push((s, i + 1));
            }
            start = None;
        } else if start.is_none() && !py_isspace(c) && depth == 0 {
            start = Some(i);
        }
        i += 1;
    }
    out
}

fn local_type(body: &[char], name: &[char]) -> Option<Text> {
    let n: String = name.iter().collect();
    let rx = re_m(&format!(r"^[ \t]*(?:volatile\s+)?({IDENT}(?:\s+{IDENT})?)\s*(\**)\s*(?<!\w){n}\s*(\[[^\]]*\])?\s*;"));
    let m = rx.search(body, 0)?;
    let (base, stars) = (group(body, &m, 1), group(body, &m, 2));
    if base == cs("return") || base == cs("goto") || base == cs("else") {
        return None;
    }
    let mut out = base.to_vec();
    out.push(' ');
    out.extend(stars);
    out.push('*');
    Some(out)
}

struct Pair {
    a0: usize,
    b1: usize,
    x: Text,
    kind: Text,
}

fn rewrite(source: &[char], chosen: &[&Pair]) -> Text {
    let mut order: Vec<&&Pair> = chosen.iter().collect();
    order.sort_by(|p, q| (p.a0, p.b1, &p.x, &p.kind).cmp(&(q.a0, q.b1, &q.x, &q.kind)));
    order.reverse();
    let mut text = source.to_vec();
    for p in order {
        let xs: String = p.x.iter().collect();
        let rx = re(&format!(r"(?<=\()\s*&\s*{xs}\b(?!\s*[\[.(]|\s*->)"));
        let run = sub(&rx, slice(&text, p.a0, p.b1), &cs(LOCAL));
        let mut repl = cs(LOCAL);
        repl.extend(cs(" = &"));
        repl.extend(&p.x);
        repl.extend(cs("; "));
        repl.extend(run);
        let e: Edit = (p.a0, p.b1, repl);
        text = splice(text, &[e]);
    }
    text
}

fn declare(text: &[char], name: &[char], kind: &[char]) -> Option<Text> {
    let f = find(text, name)?;
    let at = text.iter().skip(f.0).position(|&c| c == '{').map_or(0, |p| f.0 + p + 1);
    let mut out = text[..at].to_vec();
    out.extend(cs("\n    "));
    out.extend(kind);
    out.extend(cs(LOCAL));
    out.push(';');
    out.extend_from_slice(&text[at..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| span.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if super::pattern_repairs::contains(&clean, LOCAL) {
        return Some(vec![]);
    }
    let body = slice(&clean, opening, end).to_vec();
    let stmts = statements(&clean, opening + 1, end.saturating_sub(1));
    let call_rx = re(&format!(r"\b{IDENT}\s*\("));
    let lead_rx = re(&format!(r"\b{IDENT}\s*\(\s*&\s*({IDENT})\b(?!\s*[\[.(]|\s*->)"));
    let kw_rx = re(r"\s*(?:if|while|for|switch|return|goto)\b");
    let mut pairs: Vec<Pair> = vec![];
    for w in stmts.windows(2) {
        let ((a0, a1), (b0, b1)) = (w[0], w[1]);
        let (first, second) = (slice(&clean, a0, a1), slice(&clean, b0, b1));
        let mut joined = first.to_vec();
        joined.push(' ');
        joined.extend_from_slice(second);
        if !lstrip(rstrip(slice(&clean, a1, b0))).is_empty() || kw_rx.match_at(&joined, 0).is_some() {
            continue;
        }
        if call_rx.find_all(first).len() != 1 || call_rx.find_all(second).len() != 1 {
            continue;
        }
        let (Some(lead), Some(again)) = (lead_rx.search(first, 0), lead_rx.search(second, 0)) else { continue };
        let x = group(first, &lead, 1).to_vec();
        if x != group(second, &again, 1) {
            continue;
        }
        let mut kind = local_type(&body, &x);
        let xs: String = x.iter().collect();
        let alias = re_m(&format!(r"^[ \t]*#\s*define\s+{xs}\s+({IDENT})\s*\[")).search(source, 0);
        if kind.is_none() {
            if let Some(al) = alias {
                kind = local_type(&body, group(source, &al, 1));
            }
        }
        let Some(kind) = kind else { continue };
        pairs.push(Pair { a0, b1, x, kind });
    }
    if pairs.is_empty() {
        return Some(vec![]);
    }
    let mut kinds: Vec<&Text> = vec![];
    for p in &pairs {
        if !kinds.contains(&&p.kind) {
            kinds.push(&p.kind);
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    if kinds.len() == 1 && pairs.len() > 1 {
        let all: Vec<&Pair> = pairs.iter().collect();
        out.push((cs(FAMILY), declare(&rewrite(source, &all), name, kinds[0])?));
    }
    for p in pairs.iter().take(LIMIT) {
        out.push((cs(FAMILY), declare(&rewrite(source, &[p]), name, &p.kind)?));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pair_address_share.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
