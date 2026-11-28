//! goto_or_loop.py: m2c's `while (a || b)` loop, written back from the `goto` into its `else`.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "goto_or_loop";

fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn txt(t: &[char]) -> String { t.iter().collect() }
fn pystrip(t: &[char]) -> &[char] { super::wave3_m_util::strip(t) }

/// `_block(clean, at)`: (inside start, inside end, position past the brace).
fn block(clean: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let opening = re(r"\s*\{").match_at(clean, at)?;
    let o = opening[1].unwrap();
    let end = close(clean, o - 1, '{', '}')?;
    Some((o, end - 1, end))
}

fn negated(op: &str) -> &'static str {
    match op { "<=" => ">", ">" => "<=", "<" => ">=", ">=" => "<", "==" => "!=", _ => "==" }
}

/// `_negate(condition)`.
fn negate(condition: &[char]) -> Text {
    let pat = cs(r"\s*([A-Za-z_]\w*)\s*(<=|>=|==|!=|<|>)\s*(-?\w+)\s*");
    if let Some(m) = fullmatch(&[&pat], 0, condition) {
        let g = |k: usize| txt(&condition[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        return cs(&format!("{} {} {}", g(1), negated(&g(2)), g(3)));
    }
    cat(&[&cs("!("), pystrip(condition), &cs(")")])
}

fn words(t: &[char]) -> Text { t.iter().copied().filter(|&c| !py_isspace(c)).collect() }

fn moved(t: &[char]) -> bool {
    re(r"\b(?:break|continue|case|default|goto)\b|\b[A-Za-z_]\w*\s*:(?!:)").search(t, 0).is_some()
}

/// `lines(spans, margin)`.
fn lines(source: &[char], spans: &[(usize, usize)], margin: &[char]) -> Text {
    let mut out = vec![];
    for &(start, end) in spans {
        for line in slice(source, start, end).split(|&c| c == '\n') {
            let l = pystrip(line);
            if l.is_empty() { continue; }
            out.extend_from_slice(margin);
            out.extend_from_slice(l);
            out.push('\n');
        }
    }
    out
}

/// `_rewrite(part, head)`.
fn rewrite(part: &View, head: &Caps) -> Option<Text> {
    let (source, clean) = (&part.source, &part.clean);
    let loop_name = &clean[head[4].unwrap()..head[5].unwrap()];
    let h_end = head[1].unwrap();
    let shut = close_paren(clean, h_end)?;
    let condition = slice(source, h_end + 1, shut - 1);
    let then = block(clean, shut)?;
    let inner = re(r"\s*if\s*(?=\()").match_at(clean, then.0)?;
    let inner_shut = close_paren(clean, inner[1].unwrap());
    let second = inner_shut.map(|s| slice(source, inner[1].unwrap() + 1, s - 1));
    let arm = inner_shut.and_then(|s| block(clean, s));
    let other = re(r"\s*else\b").match_at(clean, then.2).and_then(|o| block(clean, o[1].unwrap()));
    let (arm, other) = (arm?, other?);
    let jump = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;\s*$").search(slice(clean, arm.0, arm.1), 0)?;
    let step = txt(&slice(clean, arm.0, arm.1)[jump[2].unwrap()..jump[3].unwrap()]);
    let ln = txt(loop_name);
    let oc = slice(clean, other.0, other.1);
    let mark = re_m(&format!(r"^[ \t]*{step}\s*:")).search(oc, 0);
    let again = re(&format!(r"\bgoto\s+{ln}\s*;\s*$")).search(oc, 0);
    let (Some(mark), Some(again)) = (mark, again) else { return None };
    let body = part.body();
    if re(&format!(r"\bgoto\s+{step}\b")).find_all(body).len() != 1 || re(&format!(r"\bgoto\s+{ln}\b")).find_all(body).len() != 1 { return None; }
    let first = (arm.0, arm.0 + jump[0].unwrap());
    let copy = (other.0, other.0 + mark[0].unwrap());
    let rest = (other.0 + mark[1].unwrap(), other.0 + again[0].unwrap());
    let sp = |s: (usize, usize)| slice(clean, s.0, s.1);
    if words(sp(first)) != words(sp(copy)) || moved(sp(copy)) || moved(sp(rest)) { return None; }
    let leave = (arm.2, then.1);
    if re_m(r"^\s*(?!default\b)[A-Za-z_]\w*\s*:(?!:)").search(sp(leave), 0).is_some() { return None; }
    let brace = other.2 - 1;
    let ls = source[..brace.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Text = slice(source, ls, brace).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let mut wanted = pystrip(second?).to_vec();
    let simple = cs(r"[A-Za-z_]\w*\s*(?:<=|>=|==|!=|<|>)\s*-?\w+");
    if fullmatch(&[&simple], 0, &wanted).is_none() { wanted = cat(&[&cs("("), &wanted, &cs(")")]); }
    let margin = cat(&[&indent, &cs("    ")]);
    let mut leave_lines = lines(source, &[leave], &indent);
    while leave_lines.last() == Some(&'\n') { leave_lines.pop(); }
    let text = cat(&[&indent, &cs("while ("), &negate(condition), &cs(" || "), &wanted, &cs(") {\n"),
        &lines(source, &[copy, rest], &margin), &indent, &cs("}\n"), &leave_lines]);
    Some(edit(source, &[(head[0].unwrap(), other.2, text)]))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !part.body().windows(4).any(|w| w == ['g', 'o', 't', 'o']) { return vec![]; }
    let mut out = vec![];
    for head in finditer(&re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*:\s*if\s*(?=\()"), &part.clean, part.opening + 1, part.end - 1) {
        // groups: 1 indent (2,3), 2 loop (4,5)
        if let Some(t) = rewrite(&part, &head) { out.push((cs(FAMILY), t)); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_or_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
