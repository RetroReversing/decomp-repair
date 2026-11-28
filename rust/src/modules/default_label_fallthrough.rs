//! default_label_fallthrough.py: a `default:` label m2c put in one arm's `else`, written as the arm falling through into
//! its own `default:` arm.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, rstrip, span, Edit};
use super::wave3_m_util::{find_sub, fullmatch};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "default_label_fallthrough";

/// `re.sub(r'\s+', '', text)`.
fn squeeze(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `_top_level_assignments(text, name)`: `(depth, start, value without whitespace)`.
fn top_level_assignments(text: &[char], name: &[char]) -> Vec<(i64, usize, Text)> {
    let pattern = re(&format!(r"[{{}}]|\b{}\s*=(?!=)\s*([^;]*);", super::escape(name).iter().collect::<String>()));
    let mut depth = 0;
    let mut found = vec![];
    for hit in pattern.find_all(text) {
        let (s, e) = span(&hit, 0);
        match text[s] {
            '{' if e == s + 1 => depth += 1,
            '}' if e == s + 1 => depth -= 1,
            _ => found.push((depth, s, squeeze(group(text, &hit, 1)))),
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut results = vec![];
    let ident = IDENT;
    let body_re = format!(r"\s*default\s*:\s*((?:{ident}\s*:(?!:)\s*)*)({ident})\s*=\s*((?:-?\s*{NUMBER}|NULL))\s*;\s*");
    let whole = &clean[part.opening..part.end];
    for hit in re(r"\belse\s*\{\s*default\s*:").find_all(whole) {
        let else_at = part.opening + hit[0].unwrap();
        let brace = whole[hit[0].unwrap()..hit[1].unwrap()].iter().position(|&c| c == '{').unwrap();
        let block = else_at + brace;
        let Some(block_end) = close(clean, block, '{', '}') else { continue };
        let inner = &clean[block + 1..block_end - 1];
        let Some(body) = fullmatch(&[&cs(&body_re)], 0, inner) else { continue };
        let variable = group(inner, &body, 2).to_vec();
        let value = squeeze(group(inner, &body, 3));
        let mut then_end = else_at;
        while then_end > 0 && py_isspace(clean[then_end - 1]) {
            then_end -= 1;
        }
        if clean[then_end - 1] != '}' {
            continue;
        }
        let mut depth = 0i64;
        let mut then_open = None;
        for pos in (part.opening + 1..then_end).rev() {
            if clean[pos] == '}' {
                depth += 1;
            } else if clean[pos] == '{' {
                depth -= 1;
                if depth == 0 {
                    then_open = Some(pos);
                    break;
                }
            }
        }
        let Some(then_open) = then_open else { continue };
        let head = rstrip(&clean[..then_open]);
        if head.last() != Some(&')') {
            continue;
        }
        let mut level = 0i64;
        let mut paren = None;
        for pos in (0..head.len()).rev() {
            level += (head[pos] == ')') as i64 - (head[pos] == '(') as i64;
            if level == 0 {
                paren = Some(pos);
                break;
            }
        }
        let Some(paren) = paren else { continue };
        if re(r"\bif\s*$").search(&clean[..paren], 0).is_none() {
            continue;
        }
        let then = &clean[then_open + 1..then_end - 1];
        if re(r"\b(?:break|continue|goto|return)\b").search(then, 0).is_some() {
            continue;
        }
        let writes = top_level_assignments(then, &variable);
        let tops: Vec<usize> = (0..writes.len()).filter(|&i| writes[i].0 == 0 && writes[i].2 == value).collect();
        let Some(&last) = tops.last() else { continue };
        if writes.iter().enumerate().any(|(i, w)| i != last && w.1 > writes[last].1) {
            continue;
        }
        let v: String = super::escape(&variable).iter().collect();
        if re(&format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--|[-+*/%&|^]=)")).search(then, 0).is_some() {
            continue;
        }
        let Some(after) = re(r"\s*break\s*;").match_at(&clean[block_end..part.end], 0) else { continue };
        let mut stop = block_end + after[1].unwrap();
        let closing = re(r"\s*\}").match_at(&clean[stop..part.end], 0);
        if let Some(closing) = closing {
            let span_text = &clean[part.opening..else_at];
            let after_break = match last_break(span_text) {
                Some(p) => &span_text[p + 5..],
                None => span_text,
            };
            if re(r"\bcase\b[^:;{}]*:\s*\{").search(after_break, 0).is_some() {
                stop += closing[1].unwrap();
            } else {
                continue;
            }
        }
        let indent = "      ";
        let labels = group(inner, &body, 1);
        let mut label_text = String::new();
        for label in re(&format!(r"{ident}\s*:")).find_all(labels) {
            let l: String = group(labels, &label, 0).iter().collect();
            label_text.push_str(&format!("{indent}  {}\n", l.trim_matches(|c: char| py_isspace(c))));
        }
        let raw: String = group(inner, &body, 3).iter().collect();
        let value_text = raw.trim_matches(|c: char| py_isspace(c));
        let var_s: String = variable.iter().collect();
        let tail = format!("\n{indent}default:\n{label_text}{indent}  {var_s} = {value_text};\n{indent}  break;\n");
        let edits: Vec<Edit> = vec![(then_end, block_end, vec![]), (stop, stop, tail.chars().collect())];
        let text = edit(source, &edits);
        results.push((FAMILY.to_string(), drop_break(&text, then_end)));
    }
    results
}

/// `text.rsplit('break', 1)`: where the last `break` starts.
fn last_break(text: &[char]) -> Option<usize> {
    let needle = cs("break");
    let mut found = None;
    let mut from = 0;
    while let Some(k) = find_sub(text, &needle, from) {
        found = Some(k);
        from = k + 1;
    }
    found
}

fn drop_break(text: &[char], at: usize) -> Text {
    match re(r"\s*break\s*;").match_at(text, at) {
        Some(hit) => {
            let mut out = text[..at].to_vec();
            out.extend_from_slice(&text[hit[1].unwrap()..]);
            out
        }
        None => text.to_vec(),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_label_fallthrough.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
