//! m2c_switch_loop.py: m2c's label-and-`goto` loop around a `switch`, with a tail its arms share, written as
//! `for (;;) { switch; TAIL }`. Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{grp, span, strip, Caps};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "m2c_switch_loop";
const EXIT: &str = "__repair_loop_exit";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn label_re() -> Regex {
    re_m(&format!(r"^[ \t]*(?!default\b|case\b)({IDENT})[ \t]*:(?!:)"))
}

fn declaration() -> Regex {
    re(&format!(r"(?:^|;)\s*(?!return\b){IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:[=;\[]|$)"))
}

fn jumps() -> Regex {
    re(r"\b(?:goto|break|continue|return|case|default|for|while|do|switch|if|else)\b|[{}]")
}

fn rfind_nl(t: &[char], end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

fn rewrite(source: &[char], clean: &[char], end: usize, lp: &Caps) -> Option<Text> {
    let name = grp(clean, lp, 1).unwrap().to_vec();
    let nm = st(&name);
    let (lp_start, lp_end) = span(lp, 0);
    if re(&format!(r"\bgoto\s+{nm}\s*;")).find_all(clean).len() != 1 {
        return None;
    }
    let head = re(r"\bswitch\s*\(").search(&clean[..end], lp_end)?;
    let (head_start, head_end) = span(&head, 0);
    let before = slice(clean, lp_end, head_start);
    if jumps().search(before, 0).is_some() || label_re().search(&clean[..head_start], lp_end).is_some() {
        return None;
    }
    if declaration().search(before, 0).is_some() {
        return None;
    }
    let paren = super::pattern_repairs::close(clean, head_end - 1, '(', ')');
    let brace = match paren {
        Some(p) => (p..clean.len()).find(|&i| clean[i] == '{'),
        None => None,
    };
    let stop = match (paren, brace) {
        (Some(p), Some(b)) if strip(slice(clean, p, b)).is_empty() => close(clean, b, '{', '}'),
        _ => None,
    };
    let (brace, stop) = (brace?, stop?);
    if stop == 0 {
        return None;
    }
    let stop = stop - 1;
    let back = re(&format!(r"\bgoto\s+{nm}\s*;\s*$")).search(slice(clean, brace + 1, stop), 0)?;
    let back_at = brace + 1 + back[0].unwrap();
    let labels = finditer(&label_re(), clean, brace + 1, back_at);
    if labels.len() != 1 {
        return None;
    }
    let label = &labels[0];
    let (label_start, label_end) = span(label, 0);
    let tail = slice(clean, label_end, back_at);
    if jumps().search(tail, 0).is_some() || declaration().search(tail, 0).is_some() || strip(tail).is_empty() {
        return None;
    }
    let arms = slice(clean, brace + 1, label_start);
    if re(r"\b(?:continue|for|while|do|switch)\b|\b__repair_loop_exit\b").search(arms, 0).is_some() || re(r"\bdefault\s*:").search(arms, 0).is_none() {
        return None;
    }
    let target = st(grp(clean, label, 1).unwrap());
    for m in re(&format!(r"\bgoto\s+{target}\s*;")).find_all(clean) {
        let s = m[0].unwrap();
        if !(brace < s && s < label_start) {
            return None;
        }
    }
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for hit in re(&format!(r"\bbreak\s*;|\bgoto\s+{target}\s*;")).find_all(arms) {
        let (a, b) = span(&hit, 0);
        let is_break = arms[a..].starts_with(&['b', 'r', 'e', 'a', 'k']);
        edits.push((brace + 1 + a, brace + 1 + b, if is_break { format!("goto {EXIT};") } else { "break;".to_string() }));
    }
    let line = (rfind_nl(clean, head_start) + 1) as usize;
    let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let ind = st(&indent);
    let inner = strip(slice(source, lp_end, head_start)).to_vec();
    let mut body: Text = slice(source, head_start, label_start).to_vec();
    edits.sort();
    for (first, last, new) in edits.iter().rev() {
        let mut b = body[..first - head_start].to_vec();
        b.extend(cs(new));
        b.extend_from_slice(&body[last - head_start..]);
        body = b;
    }
    let mut body: Text = super::wave3_m_util::rstrip(&body).to_vec();
    if re(r"(?:\bbreak\s*;|\breturn\b[^;{}]*;|\bgoto\s+\w+\s*;)$").search(&body, 0).is_none() {
        body.extend(cs(&format!("\n{ind}    break;")));
    }
    let lines = |t: &[char]| -> Vec<Text> {
        t.split(|&c| c == '\n').map(|p| strip(p).to_vec()).filter(|p| !p.is_empty()).collect()
    };
    let shared: Vec<String> = lines(slice(source, label_end, back_at)).iter().map(|p| format!("{ind}    {}", st(p))).collect();
    let after = &source[stop + 1..];
    let mut text: Text = cs("for (;;) {\n");
    for p in lines(&inner) {
        text.extend(cs(&format!("{ind}    {}\n", st(&p))));
    }
    text.extend(cs(&format!("{ind}    ")));
    text.extend_from_slice(&body);
    text.extend(cs(&format!("\n{ind}    }}\n{}\n{ind}}}", shared.join("\n"))));
    if re(&format!(r"\bgoto\s+{EXIT}\s*;")).search(&text, 0).is_some() {
        text.extend(cs(&format!("\n{EXIT}:")));
        if re(r"\s*\}").match_at(after, 0).is_some() {
            text.extend(cs(" ;"));
        }
    }
    let mut out = source[..lp_start].to_vec();
    out.extend_from_slice(&indent);
    out.extend(text);
    out.extend_from_slice(after);
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^[ \t]*#").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    for lp in finditer(&label_re(), &clean, opening, end) {
        if let Some(child) = rewrite(source, &clean, end, &lp) {
            return vec![(FAMILY.to_string(), child)];
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_switch_loop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
