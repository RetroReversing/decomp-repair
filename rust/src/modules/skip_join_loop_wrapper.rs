//! skip_join_loop_wrapper.py: a loop's skipped body and its step joined at a label inside a one-pass `do { } while (0)`.
//! `variants(source, name, header='')`; `None` where Python would fail on a function that vanished after the collapse.
use super::csource::{blank, find, rfind_char, strip};
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, close_paren, negate, re};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "skip_join_loop_wrapper";
const COLLAPSED: &str = "skip_join_collapse";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn step_ok(t: &[char]) -> bool {
    re(&format!(r"(?:(?:{IDENT}\s*\+\+|\+\+\s*{IDENT}|{IDENT}\s*\+=\s*1|{IDENT}\s*=\s*{IDENT}\s*\+\s*1)\s*;)\Z")).match_at(t, 0).is_some()
}

fn loops(clean: &[char], span: (usize, usize)) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in re(r"\bdo\s*\{").find_all(&clean[span.0..span.1]) {
        let open_at = span.0 + m[1].unwrap() - 1;
        if let Some(end) = close(clean, open_at, '{', '}') {
            if end != 0 && re(r"\s*while\s*\(").match_at(&clean[end..span.1], 0).is_some() {
                out.push((open_at + 1, end - 1));
            }
        }
    }
    out
}

fn wrap(source: &[char], clean: &[char], span: (usize, usize), number: usize) -> Vec<Text> {
    let mut out = vec![];
    for (lo, hi) in loops(clean, span) {
        let statements = crate::scan::statements_skip_join(clean, lo as isize, hi as isize).unwrap_or_default();
        if statements.len() < 2 {
            continue;
        }
        let ((a, b), (c, d)) = (statements[statements.len() - 2], statements[statements.len() - 1]);
        let step = &source[c..d];
        let Some(head) = re(r"if\s*\(").match_at(&clean[a..b], 0) else { continue };
        if !step_ok(strip(&clean[c..d])) {
            continue;
        }
        let paren = a + head[1].unwrap() - 1;
        let after = match close_paren(clean, paren) {
            Some(x) if x != 0 => x,
            _ => continue,
        };
        if re(r"\s*\{").match_at(&clean[after..b.max(after)], 0).is_none() {
            continue;
        }
        let block = match clean[after..].iter().position(|&c| c == '{') {
            Some(i) => after + i,
            None => continue,
        };
        if close(clean, block, '{', '}') != Some(b) {
            continue;
        }
        if re(r"\b(?:continue|break|goto|return)\b").search(&clean[block..b], 0).is_some() {
            continue;
        }
        let condition = strip(&source[paren + 1..after - 1]);
        let negated = match negate(condition) {
            Some(n) if !n.is_empty() => n,
            _ => cs(&format!("!({})", st(condition))),
        };
        let label = format!("skip_join_{number}");
        if re(&format!(r"\b{label}\b")).search(source, 0).is_some() {
            continue;
        }
        let line = (rfind_char(source, '\n', a) + 1) as usize;
        let indent: Text = source[line..a].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let head_text = cs(&format!("if ({}) goto {label};\n{}", st(&negated), st(&indent)));
        let tail_text = cs(&format!("do {{ {label}: {} }} while (0);", st(strip(step))));
        out.push(edit(source, &[(a, after, head_text), (c, d, tail_text)]));
    }
    out
}

fn collapsed(source: &[char], name: &[char]) -> Option<Text> {
    let (mut current, mut changed) = (source.to_vec(), false);
    for _ in 0..8 {
        let children = identical_arm_collapse_repairs::variants(&current, name, true);
        if children.is_empty() {
            break;
        }
        current = children[0].1.clone();
        changed = true;
    }
    changed.then_some(current)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let mut out: Vec<(Text, Text)> = vec![];
    let clean = blank(source);
    for t in wrap(source, &clean, span, 1).into_iter().take(LIMIT) {
        out.push((cs(FAMILY), t));
    }
    if let Some(c) = collapsed(source, name).filter(|c| !c.is_empty()) {
        let span = find(&c, name)?;
        for t in wrap(&c, &blank(&c), span, 1).into_iter().take(LIMIT) {
            out.push((cs(COLLAPSED), t));
        }
    }
    Some(out.into_iter().filter(|(_, s)| s != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "skip_join_loop_wrapper.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
