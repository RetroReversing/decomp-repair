//! constant_term_stage.py: `a - (e - K)` with the bracket in a local of its own.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, slice_from, span};
use super::cs;

const FAMILY: &str = "constant_term_stage";
const LIMIT: usize = 4;

/// `variants(source, name)`: each `x = left ± (e ± K);` statement with the bracket staged in a new `s32 term;` local.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let assign = re(&format!(
        r"(?<=[;{{}}])(?P<gap>\s*)(?P<to>{IDENT}(?:(?:\.|->){IDENT})*)\s*=(?!=)\s*(?P<left>{IDENT}(?:(?:\.|->){IDENT})*)\s*[-+]\s*(?=\()"
    ));
    let (g_gap, g_to) = (assign.names["gap"], assign.names["to"]);
    let tail_rx = re(&format!(r"[-+]\s*{NUMBER}\s*$"));
    let before_rx = re(r"[\w\])]\s*$");
    let mut out = vec![];
    for hit in finditer(&assign, &part.clean, part.opening, part.end) {
        let opening = span(&hit, 0).1;
        let Some(end) = close(&part.clean, opening, '(', ')') else { continue };
        if end == 0 || lstrip(slice_from(&part.clean, end)).first() != Some(&';') {
            continue;
        }
        let inner = slice(&part.clean, opening + 1, end - 1);
        let Some(tail) = tail_rx.search(inner, 0) else { continue };
        if before_rx.search(slice(inner, 0, span(&tail, 0).0), 0).is_none() {
            continue;
        }
        let mut word = "term".to_string();
        while re(&format!(r"\b{word}\b")).search(source, 0).is_some() {
            word.push('_');
        }
        let value = lstrip(rstrip(slice(source, opening + 1, end - 1))).to_vec();
        let body = part.opening + 1;
        let gap = group(&part.clean, &hit, g_gap);
        let to_start = span(&hit, g_to).0;
        let mut stage = cs(&format!("{word} = "));
        stage.extend_from_slice(&value);
        stage.push(';');
        if gap.is_empty() { stage.push(' ') } else { stage.extend_from_slice(gap) }
        out.push((
            cs(FAMILY),
            edit(source, &[(body, body, cs(&format!("\n    s32 {word};"))), (to_start, to_start, stage), (opening, end, cs(&word))]),
        ));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_term_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
