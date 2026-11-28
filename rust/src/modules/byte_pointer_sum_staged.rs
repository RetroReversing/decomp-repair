//! byte_pointer_sum_staged.py: pointer sum `v = X + P;` of a byte pointer P as an integer sum, X first, staged and unstaged.
//! Texts are `&[char]` (Python code points), every index a code-point offset.
use super::byte_pointer_sum_int_first::byte_pointer;
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, rstrip};
use super::wave10_p_util::gn;
use super::wave6m_util::replace_all;
use super::{cs, escape, rx};

type Text = Vec<char>;
const FAMILY: &str = "byte_pointer_sum_staged";
const LIMIT: usize = 8;
const TERM: &str = r"(?:[^;=(){}+]|\([^;=(){}]*\))+?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_pointer_local(clean, name)`: whether `name` is declared as a pointer (any element type).
pub fn pointer_local(clean: &[char], name: &[char]) -> bool {
    re(&format!(r"\b{IDENT}\s*\*+\s*{}\s*[;,=)]", esc(name)))
        .search(clean, 0)
        .is_some()
}

/// `variants(source, name)`: staged and unstaged `(void *)` integer sums for `v = X + P;` / `v = P + X;`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let constant = rx(&[&cs(r"(?:\(?\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)?)\Z")], 0);
    let ident_full = rx(&[&cs(&format!(r"(?:{IDENT})\Z"))], 0);
    let plain = re(&format!(
        r"(?<![\w.>])(?P<v>{IDENT})\s*=\s*(?P<a>{TERM})\s*\+\s*(?P<b>{TERM})\s*;"
    ));
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let bad_ops = re(r"\+\+|--|[<>&|^?:!=]");
    let s32_cast = cs("(s32)");
    let mut out = vec![];
    for hit in finditer(&plain, clean, part.opening, part.end) {
        let a_raw = gn(clean, &hit, &plain, "a");
        let b_raw = gn(clean, &hit, &plain, "b");
        let a = strip(&a_raw);
        let b = strip(&b_raw);
        let v = gn(clean, &hit, &plain, "v");
        let (x, p) = if ident_full.match_at(b, 0).is_some() && byte_pointer(clean, b) {
            (a, b)
        } else if ident_full.match_at(a, 0).is_some() && byte_pointer(clean, a) {
            (b, a)
        } else {
            continue;
        };
        if x.is_empty()
            || x[0] == '*'
            || x[0] == '&'
            || constant.match_at(x, 0).is_some()
            || re(&format!(r"\b{}\b", esc(p))).search(x, 0).is_some()
            || bad_ops.search(x, 0).is_some()
            || call_re
                .search(&replace_all(x, &s32_cast, &[]), 0)
                .is_some()
            || !pointer_local(clean, &v)
            || v == p
            || byte_pointer(clean, x)
        {
            continue;
        }
        let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
        let before = rstrip(&clean[..start]);
        if let Some(&last) = before.last() {
            if last != ';' && last != '{' && last != '}' {
                continue;
            }
        }
        let (xs, ps, vs) = (st(x), st(p), st(&v));
        for text in [
            format!("{{ s32 __repair_sum; __repair_sum = {xs} + (s32) {ps}; {vs} = (void *) __repair_sum; }}"),
            format!("{vs} = (void *) ({xs} + (s32) {ps});"),
        ] {
            out.push((cs(FAMILY), edit(source, &[(start, end, cs(&text))])));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_pointer_sum_staged.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
