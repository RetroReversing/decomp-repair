//! settile_clamp_locals.py: gDPSetTile words with the clamp fields as zero-valued locals.
use super::c_scan;
use super::csource::{blank, find, strip};
use super::wave3_m_util::{finditer, grp, join, lstrip};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

const FAMILY: &str = "settile_clamp_locals";
type Text = Vec<char>;

macro_rules! cached {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| rx(&[&cs($pat)], 0))
        }
    };
}
cached!(settile, r"0[xX][fF]5[0-9A-Fa-f]{6}\b");
cached!(call, r"\b([A-Za-z_]\w*)\s*\(");
cached!(w0, r"(?:->|\.)\s*w0\s*=\s*([^;]*);");
cached!(w1, r"\s*[^;{}]*?(?:->|\.)\s*w1\s*=\s*([^;]*);");
cached!(maskt, r"<<\s*14\s*\)$");
cached!(masks, r"<<\s*4\s*\)$");
cached!(declaration, r"[ \t]*(?!(?:return|goto|break|continue|else|case|default|sizeof|do|if|for|while|switch)\b)(?:(?:unsigned|signed|const|volatile|register|static|struct|union|enum)\s+)*[A-Za-z_]\w*[ \t]+\**[ \t]*[A-Za-z_]\w*(?:\[[^\]\n]*\])*[ \t]*(?:[=,][^;\n]*)?;[ \t]*\Z");
cached!(names, r"\b(?:cmt|cms)\b");
cached!(wide_shift, r"<<\s*(?:18|8)\s*\)");
cached!(indent_re, r"[ \t]*");

fn close(t: &[char], i: usize, l: char, r: char) -> isize { c_scan::close(t, i as isize, &[l], &[r]).unwrap() }

/// `_split(expr, sep)`: spans of the top-level operands, or None.
fn split(expr: &[char], sep: char) -> Option<Vec<(usize, usize)>> {
    let (mut spans, mut at, mut i) = (vec![], 0, 0);
    while i < expr.len() {
        let c = expr[i];
        if c == '(' || c == '[' {
            let cl = close(expr, i, c, if c == '(' { ')' } else { ']' });
            if cl < 0 { return None; }
            i = cl as usize + 1;
            continue;
        }
        if c == sep && (sep != '|' || (expr.get(i + 1) != Some(&'|') && (i == 0 || expr[i - 1] != '|'))) {
            spans.push((at, i));
            at = i + 1;
        }
        i += 1;
    }
    spans.push((at, expr.len()));
    Some(spans)
}

fn insertions(expr: &[char], base: usize) -> Vec<(usize, &'static str)> {
    let Some(spans) = split(expr, '|') else { return vec![] };
    let mut found = vec![];
    for (a, b) in spans {
        let part = &expr[a..b];
        let text = strip(part);
        if text.is_empty() { return vec![]; }
        let lead = a + part.len() - lstrip(part).len();
        if maskt().search(text, 0).is_some() {
            found.push((base + lead, "cmt"));
        } else if masks().search(text, 0).is_some() {
            found.push((base + lead, "cms"));
        } else if text[0] == '(' && close(text, 0, '(', ')') == text.len() as isize - 1 {
            let inner = &text[1..text.len() - 1];
            if split(inner, '|').is_some_and(|s| s.len() > 1) {
                found.extend(insertions(inner, base + lead + 1));
            }
        }
    }
    found
}

fn word_sites(body: &[char], base: usize) -> Vec<(usize, usize)> {
    let mut sites = vec![];
    for m in call().find_all(body) {
        let opening = m[1].unwrap() - 1;
        let cl = close(body, opening, '(', ')');
        if cl < 0 { continue; }
        let Some(args) = split(&body[opening + 1..cl as usize], ',') else { continue };
        if args.len() < 2 { continue; }
        for k in 0..args.len() - 1 {
            let (a, b) = args[k];
            if settile().search(&body[opening + 1 + a..opening + 1 + b], 0).is_some() {
                let (c, d) = args[k + 1];
                sites.push((base + opening + 1 + c, base + opening + 1 + d));
                break;
            }
        }
    }
    for m in w0().find_all(body) {
        if settile().search(grp(body, &m, 1).unwrap(), 0).is_none() { continue; }
        if let Some(n) = w1().match_at(body, m[1].unwrap()) {
            sites.push((base + n[2].unwrap(), base + n[3].unwrap()));
        }
    }
    sites
}

fn first_statement(clean: &[char], opening: usize, end: usize) -> usize {
    let mut at = clean[opening..].iter().position(|&c| c == '\n').map_or(0, |p| opening + p + 1);
    while 0 < at && at < end {
        let le = (at..clean.len()).find(|&i| clean[i] == '\n');
        let line_end = match le { Some(l) if l <= end => l, _ => end };
        let line = &clean[at..line_end];
        if strip(line).is_empty() || declaration().match_at(line, 0).is_some() { at = line_end + 1; } else { break; }
    }
    at
}

/// `rewrites(source, name)`.
pub fn rewrites(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let cl = close(&clean, opening, '{', '}');
    if cl < 0 { return vec![]; }
    let cl = cl as usize;
    let body = &clean[opening..cl];
    if names().search(&clean[start..cl], 0).is_some() { return vec![]; }
    let mut edits: Vec<(usize, &str)> = vec![];
    for (a, b) in word_sites(body, opening) {
        let word = &clean[a..b];
        if wide_shift().search(word, 0).is_some() { continue; }
        let found = insertions(word, a);
        let cmt = found.iter().filter(|f| f.1 == "cmt").count();
        let cms = found.iter().filter(|f| f.1 == "cms").count();
        if cmt != 1 || cms != 1 { continue; }
        edits.extend(found);
    }
    if edits.is_empty() { return vec![]; }
    let mut text = source.to_vec();
    edits.sort();
    for &(at, kind) in edits.iter().rev() {
        let term = cs(if kind == "cmt" { "((cmt & 3) << 18) | " } else { "((cms & 3) << 8) | " });
        text = join(&[&text[..at.min(text.len())], &term, &text[at.min(text.len())..]]);
    }
    let first = first_statement(&blank(&text), opening, cl);
    if first <= opening { return vec![]; }
    let rest = &text[first.min(text.len())..];
    let m = indent_re().match_at(rest, 0).unwrap();
    let ind: Text = if m[1].unwrap() > 0 { rest[..m[1].unwrap()].to_vec() } else { cs("    ") };
    let mut out = vec![];
    for init in ["cmt = cms = 0;", "cms = cmt = 0;"] {
        let i: String = ind.iter().collect();
        out.push(join(&[&text[..first], &cs(&format!("{i}s32 cms;\n{i}s32 cmt;\n\n{i}{init}\n")), &text[first..]]));
    }
    let _ = (finditer, py_isspace);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "settile_clamp_locals.variants" => {
            let r = rewrites(&text(a[0]), &text(a[1]));
            Some(list(&r, |t| tuple(&[s(&cs(FAMILY)), s(t)])))
        }
        _ => None,
    }
}
