//! call_arity.py: calls fitted to the argument counts the destination's header declares. Complete for every argument.
use super::array_address_rebase::apply;
use super::csource::{find, strip};
use super::pattern_repairs::{finditer, re, slice, span};
use super::repair_preflight::{clean, header_info};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_arity";

/// `_arguments(text, opening)`: (end of the call's closing parenthesis, the top-level argument spans) or None.
fn arguments(text: &[char], opening: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let (mut depth, mut start, mut spans) = (0i64, opening + 1, vec![]);
    for (i, &c) in text.iter().enumerate().skip(opening) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    if !strip(&text[start..i]).is_empty() || !spans.is_empty() {
                        spans.push((start, i));
                    }
                    return Some((i + 1, spans));
                }
            }
            ',' if depth == 1 => {
                spans.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}

/// `fit(source, name, header='')`: `''` (empty) when nothing needed fitting or a call can't be read.
pub fn fit(source: &[char], name: &[char], header: &[char]) -> Text {
    let (_, unknown, complete, declared) = header_info(header);
    if unknown || !complete || declared.is_empty() {
        return vec![];
    }
    let Some(sp) = find(source, name) else { return vec![] };
    let text = clean(source);
    let Some(body_start) = text.iter().skip(sp.0).position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    if body_start > sp.1 {
        return vec![];
    }
    let call = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(");
    let mut edits = vec![];
    for hit in finditer(&call, &text, body_start, sp.1) {
        let callee = slice(&text, span(&hit, 1).0, span(&hit, 1).1);
        let Some(counts) = declared.iter().find(|d| d.0 == callee).map(|d| &d.1) else { continue };
        if counts.len() != 1 || counts.contains(&None) {
            continue;
        }
        let e: String = escape(callee).iter().collect();
        if re(&format!(r"\b{e}\b(?!\s*\()")).search(slice(&text, sp.0, sp.1), 0).is_some() {
            continue;
        }
        let Some((end, spans)) = arguments(&text, span(&hit, 0).1 - 1) else { return vec![] };
        let expected = counts[0].unwrap();
        if spans.len() == expected {
            continue;
        }
        let mut kept: Vec<String> = spans.iter().take(expected).map(|&(a, b)| strip(&source[a..b]).iter().collect()).collect();
        for _ in spans.len()..expected {
            kept.push("0".into());
        }
        edits.push((span(&hit, 0).1, end - 1, cs(&kept.join(", "))));
    }
    if edits.is_empty() {
        return vec![];
    }
    apply(source, &edits)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let fitted = fit(source, name, header);
    if fitted.is_empty() { vec![] } else { vec![(FAMILY.to_string(), fitted)] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arity.fit" => Some(s(&fit(&text(a[0]), &text(a[1]), &text(a[2])))),
        "call_arity.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
