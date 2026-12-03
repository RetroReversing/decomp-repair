//! guarded_search_else.py: m2c's table search whose found body sits in the guard's `else` arm, written as the `while` loop.
//! `variants` returns `None` (ni) only where the Python would raise (the rewritten function not found again).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape, target_call_arity_repairs};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guarded_search_else_loop";
const ID: &str = r"[A-Za-z_]\w*";
const VALUE: &str = r"(?:-?(?:0[xX][0-9A-Fa-f]+|\d+)|[A-Za-z_]\w*)";

fn head_regex() -> Regex {
    let parts = [
        format!(r"^(?P<indent>[ \t]*)if\s*\(\s*(?P<array>[^\n;{{}}]+?)\[0\]\s*!=\s*(?P<key>{VALUE})\s*\)\s*\{{\s*\n"),
        format!(r"\s*(?P<copy>{ID})\s*=\s*0\s*&\s*(?P<mask>0x[Ff]+)\s*;\s*\n"),
        format!(r"\s*(?P<loop>{ID}):\s*\n"),
        format!(r"\s*if\s*\(\s*(?P=array)\[(?P=copy)\]\s*!=\s*(?P<end>{VALUE})\s*\)\s*\{{\s*\n"),
        format!(r"\s*(?P<index>{ID})\s*\+=\s*1\s*;\s*\n"),
        r"\s*(?P=copy)\s*=\s*(?P=index)\s*&\s*(?P=mask)\s*;\s*\n".to_string(),
        format!(r"\s*if\s*\(\s*(?P=array)\[(?:(?P=index)\s*&\s*(?P=mask)|(?P=copy))\]\s*==\s*(?P=key)\s*\)\s*\{{\s*\n"),
        format!(r"\s*goto\s+(?P<found>{ID})\s*;\s*\n"),
        r"\s*\}\s*\n".to_string(),
        r"\s*goto\s+(?P=loop)\s*;\s*\n".to_string(),
        r"\s*\}\s*\n".to_string(),
        r"\s*\}\s*else\s*\{\s*\n".to_string(),
        r"(?P=found):[ \t]*\n".to_string(),
    ];
    re_m(&parts.concat())
}

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn p(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if re(&format!(r"\bvoid\s+{}\s*\(", esc(name))).search(slice(source, sp.0, sp.1), 0).is_none() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let limited = &clean[..sp.1.min(clean.len())];
    let Some(h) = (if sp.0 <= limited.len() { head_regex().search(limited, sp.0) } else { None }) else { return Some(vec![]) };
    let (hs, he) = span(&h, 0);
    let mask = group(&clean, &h, 5);
    let kind = if mask.len() == 4 && mask[2..].iter().all(|c| *c == 'f' || *c == 'F') {
        Some("u8")
    } else if mask.len() == 6 && mask[2..].iter().all(|c| *c == 'f' || *c == 'F') {
        Some("u16")
    } else {
        None
    };
    let index = group(&clean, &h, 8).to_vec();
    let copy = group(&clean, &h, 4).to_vec();
    let opening = clean[hs..he].iter().rposition(|c| *c == '{').map(|x| x + hs)?;
    let Some(closing) = close(&clean, opening, '{', '}').filter(|c| *c != 0) else { return Some(vec![]) };
    let Some(kind) = kind else { return Some(vec![]) };
    if !slice(&clean, closing, sp.1).iter().all(|c| py_isspace(*c) || *c == '}') {
        return Some(vec![]);
    }
    let body_start = clean[sp.0..].iter().position(|c| *c == '{').map(|x| x + sp.0)?;
    let before = slice(&clean, body_start, hs).to_vec();
    let mut outside = before.clone();
    outside.extend_from_slice(slice(&clean, he, sp.1));
    let (ix, cp) = (p(&index), p(&copy));
    let starts = re_m(&format!(r"^[ \t]*{ix}\s*=\s*0\s*;")).search(&before, 0).is_some();
    let declared = re_m(&format!(r"^(?P<indent>[ \t]*)(?:s32|u32|int|s16|u16|u8)\s+{ix}\s*;"));
    let decl_ok = body_start <= hs && declared.search(&source[..hs], body_start).is_some();
    if !starts || !decl_ok
        || re(&format!(r"\b{cp}\b(?!\s*;)")).search(&outside, 0).is_some()
        || [group(&clean, &h, 6), group(&clean, &h, 9)].iter().any(|l| re(&format!(r"\b{}\b", p(l))).search(&outside, 0).is_some())
    {
        return Some(vec![]);
    }
    let indent = p(group(&clean, &h, 1));
    let step = format!("{indent}    ");
    let (array, key, end) = (p(group(source, &h, 2)), p(group(source, &h, 3)), p(group(source, &h, 7)));
    let lp = format!(
        "{indent}while ({array}[{ix}] != {key}) {{\n{step}if ({array}[{ix}] == {end}) {{\n{step}    return;\n{step}}}\n{step}{ix} += 1;\n{indent}}}\n"
    );
    let mut found: Text = rstrip(slice(source, he, closing - 1)).to_vec();
    found.push('\n');
    let mut text: Text = source[..hs].to_vec();
    text.extend(cs(&lp));
    text.extend(found);
    let tail = slice_from(source, closing);
    let mut at = 0;
    while at < tail.len() && (tail[at] == ' ' || tail[at] == '\t') { at += 1; }
    if tail.get(at) == Some(&'\n') { at += 1; }
    text.extend_from_slice(&tail[at..]);
    let (start, stop) = find(&text, name)?;
    let mut body: Text = slice(&text, start, stop).to_vec();
    if let Some(m) = declared.search(&body, 0) {
        let (ms, me) = span(&m, 0);
        let indent_m = group(&body, &m, 1).to_vec();
        let mut nb = body[..ms].to_vec();
        nb.extend(indent_m);
        nb.extend(cs(&format!("{kind} {ix};")));
        nb.extend_from_slice(&body[me..]);
        body = nb;
    }
    body = sub(&re_m(&format!(r"^[ \t]*(?:s32|u32|int|s16|u16|u8)\s+{cp}\s*;[ \t]*\n")), &body, &[]);
    let mk = p(mask);
    body = sub(&re(&format!(r"\(\s*{ix}\s*&\s*{mk}\s*\)")), &body, &index);
    body = sub(&re(&format!(r"\b{ix}\s*&\s*{mk}\b")), &body, &index);
    let mut result: Text = slice(&text, 0, start).to_vec();
    result.extend(body);
    result.extend_from_slice(slice_from(&text, stop));
    let mut children = vec![(FAMILY.to_string(), result.clone())];
    if !asm.is_empty() {
        let trimmed = target_call_arity_repairs::variants(&result, name, asm)?;
        if let Some((_, t)) = trimmed.into_iter().next() {
            children.push((FAMILY.to_string(), t));
        }
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_search_else.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            variants(&text(a[0]), &text(a[1]), &asm).map(|v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
