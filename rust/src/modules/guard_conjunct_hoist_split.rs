//! guard_conjunct_hoist_split.py: split an `else`-free `if (a && b && c) { p = safe; ... }` into
//! `if (a && b) { p = safe; if (c) { ... } }` (last `&&` cut first) for unescaped locals not named in the
//! split-off tail or after the block. `variants(source, name)` is infallible.
use super::cs;
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, re, re_m, rstrip, slice};
use super::wave10_p_util::gn;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "guard_conjunct_hoist_split";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn assignment_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let safe = format!(r"(?:&\s*{IDENT}|{IDENT}|-?{NUMBER}|-?[0-9]+\.[0-9]*[fF]?)");
        re(&format!(
            r"\s*(?P<name>{IDENT})\s*=(?!=)\s*(?:\(\s*{IDENT}(?:\s+{IDENT})?[\s*]*\)\s*)?{safe}\s*;"
        ))
    })
}
fn cut_tok_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[()\[\]]|&&|\|\||\?"))
}
fn if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}
fn brace_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}
fn else_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*else\b"))
}

fn cuts(condition: &[char]) -> Vec<usize> {
    let mut depth: i64 = 0;
    let mut found = vec![];
    for hit in cut_tok_re().find_all(condition) {
        let s = hit[0].unwrap();
        let e = hit[1].unwrap();
        let tok = st(&condition[s..e]);
        match tok.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "||" | "?" if depth == 0 => return vec![],
            "&&" if depth == 0 => found.push(s),
            _ => {}
        }
    }
    found
}

fn is_local(body: &[char], name: &[char]) -> bool {
    let esc_n = esc(name);
    let declared = re_m(&format!(
        r"^\s*(?:(?:struct|union|unsigned|signed|register|const)\s+)*{IDENT}[\s*]+(?:{IDENT}\s*,[\s*]*)*{esc_n}\s*(?:[;,=])"
    ))
    .search(body, 0)
    .is_some();
    declared
        && re(&format!(r"(?<![&\w\])])\s*&\s*{esc_n}\b"))
            .search(body, 0)
            .is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let a_re = assignment_re();
    let mut result = vec![];
    for hit in if_re().find_all(slice(clean, part.opening, part.end)) {
        let start = part.opening + hit[0].unwrap();
        let cond_open = part.opening + hit[1].unwrap() - 1;
        let Some(cond_close) = close_paren(clean, cond_open) else { continue };
        if cond_close == 0 {
            continue;
        }
        let Some(brace) = brace_re().match_at(slice(clean, cond_close, part.end), 0) else { continue };
        let block_open = cond_close + brace[1].unwrap() - 1;
        let Some(block_close) = close(clean, block_open, '{', '}') else { continue };
        if block_close == 0 || else_re().match_at(slice(clean, block_close, part.end), 0).is_some() {
            continue;
        }
        let condition = slice(clean, cond_open + 1, cond_close - 1);
        let cut_list = cuts(condition);
        if cut_list.is_empty() {
            continue;
        }
        let mut moved: Vec<(Text, Text)> = vec![];
        let mut at = block_open + 1;
        let limit_end = block_close - 1;
        let body_after = slice(clean, block_close, part.end);
        while at <= limit_end {
            let Some(stmt) = a_re.match_at(&clean[..limit_end], at) else { break };
            let lname = gn(clean, &stmt, a_re, "name");
            if !is_local(part.body(), &lname)
                || re(&format!(r"\b{}\b", esc(&lname))).search(body_after, 0).is_some()
            {
                break;
            }
            let stmt_end = stmt[1].unwrap();
            moved.push((lname, strip(slice(source, at, stmt_end)).to_vec()));
            at = stmt_end;
        }
        if moved.is_empty() || strip(slice(clean, at, limit_end)).is_empty() {
            continue;
        }
        let line = (rfind_char(source, '\n', start) + 1) as usize;
        let indent: Text = source[line..]
            .iter()
            .take_while(|&&c| c == ' ' || c == '\t')
            .copied()
            .collect();
        let raw = slice(source, cond_open + 1, cond_close - 1);
        let mut rest_slice = slice(source, at, limit_end);
        while rest_slice.first() == Some(&'\n') {
            rest_slice = &rest_slice[1..];
        }
        while rest_slice.last() == Some(&'\n') {
            rest_slice = &rest_slice[..rest_slice.len() - 1];
        }
        let rest = rstrip(rest_slice);

        for &cut in cut_list.iter().rev() {
            let first = strip(&raw[..cut]);
            let second = strip(&raw[cut + 2..]);
            if moved
                .iter()
                .any(|(local, _)| re(&format!(r"\b{}\b", esc(local))).search(&condition[cut..], 0).is_some())
            {
                continue;
            }
            let mut text = Vec::with_capacity(source.len() + 64);
            text.extend_from_slice(&source[..start]);
            text.extend_from_slice(&cs("if ("));
            text.extend_from_slice(first);
            text.extend_from_slice(&cs(") {\n"));
            for (_, stmt_txt) in &moved {
                text.extend_from_slice(&indent);
                text.extend_from_slice(&cs("    "));
                text.extend_from_slice(stmt_txt);
                text.push('\n');
            }
            text.extend_from_slice(&indent);
            text.extend_from_slice(&cs("    if ("));
            text.extend_from_slice(second);
            text.extend_from_slice(&cs(") {\n"));
            for row in rest.split(|&c| c == '\n') {
                if !strip(row).is_empty() {
                    text.extend_from_slice(&cs("    "));
                    text.extend_from_slice(row);
                }
                text.push('\n');
            }
            text.extend_from_slice(&indent);
            text.extend_from_slice(&cs("    }\n"));
            text.extend_from_slice(&indent);
            text.push('}');
            text.extend_from_slice(&source[block_close..]);
            result.push((FAMILY.to_string(), text));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_conjunct_hoist_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
