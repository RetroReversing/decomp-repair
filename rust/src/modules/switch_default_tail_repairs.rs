//! switch_default_tail_repairs.py: lift an early default arm shared by case gotos to a continuation after the switch.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "switch_default_tail";

type Text = Vec<char>;

/// `_body(text, condition)`: `(opening, end)` of the braces that follow the parenthesis (or `do`) at `condition`.
fn body(text: &[char], condition: usize) -> Option<(usize, usize)> {
    let start = if text.get(condition) == Some(&'(') { close_paren(text, condition)? } else { condition };
    let mut opening = start;
    while opening < text.len() && py_isspace(text[opening]) {
        opening += 1;
    }
    if text.get(opening) != Some(&'{') {
        return None;
    }
    let end = close(text, opening, '{', '}')?;
    Some((opening, end))
}

pub fn has_outer_break(text: &[char]) -> bool {
    let control = re(r"\b(?:switch|for|while)\s*\(|\bdo\s*(?=\{)");
    let brk = re(r"\bbreak\s*;");
    let mut nested = vec![];
    for c in finditer(&control, text, 0, text.len()) {
        let (a, b) = span(&c, 0);
        let start = if text[a..b].last() == Some(&'(') { b - 1 } else { b };
        if let Some(bd) = body(text, start) {
            nested.push(bd);
        }
    }
    finditer(&brk, text, 0, text.len()).iter().any(|h| {
        let s = span(h, 0).0;
        !nested.iter().any(|&(a, b)| a < s && s < b)
    })
}

/// `_default_bounds`: the `default` label token `(start, end)` and the start of the next label at depth 0.
fn default_bounds(text: &[char], opening: usize, end: usize) -> Option<((usize, usize), usize)> {
    let rx = re(r"\b(?P<label>default\s*:|case\b)|[{}]");
    let mut depth = 0i64;
    let mut default: Option<(usize, usize)> = None;
    for t in finditer(&rx, text, opening + 1, end - 1) {
        let (a, b) = span(&t, 0);
        let s: String = text[a..b].iter().collect();
        if s == "{" {
            depth += 1;
        } else if s == "}" {
            depth -= 1;
        } else if depth == 0 {
            if let Some(d) = default {
                return Some((d, a));
            }
            if s.starts_with("default") {
                default = Some((a, b));
            }
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let switch_rx = re(r"\bswitch\s*\(");
    let join_rx = re(r"\s*(?P<label>[A-Za-z_]\w*)\s*:(?!:)");
    let term_rx = re(r"\bbreak\s*;\s*$");
    for sw in finditer(&switch_rx, &clean, sp.0, sp.1) {
        let (sw_s, sw_e) = span(&sw, 0);
        let before = rstrip(&clean[..sw_s]);
        match before.last() {
            Some(c) if "{;}".contains(*c) => {}
            _ => continue,
        }
        let Some((opening, end)) = body(&clean, sw_e - 1) else { continue };
        if re_m(r"^\s*#").search(slice(&clean, opening, end), 0).is_some() {
            continue;
        }
        let Some((default, next_case)) = default_bounds(&clean, opening, end) else { continue };
        let upto = &clean[..next_case];
        let join = join_rx.match_at(upto, default.1);
        let terminator = term_rx.search(upto, default.1);
        let (Some(join), Some(terminator)) = (join, terminator) else { continue };
        if span(&join, 0).1 >= span(&terminator, 0).0 {
            continue;
        }
        let label = &clean[span(&join, join_rx.names["label"]).0..span(&join, join_rx.names["label"]).1];
        let goto = re(&format!(r"\bgoto\s+{}\s*;", escape(label).iter().collect::<String>()));
        if goto.search(slice(&clean, next_case, end), 0).is_none() {
            continue;
        }
        let tail = &clean[span(&join, 0).1..span(&terminator, 0).0];
        let tr = rstrip(tail);
        if !matches!(tr.last(), Some(';') | Some('}')) || has_outer_break(tail) {
            continue;
        }
        let mut skip = cs("after_switch_tail");
        loop {
            let rx = re(&format!(r"\b{}\b", skip.iter().collect::<String>()));
            if rx.search(&clean, 0).is_none() {
                break;
            }
            skip.push('_');
        }
        let ls = (rfind_char(source, '\n', sw_s) + 1) as usize;
        let indent: Text = source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let label_start = span(&join, join_rx.names["label"]).0;
        let lifted = rstrip(&source[label_start..span(&terminator, 0).0]);
        let case_line = {
            let hay = &source[..next_case];
            match hay[default.1.min(next_case)..].iter().rposition(|&c| c == '\n') {
                Some(p) => default.1 + p + 1,
                None => 0,
            }
        };
        let tidy = clean[case_line..next_case].iter().all(|&c| py_isspace(c));
        let suffix: &[char] = if tidy { &source[case_line..end] } else { &source[next_case..end] };
        let mut out = source[..default.1].to_vec();
        out.extend(cs(" goto "));
        out.extend_from_slice(label);
        out.extend(cs(";\n"));
        out.extend_from_slice(suffix);
        out.push('\n');
        out.extend_from_slice(&indent);
        out.extend(cs("goto "));
        out.extend_from_slice(&skip);
        out.extend(cs(";\n"));
        out.extend_from_slice(&indent);
        out.extend_from_slice(lifted);
        out.push('\n');
        out.extend_from_slice(&indent);
        out.extend_from_slice(&skip);
        out.extend(cs(": ;"));
        out.extend_from_slice(&source[end..]);
        return vec![(cs(FAMILY), out)];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_default_tail_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
