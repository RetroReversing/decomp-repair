//! pointer_weight_ladder.py: wrap a plain pointer-offset assignment in nested `do { ... } while (0);` scopes to vary
//! register-allocation loop weights for MIPS compilers.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::csource::{blank, find};
use super::pattern_repairs::{group, re, rstrip, slice};
use super::{cs, escape, rx};

type Text = Vec<char>;
const FAMILY: &str = "pointer_weight_ladder";
const IDENT: &str = r"[A-Za-z_]\w*";

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = slice(&clean, span.0, span.1);
    let assign = re(&format!(
        r"\b({IDENT})\s*=\s*({IDENT})\s*\+\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*;"
    ));
    let mut out = vec![];
    for m in assign.find_all(body) {
        let m_start = m[0].unwrap();
        let m_end = m[1].unwrap();
        let target = group(body, &m, 1);
        let base = group(body, &m, 2);
        let prev = rstrip(&body[..m_start]);
        match prev.last() {
            Some(&c) if matches!(c, '{' | '}' | ';' | ':') => {}
            _ => continue,
        }
        if target == base {
            continue;
        }
        let decl = rx(
            &[
                &cs(r"(?m)^\s*(?:void|char|s8|u8|s16|u16|s32|u32)\s*\*\s*"),
                &escape(target),
                &cs(r"\s*;"),
            ],
            0,
        );
        if decl.search(body, 0).is_none() {
            continue;
        }
        let start = span.0 + m_start;
        let end = span.0 + m_end;
        let statement = &source[start..end];
        let open = cs("do { ");
        let close = cs(" } while (0);");
        for depth in 2..7 {
            let mut variant = Vec::with_capacity(
                source.len() - (end - start) + depth * (open.len() + close.len()) + statement.len(),
            );
            variant.extend_from_slice(&source[..start]);
            for _ in 0..depth {
                variant.extend_from_slice(&open);
            }
            variant.extend_from_slice(statement);
            for _ in 0..depth {
                variant.extend_from_slice(&close);
            }
            variant.extend_from_slice(&source[end..]);
            out.push((FAMILY.to_string(), variant));
        }
    }
    out
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_weight_ladder.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
