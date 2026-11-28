//! unguarded_do_for.py: rewrite m2c's unguarded counted `do` loop as the `for` loop it came from.
//! Returns `None` (`"ni"`) when the `while (i < N)` bound fails Python `int(..., 0)` (octal `010` or >4300 digits).
use super::c_scan::close;
use super::cs;
use super::csource::{blank, decimal_value, find, find_char, rfind_char, strip, sub};
use super::pattern_repairs::{re, re_m, rstrip, slice, splice, Edit};
use super::wave10_p_util::gn;
use super::wave3_m_util::find_ch;
use crate::pyre::Regex;
use crate::unicode::isdecimal;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "unguarded_do_for";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn do_head_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![\w.])do\s*\{"))
}
fn tail_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\}}\s*while\s*\(\s*(?P<i>{ID})\s*<\s*(?P<n>{NUM})\s*\)\s*;")))
}
fn body_bad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![\w.])(?:continue|goto)\b"))
}
fn any_tail_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\}\s*while\s*\([^;]*\)\s*;"))
}

struct LoopInfo {
    init: (usize, usize),
    start: usize,
    body_open: usize,
    body_close: usize,
    counter: Text,
    bound: Text,
    step: (usize, usize),
}

fn bound_positive(raw: &[char]) -> Result<bool, ()> {
    let trimmed = if matches!(raw.last(), Some(&'u' | &'U')) {
        &raw[..raw.len() - 1]
    } else {
        raw
    };
    if trimmed.is_empty() {
        return Err(());
    }
    let is_hex = trimmed.len() >= 2 && trimmed[0] == '0' && (trimmed[1] == 'x' || trimmed[1] == 'X');
    if is_hex {
        if trimmed.len() == 2 || !trimmed[2..].iter().all(|&c| c.to_digit(16).is_some()) {
            return Err(());
        }
        return Ok(trimmed[2..].iter().any(|&c| c != '0'));
    }
    if trimmed.len() > 4300 {
        return Err(());
    }
    for &c in trimmed {
        if !isdecimal(c) {
            return Err(());
        }
    }
    if trimmed.len() > 1
        && decimal_value(trimmed[0]) == 0
        && trimmed.iter().any(|&c| decimal_value(c) != 0)
    {
        return Err(());
    }
    Ok(trimmed.iter().any(|&c| decimal_value(c) != 0))
}

fn loops(clean: &[char], opening: usize, end: usize) -> Result<Vec<LoopInfo>, ()> {
    let mut found = vec![];
    let t_re = tail_re();
    let b_re = body_bad_re();
    for head in do_head_re().find_all(slice(clean, opening, end)) {
        let start = opening + head[0].unwrap();
        let body_open = opening + head[1].unwrap() - 1;
        let body_close_raw = close(clean, body_open as isize, &['{'], &['}']).unwrap();
        if body_close_raw < 0 {
            continue;
        }
        let body_close = body_close_raw as usize;
        let Some(tail) = t_re.match_at(clean, body_close) else {
            continue;
        };
        let bound = gn(clean, &tail, t_re, "n");
        if !bound_positive(&bound)? {
            continue;
        }
        let counter = gn(clean, &tail, t_re, "i");
        let body = slice(clean, body_open + 1, body_close);
        if b_re.search(body, 0).is_some() {
            continue;
        }
        let esc_c = esc(&counter);
        let step_re = re(&format!(
            r"(?<![\w.>])(?:{esc_c}\s*\+=\s*1[uU]?|{esc_c}\s*\+\+|\+\+\s*{esc_c}|{esc_c}\s*=\s*{esc_c}\s*\+\s*1[uU]?)\s*;"
        ));
        let steps: Vec<(usize, usize)> = step_re
            .find_all(body)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s_start, _)| {
                let prefix = &body[..s_start];
                prefix.iter().filter(|&&c| c == '{').count() == prefix.iter().filter(|&&c| c == '}').count()
            })
            .collect();
        if steps.len() != 1 {
            continue;
        }
        let pre = rstrip(&body[..steps[0].0]);
        if !pre.is_empty() && !matches!(pre.last(), Some(&';' | &'}' | &'{')) {
            continue;
        }
        let use_re = re(&format!(
            r"\(\s*{esc_c}\s*-\s*1\s*\)|(?<![\w.>]){esc_c}\s*-\s*1\b(?=\s*\])"
        ));
        let after = sub(&use_re, &body[steps[0].1..], &[' ']);
        if re(&format!(r"(?<![\w.>]){esc_c}\b")).search(&after, 0).is_some() {
            continue;
        }
        let writes = re(&format!(
            r"(?<![\w.>]){esc_c}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{esc_c}\b|(?<!&)&\s*{esc_c}\b"
        ))
        .find_all(body);
        if writes.len() != 1 {
            continue;
        }
        let sets = re_m(&format!(r"^[ \t]*{esc_c}\s*=\s*0[uU]?\s*;[ \t]*\n"))
            .find_all(slice(clean, opening, start));
        if sets.is_empty() {
            continue;
        }
        let last_set = sets.last().unwrap();
        let init = (opening + last_set[0].unwrap(), opening + last_set[1].unwrap());
        let between = slice(clean, init.1, start);
        if re(&format!(
            r"(?<![\w.>]){esc_c}\b|[{{}}]|(?<![\w.])(?:if|else|goto|return|break|continue|case)\b|(?m:^\s*\w+\s*:(?!:))"
        ))
        .search(between, 0)
        .is_some()
        {
            continue;
        }
        let step = (body_open + 1 + steps[0].0, body_open + 1 + steps[0].1);
        found.push(LoopInfo {
            init,
            start,
            body_open,
            body_close,
            counter,
            bound,
            step,
        });
    }
    Ok(found)
}

fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let a = (rfind_char(source, '\n', start) + 1) as usize;
    let b_raw = find_char(source, '\n', end);
    let b = if b_raw < 0 { source.len() } else { b_raw as usize + 1 };
    if strip(&source[a..start]).is_empty() && strip(&source[end..b]).is_empty() {
        (a, b)
    } else {
        (start, end)
    }
}

fn loop_edits(source: &[char], clean: &[char], info: &LoopInfo) -> Vec<Edit> {
    let tail = any_tail_re().match_at(clean, info.body_close).unwrap();
    let tail_end = tail[1].unwrap();
    let step_line = line_span(source, info.step.0, info.step.1);
    let c_str = st(&info.counter);
    let b_str = st(&info.bound);
    let mut edits: Vec<Edit> = vec![
        (info.init.0, info.init.1, vec![]),
        (
            info.start,
            info.body_open,
            cs(&format!("for ({c_str} = 0; {c_str} < {b_str}; {c_str}++) ")),
        ),
        (step_line.0, step_line.1, vec![]),
        (info.body_close + 1, tail_end, vec![]),
    ];
    let esc_c = esc(&info.counter);
    let use_re = re(&format!(
        r"\(\s*{esc_c}\s*-\s*1\s*\)|(?<![\w.>]){esc_c}\s*-\s*1\b(?=\s*\])"
    ));
    for u in use_re.find_all(slice(clean, info.step.1, info.body_close)) {
        edits.push((
            info.step.1 + u[0].unwrap(),
            info.step.1 + u[1].unwrap(),
            info.counter.clone(),
        ));
    }
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort_by(|a, b| b.cmp(a));
    splice(source.to_vec(), &sorted)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else {
        return Some(vec![]);
    };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else {
        return Some(vec![]);
    };
    let found = loops(&clean, opening, span.1).ok()?;
    let groups: Vec<Vec<Edit>> = found.iter().map(|l| loop_edits(source, &clean, l)).collect();
    if groups.is_empty() {
        return Some(vec![]);
    }
    let every: Vec<Edit> = groups.iter().flat_map(|g| g.iter().cloned()).collect();
    let mut ordered = every.clone();
    ordered.sort();
    let mut out = vec![];
    if groups.len() > 1 && !ordered.windows(2).any(|w| w[0].1 > w[1].0) {
        out.push((FAMILY.to_string(), apply(source, &every)));
    }
    for g in &groups {
        out.push((FAMILY.to_string(), apply(source, g)));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unguarded_do_for.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
