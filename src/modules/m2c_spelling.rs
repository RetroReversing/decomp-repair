//! m2c_spelling.py: m2c's own spelling (`M2C_FIELD`, `M2C_UNK`, frame-slot `#define`s) written as the plain C the
//! families read. Character classification for the byte before `M2C_FIELD(` uses Rust's `is_alphanumeric` (Python's
//! `isalnum`): they agree on ASCII and on letters/digits; exotic numeric categories are the only difference.
use super::csource::sub;
use super::m2cfix::{closing, split_top_level};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "m2c_spelling";
const IDENT: &str = r"[A-Za-z_]\w*";

fn cat(parts: &[&[char]]) -> Vec<char> { parts.iter().flat_map(|p| p.iter().copied()).collect() }

fn bare(text: &[char], simple: &Regex) -> Vec<char> {
    // fullmatch backtracks over alternatives: the pattern is built with a trailing `\Z`, so `match_at` is a fullmatch
    if simple.match_at(text, 0).is_some() || (text.first() == Some(&'(') && closing(text, 1) == text.len()) {
        text.to_vec()
    } else {
        cat(&[&cs("("), text, &cs(")")])
    }
}

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

/// `body.rfind('M2C_FIELD(', 0, stop)`.
fn rfind_field(body: &[char], stop: usize) -> Option<usize> {
    let p = cs("M2C_FIELD(");
    let stop = stop.min(body.len());
    if stop < p.len() { return None; }
    (0..=stop - p.len()).rev().find(|&i| body[i..i + p.len()] == p[..])
}

fn expand_fields(body: &[char]) -> Vec<char> {
    let simple = rx(&[&cs(r"(?:(?&)?[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*|0x[0-9A-Fa-f]+|\d+|-?0x[0-9A-Fa-f]+|-?\d+)\Z")], 0);
    let number = rx(&[&cs(r"(?:0x[0-9A-Fa-f]+|\d+)\Z")], 0);
    let mut body = body.to_vec();
    let mut stop = body.len();
    while let Some(i) = rfind_field(&body, stop) {
        if i > 0 && (body[i - 1].is_alphanumeric() || body[i - 1] == '_') {
            stop = i;
            continue;
        }
        let start = i + "M2C_FIELD(".len();
        let end = closing(&body, start);
        let inner: Vec<char> = if end >= 1 && start <= end - 1 { body[start..end - 1].to_vec() } else { vec![] };
        let args: Vec<Vec<char>> = split_top_level(&inner).iter().map(|a| strip(a).to_vec()).collect();
        if end > body.len() || args.len() != 3 || args.iter().any(|a| a.is_empty()) {
            stop = i;
            continue;
        }
        let t = cat(&[&cs("(*("), &args[1], &cs(")((s8 *)"), &bare(&args[0], &simple), &cs(" + "), &bare(&args[2], &number), &cs("))")]);
        body = cat(&[&body[..i], &t, &body[end..]]);
        stop = i;
    }
    body
}

/// `frame_slots(source)`: function-local `#define NAME base.member` written out.
pub fn frame_slots(source: &[char]) -> Vec<char> {
    let slot = rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})[ \t]+({IDENT})\.({IDENT})[ \t]*\n"))], MULTILINE);
    let mut source = source.to_vec();
    let hits = slot.find_all(&source);
    for hit in hits.iter().rev() {
        let g = |n: usize| source[hit[2 * n].unwrap()..hit[2 * n + 1].unwrap()].to_vec();
        let (name, base, field) = (g(1), g(2), g(3));
        let before = source[..hit[0].unwrap()].to_vec();
        let after = source[hit[1].unwrap()..].to_vec();
        let inside = before.iter().filter(|c| **c == '{').count() > before.iter().filter(|c| **c == '}').count();
        let b = escape(&base);
        let declared = rx(&[&cs(r"}\s*"), &b, &cs(r"\s*;|\b(?:struct|union)\s+\w+\s+"), &b, &cs(r"\s*;")], 0).search(&before, 0).is_some();
        let both = cat(&[&before, &after]);
        let redefined = rx(&[&cs(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+"), &escape(&name), &cs(r"\b")], MULTILINE).search(&both, 0).is_some();
        if !inside || !declared || redefined { continue; }
        let use_re = rx(&[&cs(r"(?<![\w.>])"), &escape(&name), &cs(r"\b")], 0);
        let repl = cat(&[&base, &cs("."), &field]);
        let after = sub(&use_re, &after, &repl);
        source = cat(&[&before, &after]);
    }
    source
}

/// `plain(source)`.
pub fn plain(source: &[char]) -> Vec<char> {
    let source = frame_slots(source);
    let block = rx(&[&cs(r"#ifndef M2C_DEFINES\n.*?#endif\n?")], DOTALL);
    let Some(b) = block.search(&source, 0) else { return source };
    let (bs, be) = (b[0].unwrap(), b[1].unwrap());
    let (head, defines, mut tail) = (&source[..bs], &source[bs..be], source[be..].to_vec());
    let field = rx(&[&cs(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+\(\*\(type_ptr\)\(\(s8 \*\)\(expr\) \+ \(offset\)\)\)\s*$")], MULTILINE);
    if tail.windows(10).any(|w| w == &cs("M2C_FIELD(")[..]) && field.search(defines, 0).is_some() {
        tail = expand_fields(&tail);
    }
    for (m, ty) in [("M2C_UNK", "s32"), ("M2C_UNK8", "s8"), ("M2C_UNK16", "s16"), ("M2C_UNK32", "s32")] {
        let td = rx(&[&cs(&format!(r"^\s*typedef\s+{ty}\s+{m}\s*;"))], MULTILINE);
        if td.search(defines, 0).is_some() {
            tail = sub(&rx(&[&cs(&format!(r"\b{m}\b"))], 0), &tail, &cs(ty));
        }
    }
    cat(&[head, defines, &tail])
}

/// `variants(source, name)`: the plain spelling as one candidate when it differs.
pub fn variants(source: &[char]) -> Vec<(String, Vec<char>)> {
    let text = plain(source);
    if text != source { vec![(FAMILY.to_string(), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_spelling.frame_slots" => Some(s(&frame_slots(&text(a[0])))),
        "m2c_spelling.plain" => Some(s(&plain(&text(a[0])))),
        "m2c_spelling.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
