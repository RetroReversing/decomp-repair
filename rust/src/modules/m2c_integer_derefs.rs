//! m2c_integer_derefs.py: dereferences of integers in an m2c draft, given the pointer type they were read through.
//! `None` (keep the Python): any non-ASCII character in the source (Python's `isalpha`/`isalnum`/`isdigit` are Unicode
//! aware, this port reads ASCII), or a function span with no `{` (Python raises `ValueError`).
use super::{cs, rx};
use crate::modules::csource::{blank, find, strip};
use crate::modules::m2cfix::{closing, definition, split_top_level};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const SCALARS: [&str; 24] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "float", "double", "unsigned", "signed",
    "M2C_UNK", "M2C_UNK8", "M2C_UNK16", "M2C_UNK32", "", "", "",
];
const KEYWORDS: [&str; 8] = ["return", "goto", "else", "break", "continue", "case", "default", "do"];

fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    Some(&t[c[2 * n]?..c[2 * n + 1]?])
}
fn is_scalar(t: &str) -> bool {
    !t.is_empty() && SCALARS.contains(&t)
}
fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}
fn rstrip_ws(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}
fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    crate::modules::csource::rfind_char(t, ch, end)
}

/// (identifiers that are pointers or arrays, the scalar type of each other identifier).
pub type Declared = (BTreeSet<Text>, Vec<(Text, Text)>);

/// `declared(source, name)`.
pub fn declared(source: &[char], name: &[char]) -> Declared {
    let mut pointers: BTreeSet<Text> = BTreeSet::new();
    let mut scalars: Vec<(Text, Text)> = vec![];
    let mut note = |kind: &[char], stars: &[char], ident: &[char], array: Option<&[char]>| {
        let k = st(kind);
        if KEYWORDS.contains(&k.as_str()) {
            return;
        }
        let array_set = array.map_or(false, |a| !a.is_empty());
        if k == "void" && stars == ['*'] && !array_set {
            return;
        }
        if !stars.is_empty() || array_set {
            pointers.insert(ident.to_vec());
        } else {
            let last = kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap_or(&[]).to_vec();
            let ls = st(&last);
            let ty = match ls.as_str() {
                "M2C_UNK" | "M2C_UNK32" => cs("s32"),
                "M2C_UNK8" => cs("s8"),
                "M2C_UNK16" => cs("s16"),
                _ => kind.to_vec(),
            };
            match scalars.iter_mut().find(|(n, _)| n == ident) {
                Some(p) => p.1 = ty,
                None => scalars.push((ident.to_vec(), ty)),
            }
        }
    };
    let decl = re(
        r"^[ \t]*(?:extern[ \t]+)?((?:struct[ \t]+)?[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*?)[ \t]*(\**)[ \t]*([A-Za-z_]\w*)(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;[ \t]*$",
        MULTILINE,
    );
    let clean = blank(source);
    for m in decl.find_all(&clean) {
        note(g(&clean, &m, 1).unwrap(), g(&clean, &m, 2).unwrap(), g(&clean, &m, 3).unwrap(), g(&clean, &m, 4));
    }
    if let Some(sig) = definition(source, name) {
        let params = g(source, &sig, 2).unwrap();
        let one = re(r"^\s*((?:struct\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*?)\s*(\**)\s*([A-Za-z_]\w*)(\[[^\]]*\])?\s*\Z", 0);
        for p in split_top_level(params) {
            if let Some(f) = one.search(&p, 0) {
                note(g(&p, &f, 1).unwrap(), g(&p, &f, 2).unwrap(), g(&p, &f, 3).unwrap(), g(&p, &f, 4));
            }
        }
    }
    (pointers, scalars)
}

fn split_arguments(text: &[char]) -> Vec<Text> {
    split_top_level(text).iter().map(|p| strip(p).to_vec()).collect()
}

/// `_is_pointer(expr, pointers)`.
pub fn is_pointer(expr: &[char], pointers: &BTreeSet<Text>) -> bool {
    let cast = re(r"^\s*[A-Za-z_][\w\s]*\*+\s*\Z", 0);
    let wordish = re(r"^\w+\Z", 0);
    let voidpp = re(r"^void\s*\*\s*\*\Z", 0);
    let (mut i, mut previous, mut unary) = (0usize, cs(""), true);
    while i < expr.len() {
        let ch = expr[i];
        if py_isspace(ch) {
            i += 1;
        } else if ch == '(' {
            let end = closing(expr, i + 1);
            let inner = sl(expr, i + 1, end.saturating_sub(1));
            if cast.search(inner, 0).is_some() {
                return true;
            }
            if wordish.search(&previous, 0).is_some() && previous != cs("return") {
                if previous == cs("M2C_FIELD") {
                    let kind = split_arguments(inner);
                    if kind.len() > 1 && kind[1].iter().filter(|&&c| c == '*').count() >= 2 && voidpp.search(&kind[1], 0).is_none() {
                        return true;
                    }
                }
            } else if previous == ['*'] && unary {
            } else if is_pointer(inner, pointers) {
                return true;
            }
            i = end;
            previous = vec![')'];
            unary = false;
        } else if ch.is_ascii_alphabetic() || ch == '_' {
            let mut end = i;
            while end < expr.len() && (alnum(expr[end]) || expr[end] == '_') {
                end += 1;
            }
            let word = expr[i..end].to_vec();
            if pointers.contains(&word) {
                return true;
            }
            i = end;
            previous = word;
            unary = false;
        } else if ch.is_ascii_digit() {
            let mut end = i;
            while end < expr.len() && (alnum(expr[end]) || expr[end] == '.' || expr[end] == '_') {
                end += 1;
            }
            i = end;
            previous = vec!['0'];
            unary = false;
        } else {
            if ch == '&' && unary {
                return true;
            }
            i += 1;
            previous = vec![ch];
            unary = true;
        }
    }
    false
}

/// `_unary(text, at)`.
pub fn unary(text: &[char], at: usize) -> bool {
    let before = rstrip_ws(&text[..at]);
    if before.is_empty() {
        return true;
    }
    if *before.last().unwrap() == '}' {
        return re(r"^\*\s*[A-Za-z_]\w*\s*=(?!=)", 0).search(&text[at..], 0).is_some();
    }
    let last = *before.last().unwrap();
    if "(,=+-*/%<>!?:|&^~{;[".contains(last) {
        let mut e = before.len();
        while e > 0 && matches!(before[e - 1], '*' | ' ' | '\t') {
            e -= 1;
        }
        let chain = &before[..e];
        let ret = re(r"\breturn$", 0).search(chain, 0).is_some();
        return !(!chain.is_empty() && (alnum(*chain.last().unwrap()) || *chain.last().unwrap() == '_') && !ret && last == '*');
    }
    re(r"\breturn$", 0).search(before, 0).is_some()
        || re(r"\(\s*(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64)\s*\)$", 0).search(before, 0).is_some()
}

/// `_width(text, at, end, scalars)`: the type of the access.
pub fn width(text: &[char], at: usize, end: usize, scalars: &[(Text, Text)]) -> Text {
    let start = (rfind_before(text, ';', at).max(rfind_before(text, '{', at)).max(rfind_before(text, '}', at)) + 1) as usize;
    let stop = (end..text.len()).find(|&i| text[i] == ';');
    let statement = sl(text, start, stop.unwrap_or(text.len()));
    let local = at - start;
    let before = sl(statement, 0, local);
    if let Some(c) = re(r"\(\s*(s8|u8|s16|u16|s32|u32|f32|f64)\s*\)\s*$", 0).search(before, 0) {
        return g(before, &c, 1).unwrap().to_vec();
    }
    let get = |w: &[char]| scalars.iter().find(|(n, _)| n == w).map(|(_, t)| t.clone());
    if let Some(l) = re(r"^\s*(\w+)\s*=\s*$", 0).search(before, 0) {
        if let Some(t) = get(g(before, &l, 1).unwrap()) {
            if is_scalar(&st(&t)) {
                return t;
            }
        }
    }
    let store = strip(before).is_empty();
    if store {
        if let Some(stop) = stop {
            let tail = sl(text, end, stop);
            if let Some(v) = re(r"^\s*=\s*(\w+(?:\.\d+)?f?)\s*$", 0).search(tail, 0) {
                let word = g(tail, &v, 1).unwrap();
                if let Some(t) = get(word) {
                    if is_scalar(&st(&t)) {
                        return t;
                    }
                }
                if re(r"^\d+\.\d*f?\Z", 0).search(word, 0).is_some() {
                    return cs("f32");
                }
            }
        }
    }
    cs("s32")
}

/// `typed_dereferences(source, name)`.
pub fn typed_dereferences(source: &[char], name: &[char]) -> Option<Text> {
    if source.iter().any(|c| !c.is_ascii()) || name.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let Some(span) = find(source, name) else { return Some(source.to_vec()) };
    let (pointers, scalars) = declared(source, name);
    let opening = sl(&blank(source), span.0, span.1).iter().position(|&c| c == '{')? + span.0;
    let mut text = source.to_vec();
    let declares = re(
        r"^\s*(?:(?:unsigned|signed|struct|const|volatile|static|extern)\s+)*(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|void|char|short|int|float|double)\b",
        0,
    );
    let tail = re(r"^[\s*]*[),]", 0);
    let paren = re(r"^\s*\)\s*[\[(]", 0);
    let clean0 = blank(&text);
    let stars: Vec<usize> = (opening..span.1.min(clean0.len())).filter(|&i| clean0[i] == '*').map(|i| i - opening).collect();
    for relative in stars.into_iter().rev() {
        let at = opening + relative;
        let clean = blank(&text);
        if clean[at] != '*' || !unary(&clean, at) || tail.search(&clean[at + 1..], 0).is_some() {
            continue;
        }
        let start = (rfind_before(&clean, ';', at).max(rfind_before(&clean, '{', at)).max(rfind_before(&clean, '}', at)) + 1) as usize;
        if declares.search(&clean[start..at], 0).is_some() && !clean[start..at].contains(&'=') {
            continue;
        }
        let mut k = at + 1;
        while k < clean.len() && (clean[k] == ' ' || clean[k] == '\t') {
            k += 1;
        }
        if k >= clean.len() {
            continue;
        }
        let end;
        if clean[k] == '(' {
            end = closing(&clean, k + 1);
        } else if clean[k] == '*' {
            end = k;
        } else if clean[k].is_ascii_alphabetic() || clean[k] == '_' {
            let mut e = k;
            while e < clean.len() && (alnum(clean[e]) || clean[e] == '_') {
                e += 1;
            }
            let next = clean.get(e).copied();
            if matches!(next, Some('[') | Some('.') | Some('('))
                || (next == Some('-') && clean.get(e + 1) == Some(&'>'))
                || pointers.contains(&clean[k..e].to_vec())
                || paren.search(&clean[e..], 0).is_some()
            {
                continue;
            }
            end = e;
        } else {
            continue;
        }
        if clean[k] != '*' && is_pointer(sl(&clean, k, end), &pointers) {
            continue;
        }
        let kind = width(&clean, at, end, &scalars);
        text = join(&[&text[..at + 1], &cs("("), &kind, &cs(" *)"), &text[at + 1..]]);
    }
    Some(text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_integer_derefs.typed_dereferences" => Some(s(&typed_dereferences(&text(a[0]), &text(a[1]))?)),
        "m2c_integer_derefs.declared" => {
            let (src, nm) = (text(a[0]), text(a[1]));
            if src.iter().any(|c| !c.is_ascii()) || nm.iter().any(|c| !c.is_ascii()) {
                return None;
            }
            let (p, sc) = declared(&src, &nm);
            let ps: Vec<Text> = p.into_iter().collect();
            Some(tuple(&[list(&ps, |x| s(x)), list(&sc, |(k, v)| format!("[{},{}]", s(k), s(v)))]))
        }
        "m2c_integer_derefs.is_pointer" => {
            let (e, nm) = (text(a[0]), text(a[1]));
            if e.iter().any(|c| !c.is_ascii()) {
                return None;
            }
            let ptrs: BTreeSet<Text> = items(a[1]).iter().map(|x| text(x)).collect();
            let _ = nm;
            Some(b(is_pointer(&e, &ptrs)))
        }
        _ => None,
    }
}

