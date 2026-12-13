//! call_argument_in_place.py: a call argument updated in place on the line before, and a known-zero last argument
//! dropped. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, slice, slice_from};
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;
const UPDATE: &str = "call_argument_inplace_update";
const DROP: &str = "known_zero_argument_drop";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long|[su](?:8|16|32|64))";
const KEYWORDS: [&str; 6] = ["if", "for", "while", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn arguments(text: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (index, &ch) in text.iter().enumerate() {
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if ch == ',' && depth == 0 {
            out.push((start, index));
            start = index + 1;
        }
    }
    if !strip(text).is_empty() {
        out.push((start, text.len()));
    }
    out
}

struct Call {
    start: usize,
    indent: Text,
    spans: Vec<(usize, usize)>,
}

fn calls(body: &[char]) -> Vec<Call> {
    let call = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*\("));
    let mut out = vec![];
    for m in call.find_all(body) {
        if KEYWORDS.contains(&st(group(body, &m, 2)).as_str()) {
            continue;
        }
        let Some(stop) = close(body, m[1].unwrap() - 1, '(', ')').filter(|&s| s != 0) else { continue };
        if lstrip(slice_from(body, stop)).first() != Some(&';') {
            continue;
        }
        let e = m[1].unwrap();
        let spans = arguments(slice(body, e, stop - 1)).iter().map(|&(a, b)| (e + a, e + b)).collect();
        out.push(Call { start: m[0].unwrap(), indent: group(body, &m, 1).to_vec(), spans });
    }
    out
}

fn loops(body: &[char]) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    for m in re(r"\b(for|while|do)\b").find_all(body) {
        let mut at = m[1].unwrap();
        if group(body, &m, 1) != cs("do").as_slice() {
            let opening = body.iter().skip(at).position(|&c| c == '(').map(|p| p + at);
            at = match opening {
                Some(o) => close(body, o, '(', ')').unwrap_or(0),
                None => 0,
            };
        }
        if at == 0 {
            continue;
        }
        at += slice_from(body, at).len() - lstrip(slice_from(body, at)).len();
        if body.get(at) == Some(&'{') {
            spans.push((m[0].unwrap(), close(body, at, '{', '}').filter(|&e| e != 0).unwrap_or(body.len())));
        }
    }
    spans
}

fn words(pattern: &str, t: &[char]) -> Vec<Text> {
    let r = re(pattern);
    r.find_all(t).iter().map(|m| if m.len() > 2 && m[2].is_some() { group(t, m, 1).to_vec() } else { t[m[0].unwrap()..m[1].unwrap()].to_vec() }).collect()
}

fn updates(body: &[char], locals: &[Text]) -> Vec<(usize, Text, usize, usize, Text)> {
    let lps = loops(body);
    let labels = re(r"\bgoto\b").search(body, 0).is_some();
    let ident_full = re(&format!(r"(?:{IDENT})\Z"));
    let caps_full = re(r"(?:[A-Z][A-Z0-9_]*)\Z");
    let mut out = vec![];
    for c in calls(body) {
        if labels || lps.iter().any(|&(a, b)| a <= c.start && c.start < b) {
            continue;
        }
        for &(a, b) in &c.spans {
            let argument = strip(&body[a..b]);
            let astr = st(argument);
            if ident_full.match_at(argument, 0).is_some() || astr.contains("++") || astr.contains("--") || astr.contains('=') {
                continue;
            }
            let called = words(&format!(r"\b({IDENT})\s*\("), argument);
            if called.iter().any(|w| caps_full.match_at(w, 0).is_none()) {
                continue;
            }
            let read: Vec<Text> = words(&format!(r"\b{IDENT}\b"), argument).into_iter().filter(|w| locals.contains(w)).collect();
            if read.len() != 1 {
                continue;
            }
            let local = read[0].clone();
            let l = st(&local);
            if re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some() {
                continue;
            }
            let word = re(&format!(r"\b{l}\b"));
            if c.spans.iter().any(|&(x, y)| (x, y) != (a, b) && word.search(&body[x..y], 0).is_some())
                || word.search(body, c.spans[c.spans.len() - 1].1).is_some()
            {
                continue;
            }
            let lead = (b - a) - lstrip(&body[a..b]).len();
            out.push((c.start, c.indent.clone(), a + lead, a + lead + argument.len(), local));
        }
    }
    out
}

fn zero_arms(body: &[char]) -> Vec<(usize, usize, Text)> {
    let r = re(&format!(r"\bif\s*\(\s*({IDENT})\s*(!=\s*0|==\s*0)?\s*\)\s*\{{"));
    let other_re = re(r"\s*else\s*\{");
    let mut out = vec![];
    for m in r.find_all(body) {
        let e = m[1].unwrap();
        let Some(stop) = close(body, e - 1, '{', '}').filter(|&s| s != 0) else { continue };
        let var = group(body, &m, 1).to_vec();
        if m[4].is_some() && group(body, &m, 2).starts_with(&cs("==")) {
            out.push((e - 1, stop, var));
            continue;
        }
        if let Some(o) = other_re.match_at(slice_from(body, stop), 0) {
            let opening = stop + o[1].unwrap() - 1;
            if let Some(end) = close(body, opening, '{', '}').filter(|&x| x != 0) {
                out.push((opening, end, var));
            }
        }
    }
    out
}

fn drops(body: &[char]) -> Vec<(usize, usize)> {
    let cs_ = calls(body);
    let mut out = vec![];
    for (first, end, variable) in zero_arms(body) {
        let v = st(&variable);
        let write = re(&format!(r"\b{v}\b\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)"));
        for c in &cs_ {
            if !(first < c.start && c.start < end) || c.spans.len() < 2 {
                continue;
            }
            let (a, b) = c.spans[c.spans.len() - 1];
            if strip(&body[a..b]) != variable.as_slice() {
                continue;
            }
            if write.search(slice(body, first, c.start), 0).is_some() {
                continue;
            }
            out.push((c.spans[c.spans.len() - 2].1, b));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let (head, text, tail) = (&source[..span.0], &source[span.0..span.1], &source[span.1..]);
    let body = blank(text);
    if !body.contains(&'{') {
        return vec![];
    }
    let loc = re_m(&format!(r"^[ \t]+{TYPE}[ \t]+({IDENT})[ \t]*(?=[;=])"));
    let mut locals: Vec<Text> = vec![];
    for m in loc.find_all(&body) {
        let w = group(&body, &m, 1).to_vec();
        if !locals.contains(&w) {
            locals.push(w);
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (start, indent, a, b, local) in updates(&body, &locals).into_iter().take(LIMIT) {
        let mut changed = text[..start].to_vec();
        changed.extend(cs(&format!("{}{} = {};\n", st(&indent), st(&local), st(&text[a..b]))));
        changed.extend_from_slice(&text[start..a]);
        changed.extend_from_slice(&local);
        changed.extend_from_slice(&text[b..]);
        let mut full = head.to_vec();
        full.extend(changed);
        full.extend_from_slice(tail);
        out.push((UPDATE.to_string(), full));
    }
    for (a, b) in drops(&body).into_iter().take(LIMIT) {
        let mut full = head.to_vec();
        full.extend_from_slice(&text[..a]);
        full.extend_from_slice(&text[b..]);
        full.extend_from_slice(tail);
        out.push((DROP.to_string(), full));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_in_place.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
