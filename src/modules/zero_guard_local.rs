//! zero_guard_local.py: every `if (0)` / `if (0 != 0)` / `if (FALSE)` in a function reads a new local `int debug = 0;`.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use std::collections::HashSet;

/// `rewrite(source, name)`: the new source, `None` when the function, its `{`, a test or a line end is missing.
pub fn rewrite(source: &[char], name: &[char]) -> Option<Text> {
    let (start, end) = find(source, name)?;
    let clean = blank(source);
    let opening = find_ch(&clean, '{', start, end);
    if opening < 0 { return None; }
    let opening = opening as usize;
    let test = re(r"\bif\s*\(\s*(?:0|0\s*!=\s*0|FALSE|false)\s*\)", 0);
    let tests = finditer(&test, &clean, opening, end);
    if tests.is_empty() { return None; }
    let words: HashSet<Text> = re(r"[A-Za-z_]\w*", 0).find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let (mut flag, mut n) = (cs("debug"), 2);
    while words.contains(&flag) {
        flag = cs(&format!("debug{n}"));
        n += 1;
    }
    let mut out = source.to_vec();
    for hit in tests.iter().rev() {
        out = cat(&[sl(&out, 0, hit[0].unwrap()), &cs("if ("), &flag, &cs(")"), from(&out, hit[1].unwrap())]);
    }
    let line_end = find_ch(&out, '\n', opening, usize::MAX);
    if line_end < 0 { return None; }
    let le = line_end as usize;
    let rest = from(&out, le + 1);
    let k = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let first = if k == 0 { cs("    ") } else { rest[..k].to_vec() };
    Some(cat(&[sl(&out, 0, le + 1), &first, &cs("int "), &flag, &cs(" = 0;\n"), from(&out, le + 1)]))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    match rewrite(source, name) {
        Some(t) => vec![(cs("zero_guard_local"), t)],
        None => vec![],
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_guard_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "zero_guard_local.rewrite" => Some(opt(rewrite(&text(a[0]), &text(a[1])), |v| s(&v))),
        _ => None,
    }
}
