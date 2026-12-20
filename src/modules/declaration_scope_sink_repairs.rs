//! declaration_scope_sink_repairs.py: a local declared at the top of the function, moved into the one block that uses it.
//! Complete for every argument of `variants(source, name)` and `array_variants(source, name)`.
use super::pattern_repairs::blank_tail;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "declaration_scope_sink";
const ARRAY_FAMILY: &str = "array_declaration_scope_sink";
const LIMIT: usize = 8;
const HEAD_ARGS: &str = r"\((?:[^(){}]|\((?:[^(){}]|\([^(){}]*\))*\))*\)";
const KEYWORDS: [&str; 6] = ["return", "case", "else", "goto", "sizeof", "do"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn blocks(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut found) = (vec![], vec![]);
    for index in opening..end.min(clean.len()) {
        if clean[index] == '{' {
            stack.push(index);
        } else if clean[index] == '}' && !stack.is_empty() {
            found.push((stack.pop().unwrap(), index));
        }
    }
    found.sort();
    found
}

pub fn innermost(blocks: &[(usize, usize)], positions: &[usize]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for &b in blocks {
        if positions.iter().all(|&p| b.0 < p && p < b.1) && best.is_none_or(|x| b.1 - b.0 < x.1 - x.0) {
            best = Some(b);
        }
    }
    best
}

fn count(clean: &[char], c: char, a: usize, b: usize) -> usize {
    slice(clean, a, b).iter().filter(|&&x| x == c).count()
}

fn rstrip_ws(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    &t[..b]
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn head_before(clean: &[char], holder: usize) -> Text {
    let s = rstrip_ws(slice(clean, holder.saturating_sub(120), holder));
    s[s.len().saturating_sub(120)..].to_vec()
}

fn has_banned(part: &View) -> bool {
    re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some()
}

fn references_of(clean: &[char], local: &[char], body_start: usize, body_end: usize) -> Vec<usize> {
    let r = re(&format!(r"(?<![\w.>]){}\b", st(&escape(local))));
    r.find_all(slice(clean, body_start, body_end)).iter().map(|m| body_start + m[0].unwrap()).collect()
}

fn redeclared_count(clean: &[char], local: &[char], body_start: usize, body_end: usize) -> usize {
    let r = re(&format!(r"\b({IDENT})[\s*]+{}\s*[;,\[=](?!=)", st(&escape(local))));
    let region = slice(clean, body_start, body_end);
    r.find_all(region).iter().filter(|h| !KEYWORDS.contains(&st(&region[h[2].unwrap()..h[3].unwrap()]).as_str())).count()
}

fn indent_trailing(t: &[char]) -> Text {
    let m = blank_tail(t);
    t[m[0].unwrap()..m[1].unwrap()].to_vec()
}

fn source_edit(source: &[char], m: &(usize, usize), insert_at: usize, text: Text) -> Text {
    edit(source, &[(m.0, m.1, vec![]), (insert_at, insert_at, text)])
}

/// `(start, end, type span, name span)` of one declaration match.
struct Hit {
    start: usize,
    end: usize,
    ty: (usize, usize),
    name: (usize, usize),
}

fn hits(re: &Regex, clean: &[char], body_start: usize, body_end: usize) -> Vec<Hit> {
    finditer(re, clean, body_start, body_end)
        .iter()
        .map(|m| Hit { start: m[0].unwrap(), end: m[1].unwrap(), ty: (m[2].unwrap(), m[3].unwrap()), name: (m[4].unwrap(), m[5].unwrap()) })
        .collect()
}

fn control() -> Regex {
    re(r"\b(?:return|goto|break|continue|case|default|else|typedef|extern|static)\b")
}

fn setup(source: &[char], name: &[char]) -> Option<(View, Vec<(usize, usize)>, usize, usize)> {
    let part = view(source, name)?;
    if has_banned(&part) {
        return None;
    }
    let bl = blocks(&part.clean, part.opening, part.end);
    let top = bl.iter().find(|b| b.0 == part.opening)?;
    let (bs, be) = (part.opening + 1, top.1);
    Some((part.clone(), bl, bs, be))
}

/// `array_variants(source, name)`.
pub fn array_variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, bl, body_start, body_end)) = setup(source, name) else { return vec![] };
    let clean = &part.clean;
    let array = re(&format!(
        r"((?:(?:unsigned|signed|const|register|volatile)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*((?:\[[^\]\n]*\])+)\s*;"
    ));
    let scratch_re = re(&format!(r"(volatile\s+(?:{IDENT}\s+)*{IDENT}[\s*]*?)\b({IDENT})\s*;"));
    let ctl = control();
    let depth0 = |pattern: &Regex| -> Vec<Hit> {
        let mut found = vec![];
        for h in hits(pattern, clean, body_start, body_end) {
            let depth = count(clean, '{', body_start, h.start) as isize - count(clean, '}', body_start, h.start) as isize;
            let ty = &clean[h.ty.0..h.ty.1];
            let last: Text = ty.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().map_or(vec![], |w| w.to_vec());
            if depth == 0 && ctl.search(ty, 0).is_none() && !KEYWORDS.contains(&st(&last).as_str()) {
                found.push(h);
            }
        }
        found
    };
    let scratches: Vec<Hit> = depth0(&scratch_re)
        .into_iter()
        .filter(|m| {
            !references_of(clean, &clean[m.name.0..m.name.1], body_start, body_end).iter().any(|&o| !(m.start <= o && o < m.end))
        })
        .collect();
    let block_head = re(&format!(r"\b(?:for|while)\s*{HEAD_ARGS}\s*$|\bdo\s*$"));
    let mut result: Vec<Text> = vec![];
    for m in depth0(&array) {
        let local = &clean[m.name.0..m.name.1];
        let refs: Vec<usize> = references_of(clean, local, body_start, body_end).into_iter().filter(|&o| !(m.start <= o && o < m.end)).collect();
        if refs.is_empty() || redeclared_count(clean, local, body_start, body_end) != 1 {
            continue;
        }
        let tops: Vec<(usize, usize)> = bl.iter().copied().filter(|b| b.0 > part.opening).collect();
        let Some(holder) = innermost(&tops, &refs) else { continue };
        if block_head.search(&head_before(clean, holder.0), 0).is_some() {
            continue;
        }
        let line = &source[m.start..m.end];
        let before = &source[..m.start];
        let line_start = before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent = indent_trailing(&before[line_start..]);
        let insert_at = holder.0 + 1;
        let decl = [&cs("\n")[..], &indent, &cs("  "), strip(line)].concat();
        result.push(source_edit(source, &(m.start, m.end), insert_at, decl.clone()));
        for sc in &scratches {
            let both = [&decl[..], &cs("\n"), &indent, &cs("  "), strip(&source[sc.start..sc.end])].concat();
            result.push(edit(source, &[(m.start, m.end, vec![]), (sc.start, sc.end, vec![]), (insert_at, insert_at, both)]));
        }
    }
    result.truncate(LIMIT);
    result.into_iter().map(|t| (cs(ARRAY_FAMILY), t)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, bl, body_start, body_end)) = setup(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(
        r"\s*((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"
    ));
    let narrow = re(r"\b(?:u8|s8|u16|s16|char|short)\b");
    let scalar = re(r"\*|^\s*(?:(?:unsigned|signed|const|register)\s+)*(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|int|char|short|long|float|double|unsigned|signed)\b");
    let looped = re(&format!(r"\b(?:for|while|switch)\s*{HEAD_ARGS}\s*$|\bdo\s*$"));
    let ctl = control();
    let mut result: Vec<(usize, usize, Text)> = vec![];
    for m in hits(&decl, clean, body_start, body_end) {
        let depth = count(clean, '{', body_start, m.start) as isize - count(clean, '}', body_start, m.start) as isize;
        let ty = &clean[m.ty.0..m.ty.1];
        if depth != 0 || ctl.search(ty, 0).is_some() {
            continue;
        }
        let local = &clean[m.name.0..m.name.1];
        let refs: Vec<usize> = references_of(clean, local, body_start, body_end).into_iter().filter(|&o| !(m.start <= o && o < m.end)).collect();
        let esc = st(&escape(local));
        if refs.is_empty() || re(&format!(r"(?&)\s*{esc}\b")).search(slice(clean, body_start, body_end), 0).is_some() {
            continue;
        }
        if redeclared_count(clean, local, body_start, body_end) != 1 {
            continue;
        }
        let tops: Vec<(usize, usize)> = bl.iter().copied().filter(|b| b.0 > part.opening).collect();
        let Some(holder) = innermost(&tops, &refs) else { continue };
        if looped.search(&head_before(clean, holder.0), 0).is_some() {
            continue;
        }
        let line = &source[m.start..m.end];
        let lead = line.len() - super::pattern_repairs::lstrip(line).len();
        let indent = indent_trailing(&line[..lead]);
        let insert_at = holder.0 + 1;
        let text = [&cs("\n")[..], &indent, &cs("  "), strip(line)].concat();
        let rank = if narrow.search(ty, 0).is_some() { 0 } else if scalar.search(ty, 0).is_some() { 1 } else { 2 };
        result.push((rank, result.len(), source_edit(source, &(m.start, m.end), insert_at, text)));
    }
    result.sort_by_key(|r| (r.0, r.1));
    let mut out = array_variants(source, name);
    out.extend(result.into_iter().take(LIMIT).map(|(_, _, t)| (cs(FAMILY), t)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "declaration_scope_sink_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "declaration_scope_sink_repairs.array_variants" => Some(list(&array_variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused(_: Edit) {}
