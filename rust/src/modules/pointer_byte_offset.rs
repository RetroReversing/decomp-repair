//! pointer_byte_offset.py: a word pointer stepped by a byte count, written as the byte step it is
//! (`P + N` as a whole right-hand side or argument becomes `(T *) ((s8 *) P + N)`).
use super::csource::rfind_str;
use super::integer_repair_support::{edit, view, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, span, IDENT};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "pointer_byte_offset";
const LIMIT: usize = 8;
const WIDE: &str = r"(?:s16|u16|s32|u32|s64|u64|f32|f64|float|double|short|int|long|unsigned\s+(?:short|int|long))";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name)`: the one-site children and the all-sites child (duplicates dropped), at most `LIMIT` sites.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !part.body().iter().any(|&c| !py_isspace(c)) {
        return vec![];
    }
    let clean = &part.clean;
    let head = &clean[..part.opening];
    let at = rfind_str(head, name, head.len());
    let signature: &[char] = if at >= 0 { &head[at as usize..] } else { &head[head.len().saturating_sub(1)..] };
    let pointer = re(&format!(r"(?<![\w.])({WIDE})\s*\*\s*({IDENT})\s*(?=[;=,)\[])"));
    let mut seen: Vec<(Text, Vec<Text>)> = vec![];
    let scopes: [&[char]; 2] = [signature, slice(clean, part.opening, part.end)];
    for scope in scopes {
        for hit in pointer.find_all(scope) {
            let (ty, nm) = (squeeze(group(scope, &hit, 1)), group(scope, &hit, 2).to_vec());
            match seen.iter_mut().find(|(k, _)| *k == nm) {
                Some((_, types)) => {
                    if !types.contains(&ty) {
                        types.push(ty);
                    }
                }
                None => seen.push((nm, vec![ty])),
            }
        }
    }
    let site = re(&format!(r"(?<![\w.>*&])({IDENT})\s*([-+])\s*({NUMBER})(?![\w.(\[])"));
    let before_re = re(r"(?:[(,=]|\breturn)\s*$");
    let after_re = re(r"\s*(?:[,;)])");
    let byte_cast = re(r"(?<![\w])(?:s8|u8|char)\s*\*");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&site, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let p = group(clean, &hit, 1);
        let Some((_, types)) = seen.iter().find(|(k, _)| k == p) else { continue };
        if types.len() != 1 {
            continue;
        }
        let kind = &types[0];
        let (h0, h1) = span(&hit, 0);
        if before_re.search(&clean[..h0], 0).is_none() || after_re.match_at(clean, h1).is_none() {
            continue;
        }
        // `clean[hit.start() - 12:hit.start()]`: a start below 12 slices from the end (Python's negative index)
        let lo = h0 as isize - 12;
        let lo = if lo < 0 { (lo + clean.len() as isize).max(0) as usize } else { lo as usize };
        if lo < h0 && byte_cast.search(&clean[lo..h0], 0).is_some() {
            continue;
        }
        let mut rep = chars("(");
        rep.extend_from_slice(kind);
        rep.extend_from_slice(&chars(" *) ((s8 *) "));
        rep.extend_from_slice(p);
        rep.push(' ');
        rep.extend_from_slice(group(clean, &hit, 2));
        rep.push(' ');
        rep.extend_from_slice(group(clean, &hit, 3));
        rep.push(')');
        edits.push((h0, h1, rep));
    }
    edits.truncate(LIMIT);
    if edits.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    let mut push = |t: Text| {
        if !out.contains(&t) {
            out.push(t);
        }
    };
    for one in &edits {
        push(edit(source, std::slice::from_ref(one)));
    }
    if edits.len() > 1 {
        push(edit(source, &edits));
    }
    out.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_byte_offset.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
