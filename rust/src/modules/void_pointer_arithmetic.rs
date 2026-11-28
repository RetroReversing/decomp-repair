//! void_pointer_arithmetic.py: m2c's `void *` names that take arithmetic declared `u8 *`.
//! `c_scan.close` is an alias of `_close`, inlined here as `close`.
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::HashSet;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn join(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// c_scan._close: index of the bracket closing the one at `opening`, or -1.
fn close(t: &[char], opening: usize, left: char, right: char) -> isize {
    let mut depth = 0;
    for i in opening..t.len() {
        if t[i] == left {
            depth += 1;
        } else if t[i] == right {
            depth -= 1;
            if depth == 0 {
                return i as isize;
            }
        }
    }
    -1
}

/// Returns (start0, end0, start1, end1) of the head match.
fn head(source: &[char], name: &[char]) -> Option<Vec<Option<usize>>> {
    let re = rx(&[&cs(r"^[^\n;]*\b"), &escape(name), &cs(r"[ \t]*\(([^)]*)\)[ \t]*\{[ \t]*$")], MULTILINE);
    re.search(source, 0)
}

fn arithmetic(body: &[char], name: &[char]) -> bool {
    let n = escape(name);
    let a = rx(&[&cs(r"(?<![\w.])"), &n, &cs(r"[ \t]*(?:\+\+|--|[+\-]=?|\[)")], 0);
    if a.search(body, 0).is_some() {
        return true;
    }
    let b = rx(&[&cs(r"(?<=[\w)\]])[ \t]*[+\-][ \t]*"), &n, &cs(r"\b(?![\w.(])")], 0);
    if b.search(body, 0).is_some() {
        return true;
    }
    let c = rx(&[&cs(r"(?:^|[=(,;{}!&|?:<>+\-*/])[ \t]*\*[ \t]*"), &n, &cs(r"\b(?![\w.(])")], MULTILINE);
    c.search(body, 0).is_some()
}

fn decl() -> crate::pyre::Regex {
    rx(&[&cs(r"^([ \t]+)void \*(\w+)((?:[ \t]*=[^;\n]*)?;[ \t]*)$")], MULTILINE)
}

pub fn rewrite(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let h = head(source, name)?;
    let (hs1, he1, he0) = (h[2].unwrap(), h[3].unwrap(), h[1].unwrap());
    let body = &source[he0..];
    let params = &source[hs1..he1];
    let pre = rx(&[&cs(r"(?<![\w*])void \*(\w+)")], 0);
    let mut declared: Vec<Vec<char>> = pre.find_all(params).iter().map(|m| grp(params, m, 1).unwrap().to_vec()).collect();
    let d = decl();
    declared.extend(d.find_all(body).iter().map(|m| grp(body, m, 2).unwrap().to_vec()));
    let mut chosen: HashSet<Vec<char>> = HashSet::new();
    for n in &declared {
        if arithmetic(body, n) {
            chosen.insert(n.clone());
        }
    }
    if chosen.is_empty() {
        return None;
    }
    let sub = |text: &[char], re: &crate::pyre::Regex, f: &dyn Fn(&[char], &[Option<usize>]) -> Vec<char>| -> Vec<char> {
        let mut out = vec![];
        let mut at = 0;
        for m in re.find_all(text) {
            out.extend_from_slice(&text[at..m[0].unwrap()]);
            out.extend(f(text, &m));
            at = m[1].unwrap();
        }
        out.extend_from_slice(&text[at..]);
        out
    };
    let new_params = sub(params, &pre, &|t, m| {
        let n = grp(t, m, 1).unwrap();
        join(&[&cs(if chosen.contains(n) { "u8 *" } else { "void *" }), n])
    });
    let new_body = sub(body, &d, &|t, m| {
        let n = grp(t, m, 2).unwrap();
        join(&[grp(t, m, 1).unwrap(), &cs(if chosen.contains(n) { "u8" } else { "void" }), &cs(" *"), n, grp(t, m, 3).unwrap()])
    });
    let out = join(&[&source[..hs1], &new_params, &source[he1..he0], &new_body]);
    if out != source { Some(out) } else { None }
}

pub fn externs(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let h = head(source, name)?;
    let (hs0, he0) = (h[0].unwrap(), h[1].unwrap());
    let body = &source[he0..];
    let ext = rx(&[&cs(r"^extern void \*(\w+);")], MULTILINE);
    let prefix = &source[..hs0];
    let mut chosen: HashSet<Vec<char>> = HashSet::new();
    for m in ext.find_all(prefix) {
        let n = grp(prefix, &m, 1).unwrap();
        if arithmetic(body, n) {
            chosen.insert(n.to_vec());
        }
    }
    if chosen.is_empty() {
        return None;
    }
    let mut out = vec![];
    let mut at = 0;
    for m in ext.find_all(source) {
        out.extend_from_slice(&source[at..m[0].unwrap()]);
        let n = grp(source, &m, 1).unwrap();
        if chosen.contains(n) {
            out.extend(join(&[&cs("extern u8 *"), n, &cs(";")]));
        } else {
            out.extend_from_slice(&source[m[0].unwrap()..m[1].unwrap()]);
        }
        at = m[1].unwrap();
    }
    out.extend_from_slice(&source[at..]);
    if out != source { Some(out) } else { None }
}

pub fn stores(source: &[char]) -> Option<Vec<char>> {
    let re = rx(&[&cs(r"\(\(void \(\*\)\(\)\) \*\((\w+(?: \*)?)\)\)\(")], 0);
    let mut out: Vec<char> = vec![];
    let mut any = false;
    let mut at = 0usize;
    for m in re.find_all(source) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        if s < at {
            continue;
        }
        let end = close(source, e - 1, '(', ')');
        if end < 0 {
            return None;
        }
        any = true;
        let end = end as usize;
        out.extend_from_slice(&source[at..s]);
        out.extend(join(&[&cs("*("), grp(source, &m, 1).unwrap(), &cs("("), &source[e..end + 1]]));
        at = end + 1;
    }
    if !any {
        return None;
    }
    out.extend_from_slice(&source[at..]);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_pointer_arithmetic.rewrite" => Some(opt(rewrite(&text(a[0]), &text(a[1])), |v| s(&v))),
        "void_pointer_arithmetic.externs" => Some(opt(externs(&text(a[0]), &text(a[1])), |v| s(&v))),
        "void_pointer_arithmetic.stores" => Some(opt(stores(&text(a[0])), |v| s(&v))),
        _ => None,
    }
}
