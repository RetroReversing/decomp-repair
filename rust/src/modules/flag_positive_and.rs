//! flag_positive_and.py: a 0/1 flag and a comparison joined by `&`, with the flag written as `flag > 0`.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, slice, span};
use super::wave3_m_util::fullmatch;

type Text = Vec<char>;

const FAMILY: &str = "flag_positive_and";

/// `_is_flag(body, flag)`: every write to `flag` stores the literal 0 or 1 and its address is never taken.
fn is_flag(body: &[char], flag: &[char]) -> bool {
    let f: String = flag.iter().collect();
    let writes = finditer(
        &re(&format!(r"(?<![\w.>]){f}[ \t]*(=(?!=)[^;,)]*|[-+*/%&|^]=|<<=|>>=|\+\+|--)")),
        body,
        0,
        body.len(),
    );
    if re(&format!(r"(?:\+\+|--)\s*{f}\b|(?<!&)&{f}\b")).search(body, 0).is_some() {
        return false;
    }
    !writes.is_empty() && writes.iter().all(|w| fullmatch(&[&cs(r"=\s*[01]\s*")], 0, group(body, w, 1)).is_some())
}

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let decl_re = re(&format!(r"(?<![\w.])(?:s32|u32|int|s16|u16|s8|u8)[ \t]+({IDENT})[ \t]*(?:=[ \t]*[01][ \t]*)?;"));
    let compare = re(r"==|!=|<=|>=|(?<![<>-])[<>](?![<>=])|^\s*!");
    let before_ok = re(r"(?:[(=]|\breturn)\s*$");
    let mut out = vec![];
    for decl in finditer(&decl_re, body, 0, body.len()) {
        let flag = group(body, &decl, 1).to_vec();
        if !is_flag(body, &flag) {
            continue;
        }
        let f: String = flag.iter().collect();
        let hit_re = re(&format!(r"(?<![\w.>])({f})[ \t]*(?<!&)&(?![&=])[ \t]*\("));
        for hit in finditer(&hit_re, body, 0, body.len()) {
            if before_ok.search(slice(body, 0, hit[0].unwrap()), 0).is_none() {
                continue;
            }
            let opening = part.opening + hit[1].unwrap() - 1;
            let Some(end) = close_paren(clean, opening) else { continue };
            if compare.search(slice(clean, opening + 1, end - 1), 0).is_none() || slice(clean, opening, end).windows(2).any(|w| w == ['&', '&']) {
                continue;
            }
            let at = part.opening + span(&hit, 1).0;
            let mut rep = flag.clone();
            rep.extend(cs(" > 0"));
            out.push((FAMILY.to_string(), edit(source, &[(at, at + flag.len(), rep)])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_positive_and.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
