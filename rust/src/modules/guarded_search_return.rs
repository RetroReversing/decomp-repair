//! guarded_search_return.py: rewrite m2c's guarded `for (;;)` search with duplicated exit return into a `while` loop.
use super::csource::{blank, find, find_char, rfind_char, strip};
use super::pattern_repairs::{close, find_text, finditer, group, negate, re, rstrip, slice, Edit};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "guarded_search_return";
const LIMIT: usize = 8;

fn re_guard() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_loop() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{\s*for\s*\(\s*;\s*;\s*\)\s*\{\s*if\s*\("))
}

fn re_open() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}

fn re_exit() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{\s*return\b([^;{}]*);\s*\}\s*continue\s*;\s*\}\s*break\s*;\s*\}"))
}

fn re_return() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*return\b([^;{}]*);"))
}

fn re_unsafe() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"[{}#]|\b(?:break|continue|goto|if|else|for|while|do|switch|case|default)\b|(?:^|;)\s*\w+\s*:(?!:)")
    })
}

fn re_last_return() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:^|;)\s*return\b[^;]*;\s*$"))
}

fn re_eq_ne() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"==|!="))
}

fn squeeze(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn opposite(condition: &[char]) -> Text {
    let text = strip(condition);
    if let Some(flipped) = negate(text) {
        if re_eq_ne().search(text, 0).is_some() || text.first() == Some(&'!') {
            return flipped;
        }
    }
    let mut out = cs("!(");
    out.extend_from_slice(text);
    out.push(')');
    out
}

fn opposites(first: &[char], second: &[char]) -> bool {
    squeeze(&opposite(first)) == squeeze(second) || squeeze(&opposite(second)) == squeeze(first)
}

fn condition_span(clean: &[char], opening: usize) -> Option<(usize, usize)> {
    let end = close(clean, opening, '(', ')')?;
    if end == 0 {
        return None;
    }
    Some((opening + 1, end - 1))
}

fn rewrite(source: &[char], clean: &[char], guard: &[Option<usize>]) -> Option<Edit> {
    let guard_start = guard[0].unwrap();
    let entry = condition_span(clean, guard[1].unwrap() - 1)?;
    let loop_m = if entry.1 + 1 <= clean.len() {
        re_loop().match_at(clean, entry.1 + 1)?
    } else {
        return None;
    };
    let skip = condition_span(clean, loop_m[1].unwrap() - 1)?;
    let body = if skip.1 + 1 <= clean.len() {
        re_open().match_at(clean, skip.1 + 1)?
    } else {
        return None;
    };
    let back = re_guard().search(clean, body[1].unwrap())?;
    let step = (body[1].unwrap(), back[0].unwrap());
    let again = condition_span(clean, back[1].unwrap() - 1)?;
    let leave = if again.1 + 1 <= clean.len() {
        re_exit().match_at(clean, again.1 + 1)?
    } else {
        return None;
    };
    let found_end_pos = find_char(clean, '}', leave[1].unwrap());
    if found_end_pos < 0 {
        return None;
    }
    let found_end = found_end_pos as usize;
    let last = if found_end + 1 <= clean.len() {
        re_return().match_at(clean, found_end + 1)?
    } else {
        return None;
    };
    let stepped = slice(clean, step.0, step.1);
    let found = slice(clean, leave[1].unwrap(), found_end);
    if re_unsafe().search(stepped, 0).is_some()
        || re_unsafe().search(found, 0).is_some()
        || re_last_return().search(rstrip(found), 0).is_none()
    {
        return None;
    }
    if !strip(stepped).is_empty() && !rstrip(stepped).ends_with(&[';']) {
        return None;
    }
    if squeeze(group(source, &leave, 1)) != squeeze(group(source, &last, 1)) {
        return None;
    }
    let condition = strip(slice(source, entry.0, entry.1));
    if !opposites(condition, slice(source, again.0, again.1)) {
        return None;
    }
    let line_start = (rfind_char(source, '\n', guard_start) + 1) as usize;
    let indent = &source[line_start..guard_start];
    if !strip(indent).is_empty() {
        return None;
    }
    let indent_s: String = indent.iter().collect();
    let one = format!("{indent_s}    ");
    let two = format!("{indent_s}        ");
    let lines = |start: usize, end: usize, pad: &str| -> Vec<String> {
        let mut spans = vec![];
        let mut at = start;
        for raw_line in slice(clean, start, end).split(|&c| c == ';') {
            let line = strip(raw_line);
            if !line.is_empty() {
                if let Some(begin) = find_text(clean, line, at) {
                    if begin < end {
                        let s_txt: String = source[begin..begin + line.len()].iter().collect();
                        spans.push(format!("{pad}{s_txt};"));
                        at = begin + line.len();
                    }
                }
            }
        }
        spans
    };
    let cond_s: String = condition.iter().collect();
    let skip_opp_s: String = opposite(slice(source, skip.0, skip.1)).iter().collect();
    let last_s: String = strip(&source[last[0].unwrap()..last[1].unwrap()]).iter().collect();
    let mut parts: Vec<String> = vec![
        format!("while ({cond_s}) {{"),
        format!("{one}if ({skip_opp_s}) {{"),
    ];
    parts.extend(lines(leave[1].unwrap(), found_end, &two));
    parts.push(format!("{one}}}"));
    parts.extend(lines(step.0, step.1, &one));
    parts.push(format!("{indent_s}}}"));
    parts.push(format!("{indent_s}{last_s}"));
    Some((guard_start, last[1].unwrap(), cs(&parts.join("\n"))))
}

fn collect_edits(source: &[char], name: &[char]) -> Vec<Edit> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut edits: Vec<Edit> = vec![];
    let mut done = span.0;
    for guard in finditer(re_guard(), &clean, span.0, span.1) {
        if guard[0].unwrap() < done {
            continue;
        }
        if let Some(e) = rewrite(source, &clean, &guard) {
            done = e.1;
            edits.push(e);
        }
    }
    edits.truncate(LIMIT);
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut out = source.to_vec();
    for (start, end, text) in edits.iter().rev() {
        let mut next = out[..*start].to_vec();
        next.extend_from_slice(text);
        next.extend_from_slice(&out[*end..]);
        out = next;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let edits = collect_edits(source, name);
    if edits.is_empty() {
        return vec![];
    }
    let fam = cs(FAMILY);
    let mut out = vec![(fam.clone(), apply(source, &edits))];
    if edits.len() > 1 {
        for one in edits {
            out.push((fam.clone(), apply(source, &[one])));
        }
    }
    out
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_search_return.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
