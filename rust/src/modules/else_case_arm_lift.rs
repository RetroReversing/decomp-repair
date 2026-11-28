//! else_case_arm_lift.py: lift `case` labels left inside an arm's `else` out as switch arms of their own.
use super::cs;
use super::csource::{blank, find, find_char, rfind_char, sl, strip};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice, splice, Edit};
use super::wave3_m_util::find_ch;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "else_case_arm_lift";
const LIMIT: usize = 6;
const MAX_LABELS: usize = 24;
const LABEL: &str = r"case\s+[^:;{}?]+:";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn nested_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\belse\s*\{{\s*(?=case\b)((?:{LABEL}\s*)+)")))
}
fn run_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<![\w])(?:{LABEL}\s*){{2,}}")))
}
fn one_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(LABEL))
}
fn after_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*break\s*;"))
}
fn barred_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(
            r"\bcase\b|\bdefault\b|\bstatic\b|^\s*[A-Za-z_]\w*\s*:(?!:)|(?:^|[;{}])\s*(?!return\b|goto\b|else\b)[A-Za-z_]\w*\s+\**\s*[A-Za-z_]\w*\s*[=;\[]",
        )
    })
}
fn plain_end_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:break|continue|return\b[^;{}]*)\s*;"))
}
fn switch_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bswitch\s*\("))
}
fn indent_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[ \t]*"))
}
fn ends_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:break|continue|return\b[^;{}]*|goto\s+\w+)\s*;\s*$"))
}
fn break_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bbreak\b"))
}
fn if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}
fn brace_ws_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}
fn trailing_else_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\belse\s*$"))
}

fn switch_block(clean: &[char], opening: usize, end: usize, at: usize) -> Option<(usize, usize)> {
    for m in finditer(switch_re(), clean, opening, end) {
        let paren = m[1].unwrap() - 1;
        let Some(past) = close(clean, paren, '(', ')') else {
            continue;
        };
        let brace_raw = find_char(clean, '{', past);
        if brace_raw < 0 {
            continue;
        }
        let brace = brace_raw as usize;
        let Some(stop) = close(clean, brace, '{', '}') else {
            continue;
        };
        if !(brace < at && at < stop) {
            continue;
        }
        let before = &clean[brace + 1..at];
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            return Some((brace, stop));
        }
    }
    None
}

fn indent_at(source: &[char], at: usize) -> String {
    let line = (rfind_char(source, '\n', at) + 1) as usize;
    let m = indent_re().match_at(&source[line..], 0).unwrap();
    st(&source[line..line + m[1].unwrap()])
}

fn lines(body: &str, indent: &str) -> String {
    let mut out = String::new();
    for row in body.split('\n') {
        let row_cs = cs(row);
        let trimmed = strip(&row_cs);
        if !trimmed.is_empty() {
            out.push_str(&format!("{indent}    {}\n", st(trimmed)));
        }
    }
    out
}

fn copies(labels: &[String], body: &str, indent: &str) -> String {
    let mut out = String::new();
    let body_lines = lines(body, indent);
    for label in labels {
        out.push_str(&format!("{indent}{label}\n{body_lines}"));
    }
    out
}

fn end_of_switch(source: &[char], clean: &[char], stop: usize, indent: &str, labels: &[String], jump: &str) -> Edit {
    let close_brace = stop - 1;
    let at = rstrip(&source[..close_brace]).len();
    let ends = ends_re().search(&clean[..close_brace], 0).is_some();
    let fence = if ends {
        String::new()
    } else {
        format!("\n{indent}    break;")
    };
    let copied = copies(labels, jump, indent);
    let trimmed_copied = copied.trim_end_matches('\n');
    (at, at, cs(&format!("{fence}\n{trimmed_copied}")))
}

fn plain_runs(source: &[char], clean: &[char], brace: usize, stop: usize) -> Vec<(usize, usize, Vec<String>, String)> {
    let mut out = vec![];
    let r_re = run_re();
    let p_re = plain_end_re();
    let o_re = one_re();
    let b_re = barred_re();
    for run in finditer(r_re, clean, brace + 1, stop) {
        let run_s = run[0].unwrap();
        let run_e = run[1].unwrap();
        let Some(leave) = finditer(p_re, clean, run_e, stop).into_iter().next() else {
            continue;
        };
        let leave_e = leave[1].unwrap();
        let between = slice(clean, run_e, leave_e);
        if between.contains(&'{') || between.contains(&'}') || b_re.search(between, 0).is_some() {
            continue;
        }
        let labels: Vec<String> = o_re
            .find_all(&clean[run_s..run_e])
            .into_iter()
            .map(|m| st(&source[run_s + m[0].unwrap()..run_s + m[1].unwrap()]))
            .collect();
        if labels.len() <= MAX_LABELS {
            out.push((run_s, leave_e, labels, st(&source[run_e..leave_e])));
        }
    }
    out
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort_by(|a, b| b.cmp(a));
    splice(source.to_vec(), &sorted)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else {
        return vec![];
    };
    let Some(end) = close(&clean, opening, '{', '}') else {
        return vec![];
    };
    let mut out: Vec<(String, Text)> = vec![];
    let n_re = nested_re();
    let a_re = after_re();
    let b_re = barred_re();
    let brk_re = break_re();
    let i_re = if_re();
    let bw_re = brace_ws_re();
    let te_re = trailing_else_re();
    let o_re = one_re();
    for m in finditer(n_re, &clean, opening, end) {
        let m_start = m[0].unwrap();
        let m_end = m[1].unwrap();
        let g1_s = m[2].unwrap();
        let g1_e = m[3].unwrap();
        let else_brace = find_ch(&clean, '{', m_start, clean.len()).unwrap();
        let Some(else_end) = close(&clean, else_brace, '{', '}') else {
            continue;
        };
        let Some(after) = a_re.match_at(&clean, else_end) else {
            continue;
        };
        let inside = slice(&clean, m_end, else_end - 1);
        if strip(inside).is_empty() || b_re.search(inside, 0).is_some() || brk_re.search(inside, 0).is_some() {
            continue;
        }
        let mut owner: Option<usize> = None;
        for test in i_re.find_all(slice(&clean, opening, m_start)) {
            let paren = opening + test[1].unwrap() - 1;
            let past = close(&clean, paren, '(', ')');
            let then = past.and_then(|p| bw_re.match_at(&clean, p));
            let then_end = then.and_then(|t| close(&clean, t[1].unwrap() - 1, '{', '}'));
            if let Some(te) = then_end {
                if strip(sl(&clean, te, m_start)).is_empty() {
                    owner = Some(opening + test[0].unwrap());
                }
            }
        }
        let Some(owner) = owner else {
            continue;
        };
        if te_re.search(&clean[..owner], 0).is_some() {
            continue;
        }
        let Some((brace, stop)) = switch_block(&clean, opening, end, owner) else {
            continue;
        };
        let labels: Vec<String> = o_re
            .find_all(&clean[g1_s..g1_e])
            .into_iter()
            .map(|lm| st(&source[g1_s + lm[0].unwrap()..g1_s + lm[1].unwrap()]))
            .collect();
        if labels.len() > MAX_LABELS {
            continue;
        }
        let body = st(strip(slice(source, m_end, else_end - 1)));
        let Some(first) = o_re.search(&clean[..owner], brace + 1) else {
            continue;
        };
        let indent = indent_at(source, first[0].unwrap());
        let inner = format!("{indent}    ");
        let head: Edit = (
            else_brace + 1,
            else_end - 1,
            cs(&format!("\n{inner}    {body}\n{inner}")),
        );
        let tail_at = after[1].unwrap();
        let jump = format!("{body}\nbreak;");
        let copied_str = copies(&labels, &jump, &indent);
        let copied: Edit = (
            tail_at,
            tail_at,
            cs(&format!("\n{}", copied_str.trim_end_matches('\n'))),
        );
        let label_lines: String = labels.iter().map(|l| format!("{indent}{l}\n")).collect();
        let jump_lines = lines(&jump, &indent);
        let shared: Edit = (
            tail_at,
            tail_at,
            cs(&format!("\n{label_lines}{}", jump_lines.trim_end_matches('\n'))),
        );
        let others: Vec<Edit> = plain_runs(source, &clean, brace, stop)
            .into_iter()
            .filter(|&(start, stop_at, _, _)| stop_at <= owner || start >= tail_at)
            .map(|(start, stop_at, run, text)| {
                let rep_cs = cs(&copies(&run, &text, &indent));
                (start, stop_at, strip(&rep_cs).to_vec())
            })
            .collect();
        let last = end_of_switch(source, &clean, stop, &indent, &labels, &jump);
        if !others.is_empty() {
            let mut e1 = vec![head.clone(), last.clone()];
            e1.extend(others.iter().cloned());
            out.push((FAMILY.to_string(), apply(source, &e1)));
            let mut e2 = vec![head.clone(), copied];
            e2.extend(others);
            out.push((FAMILY.to_string(), apply(source, &e2)));
        }
        out.push((FAMILY.to_string(), apply(source, &[head.clone(), last])));
        out.push((FAMILY.to_string(), apply(source, &[head, shared])));
    }
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut kept: Vec<(String, Text)> = vec![];
    for (family, text) in out {
        if !seen.contains(&text) {
            seen.push(text.clone());
            kept.push((family, text));
            if kept.len() >= LIMIT {
                break;
            }
        }
    }
    kept
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_case_arm_lift.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
