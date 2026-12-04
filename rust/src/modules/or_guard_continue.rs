//! or_guard_continue.py: a loop body that ends in `if (A || B) { ... }`, written as the two tests that skip it, and
//! `if (A || B) { continue; }` split into one guard per side. Complete.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "or_guard_continue";
const LIMIT: usize = 3;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn opposite(op: &[char]) -> &'static str {
    match st(op).as_str() {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        _ => ">",
    }
}

fn flip(atom: &[char]) -> Option<Text> {
    let compare = re(r"^\s*\(?\s*([^=!<>()]+?(?:\([^()]*\))?)\s*(==|!=|<=|>=|<|>)\s*([^=!<>()]+?)\s*\)?\s*$");
    let hit = compare.match_at(atom, 0)?;
    if re(r"\+\+|--|[^=!<>]=[^=]|\w\s*\(").search(atom, 0).is_some() {
        return None;
    }
    Some(cs(&format!("{} {} {}", st(strip(group(atom, &hit, 1))), opposite(group(atom, &hit, 2)), st(strip(group(atom, &hit, 3))))))
}

fn split_or(cond: &[char]) -> Vec<Text> {
    crate::scan::split_top(cond, &['|', '|'], false).unwrap()
}

fn blocks(text: &[char], pattern: &Regex) -> Text {
    let mut text = text.to_vec();
    loop {
        let Some(hit) = pattern.search(&text, 0) else { return text };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let open = (he - 1..text.len()).find(|&i| text[i] == '{').unwrap();
        let Some(end) = close(&text, open, '{', '}') else { return text[..hs].to_vec() };
        let mut out = text[..hs].to_vec();
        out.extend(std::iter::repeat(' ').take(end - hs));
        out.extend_from_slice(slice_from(&text, end));
        text = out;
    }
}

fn jumps(body: &[char]) -> bool {
    let plain = blocks(body, &re(r"\b(?:for|while)\s*\([^{};]*\)\s*\{"));
    let plain = blocks(&plain, &re(r"\bdo\s*\{"));
    if re(r"\b(?:continue|goto)\b").search(&plain, 0).is_some() {
        return true;
    }
    re(r"\bbreak\b").search(&blocks(&plain, &re(r"\bswitch\s*\([^{};]*\)\s*\{")), 0).is_some()
}

fn indent_of(t: &[char]) -> &[char] {
    let n = t.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    &t[..n]
}

fn skips(source: &[char], clean: &[char], span: (usize, usize)) -> Vec<Text> {
    let skip = re(r"\bif\s*\(");
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&skip, clean, span.0, span.1) {
        let cond_open = hit[1].unwrap() - 1;
        let Some(cond_close) = close(clean, cond_open, '(', ')') else { continue };
        let rest = slice(clean, cond_close, span.1);
        let Some(tail) = re(r"\s*(?:\{\s*continue\s*;\s*\}|continue\s*;)").match_at(rest, 0) else { continue };
        let tail_end = tail[1].unwrap();
        if re(r"\s*else\b").match_at(slice(clean, cond_close + tail_end, span.1), 0).is_some() {
            continue;
        }
        let parts = split_or(slice(clean, cond_open + 1, cond_close - 1));
        if parts.len() < 2 || parts.iter().any(|p| flip(p).is_none()) {
            continue;
        }
        let line = (rfind_char(source, '\n', hit[0].unwrap()) + 1) as usize;
        let before = &source[line..hit[0].unwrap()];
        let indent = indent_of(before).to_vec();
        if !strip(before).is_empty() {
            continue;
        }
        let ind = st(&indent);
        let pieces: Vec<String> = parts
            .iter()
            .map(|p| format!("if ({})\n{ind}{{\n{ind}    continue;\n{ind}}}", st(strip(p))))
            .collect();
        edits.push((hit[0].unwrap(), cond_close + tail_end, cs(&pieces.join(&format!("\n{ind}")))));
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort();
    edits.reverse();
    vec![splice(source.to_vec(), &edits)]
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut out = skips(source, &clean, span);
    let lp = re(r"\b(?:for|while)\s*\(");
    let if_end = re(r"\bif\s*$");
    let else_end = re(r"\belse\s*$");
    let ws = |c: char| c == ' ' || c == '\t' || c == '\n';
    for lh in finditer(&lp, &clean, span.0, span.1) {
        let Some(head_close) = close(&clean, lh[1].unwrap() - 1, '(', ')') else { continue };
        let Some(body_open) = (head_close..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(&clean, head_close, body_open)).is_empty() {
            continue;
        }
        let Some(body_close) = close(&clean, body_open, '{', '}') else { continue };
        let mut stop = body_close - 1;
        while stop > body_open && ws(clean[stop - 1]) {
            stop -= 1;
        }
        if stop == 0 || clean[stop - 1] != '}' {
            continue;
        }
        let (mut depth, mut start) = (0i64, None);
        for at in (body_open + 1..stop).rev() {
            depth += (clean[at] == '}') as i64 - (clean[at] == '{') as i64;
            if depth == 0 {
                start = Some(at);
                break;
            }
        }
        let Some(start) = start else { continue };
        let mut cond_close = start;
        while cond_close > body_open && ws(clean[cond_close - 1]) {
            cond_close -= 1;
        }
        if cond_close == 0 || clean[cond_close - 1] != ')' {
            continue;
        }
        let (mut depth, mut cond_open) = (0i64, None);
        for at in (body_open + 1..cond_close).rev() {
            depth += (clean[at] == ')') as i64 - (clean[at] == '(') as i64;
            if depth == 0 {
                cond_open = Some(at);
                break;
            }
        }
        let Some(cond_open) = cond_open else { continue };
        let Some(m) = if_end.search(slice(&clean, body_open, cond_open), 0) else { continue };
        let if_start = cond_open - (m[1].unwrap() - m[0].unwrap());
        if else_end.search(slice(&clean, body_open + 1, if_start), 0).is_some() {
            continue;
        }
        let parts = split_or(slice(&clean, cond_open + 1, cond_close - 1));
        if parts.len() != 2 {
            continue;
        }
        let (Some(first), Some(second)) = (flip(&parts[0]), flip(&parts[1])) else { continue };
        let inner = slice(source, start, stop);
        if jumps(slice(&clean, start, stop)) {
            continue;
        }
        let ls = (rfind_char(source, '\n', if_start) + 1) as usize;
        let indent = st(indent_of(slice(source, ls, if_start)));
        let text = format!(
            "if ({})\n{indent}{{\n{indent}    if ({})\n{indent}    {{\n{indent}        continue;\n{indent}    }}\n{indent}}}\n{indent}{}",
            st(&first),
            st(&second),
            st(inner)
        );
        let mut whole = slice(source, 0, if_start).to_vec();
        whole.extend(text.chars());
        whole.extend_from_slice(slice_from(source, stop));
        out.push(whole);
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().map(|t| (FAMILY.to_string(), t)).take(LIMIT).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = (lstrip as fn(&[char]) -> &[char], rstrip as fn(&[char]) -> &[char]);
    match name {
        "or_guard_continue.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "or_guard_continue._flip" => Some(opt(flip(&text(a[0])), |t| s(&t))),
        "or_guard_continue._jumps" => Some(b(jumps(&text(a[0])))),
        _ => None,
    }
}
