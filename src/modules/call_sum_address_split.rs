//! call_sum_address_split.py: a call's result plus a constant, split so an address is set between the call and the sum.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. All valid string inputs are
//! total; `"ni"` is returned only when wire arguments are missing or `"none"`.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, rstrip, slice, slice_from, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "call_sum_address_split";
const LIMIT: usize = 12;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn pairs() -> (&'static Regex, &'static Regex) {
    static R: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (a, b) = R.get_or_init(|| {
        let addr = format!(
            r"(?P<pointer>{IDENT})\s*=\s*(?P<address>(?&)?\s*{IDENT}(?:\s*\[\s*{NUMBER}\s*\])?)\s*;"
        );
        let sum = format!(
            r"(?P<target>{IDENT})\s*=\s*(?P<call>(?P<callee>{IDENT})\s*\([^;{{}}]*\))\s*(?P<tail>[+\-]\s*{NUMBER})\s*;"
        );
        (
            re(&format!(r"(?<![\w.>]){addr}\s*{sum}")),
            re(&format!(r"(?<![\w.>]){sum}\s*{addr}")),
        )
    });
    (a, b)
}

fn ident_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn decl_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*"))
}

fn one_call(text: &[char]) -> bool {
    let mut depth = 0i64;
    for (at, &ch) in text.iter().enumerate() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                return at == text.len() - 1;
            }
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let id = ident_rx();
    let words: BTreeSet<&[char]> = id.find_all(clean).into_iter().map(|m| &clean[m[0].unwrap()..m[1].unwrap()]).collect();
    let mut local = cs("call_result");
    while words.contains(local.as_slice()) {
        local.push('_');
    }
    let (p0, p1) = pairs();
    let declarations = decl_rx();
    let kw_sizeof = cs("sizeof");
    let kw_if = cs("if");
    let kw_while = cs("while");
    let mut out: Vec<(String, Text)> = vec![];
    for pattern in [p0, p1] {
        for hit in finditer(pattern, clean, part.opening + 1, part.end) {
            let hit_start = hit[0].unwrap();
            let hit_end = hit[1].unwrap();
            let before = rstrip(&clean[..hit_start]).last().copied();
            if !matches!(before, Some(';') | Some('{') | Some('}')) {
                continue;
            }
            let (call_s, call_e) = gspan(&hit, pattern, "call").unwrap();
            if !one_call(&clean[call_s..call_e]) {
                continue;
            }
            let pointer = gn(clean, &hit, pattern, "pointer");
            let target = gn(clean, &hit, pattern, "target");
            let callee = gn(clean, &hit, pattern, "callee");
            let (addr_s, addr_e) = gspan(&hit, pattern, "address").unwrap();
            let tail = gn(clean, &hit, pattern, "tail");
            let names: BTreeSet<&[char]> = id
                .find_all(&clean[call_s..call_e])
                .into_iter()
                .map(|m| &clean[call_s + m[0].unwrap()..call_s + m[1].unwrap()])
                .collect();
            let addr_has_pt = id.find_all(&clean[addr_s..addr_e]).into_iter().any(|m| {
                let w = &clean[addr_s + m[0].unwrap()..addr_s + m[1].unwrap()];
                w == pointer.as_slice() || w == target.as_slice()
            });
            if pointer == target
                || names.contains(pointer.as_slice())
                || callee == kw_sizeof
                || callee == kw_if
                || callee == kw_while
                || addr_has_pt
            {
                continue;
            }
            let line_start = (rfind_char(source, '\n', hit_start) + 1) as usize;
            let raw_indent = slice(source, line_start, hit_start);
            let indent: Text = if strip(raw_indent).is_empty() {
                raw_indent.to_vec()
            } else {
                cs("    ")
            };
            let mut replacement = Vec::new();
            replacement.extend_from_slice(&local);
            replacement.extend_from_slice(&cs(" = "));
            replacement.extend_from_slice(slice(source, call_s, call_e));
            replacement.push(';');
            replacement.push('\n');
            replacement.extend_from_slice(&indent);
            replacement.extend_from_slice(&pointer);
            replacement.extend_from_slice(&cs(" = "));
            replacement.extend_from_slice(slice(source, addr_s, addr_e));
            replacement.push(';');
            replacement.push('\n');
            replacement.extend_from_slice(&indent);
            replacement.extend_from_slice(&target);
            replacement.extend_from_slice(&cs(" = "));
            replacement.extend_from_slice(&local);
            replacement.push(' ');
            replacement.extend_from_slice(&tail);
            replacement.push(';');

            let text = edit(source, &[(hit_start, hit_end, replacement)] as &[Edit]);
            let mut opening = part.opening + 1;
            if let Some(m) = declarations.match_at(source, opening) {
                opening = m[1].unwrap();
            }
            let mut decl = cs("s32 ");
            decl.extend_from_slice(&local);
            decl.extend_from_slice(&cs(";\n    "));
            let mut candidate = Vec::with_capacity(text.len() + decl.len());
            candidate.extend_from_slice(slice(&text, 0, opening));
            candidate.extend_from_slice(&decl);
            candidate.extend_from_slice(slice_from(&text, opening));
            let item = (FAMILY.to_string(), candidate);
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_sum_address_split.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
