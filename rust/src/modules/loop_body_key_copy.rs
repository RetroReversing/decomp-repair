//! loop_body_key_copy.py: a narrow loop-invariant local copied into a word local as the first statement of the loop body.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loop_invariant_key_copy::{loop_end, write_pattern};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_body_key_copy";
const LIMIT: usize = 8;
const NARROW_TYPE: &str = r"(?:[su](?:8|16)|char|short|(?:signed|unsigned)\s+(?:char|short))";
const KEYWORDS: [&str; 12] = ["break", "case", "continue", "default", "do", "else", "for", "goto", "if", "return", "switch", "while"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_after_declarations(clean, cursor, end)`.
fn after_declarations(clean: &[char], mut cursor: usize, end: usize) -> usize {
    let decl = re(&format!(
        r"\s*(?:(?:unsigned|signed|const|volatile)\s+)*(?!(?:{})\b){IDENT}\s+\**\s*{IDENT}\s*(?:\[[^\]]*\])*\s*(?:=[^;{{}}]*)?;",
        KEYWORDS.join("|")
    ));
    let clean = &clean[..end.min(clean.len())];
    loop {
        match decl.match_at(clean, cursor) {
            Some(m) => cursor = m[1].unwrap(),
            None => return cursor,
        }
    }
}

/// `_body(clean, loop_start, loop_end)`.
fn body_span(clean: &[char], loop_start: usize, loop_end: usize) -> Option<(usize, usize)> {
    let opening;
    if clean[loop_start..].starts_with(&['d', 'o']) {
        opening = (loop_start..clean.len()).find(|&i| clean[i] == '{')?;
    } else {
        let header = (loop_start..clean.len()).find(|&i| clean[i] == '(');
        let after = match header {
            Some(h) => close_paren(clean, h),
            None => None,
        }?;
        opening = re(r"\s*").match_at(clean, after).unwrap()[1].unwrap();
        if clean.get(opening) != Some(&'{') {
            return None;
        }
    }
    let stop = close(clean, opening, '{', '}')?;
    if stop != 0 && stop <= loop_end { Some((opening, stop)) } else { None }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() || re_m(r"^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let top = after_declarations(clean, part.opening + 1, part.end - 1);
    let mut decls: Vec<(Text, usize)> = vec![];
    let decl_re = re(&format!(r"\b(?P<type>{NARROW_TYPE})\s+(?P<name>{IDENT})\s*(?:=[^;]*)?;"));
    let head = slice(clean, part.opening + 1, top);
    for hit in decl_re.find_all(head) {
        let nm: Text = head[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        let count = re(&format!(r"\b(?:[su](?:8|16|32)|int|short|char|long)\s*\**\s*{}\b", esc(&nm))).find_all(part.body()).len();
        if count == 1 && !address_taken(part.body(), &nm) {
            let start = hit[0].unwrap();
            if let Some(slot) = decls.iter_mut().find(|(n, _)| *n == nm) {
                slot.1 = start;
            } else {
                decls.push((nm, start));
            }
        }
    }
    if decls.is_empty() {
        return vec![];
    }
    let loop_re = re(r"\b(?:for|while)\s*\(|\bdo\b(?=\s*[{\w])");
    let guard = re(&format!(r"\b(?:volatile|goto|case|default|continue|break)\b|\b{IDENT}\s*:(?!:)"));
    let mut out: Vec<(String, Text)> = vec![];
    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        let ls = lp[0].unwrap();
        let Some(end) = loop_end(clean, ls, part.end) else { continue };
        let Some((opening, stop)) = body_span(clean, ls, end) else { continue };
        let body = slice(clean, opening + 1, stop - 1);
        if guard.search(body, 0).is_some() {
            continue;
        }
        for (var, dstart) in &decls {
            let v = esc(var);
            if part.opening + 1 + dstart > ls || re(&format!(r"(?<![\w.>]){v}\b")).search(body, 0).is_none() {
                continue;
            }
            if re(&write_pattern(&v)).search(slice(clean, ls, end), 0).is_some() {
                continue;
            }
            let mut key = var.clone();
            key.extend(cs("_copy"));
            if re(&format!(r"\b{}\b", st(&key))).search(clean, 0).is_some() {
                continue;
            }
            let first = re(r"\s*").match_at(clean, opening + 1).unwrap()[1].unwrap();
            let indent: Text = if clean[opening..first].contains(&'\n') {
                let ls0 = (0..first).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
                clean[ls0..first].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
            } else {
                cs(" ")
            };
            let swapper = re(&format!(r"(?<![\w.>]){v}\b"));
            let swapped = super::wave3_m_util::sub(&swapper, &key, slice(source, first, stop - 1), 0);
            let mut decl_text = cs("\n  s32 ");
            decl_text.extend_from_slice(&key);
            decl_text.push(';');
            let mut head_text = key.clone();
            head_text.extend(cs(" = "));
            head_text.extend_from_slice(var);
            head_text.extend(cs(";\n"));
            head_text.extend_from_slice(&indent);
            head_text.extend(swapped);
            out.push((FAMILY.to_string(), edit(source, &[(top, top, decl_text), (first, stop - 1, head_text)])));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_body_key_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
