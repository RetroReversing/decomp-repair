//! guard_over_for.py: a guard that repeats a `for` loop's entry test, with the loop's invariant reads named ahead of it,
//! written as one `for`. `variants(source, name, header)` answers `None` where Python raises (a `for` head piece, read
//! from the source, with no `<` once its comments are put back).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, locals_for, view};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "guard_over_for";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const UNSIGNED: &str = r"(?:u8|u16|u32|unsigned(?:\s+(?:char|short|int|long))?)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}
fn skip_ws(t: &[char], at: usize) -> usize {
    at + t[at.min(t.len())..].iter().take_while(|&&c| py_isspace(c)).count()
}

fn unsigned(context: &[char], expression: &[char]) -> bool {
    if re(&format!(r"\(\s*{UNSIGNED}\s*\)")).match_at(expression, 0).is_some() {
        return true;
    }
    let base = match re(&format!(r"(?:->|\.)\s*({IDENT})\s*$")).search(expression, 0) {
        Some(m) => Some(st(grp(expression, &m, 1).unwrap())),
        None => {
            let p = cs(&format!(r"\s*\*?\s*({IDENT})\s*(?:\[[^\]]*\])?\s*"));
            fullmatch(&[&p], 0, expression).map(|m| st(grp(expression, &m, 1).unwrap()))
        }
    };
    match base {
        Some(b) => re(&format!(r"\b{UNSIGNED}\s*\*?\s*\b{}\b\s*(?:\[[^\]]*\]\s*)?[;,)]", esc(&cs(&b)))).search(context, 0).is_some(),
        None => false,
    }
}

fn written(text: &[char], name: &[char]) -> bool {
    let e = esc(name);
    re(&format!(
        r"(?<![\w.>])&?\b{e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)|(?<![&\w])&\s*{e}\b"
    ))
    .search(text, 0)
    .is_some()
}

fn may_store(body: &[char], local_names: &BTreeSet<String>) -> bool {
    if re(&format!(r"\b(?!if\b|for\b|while\b|switch\b|sizeof\b){IDENT}\s*\(|\+\+|--")).search(body, 0).is_some() {
        return true;
    }
    let left_re = re(&format!(r"[{{}};)]\s*({IDENT})\s*(?:[-+*/%&|^]|<<|>>)?$"));
    for hit in re(r"(?<![=!<>])=(?!=)|(?:<<|>>)=").find_all(body) {
        let before = &body[..hit[0].unwrap()];
        match left_re.search(before, 0) {
            Some(l) if local_names.contains(&st(grp(before, &l, 1).unwrap())) => {}
            _ => return true,
        }
    }
    false
}

fn only_in(clean: &[char], low: usize, high: usize, local: &[char], assigned_end: usize, body_start: usize, body_end: usize) -> bool {
    let declaration = re(&format!(r"(?m)^[ \t]*(?!return\b)[A-Za-z_]\w*[ \t]+{}[ \t]*;", esc(local)));
    let region = sl(clean, low, high);
    let mut text: Text = vec![];
    let mut last = 0;
    for m in declaration.find_all(region) {
        let (a, b) = span(&m, 0);
        text.extend_from_slice(&region[last..a]);
        text.extend(std::iter::repeat(' ').take(b - a));
        last = b;
    }
    text.extend_from_slice(&region[last..]);
    let uses: Vec<usize> = re(&format!(r"(?<![\w.>])\b{}\b", esc(local))).find_all(&text).iter().map(|m| low + m[0].unwrap()).collect();
    let outside: Vec<usize> = uses.iter().copied().filter(|&at| !(body_start <= at && at < body_end)).collect();
    outside.len() == 1 && outside[0] < assigned_end && uses.len() > 1
}

fn children(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut context = blank(header);
    context.push('\n');
    context.extend(blank(source));
    let mut result: Vec<(String, Text)> = vec![];
    let guard_re = re(r"\bif\s*\(");
    let else_re = re(r"\s*else\b");
    let test_p = cs(&format!(r"(?:0\s*<\s*(.+)|(.+?)\s*(?:>\s*0|!=\s*0)?)"));
    let gt0 = re(r">\s*0$");
    let assign = re(&format!(r"\s*({IDENT})\s*=(?!=)\s*({IDENT})\s*;"));
    let zero_re = re(&format!(r"\s*({IDENT})\s*=\s*0\s*;"));
    let for_re = re(r"\s*for\s*\(");
    let counter_p = cs(&format!(r"({IDENT})\s*\+\+|\+\+\s*({IDENT})"));
    let low = part.opening + 1;
    for guard in finditer(&guard_re, clean, part.opening, part.end) {
        let paren = guard[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let opening = skip_ws(clean, after);
        if clean.get(opening) != Some(&'{') {
            continue;
        }
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        if else_re.match_at(sl(clean, end, clean.len()), 0).is_some() {
            continue;
        }
        let condition = strip(sl(clean, paren + 1, after - 1));
        let Some(test) = fullmatch(&[&test_p], DOTALL, condition) else { continue };
        let above = grp(condition, &test, 1);
        let bound = strip(above.or(grp(condition, &test, 2)).unwrap());
        let positive = above.is_some() || gt0.search(condition, 0).is_some();
        if !positive && !unsigned(&context, bound) {
            continue;
        }
        let inner = sl(clean, opening + 1, end - 1);
        let (mut reads, mut at, mut start_value): (Vec<(Text, Text, usize, usize)>, usize, Option<Text>) = (vec![], 0, None);
        loop {
            let hit = assign.match_at(inner, at);
            let zero = zero_re.match_at(inner, at);
            if let Some(z) = zero {
                start_value = Some(grp(inner, &z, 1).unwrap().to_vec());
                at = z[1].unwrap();
            } else if let Some(h) = hit {
                reads.push((grp(inner, &h, 1).unwrap().to_vec(), grp(inner, &h, 2).unwrap().to_vec(), opening + 1 + h[2].unwrap(), opening + 1 + h[1].unwrap()));
                at = h[1].unwrap();
            } else {
                break;
            }
        }
        let Some(lp) = for_re.match_at(inner, at) else { continue };
        let head = opening + 1 + lp[1].unwrap() - 1;
        let Some(head_end) = close(clean, head, '(', ')') else { continue };
        let pieces: Vec<&[char]> = sl(clean, head + 1, head_end - 1).split(|&c| c == ';').collect();
        if pieces.len() != 3 {
            continue;
        }
        let (initial, condition_in, step) = (strip(pieces[0]), strip(pieces[1]), strip(pieces[2]));
        let Some(cm) = fullmatch(&[&counter_p], 0, step) else { continue };
        let counter: Text = grp(step, &cm, 1).or(grp(step, &cm, 2)).unwrap().to_vec();
        if squeeze(condition_in) != squeeze(&cat(&[&counter, &cs("<"), bound])) {
            continue;
        }
        let body_start = skip_ws(clean, head_end);
        if clean.get(body_start) != Some(&'{') {
            continue;
        }
        let Some(body_end) = close(clean, body_start, '{', '}') else { continue };
        if !strip(sl(clean, body_end, end - 1)).is_empty() {
            continue;
        }
        let body = sl(clean, body_start, body_end);
        let local_names: BTreeSet<String> = locals_for(&part).iter().map(|d| st(d.name(&part))).collect();
        if may_store(body, &local_names) {
            continue;
        }
        let before = sl(clean, low, guard[0].unwrap());
        let ce = esc(&counter);
        let mut zero_before = re(&format!(r"(?<![\w.>])\b{ce}\s*=\s*0\s*;\s*$")).search(before, 0);
        if !initial.is_empty() {
            if squeeze(initial) != cat(&[&counter, &cs("=0")]) {
                continue;
            }
            zero_before = None;
        } else if !(zero_before.is_some() || start_value.as_ref() == Some(&counter)) || (start_value.is_some() && start_value.as_ref() != Some(&counter)) {
            continue;
        }
        let names: Vec<&Text> = reads.iter().map(|r| &r.0).collect();
        let uniq: BTreeSet<&Text> = names.iter().copied().collect();
        if uniq.len() != names.len() || names.contains(&&counter) {
            continue;
        }
        let whole = sl(clean, low, part.end);
        if !reads.iter().all(|(local, value, _, finish)| only_in(clean, low, part.end, local, *finish, body_start, body_end) && !written(whole, value)) {
            continue;
        }
        let mut text: Text = sl(source, body_start, body_end).to_vec();
        for (local, value, _, _) in &reads {
            let b = blank(&text);
            let uses = re(&format!(r"(?<![\w.>])\b{}\b", esc(local))).find_all(&b);
            for u in uses.iter().rev() {
                text = cat(&[&text[..u[0].unwrap()], value, &text[u[1].unwrap()..]]);
            }
        }
        let raw: Vec<&[char]> = sl(source, head + 1, head_end - 1).split(|&c| c == ';').collect();
        let piece = raw.get(1)?;
        let lt = piece.iter().position(|&c| c == '<')?;
        let limit = strip(&piece[lt + 1..]);
        let loop_text = cat(&[&cs("for ("), &counter, &cs(" = 0; "), &counter, &cs(" < "), limit, &cs("; "), step, &cs(") "), &text]);
        let replace_from = match &zero_before {
            Some(z) => low + z[0].unwrap(),
            None => guard[0].unwrap(),
        };
        let mut edits = vec![(replace_from, end, loop_text)];
        for (local, _, _, _) in &reads {
            let region = sl(clean, low, replace_from);
            let d = re(&format!(r"(?m)^[ \t]*(?!return\b)[A-Za-z_]\w*[ \t]+{}[ \t]*;[ \t]*\n", esc(local))).search(region, 0);
            if let Some(d) = d {
                edits.push((low + d[0].unwrap(), low + d[1].unwrap(), vec![]));
            }
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    Some(children(source, name, header)?.into_iter().filter(|(_, t)| t != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_over_for.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            })
        }
        _ => None,
    }
}
