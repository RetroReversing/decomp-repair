//! self_mask_split.py: `v = ((v & m) << 16) / 76;` written as `v &= m; v = (v << 16) / 76;`.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, span};

type Text = Vec<char>;

const FAMILY: &str = "self_mask_split";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let statement = re(&format!(
        r"({IDENT})\s*=\s*(\(*)\(\s*(?:\1)\s*&\s*({IDENT}|{NUMBER})\s*\)([^;{{}}]*);"
    ));
    let (mut out, mut edits) = (vec![], vec![]);
    for hit in finditer(&statement, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let before = rstrip(&clean[..start]);
        match before.last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let open = group(clean, &hit, 2);
        let rest = group(clean, &hit, 4);
        let depth = open.len() as i64 + rest.iter().filter(|&&c| c == '(').count() as i64 - rest.iter().filter(|&&c| c == ')').count() as i64;
        if depth != 0 {
            continue;
        }
        let v: String = group(clean, &hit, 1).iter().collect();
        let m: String = group(clean, &hit, 3).iter().collect();
        // the mask is stored before the rest runs: the rest must not read the value as it was, nor call anything
        let tail: String = rest.iter().collect();
        // (a call can reach a global, not one of m2c's own locals)
        let local = ["temp_", "var_", "arg", "sp"].iter().any(|p| v.starts_with(p));
        let calls = !local && re(r"\b[A-Za-z_]\w*\s*\(").search(rest, 0).is_some();
        if calls || tail.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == v) {
            continue;
        }
        let (rs, re_) = span(&hit, 4);
        let mut new: Text = format!("{v} &= {m}; {v} = ").chars().collect();
        new.extend_from_slice(open);
        new.extend(v.chars());
        new.extend_from_slice(&source[rs..re_]);
        new.push(';');
        out.push((FAMILY.to_string(), edit(source, &[(start, end, new.clone())])));
        edits.push((start, end, new));
    }
    if edits.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "self_mask_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
