//! arm_constants_to_head.py: constants an arm assigns after its calls, assigned at the head of the arm.
//! `variants` answers `None` ("ni") only where `arm_block_support` hands a span back to Python (see its `brace_pairs`).
use super::arm_block_support::{brace_pairs, indentation, line_start, local_declaration, mentions, statements, IDENT, KEYWORDS, NUMBER};
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "arm_constants_to_head";

/// `_arms(clean, pairs)`: the braced arms as `(open, close)`, in source order.
fn arms(clean: &[char], pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut sorted = pairs.to_vec();
    sorted.sort();
    let mut out = vec![];
    for (opening, closing) in sorted {
        let before = rstrip(slice(clean, 0, opening));
        if before.ends_with(&cs("else")) {
            out.push((opening, closing));
        } else if before.ends_with(&[')']) {
            let (mut depth, mut at) = (0i64, before.len());
            while at > 0 {
                at -= 1;
                depth += (before[at] == ')') as i64 - (before[at] == '(') as i64;
                if depth == 0 { break; }
            }
            if re(r"\bif$").search(rstrip(slice(clean, 0, at)), 0).is_some() { out.push((opening, closing)); }
        }
    }
    out
}

fn moves(clean: &[char], part: &View, arm: (usize, usize)) -> Option<(Vec<(usize, usize)>, Vec<(usize, usize)>)> {
    let (opening, closing) = arm;
    let units = statements(clean, opening as isize + 1, closing as isize)?;
    let constant = format!(r"(?P<name>{IDENT})\s*=\s*(?P<value>-?\s*{NUMBER})\s*;");
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut called = false;
    let mut moved: Vec<(usize, usize)> = vec![];
    for (index, &(start, end)) in units.iter().enumerate() {
        let text = slice(clean, start, end);
        if called {
            let stripped = strip(text);
            if let Some(hit) = fullmatch(&[&cs(&constant)], 0, stripped) {
                let name = &stripped[hit[2].unwrap()..hit[3].unwrap()];
                let mut earlier: Text = vec![];
                for (i, &(a, b)) in units[..index].iter().enumerate() {
                    if i > 0 { earlier.push(' '); }
                    earlier.extend_from_slice(slice(clean, a, b));
                }
                let moved_names: Vec<Text> = moved.iter().map(|&(a, b)| strip(slice(clean, a, b).split(|&c| c == '=').next().unwrap()).to_vec()).collect();
                if local_declaration(clean, part.opening, name).is_some() && mentions(&earlier, name).is_empty()
                    && re(&format!(r"(?&)\s*{}\b", escape(name).iter().collect::<String>())).search(slice(clean, part.opening, part.end), 0).is_none()
                    && !moved_names.iter().any(|n| n == name) {
                    moved.push((start, end));
                    continue;
                }
            }
        }
        let any = finditer(&call, text, 0, text.len()).iter().any(|m| {
            let w: String = group(text, m, 1).iter().collect();
            !KEYWORDS.contains(&w.as_str())
        });
        if any { called = true; }
    }
    Some((moved, units))
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let mut plans = vec![];
    for arm in arms(clean, &pairs) {
        let (moved, units) = moves(clean, &part, arm)?;
        if moved.is_empty() || units.is_empty() { continue; }
        plans.push((moved, units[0].0));
    }
    let plan_edits = |plan: &(Vec<(usize, usize)>, usize)| -> Vec<(usize, usize, Text)> {
        let (moved, head) = plan;
        let mut indent = indentation(clean, *head as isize).unwrap();
        if indent.is_empty() { indent = cs("  "); }
        let mut text: Text = vec![];
        for &(a, b) in moved {
            let s = strip(slice(source, a, b));
            if !s.is_empty() { text.extend_from_slice(&indent); text.extend_from_slice(s); text.push('\n'); }
        }
        let ls = line_start(clean, *head as isize).unwrap();
        let mut edits = vec![(ls, ls, text)];
        for &(a, b) in moved {
            let mut end = b;
            while end < clean.len() && (clean[end] == ' ' || clean[end] == '\t') { end += 1; }
            if end < clean.len() && clean[end] == '\n' { end += 1; }
            let la = line_start(clean, a as isize).unwrap();
            edits.push((if strip(slice(clean, la, a)).is_empty() { la } else { a }, end, vec![]));
        }
        edits
    };
    let mut out: Vec<(String, Text)> = vec![];
    for plan in &plans {
        let text = edit(source, &plan_edits(plan));
        if text != source && !out.iter().any(|(_, t)| *t == text) { out.push((FAMILY.to_string(), text)); }
    }
    if plans.len() > 1 {
        let all: Vec<(usize, usize, Text)> = plans.iter().flat_map(|p| plan_edits(p)).collect();
        let text = edit(source, &all);
        if text != source && !out.iter().any(|(_, t)| *t == text) { out.push((FAMILY.to_string(), text)); }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_constants_to_head.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
