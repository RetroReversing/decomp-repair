//! case_label_copies.py: case labels that share one body, written as a copy of the body each.
use super::integer_repair_support::view;
use super::wave3_m_util::{finditer, span};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::{py_isalnum, py_isspace};

const FAMILY: &str = "case_label_copies";
const LABEL: &str = r"case\s+[^:;{}?]+:";
const MAX_LABELS: usize = 6;

type Text = Vec<char>;

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }

/// `_body_end(clean, start)`: just past the `break;`/`return ...;`/`continue;` that ends the arm starting at `start`.
fn body_end(clean: &[char], start: usize) -> Option<usize> {
    let case_default = re(r"(?:case|default)\b", 0);
    let leave_re = re(r"(?:break|return\b[^;{}]*|continue)\s*;", 0);
    let mut depth = 0i64;
    let mut last: Option<char> = None; // last non-space char of clean[start:i]
    let mut i = start;
    while i < clean.len() {
        let c = clean[i];
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
            if depth < 0 { return None; }
        } else if depth == 0 && (i == start || !(py_isalnum(clean[i - 1]) || clean[i - 1] == '_')) {
            if last.map_or(true, |l| ";{}".contains(l)) {
                if case_default.match_at(clean, i).is_some() { return None; }
                if let Some(l) = leave_re.match_at(clean, i) { return Some(l[1].unwrap()); }
            }
        }
        if !py_isspace(c) { last = Some(c); }
        i += 1;
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let run_re = re(&format!(r"(?<![\w])(?:{LABEL}\s*){{2,}}"), 0);
    let one = re(LABEL, 0);
    let not_copied = re(r"\bcase\b|\bdefault\b|\bstatic\b|^\s*[A-Za-z_]\w*\s*:(?!:)", MULTILINE);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for run in finditer(&run_re, clean, part.opening, part.end) {
        let (rs, re_) = span(&run, 0);
        let labels: Vec<(usize, usize)> = one.find_all(&clean[rs..re_]).iter().map(|m| (m[0].unwrap() + rs, m[1].unwrap() + rs)).collect();
        if labels.len() > MAX_LABELS { continue; }
        let Some(end) = body_end(clean, re_) else { continue };
        if not_copied.search(&clean[re_..end], 0).is_some() { continue; }
        // _split
        let first = labels[0].0;
        let line = source[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let body = &source[re_..end];
        let mut text: Text = vec![];
        for (k, &(a, b)) in labels.iter().enumerate() {
            if k > 0 { text.push('\n'); text.extend_from_slice(&indent); }
            text.extend_from_slice(&source[a..b]);
            text.push('\n');
            text.extend_from_slice(&indent);
            text.extend(cs("    "));
            text.extend_from_slice(body);
        }
        edits.push((first, end, text));
    }
    let apply = |chosen: &[(usize, usize, Text)]| -> Text {
        let mut sorted = chosen.to_vec();
        sorted.sort();
        let mut s = source.to_vec();
        for (a, b, t) in sorted.iter().rev() {
            let mut n = s[..(*a).min(s.len())].to_vec();
            n.extend_from_slice(t);
            n.extend_from_slice(&s[(*b).min(s.len())..]);
            s = n;
        }
        s
    };
    let mut out: Vec<(Text, Text)> = edits.iter().map(|e| (cs(FAMILY), apply(&[e.clone()]))).collect();
    if edits.len() > 1 { out.push((cs(FAMILY), apply(&edits))); }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_label_copies.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
