//! dead_counter_cast_copy.py: a parameter's cast, and the local that already holds it, written as one copy kept in a
//! dead loop counter. `_statement_bounds` is not needed by `variants` (it is unused there), so it is not ported.
use super::csource::{blank, find, strip, sub};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "dead_counter_cast_copy";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(s: &str) -> Regex {
    rx(&[&cs(s)], 0)
}

fn has(re: &Regex, t: &[char]) -> bool {
    re.search(t, 0).is_some()
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn texts(re: &Regex, t: &[char]) -> Vec<Text> {
    re.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn unique(v: Vec<Text>) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// Replace every non-overlapping occurrence of `pat` in `t` (`re.sub(re.escape(pat), repl, t)`).
fn replace_all(t: &[char], pat: &[char], repl: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !pat.is_empty() && t[i..].starts_with(pat) {
            out.extend_from_slice(repl);
            i += pat.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let (start, end) = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    if has(&re(r"\b(?:volatile|asm|__asm__)\b"), &clean[start..end]) {
        return vec![];
    }
    let opening = match (start..end).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return vec![],
    };
    let ident = re(IDENT);
    let params: Vec<Text> = texts(&re(&format!(r"\b{IDENT}(?=\s*[,)])")), &clean[start..opening]);
    let body = &clean[opening..end];
    let int_names = r"(?:s16|u16|s32|u32|int|short)";
    let mut counters: Vec<Text> = vec![];
    for m in re(&format!(r"\b{int_names}\s+({IDENT})\s*;")).find_all(body) {
        counters.push(body[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    for m in re(&format!(r"\b{int_names}\s+([^;()]+);")).find_all(body) {
        counters.extend(texts(&ident, &body[m[2].unwrap()..m[3].unwrap()]));
    }
    let cast_re = re(&format!(
        r"\(\s*\(\s*(?:u8|s8|u16|s16)\s*\)\s*{IDENT}\s*\)|\(\s*(?:u8|s8|u16|s16)\s*\)\s*{IDENT}"
    ));
    let inner_re = re(r"\(\s*(\(\s*\w+\s*\)\s*\w+)\s*\)");
    let mut result: Vec<Text> = vec![];
    let counters_unique = unique(counters.clone());
    for statement in re(r"[^;{}]+;").find_all(body) {
        let (begin, stop) = (opening + statement[0].unwrap(), opening + statement[1].unwrap());
        let text = &clean[begin..stop];
        for cast in unique(texts(&cast_re, text)) {
            let cast_strip = strip(&cast);
            let value: Text = match inner_re.match_at(cast_strip, 0) {
                Some(c) if c[1] == Some(cast_strip.len()) => cast_strip[c[2].unwrap()..c[3].unwrap()].to_vec(),
                _ => cast_strip.to_vec(),
            };
            let param = match texts(&ident, &value).pop() {
                Some(p) => p,
                None => continue,
            };
            if !params.contains(&param) && !counters.contains(&param) {
                continue;
            }
            let mut assign = cs(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*"));
            assign.extend(escape(&value));
            assign.extend(cs(r"\s*;"));
            let held = match rx(&[&assign], 0).find_all(&clean[opening..begin]).pop() {
                Some(h) => h,
                None => continue,
            };
            let held_name = clean[opening + held[2].unwrap()..opening + held[3].unwrap()].to_vec();
            if params.contains(&held_name) {
                continue;
            }
            let between = &clean[opening + held[1].unwrap()..begin];
            let hn: String = held_name.iter().collect();
            let pn: String = param.iter().collect();
            let mut probe = between.to_vec();
            probe.extend(replace_all(text, &cs(&format!("{hn} ")), &cs(" ")));
            if has(&re(&format!(r"(?<![\w.>])(?:{hn}|{pn})\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\+\+|--")), &probe) {
                continue;
            }
            let mut depth = 0i64;
            let mut enclosing = true;
            for &c in between {
                depth += (c == '{') as i64;
                depth -= (c == '}') as i64;
                if depth < 0 {
                    enclosing = false;
                    break;
                }
            }
            if !enclosing || !has(&re(&format!(r"(?<![\w.>]){hn}\b")), text) {
                continue;
            }
            for counter in &counters_unique {
                let cn: String = counter.iter().collect();
                let mention = re(&format!(r"(?<![\w.>]){cn}\b"));
                if *counter == held_name || has(&mention, &clean[stop..end]) {
                    continue;
                }
                if !has(&mention, &clean[opening..begin]) {
                    continue;
                }
                if has(&mention, text) {
                    continue;
                }
                let original = &source[begin..stop];
                let mut inner = replace_all(original, &cast, counter);
                inner = sub(&re(&format!(r"(?<![\w.>]){hn}\b")), &inner, counter);
                let mut replaced = counter.clone();
                replaced.extend(cs(" = "));
                replaced.extend(value.iter());
                replaced.extend(cs("; "));
                replaced.extend_from_slice(lstrip(&inner));
                let lead = original.len() - lstrip(original).len();
                let mut child = source[..begin].to_vec();
                child.extend_from_slice(&original[..lead]);
                child.extend(replaced);
                child.extend_from_slice(&source[stop..]);
                if child != source && !result.contains(&child) {
                    result.push(child);
                }
            }
        }
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_counter_cast_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
