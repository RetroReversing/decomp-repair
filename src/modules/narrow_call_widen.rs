//! narrow_call_widen.py: keep a narrow call result in an int after explicitly narrowing it.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
use super::csource::{blank, find};
use super::pattern_repairs::{re, re_m, slice, slice_from, span};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "narrow_call_widen";
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name)`: `[(family, new_source)]` widening a narrow local holding one call result to `s32`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(fn_span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = slice(&clean, fn_span.0, fn_span.1);
    if re(r"\b(?:_Generic|asm|__asm__)(?:\s+(?:volatile|__volatile__))?\s*\(")
        .search(body, 0)
        .is_some()
        || body.contains(&'#')
    {
        return vec![];
    }
    let decl_rx = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<kind>s16|u16|s8|u8)[ \t]+(?P<name>{IDENT})[ \t]*;"
    ));
    let mut out = vec![];
    for decl in decl_rx.find_all(body) {
        let var = gn(body, &decl, &decl_rx, "name");
        let kind = gn(body, &decl, &decl_rx, "kind");
        let word = format!(r"\b{}\b", esc(&var));
        if re(&format!(
            r"\b(?:s8|u8|s16|u16|s32|u32|int|char|short|long)\s+{word}"
        ))
        .find_all(body)
        .len()
            != 1
            || re(&format!(
                r"(?&)\s*\(*\s*{word}|\b(?:sizeof|typeof|__typeof__)\s*\(*\s*{word}"
            ))
            .search(body, 0)
            .is_some()
            || re(&format!(r"(?:\+\+|--)\s*\(*\s*{word}"))
                .search(body, 0)
                .is_some()
        {
            continue;
        }
        let assignments = re(&format!(
            r"{word}\s*=(?!=)\s*({IDENT}\s*\([^;{{}}]*\))\s*;"
        ))
        .find_all(body);
        let writes = re(&format!(
            r"{word}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^<>-])=|=(?!=))"
        ))
        .find_all(body);
        if assignments.len() != 1 || writes.len() != 1 {
            continue;
        }
        if re(&word).find_all(body).len() < 3 {
            continue;
        }
        let (a_start, _) = span(&assignments[0], 1);
        let start = fn_span.0 + a_start;
        let (k_start, k_end) = gspan(&decl, &decl_rx, "kind").unwrap();
        let (kind_start, kind_end) = (fn_span.0 + k_start, fn_span.0 + k_end);
        // Exact two-step splice order: insert `(kind) ` at `start`, then replace `kind_start..kind_end` with `s32`.
        let mut text = slice(source, 0, start).to_vec();
        text.push('(');
        text.extend_from_slice(&kind);
        text.extend_from_slice(&cs(") "));
        text.extend_from_slice(slice_from(source, start));
        let mut widened = slice(&text, 0, kind_start).to_vec();
        widened.extend_from_slice(&cs("s32"));
        widened.extend_from_slice(slice_from(&text, kind_end));
        out.push((cs(FAMILY), widened));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_call_widen.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
