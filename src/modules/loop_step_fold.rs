//! loop_step_fold.py: a counter stepped at the end of every path of an endless loop, written as the `for` step it was.
//! Public Python-named functions: `variants`. Statements come from `goto_structure_repairs::Arena`. `variants` hands back
//! ("ni") only where Python would raise (a loop header whose `(` never closes).
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{close, group, re};
use super::wave24a_util::{esc, fullmatch};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "loop_step_fold";

fn cs(s: &str) -> Text {
    s.chars().collect()
}

/// `_step(clean, s)`: `(variable, increment)` when the statement is a plain step.
fn step(a: &Arena, clean: &[char], s: usize) -> Option<(Text, Text)> {
    let st = &a.sts[s];
    if st.kind != "simple" {
        return None;
    }
    let text = strip(&clean[st.start..st.end]);
    if let Some(m) = fullmatch(&format!(r"\+\+\s*({IDENT})\s*;"), text) {
        return Some((group(text, &m, 1).to_vec(), cs("1")));
    }
    let m = fullmatch(&format!(r"({IDENT})\s*(?:\+=\s*(\d+)|=\s*\1\s*\+\s*(\d+)|(\+\+))\s*;"), text)?;
    let inc = [2, 3].iter().find_map(|&k| m.get(2 * k).copied().flatten().map(|_| group(text, &m, k).to_vec())).unwrap_or_else(|| cs("1"));
    Some((group(text, &m, 1).to_vec(), inc))
}

fn mentions(a: &Arena, clean: &[char], s: usize, v: &[char]) -> bool {
    re(&format!(r"\b{}\b", esc(v))).search(&clean[a.sts[s].start..a.sts[s].end], 0).is_some()
}

fn ends_the_path(a: &Arena, clean: &[char], s: usize) -> bool {
    let st = &a.sts[s];
    let t = &clean[st.start..st.end];
    if st.kind == "jump" {
        return super::pattern_repairs::lstrip(t).starts_with(&cs("break"));
    }
    st.kind == "simple" && re(r"\s*return\b").match_at(t, 0).is_some()
}

enum Found {
    Drop(usize),
    Goto(usize),
    Label(usize),
}

fn fold(a: &Arena, clean: &[char], stmts: &[usize], v: &[char], k: &[char], found: &mut Vec<Found>) -> bool {
    let Some(&last) = stmts.last() else { return false };
    let is_step = |s: usize| step(a, clean, s).map_or(false, |(x, y)| x == v && y == k);
    if ends_the_path(a, clean, last) {
        return !stmts.iter().any(|&s| is_step(s));
    }
    let st = &a.sts[last];
    if st.kind == "goto" {
        found.push(Found::Goto(last));
        return true;
    }
    if st.kind == "if" {
        for arm in [&st.then, &st.other] {
            match arm {
                Some(p) => {
                    if !fold(a, clean, &a.lists[p.list], v, k, found) {
                        return false;
                    }
                }
                None => return false,
            }
        }
        return true;
    }
    for i in (0..stmts.len()).rev() {
        let s = stmts[i];
        if is_step(s) {
            if stmts[i + 1..].iter().any(|&t| a.sts[t].kind != "simple" || mentions(a, clean, t, v)) {
                return false;
            }
            found.push(Found::Drop(s));
            if i > 0 && a.sts[stmts[i - 1]].kind == "label" {
                found.push(Found::Label(stmts[i - 1]));
            }
            return true;
        }
        if a.sts[s].kind != "simple" || mentions(a, clean, s, v) {
            return false;
        }
    }
    false
}

fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    if !source[line..start].iter().all(|&c| py_isspace(c)) {
        return (start, end);
    }
    let mut stop = end;
    while stop < source.len() && (source[stop] == ' ' || source[stop] == '\t') {
        stop += 1;
    }
    if stop < source.len() && source[stop] == '\n' {
        return (line, stop + 1);
    }
    (start, end)
}

fn loop_edits(a: &Arena, source: &[char], clean: &[char], function: &[usize], lp: usize) -> Option<Vec<Text>> {
    let st = &a.sts[lp];
    let head = st.cond?;
    let condition = strip(&clean[head.0..head.1]);
    let ok = (st.kind == "for" && fullmatch(r";\s*;", condition).is_some()) || (st.kind == "while" && (condition == cs("1").as_slice() || condition == cs("(1)").as_slice()));
    if !ok {
        return Some(vec![]);
    }
    let body = &a.lists[st.body.as_ref()?.list];
    let inside = a.walked(body);
    if inside.iter().any(|&(s, nested)| a.sts[s].kind == "jump" && !nested && super::pattern_repairs::lstrip(&clean[a.sts[s].start..a.sts[s].end]).starts_with(&cs("continue"))) {
        return Some(vec![]);
    }
    let steps: BTreeSet<(Text, Text)> = inside.iter().filter_map(|&(s, _)| step(a, clean, s)).collect();
    let mut out = vec![];
    for (v, k) in steps {
        if re(&format!(r"(?&)\s*{}\b", esc(&v))).search(clean, 0).is_some() {
            continue;
        }
        let mut found = vec![];
        if !fold(a, clean, body, &v, &k, &mut found) {
            continue;
        }
        let labels: Vec<&[char]> = found.iter().filter_map(|f| if let Found::Label(s) = f { Some(a.name(*s)) } else { None }).collect();
        let gotos: Vec<usize> = found.iter().filter_map(|f| if let Found::Goto(s) = f { Some(*s) } else { None }).collect();
        if gotos.iter().any(|&g| !labels.iter().any(|l| Some(*l) == a.sts[g].target.as_deref())) {
            continue;
        }
        if labels.iter().any(|&name| a.gotos(function, Some(name)).len() != gotos.iter().filter(|&&g| a.sts[g].target.as_deref() == Some(name)).count()) {
            continue;
        }
        if !found.iter().any(|f| matches!(f, Found::Drop(_))) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for f in found.iter().filter(|f| !matches!(f, Found::Label(_))) {
            let (Found::Drop(s) | Found::Goto(s) | Found::Label(s)) = f;
            let (x, y) = line_span(source, a.sts[*s].start, a.sts[*s].end);
            edits.push((x, y, vec![]));
        }
        for f in found.iter().filter(|f| matches!(f, Found::Label(_))) {
            let (Found::Drop(s) | Found::Goto(s) | Found::Label(s)) = f;
            let (x, y) = line_span(source, a.sts[*s].start, a.sts[*s].end);
            edits.push((x, y, vec![]));
        }
        let text = cs(&format!("for (;; {} += {})", v.iter().collect::<String>(), k.iter().collect::<String>()));
        let paren = (st.start..clean.len()).find(|&i| clean[i] == '(')?;
        edits.push((st.start, close(clean, paren, '(', ')')?, text));
        let edits: BTreeSet<(usize, usize, Text)> = edits.into_iter().collect();
        let mut result = source.to_vec();
        for (x, y, rep) in edits.into_iter().rev() {
            let mut r = result[..x.min(result.len())].to_vec();
            r.extend(rep);
            r.extend_from_slice(&result[y.min(result.len())..]);
            result = r;
        }
        out.push(result);
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    if re(r"\b(?:setjmp|longjmp|asm|__asm__)\b").search(&clean[opening..end], 0).is_some() {
        return Some(vec![]);
    }
    let mut a = Arena::empty();
    let Ok(root) = a.parse(&clean, opening + 1, end - 1) else { return Some(vec![]) };
    let function = a.lists[root].clone();
    let mut result = vec![];
    for (s, _) in a.walked(&function) {
        if a.sts[s].kind == "for" || a.sts[s].kind == "while" {
            result.extend(loop_edits(&a, source, &clean, &function, s)?);
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for text in result {
        if !seen.contains(&text) && text != source {
            seen.push(text.clone());
            out.push((cs(FAMILY), text));
        }
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_step_fold.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            match variants(&text(a[0]), &text(a[1])) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}
