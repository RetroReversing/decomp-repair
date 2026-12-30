//! collapsed_guard_inplace_step.py: a derived copy advanced in place and moved into the arm that uses it, after an
//! identical-arm guard is collapsed. Complete for every argument (the typed `enclosing_open` kernel answers as the
//! pure-Python loop ported here).
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const COMBINED: &str = "collapsed_guard_inplace_step";
const ALONE: &str = "derived_copy_in_place";
const LIMIT: usize = 4;

fn t(x: &[char]) -> String { x.iter().collect() }

/// `_python_enclosing(clean, at, floor)`: `(start of '{', end past '}')` of the innermost block around `at`.
fn enclosing(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let mut pos = at as isize - 1;
    while pos >= floor as isize {
        let p = pos as usize;
        if clean[p] == '}' { depth += 1 } else if clean[p] == '{' {
            if depth == 0 {
                return match close(clean, p, '{', '}') {
                    Some(end) if end > 0 && end > at => Some((p, end)),
                    _ => None,
                };
            }
            depth -= 1;
        }
        pos -= 1;
    }
    None
}

fn in_loop(clean: &[char], at: usize, floor: usize) -> bool {
    let mut block = enclosing(clean, at, floor);
    while let Some((open, end)) = block {
        let head = &clean[floor.max(open.saturating_sub(80))..open];
        if re(r"\b(?:for|while)\s*\([^{};]*\)\s*$").search(head, 0).is_some() { return true }
        if re(r"\bdo\s*$").search(head, 0).is_some()
            && re(r"\s*while\s*\(\s*0\s*\)").match_at(&clean[end.min(clean.len())..(end + 40).min(clean.len())], 0).is_none()
        { return true }
        block = enclosing(clean, open, floor);
    }
    false
}

fn step(source: &[char], part: &View, m: &[Option<usize>]) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let (tt, v) = (group(clean, m, 1), group(clean, m, 2));
    if tt == v { return None }
    // stepping a global or a place in place stores to it: both are locals or parameters whose address is not taken
    for name in [t(tt), t(v)] {
        let declared = re(&format!(r"(?:[(,]\s*|[;{{}}]\s*)(?!(?:return|goto|else|extern)\b)(?:[A-Za-z_]\w*[\s*]+)+{name}\s*[,);=\[]"));
        let from = clean[..part.opening].iter().rposition(|&c| c == ';' || c == '}').unwrap_or(0);
        if declared.search(&clean[from..part.end.min(clean.len())], 0).is_none() || re(&format!(r"(?<![\w)\]])\s*(?&)\s*{name}\b")).search(&clean[part.opening..part.end.min(clean.len())], 0).is_some() {
            return None;
        }
    }
    let (ms, me) = (m[0].unwrap(), m[1].unwrap());
    let after = &clean[me..part.end.min(clean.len())];
    let (ts, vs) = (t(tt), t(v));
    let first = re(&format!(r"\b{ts}\b")).search(after, 0)?;
    if in_loop(clean, ms, part.opening) { return None }
    let arm = enclosing(clean, me + first[0].unwrap(), me)?;
    let head = &clean[me..arm.0];
    if re(r"\bif\s*\([^{};]*\)\s*$").search(head, 0).is_none() { return None }
    let inside = &clean[arm.0 + 1..arm.1 - 1];
    let later = &clean[arm.1..part.end.min(clean.len())];
    if re(&format!(r"\b{vs}\b")).search(inside, 0).is_some() || re(&format!(r"\b(?:{vs}|{ts})\b")).search(later, 0).is_some() { return None }
    if re(&format!(r"\b{ts}\b")).search(&clean[me..arm.0], 0).is_some() { return None }
    let src_inside = &source[arm.0 + 1..arm.1 - 1];
    let mut new_inside: Text = vec![];
    let mut at = 0;
    for h in re(&format!(r"\b{ts}\b")).find_all(src_inside) {
        new_inside.extend_from_slice(&src_inside[at..h[0].unwrap()]);
        new_inside.extend_from_slice(v);
        at = h[1].unwrap();
    }
    new_inside.extend_from_slice(&src_inside[at..]);
    let mut ins = cs(&format!("\n      {vs} = {vs} {} {};", t(group(clean, m, 3)), t(group(clean, m, 4))));
    ins.extend(new_inside);
    let _ = escape;
    Some(vec![(ms, me, vec![]), (arm.0 + 1, arm.1 - 1, ins)])
}

fn inplace(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let step_re = re(&format!(r"(?<![\w.])({IDENT})\s*=\s*({IDENT})\s*([+-])\s*({NUMBER})\s*;"));
    let mut out = vec![];
    for m in finditer(&step_re, &part.clean, part.opening, part.end) {
        if let Some(edits) = step(source, &part, &m) { out.push(edit(source, &edits)) }
    }
    out
}

/// `variants(source, name, header='')` (the header is only passed on to a sibling that ignores it).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(&str, Text)> = vec![];
    for (_, collapsed) in identical_arm_collapse_repairs::variants(source, name, true).into_iter().take(LIMIT) {
        for text in inplace(&collapsed, name).into_iter().take(2) { out.push((COMBINED, text)) }
    }
    for text in inplace(source, name).into_iter().take(2) { out.push((ALONE, text)) }
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    let mut result = vec![];
    for (family, text) in out {
        if text.as_slice() != source && !seen.contains(&text) {
            seen.insert(text.clone());
            result.push((cs(family), text));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "collapsed_guard_inplace_step.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_global_is_not_stepped_in_place() {
        let body = |v: &str, d: &str| format!("extern s32 D_1;\ns32 f(s32 a) {{\n{d}    s32 t;\n    t = {v} + 0x2C;\n    if (a != 0) {{\n        return g(t);\n    }}\n    return 0;\n}}\n");
        let made = |s: String| inplace(&s.chars().collect::<Vec<_>>(), &['f']).len();
        assert_eq!(made(body("D_1", "")), 0);
        assert_eq!(made(body("u", "    s32 u;\n")), 1);
    }
}
