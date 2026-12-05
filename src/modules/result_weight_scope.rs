//! result_weight_scope.py: each statement `V = f(..);` offered in a `do { } while (0);` scope of its own, and the lone-statement `if` around it.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use crate::pyre::MULTILINE;
use std::collections::HashSet;

const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";

fn keyword(t: &[char]) -> bool {
    ["if", "while", "for", "switch", "return", "sizeof", "do", "else"].iter().any(|k| t == cs(k).as_slice())
}

/// `_span(source, name)`: the body start (its `{`) and the function end, `None` when absent.
pub fn span_of(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let pat = super::rx(&[&cs(r"\b"), &super::escape(name), &cs(r"\s*\([^{};]*\)\s*{")], 0);
    let m = pat.search(sl(&clean, sp.0, sp.1), 0)?;
    Some((sp.0 + m[1].unwrap() - 1, sp.1))
}

/// `_python_close(text, at, left, right)`: one past the closer of the bracket at `at`, `None` when unbalanced.
fn close_past(text: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0;
    for i in at..text.len() {
        if text[i] == left { depth += 1; } else if text[i] == right {
            depth -= 1;
            if depth == 0 { return Some(i + 1); }
        }
    }
    None
}

fn wrap(source: &[char], start: usize, end: usize) -> Text {
    let line = (rfind_ch(source, '\n', 0, start) + 1) as usize;
    let nl = find_ch(source, '\n', end, usize::MAX);
    let stop = if nl < 0 { source.len() } else { nl as usize + 1 };
    let indent_len = from(source, line).iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent = sl(source, line, line + indent_len).to_vec();
    let seg = sl(source, line, stop);
    let mut seg_end = seg.len();
    while seg_end > 0 && seg[seg_end - 1] == '\n' { seg_end -= 1; }
    let mut body: Text = vec![];
    for text in seg[..seg_end].split(|&c| c == '\n') {
        if !strip(text).is_empty() {
            body.extend(cs("  "));
            body.extend_from_slice(text);
        }
        body.push('\n');
    }
    let mut out = sl(source, 0, line).to_vec();
    for part in [&indent[..], &cs("do\n"), &indent, &cs("{\n"), &body, &indent, &cs("}\n"), &indent, &cs("while (0);\n")] {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(from(source, stop));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = span_of(source, name) else { return vec![] };
    let clean = blank(source);
    let statement = re(&format!(r"^[ \t]*(?P<var>{IDENT})\s*=\s*(?P<call>{IDENT})\s*\([^;{{}}]*\)\s*;[ \t]*$"), MULTILINE);
    let body = sl(&clean, sp.0, sp.1);
    let (mut guarded, mut plain): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let else_rx = re(r"\s*else\b", 0);
    let if_rx = re(r"\bif\s*$", 0);
    for hit in finditer(&statement, &clean, sp.0, sp.1) {
        let (var, call) = (g(&clean, &hit, 1), g(&clean, &hit, 2));
        if keyword(call) || keyword(var) { continue; }
        let decl = super::rx(&[&cs(r"^[ \t]*[A-Za-z_][\w ]*?[ \t*]+"), &super::escape(var), &cs(r"[ \t]*;")], MULTILINE);
        if decl.search(body, 0).is_none() { continue; }
        let before = rstrip(sl(&clean, 0, hit[0].unwrap()));
        let after = lstrip(from(&clean, hit[1].unwrap()));
        if before.last() == Some(&'{') && after.first() == Some(&'}') {
            let opening = before.len() - 1;
            let prefix = rstrip(sl(&clean, 0, opening));
            if prefix.last() == Some(&')') {
                let (mut depth, mut at) = (0i64, prefix.len() as isize - 1);
                while at >= 0 {
                    depth += (prefix[at as usize] == ')') as i64 - (prefix[at as usize] == '(') as i64;
                    if depth == 0 { break; }
                    at -= 1;
                }
                // Python's `prefix[:at]` with at == -1 drops the last character
                let cut = if at < 0 { prefix.len() - 1 } else { at as usize };
                let kw = if_rx.search(&prefix[..cut], 0);
                let closing = close_past(&clean, opening, '{', '}');
                if let (Some(kw), Some(closing)) = (kw, closing) {
                    if else_rx.match_at(from(&clean, closing), 0).is_none() {
                        guarded.push(wrap(source, kw[0].unwrap(), closing - 1));
                    }
                }
            }
        }
        plain.push(wrap(source, span(&hit, 1).0, hit[1].unwrap()));
    }
    let mut out = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    for child in guarded.into_iter().chain(plain) {
        if child != source && seen.insert(child.clone()) {
            out.push((cs("result_weight_scope"), child));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_weight_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
