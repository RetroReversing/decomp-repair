//! helper_call_expand.py: a call to a private `inline` helper written as the helper's own expression.
//! `variants(source, name)`. Arguments are split by the pure-Python loop (the typed kernel gives the same answers).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, rstrip, lstrip, slice, Edit};
use super::wave3_m_util::sub;
use super::{cs, escape};

const FAMILY: &str = "helper_call_expand";
const LIMIT: usize = 4;

/// `_python_split`: top-level comma pieces (depth counted over `(`/`[` and `)`/`]`), stripped, empty ones dropped.
fn split(text: &[char]) -> Vec<Vec<char>> {
    let (mut parts, mut depth, mut start) = (vec![], 0i32, 0);
    for (at, &ch) in text.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i32 - (ch == ')' || ch == ']') as i32;
        if ch == ',' && depth == 0 {
            parts.push(&text[start..at]);
            start = at + 1;
        }
    }
    parts.push(&text[start..]);
    parts.into_iter().map(|p| rstrip(lstrip(p)).to_vec()).filter(|p| !p.is_empty()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let helper_rx = re_m(&format!(
        r"^[ \t]*(?:inline\s+static|static\s+inline)\s+[\w ]+?\s+(?P<name>{IDENT})\s*\((?P<params>[^)]*)\)\s*\{{\s*return\s+(?P<expr>[^;{{}}]+);\s*\}}"
    ));
    let (g_name, g_params, g_expr) = (helper_rx.names["name"], helper_rx.names["params"], helper_rx.names["expr"]);
    let simple = re(&format!(r"^\s*(?:\(\s*[\w ]+\)\s*)?(?:{IDENT}|0[xX][0-9a-fA-F]+|\d+)\s*$"));
    let lastident = re(&format!(r"^.*?({IDENT})\s*$"));
    let mut results: Vec<(Vec<char>, Vec<char>)> = vec![];
    let head = slice(clean, 0, part.opening);
    for helper in helper_rx.find_all(head) {
        let params: Vec<Vec<char>> = split(group(head, &helper, g_params))
            .into_iter()
            .map(|p| {
                let p = rstrip(lstrip(&p)).to_vec();
                match lastident.search(&p, 0) {
                    Some(m) => group(&p, &m, 1).to_vec(),
                    None => p,
                }
            })
            .collect();
        let expr = rstrip(lstrip(group(head, &helper, g_expr))).to_vec();
        let word = |p: &[char]| -> String { escape(p).iter().collect() };
        if params.is_empty() || params.iter().any(|p| re(&format!(r"(?<![\w.>]){}\b", word(p))).find_all(&expr).len() > 1) {
            continue;
        }
        let hname = word(group(head, &helper, g_name));
        let mut edits: Vec<Edit> = vec![];
        let region = slice(clean, part.opening, part.end);
        for call in re(&format!(r"(?<![\w.>]){hname}\s*\(")).find_all(region) {
            let at = part.opening + call[0].unwrap();
            let Some(stop) = close(clean, part.opening + call[1].unwrap() - 1, '(', ')') else { continue };
            let args = split(slice(clean, part.opening + call[1].unwrap(), stop - 1));
            if args.len() != params.len() || !args.iter().all(|a| simple.match_at(a, 0).is_some()) {
                continue;
            }
            let mut body = expr.clone();
            for (p, a) in params.iter().zip(&args) {
                body = sub(&re(&format!(r"(?<![\w.>]){}\b", word(p))), a, &body, 0);
            }
            let mut rep = cs("(");
            rep.extend(body);
            rep.push(')');
            edits.push((at, stop, rep));
        }
        if !edits.is_empty() {
            let text = edit(source, &edits);
            if text != source && !results.iter().any(|(_, t)| *t == text) {
                results.push((cs(FAMILY), text));
            }
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "helper_call_expand.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
