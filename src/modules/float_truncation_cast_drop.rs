//! float_truncation_cast_drop.py: a float local cast to an integer inside float arithmetic or a comparison, written without the cast.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "float_truncation_cast_drop";
const COMBINED: &str = "float_truncation_cast_drop_nest";
const I: &str = r"[A-Za-z_]\w*";
const INT: &str = r"(?:s32|int|long|signed|signed\s+int|u32|unsigned|unsigned\s+int)";
const ARITH: &str = r"(?:[<>]=?|==|!=|[-+*/])";

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

fn group(t: &[char], c: &[Option<usize>], n: usize) -> Text {
    t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn floats_of(text: &[char]) -> Vec<Text> {
    let r = re(&format!(r"^[ \t]*(?:register\s+)?(?:f32|float)\s+({I})\s*;"), MULTILINE);
    r.find_all(text).iter().map(|m| group(text, m, 1)).collect()
}

/// Spans (start, end, name) of `((INT) x)` with x a float local, next to an arithmetic or comparison operator.
fn casts(body: &[char], floats: &[Text]) -> Vec<(usize, usize, Text)> {
    let r = re(&format!(r"\(\s*\(\s*{INT}\s*\)\s*({I})\s*\)"), 0);
    let end_arith = re(&format!(r"{ARITH}$"), 0);
    let start_arith = re(ARITH, 0);
    let mut out = vec![];
    for m in r.find_all(body) {
        let name = group(body, &m, 1);
        if !floats.contains(&name) {
            continue;
        }
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let before = &body[..s];
        let before = &before[..before.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)];
        let after = &body[e..];
        let after = &after[after.iter().position(|&c| !py_isspace(c)).unwrap_or(after.len())..];
        if end_arith.search(before, 0).is_some() || start_arith.match_at(after, 0).is_some() {
            out.push((s, e, name));
        }
    }
    out
}

fn drop_casts(body: &[char], cs_: &[(usize, usize, Text)]) -> Text {
    let mut body = body.to_vec();
    let mut sorted: Vec<&(usize, usize, Text)> = cs_.iter().collect();
    sorted.sort_by(|a, b| b.cmp(a));
    for (start, end, name) in sorted {
        let mut n = body[..*start].to_vec();
        n.extend_from_slice(name);
        n.extend_from_slice(&body[*end..]);
        body = n;
    }
    body
}

fn nest_ranges(body: &[char]) -> Text {
    let rx_ = re(&format!(r"if \(\(({I}) >= ([^()&|]+)\) && \((?:\1 < ({I})|({I}) > \1)\)\)(\s*)\{{"), 0);
    let mut body = body.to_vec();
    let mut pos = 0;
    loop {
        let m = match rx_.search(&body, pos) {
            Some(m) => m,
            None => return body,
        };
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let brace = me - 1;
        let mut depth = 0i32;
        let mut k = brace;
        for kk in brace..body.len() {
            k = kk;
            if body[kk] == '{' {
                depth += 1;
            }
            if body[kk] == '}' {
                depth -= 1;
            }
            if depth == 0 {
                break;
            }
        }
        if re(r"\s*else\b", 0).match_at(&body[(k + 1).min(body.len())..], 0).is_some() {
            pos = me;
            continue;
        }
        let bound = if m[6].is_some() { group(&body, &m, 3) } else { group(&body, &m, 4) };
        let line = body[..ms].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = body[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut new: Text = vec![];
        let push = |new: &mut Text, s: &[char]| new.extend_from_slice(s);
        push(&mut new, &cs("if ("));
        push(&mut new, &group(&body, &m, 1));
        push(&mut new, &cs(" >= "));
        push(&mut new, strip(&group(&body, &m, 2)));
        push(&mut new, &cs(")\n"));
        push(&mut new, &indent);
        push(&mut new, &cs("{\n"));
        push(&mut new, &indent);
        push(&mut new, &cs("  if ("));
        push(&mut new, &group(&body, &m, 1));
        push(&mut new, &cs(" < "));
        push(&mut new, &bound);
        push(&mut new, &cs(")"));
        push(&mut new, &group(&body, &m, 5));
        push(&mut new, &cs("{"));
        if brace + 1 < k {
            push(&mut new, &body[brace + 1..k]);
        }
        push(&mut new, &cs("}\n"));
        push(&mut new, &indent);
        push(&mut new, &cs("}"));
        let mut nb = body[..ms].to_vec();
        nb.extend(new);
        nb.extend_from_slice(&body[(k + 1).min(body.len())..]);
        body = nb;
        pos = ms + 4;
    }
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening = match (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return vec![],
    };
    let body = &source[opening..span.1];
    let mut floats = floats_of(body);
    let sig = re(&format!(r"\b(?:f32|float)\s+({I})\s*[,)]"), 0);
    let head = &source[span.0..opening];
    for m in sig.find_all(head) {
        floats.push(group(head, &m, 1));
    }
    let cs_ = casts(body, &floats);
    if cs_.is_empty() {
        return vec![];
    }
    let wrap = |t: Text| -> Text {
        let mut o = source[..opening].to_vec();
        o.extend(t);
        o.extend_from_slice(&source[span.1..]);
        o
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let dropped = drop_casts(body, &cs_);
    if cs_.len() > 1 {
        out.push((cs(FAMILY), wrap(dropped.clone())));
    }
    let nested = nest_ranges(&dropped);
    if nested != dropped {
        out.insert(0, (cs(COMBINED), wrap(nested)));
    }
    for c in cs_.iter().take(6) {
        out.push((cs(FAMILY), wrap(drop_casts(body, std::slice::from_ref(c)))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_truncation_cast_drop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
