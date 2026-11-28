//! loop_top_test_scope.py: a loop whose first statement is its exit test gets a local of its own declared in the body, so
//! gcc 2.7.2 keeps the test at the top. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, rstrip, slice, slice_from};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_top_test_scope";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const EXIT_FIRST: &str = r"\s*if\s*\([^;{}]*\)\s*(?:break\s*;|\{\s*break\s*;\s*\})";

/// `variants(source, name)`: one local's declaration moved to the top of a loop body whose first statement is the exit test.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let decl = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<type>(?!return\b|goto\b|else\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>{IDENT})[ \t]*;[ \t]*\n"
    ));
    let barred = re(r"\b(?:volatile|register|static|extern|typedef|return)\b");
    let mut declarations: Vec<(Text, Vec<Option<usize>>)> = vec![];
    for hit in finditer(&decl, &clean, sp.0, sp.1) {
        if barred.search(grp(&clean, &hit, 2).unwrap(), 0).is_some() {
            continue;
        }
        let n = grp(&clean, &hit, 3).unwrap().to_vec();
        if !declarations.iter().any(|(k, _)| *k == n) {
            declarations.push((n, hit));
        }
    }
    let loop_re = re(r"\b(?:for\s*\(\s*;\s*;\s*\)|while\s*\([^;{}]*\)|do)\s*\{");
    let exit_first = re(EXIT_FIRST);
    let opens_decl = re(&format!(r"\s*(?:[A-Za-z_][\w \t]*?[ \t*]+){IDENT}[ \t]*;"));
    let mut out: Vec<Text> = vec![];
    for loop_ in finditer(&loop_re, &clean, sp.0, sp.1) {
        let opening = loop_[1].unwrap() - 1;
        let Some(closing) = close(&clean, opening, '{', '}') else { continue };
        if exit_first.match_at(&clean, opening + 1).is_none() {
            continue;
        }
        let body: Text = slice(&clean, opening + 1, closing - 1).to_vec();
        if opens_decl.match_at(&body, 0).is_some() && exit_first.match_at(&body, 0).is_none() {
            continue;
        }
        for (local, hit) in &declarations {
            let hs = hit[0].unwrap();
            let word = re(&format!(r"\b{}\b", escape(local).iter().collect::<String>()));
            if hs > opening || word.search(&body, 0).is_none() {
                continue;
            }
            let uses = word.find_all(slice(&clean, sp.0, sp.1)).len();
            let inside = word.find_all(&body).len();
            if uses != inside + 1 {
                continue;
            }
            let line = source.iter().skip(opening).position(|&c| c == '\n').map_or(0, |p| opening + p + 1);
            let tail = slice_from(source, line);
            let mut indent: Text = tail.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
            if indent.is_empty() {
                indent = grp(&clean, hit, 1).unwrap().to_vec();
                indent.extend_from_slice(&[' ', ' ']);
            }
            let ty = rstrip(grp(&clean, hit, 2).unwrap());
            let star = ty.last() == Some(&'*');
            let mut declared = indent;
            declared.extend_from_slice(ty);
            if !star {
                declared.push(' ');
            }
            declared.extend_from_slice(local);
            declared.extend(cs(";\n"));
            let (h0, h1) = span(hit, 0);
            if h1 <= line {
                let mut text: Text = source[..h0].to_vec();
                text.extend_from_slice(slice(source, h1, line));
                text.extend(declared);
                text.extend_from_slice(slice_from(source, line));
                out.push(text);
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_top_test_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
