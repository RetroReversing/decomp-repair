//! arm_argument_copy_join.py: a call's first argument copied on two paths of the switch before it. Complete.
use super::pattern_repairs::blank_tail;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::grp;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "arm_argument_copy_join";
const COPY: &str = "arg_copy";
const MASK: &str = "mask_value";
const JOIN: &str = "arg_join";
const MAX_ARMS: usize = 6;
const KEYWORDS: [&str; 12] = ["sizeof", "switch", "if", "for", "while", "return", "do", "case", "default", "goto", "break", "continue"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

fn call_re() -> Regex {
    re(&format!(r"\b(?P<callee>{IDENT})\s*\(\s*(?P<arg>{IDENT})\s*(?=[,)])"))
}

fn store_re() -> Regex {
    re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<lhs>\(?\s*\*\s*\(\s*(?:s16|u16)\s*\*\s*\)[^;=]*?)=\s*(?:\(\s*(?:s16|u16)\s*\)\s*)?\(\s*(?P<value>[^;()=]*?&\s*{NUMBER})\s*\)\s*;"
    ))
}

/// `_pointer_type(clean, name)`.
fn pointer_type(clean: &[char], name: &[char]) -> Option<Text> {
    let mut p = cs(&format!(r"^[ \t]*(?P<type>(?:{IDENT}[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*"));
    p.extend(escape(name));
    p.extend(cs(r"[ \t]*;"));
    let m = rx(&[&p], crate::pyre::MULTILINE).search(clean, 0)?;
    let ty = grp(clean, &m, 1).unwrap();
    let stars = ty.iter().rev().take_while(|&&c| c == '*').count();
    let base = rstrip(&ty[..ty.len() - stars]);
    // re.sub(r'[ \t]+', ' ', base)
    let mut out: Text = vec![];
    let mut prev_blank = false;
    for &c in base {
        if c == ' ' || c == '\t' {
            if !prev_blank {
                out.push(' ');
            }
            prev_blank = true;
        } else {
            out.push(c);
            prev_blank = false;
        }
    }
    out.push(' ');
    out.extend_from_slice(&ty[ty.len() - stars..]);
    Some(out)
}

fn splitlines_keep(s: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur: Text = vec![];
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        cur.push(c);
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if c == '\r' && s.get(i + 1) == Some(&'\n') {
                cur.push('\n');
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `_after_declarations(clean, part)`.
pub fn after_declarations(clean: &[char], part: &View) -> usize {
    let decl = re(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)+\**[ \t]*{IDENT}(?:\[\d+\])?[ \t]*(?:=[^;()]*)?;[ \t]*$"));
    let (mut position, mut last) = (part.opening + 1, part.opening + 1);
    for line in splitlines_keep(slice(clean, part.opening + 1, part.end)) {
        let text = strip(&line);
        let mut trimmed: &[char] = &line;
        while trimmed.last() == Some(&'\n') {
            trimmed = &trimmed[..trimmed.len() - 1];
        }
        if !text.is_empty() && decl.match_at(trimmed, 0).is_none() {
            break;
        }
        position += line.len();
        if !text.is_empty() {
            last = position;
        }
    }
    last
}

type Arm = (usize, usize, usize, usize);

/// `_arms(clean, start, end)`.
fn arms_of(clean: &[char], start: usize, end: usize) -> Option<Vec<Arm>> {
    let label_re = re(r"\b(?:case\b[^:;{}]*|default)\s*:(?!:)");
    let mut labels: Vec<(usize, usize)> = vec![];
    let (mut depth, mut position) = (0i64, start);
    while position < end {
        let c = clean[position];
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        } else if depth == 0 {
            if let Some(f) = label_re.match_at(clean, position) {
                labels.push((f[0].unwrap(), f[1].unwrap()));
                position = f[1].unwrap();
                continue;
            }
        }
        position += 1;
    }
    if !(2..=MAX_ARMS).contains(&labels.len()) || !strip(slice(clean, start, labels[0].0)).is_empty() {
        return None;
    }
    let tail_re = re(r"\bbreak\s*;(?=\s*$)");
    let jumps = re(r"\b(?:break|continue|return|goto)\b");
    let mut arms = vec![];
    for (index, &(label, body)) in labels.iter().enumerate() {
        let stop = if index + 1 < labels.len() { labels[index + 1].0 } else { end };
        let text = slice(clean, body, stop);
        let tail = tail_re.search(text, 0);
        let lead = slice(clean, label, body);
        let lead_trim = &lead[lead.iter().take_while(|&&c| py_isspace(c)).count()..];
        let Some(tail) = tail else { return None };
        if lead_trim.starts_with(&cs("default")) {
            return None;
        }
        if jumps.find_all(text).len() != 1 {
            return None;
        }
        arms.push((label, body, body + tail[0].unwrap(), body + tail[1].unwrap()));
    }
    Some(arms)
}

/// `_shape(source, name)`.
fn shape(source: &[char], name: &[char]) -> Option<(View, Vec<Arm>, Caps, Caps)> {
    let part = view(source, name)?;
    if re(&format!(r"\b(?:{COPY}|{MASK}|{JOIN})\b")).search(source, 0).is_some() || re_m(r"\bgoto\b|^\s*#").search(&part.clean, 0).is_some() {
        return None;
    }
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let brace_re = re(r"\s*\{");
    let ident_call = re(&format!(r"\b({IDENT})\s*\("));
    let ctl = re(r"\b(?:switch|if|for|while|return|goto|case|do)\b");
    let call_re = call_re();
    let store_re = store_re();
    for hit in re(r"\bswitch\s*\(").find_all(region) {
        let Some(after) = close_paren(clean, part.opening + hit[1].unwrap() - 1) else { continue };
        let Some(brace) = brace_re.match_at(clean, after) else { continue };
        let Some(end) = close(clean, brace[1].unwrap() - 1, '{', '}') else { continue };
        let arms = arms_of(clean, brace[1].unwrap(), end - 1);
        let call = {
            let t = &clean[..part.end.min(clean.len())];
            call_re.search(t, end)
        };
        let (Some(arms), Some(call)) = (arms, call) else { continue };
        let window = slice(clean, end, call[0].unwrap());
        let bad = ident_call.find_all(window).iter().any(|m| !KEYWORDS.iter().any(|k| window[m[2].unwrap()..m[3].unwrap()] == cs(k)[..]));
        if bad || ctl.search(window, 0).is_some() || window.iter().filter(|&&c| c == '}').count() > window.iter().filter(|&&c| c == '{').count() {
            continue;
        }
        let pointer = grp(clean, &call, 2).unwrap().to_vec();
        let mut p = cs(r"\b");
        p.extend(escape(&pointer));
        p.extend(cs(r"\b"));
        let wr = rx(&[&p], 0);
        let stored = arms.iter().filter(|a| wr.search(slice(clean, a.1, a.2), 0).is_some()).count();
        let stores = finditer(&store_re, clean, end, call[0].unwrap());
        if stored >= 2 && stores.len() == 1 && pointer_type(region, &pointer).is_some() {
            return Some((part.clone(), arms, call, stores[0].clone()));
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((part, arms, call, store)) = shape(source, name) else { return vec![] };
    let clean = &part.clean;
    let pointer = grp(clean, &call, 2).unwrap().to_vec();
    let kind = pointer_type(slice(clean, part.opening, part.end), &pointer).unwrap();
    let last = arms.len() - 1;
    let pad: Text = {
        let m = blank_tail(slice(clean, 0, arms[0].0));
        let t = slice(clean, 0, arms[0].0);
        t[m[0].unwrap()..m[1].unwrap()].to_vec()
    };
    let join = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let mut found = vec![];
    for own in 0..arms.len() {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (index, &(_, _, stop, after)) in arms.iter().enumerate() {
            if index == own {
                edits.push((stop, after, join(&[&cs(COPY), &cs(" = "), &pointer, &cs(";\n"), &pad, &cs("    break;")])));
            } else if index == last {
                let gap = rstrip(slice(clean, 0, stop)).len();
                edits.push((gap, after, vec![]));
            } else {
                edits.push((stop, after, join(&[&cs("goto "), &cs(JOIN), &cs(";")])));
            }
        }
        edits.push((arms[last].3, arms[last].3, join(&[&cs("\n"), &pad, &cs("default:\n"), &pad, &cs(JOIN), &cs(": "), &cs(COPY), &cs(" = "), &pointer, &cs(";\n")])));
        edits.push((call[4].unwrap(), call[5].unwrap(), cs(COPY)));
        let indent = grp(clean, &store, 1).unwrap();
        let lhs = rstrip(grp(clean, &store, 2).unwrap());
        let value = grp(clean, &store, 3).unwrap();
        edits.push((store[0].unwrap(), store[1].unwrap(), join(&[indent, &cs(MASK), &cs(" = "), value, &cs(";\n"), indent, lhs, &cs(" = "), &cs(MASK), &cs(";")])));
        let at = after_declarations(clean, &part);
        edits.push((at, at, join(&[&cs("    "), &kind, &cs(COPY), &cs(";\n    u16 "), &cs(MASK), &cs(";\n")])));
        edits.sort();
        found.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let _ = st;
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_argument_copy_join.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
