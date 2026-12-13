//! loop_bound_pointer.py: a loop bounded by a global, written to read the global through a volatile pointer set in the
//! loop's own test.
use super::csource::{blank, find, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, contains, finditer, find_text, group, re, re_m, slice, span};
use super::{cs, escape};

const FAMILY: &str = "loop_bound_pointer";
const POINTER: &str = "loop_bound_ptr";
const SCALAR: &str = r"(?:(?:unsigned|signed)\s+)?(?:int|long|short|char)|[su](?:8|16|32)";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if contains(source, POINTER) {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|i| i + sp.0) else {
        return vec![];
    };
    let for_rx = re(r"\bfor\s*\(([^;{}()]*);([^;{}()]*);([^;{}()]*)\)\s*\{");
    let bound_rx = re(&format!(r"^\s*({IDENT})\s*(<=|<)\s*({IDENT})\s*$"));
    let mut out: Vec<Vec<char>> = vec![];
    for lp in finditer(&for_rx, &clean, opening, sp.1) {
        let cond = group(&clean, &lp, 2);
        let Some(test) = bound_rx.match_at(cond, 0) else { continue };
        let bound = group(cond, &test, 3);
        let word: String = escape(bound).iter().collect();
        let decl_rx = re_m(&format!(r"^[ \t]*extern\s+((?:volatile\s+)?)({SCALAR})\s+{word}\s*;"));
        let Some(declared) = decl_rx.search(slice(&clean, 0, sp.0), 0) else { continue };
        let before = slice(&clean, 0, sp.0);
        if !group(before, &declared, 1).is_empty() {
            continue;
        }
        let scalar: String = group(before, &declared, 2).iter().collect();
        let body_open = span(&lp, 0).1 - 1;
        let Some(body_close) = close(&clean, body_open, '{', '}') else { continue };
        let body = slice(&clean, body_open, body_close);
        let assigned = re(&format!(
            r"(?<![\w.]){word}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{word}\b|(?:\+\+|--)\s*{word}\b|\b{word}\s*(?:\+\+|--)"
        ));
        if assigned.search(body, 0).is_some() {
            continue;
        }
        let decl = cs(&format!("    volatile {scalar} *{POINTER};\n"));
        let cond_at = span(&lp, 2).0 + find_text(cond, bound, 0).unwrap();
        let loop_end = span(&lp, 0).1;
        for rewrite_body in [true, false] {
            let mut text = source[..cond_at].to_vec();
            text.extend(cs(&format!("*({POINTER} = &{word})")));
            text.extend_from_slice(&source[cond_at + bound.len()..loop_end]);
            let original = slice(source, loop_end, body_close);
            let mut inner = original.to_vec();
            if rewrite_body {
                let reads = re(&format!(r"(?<![\w.]){word}\b"));
                inner = sub(&reads, original, &cs(&format!("*{POINTER}")));
                if inner == original {
                    continue;
                }
            }
            text.extend(inner);
            text.extend_from_slice(&source[body_close..]);
            let line = source[opening..].iter().position(|&c| c == '\n').map_or(0, |i| opening + i + 1);
            let mut full = text[..line].to_vec();
            full.extend_from_slice(&decl);
            full.extend_from_slice(&text[line..]);
            if !out.contains(&full) {
                out.push(full);
            }
        }
        break;
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_pointer.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
