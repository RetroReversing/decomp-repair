//! result_local_narrow_return.py: a word local that is only returned, declared as narrow as the function's return type.
use super::escape;
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{group, re, rstrip, span};
use super::wave6m_util::*;

const FAMILY: &str = "result_local_narrow_return";
const LIMIT: usize = 4;
const NARROW: &str = r"(?:s8|u8|s16|u16|signed\s+char|unsigned\s+char|char|unsigned\s+short|short)";
const WIDE: &str = r"(?:s32|u32|unsigned\s+int|signed\s+int|int)";

/// `_only_returned(body, local, narrow, declared, narrow_function)`.
fn only_returned(body: &[char], local: &[char], narrow: &[char], declared: usize, narrow_function: bool) -> bool {
    let ls: String = escape(local).iter().collect();
    let ns: String = escape(narrow).iter().collect();
    let hits_re = re(&format!(r"(?<![\w.])(?<!->){ls}\b"));
    let cast_q = if narrow_function { "?" } else { "" };
    let ret_re = re(&format!(r"\breturn\s*(?:\(\s*{ns}\s*\)\s*){cast_q}\(?$"));
    let semi_re = re(r"\)?\s*;");
    let write_re = re(r"\s*(?:[+\-*|&^]?=(?!=)|\+\+|--)");
    let mut returned = false;
    for hit in hits_re.find_all(body) {
        let (h0, h1) = span(&hit, 0);
        if h0 == declared {
            continue;
        }
        let before = rstrip(&body[..h0]);
        if ret_re.search(before, 0).is_some() && semi_re.match_at(&body[h1..], 0).is_some() {
            returned = true;
            continue;
        }
        if matches!(before.last(), Some(';') | Some('{') | Some('}')) && write_re.match_at(body, h1).is_some() {
            continue;
        }
        return false;
    }
    returned
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.clean[part.opening..part.end.min(part.clean.len())].to_vec();
    let nm: String = escape(name).iter().collect();
    let returns = re(&format!(r"\b({NARROW})\s+{nm}\s*\([^(){{}};]*\)\s*$")).search(&part.clean[..part.opening], 0);
    let cast_re = re(&format!(r"\breturn\s*\(\s*({NARROW})\s*\)\s*[A-Za-z_]\w*\s*;"));
    let mut casts: Vec<Text> = vec![];
    for h in cast_re.find_all(&body) {
        let t = group(&body, &h, 1).to_vec();
        if !casts.contains(&t) {
            casts.push(t);
        }
    }
    let narrow: Text = match &returns {
        Some(r) => group(&part.clean[..part.opening], r, 1).to_vec(),
        None => {
            if casts.len() != 1 {
                return vec![];
            }
            casts.pop().unwrap()
        }
    };
    let mut out = vec![];
    let decl_re = re(&format!(r"(?<=[;{{}}])\s*({WIDE})\s+([A-Za-z_]\w*)\s*(?=[;=])"));
    for decl in decl_re.find_all(&body) {
        let local = group(&body, &decl, 2).to_vec();
        let (n0, _) = span(&decl, 2);
        if address_taken(&body, &local) || !only_returned(&body, &local, &narrow, n0, returns.is_some()) {
            continue;
        }
        let (t0, t1) = span(&decl, 1);
        out.push((FAMILY.to_string(), edit(source, &[(part.opening + t0, part.opening + t1, narrow.clone())])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "result_local_narrow_return.variants" => Some(encode_variants(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
