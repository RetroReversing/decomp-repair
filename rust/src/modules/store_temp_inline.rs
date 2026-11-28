//! store_temp_inline.py: a local computed on one line and read only by the store on the next, written into that store.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

const LIMIT: usize = 6;
const FAMILY: &str = "store_temp_inline";

/// `_top_level_equals(text)`: the first `=` at bracket depth 0 that is no part of `==`, `!=`, `<=`, `>=`; -1 when none.
fn top_level_equals(t: &[char]) -> isize {
    for at in crate::scan::top_offsets(t, &['='], 2).unwrap_or_default() {
        let prev = if at > 0 { Some(t[at - 1]) } else { None };
        let next = t.get(at + 1).copied();
        if !matches!(prev, Some('=') | Some('!') | Some('<') | Some('>')) && next != Some('=') {
            return at as isize;
        }
    }
    -1
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|volatile)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let assign = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}]+);[ \t]*\n(?=[ \t]*([^;{}]+);)");
    let mut found = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (local, expr, store) = (group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4));
        let has2 = |c: char| expr.windows(2).any(|w| w == [c, c]);
        if has2('+') || has2('-') || top_level_equals(expr) >= 0 || re(r"[A-Za-z_]\w*\s*\(").search(expr, 0).is_some() {
            continue;
        }
        let equals = top_level_equals(store);
        if equals < 0 {
            continue;
        }
        let equals = equals as usize;
        let (left, right) = (&store[..equals], &store[equals + 1..]);
        let use_re = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
        if use_re.search(left, 0).is_some() {
            continue;
        }
        let uses = finditer(&use_re, right, 0, right.len());
        let region = &clean[part.opening + 1..part.end];
        let everywhere = finditer(&use_re, region, 0, region.len());
        let decl_re = re_m(&format!(
            r"^[ \t]*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*(?:\s*\*+|\s+\*+|\s+))\s*{}\s*;[ \t]*\n",
            esc(local)
        ));
        let Some(declaration) = decl_re.search(region, 0) else { continue };
        if uses.len() < 2 || everywhere.len() != uses.len() + 2 {
            continue;
        }
        // ' '.join(text.split())
        let mut kind: Text = vec![];
        for w in region[declaration[2].unwrap()..declaration[3].unwrap()].split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
            if !kind.is_empty() {
                kind.push(' ');
            }
            kind.extend_from_slice(w);
        }
        if kind.last() != Some(&'*') {
            kind.push(' ');
        }
        let base = part.opening + 1;
        let start = span(&hit, 4).0 + equals + 1;
        let nl = clean[span(&hit, 3).1..].iter().position(|&c| c == '\n').unwrap() + span(&hit, 3).1;
        let mut edits = vec![(base + declaration[0].unwrap(), base + declaration[1].unwrap(), vec![]), (span(&hit, 0).0, nl + 1, vec![])];
        let mut text = cs("((");
        text.extend_from_slice(strip(&kind));
        text.extend(cs(")("));
        text.extend_from_slice(strip(expr));
        text.extend(cs("))"));
        for u in &uses {
            edits.push((start + u[0].unwrap(), start + u[1].unwrap(), text.clone()));
        }
        found.push((FAMILY.to_string(), edit(source, &edits)));
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_temp_inline.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
