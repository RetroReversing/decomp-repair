//! product_temporary_repairs.py: a repeated scaled index staged in a block-local temporary at its later use.
use super::integer_repair_support::edit;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::wave5_l_util::*;
use super::cs;
use std::collections::HashSet;

const PRODUCT: &str = r"(\w+)\s*\*\s*(0[xX][0-9a-fA-F]+|[0-9]+)\b";

fn lower(t: &[char]) -> Text {
    t.iter().flat_map(|c| c.to_lowercase()).collect()
}

/// `variants(source, name, limit=4)`.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, base) = (&part.clean, part.opening + 1);
    let body = slice(clean, base, part.end);
    let mut named: HashSet<(Text, Text)> = HashSet::new();
    for m in re_m(&format!(r"^[ \t]*(?:[\w ]+\s)?(\w+)\s*=\s*{PRODUCT}\s*;")).find_all(body) {
        named.insert((group(body, &m, 2).to_vec(), lower(group(body, &m, 3))));
    }
    let skip = re(r"\s*(?:return|if|while|for|do|goto|case|default)\b");
    let product = re(PRODUCT);
    let mut result = vec![];
    let mut used: HashSet<(Text, Text)> = HashSet::new();
    for line in re_m(r"^([ \t]*)([^\n;{}]*;)[ \t]*$").find_all(body) {
        let (ls, le) = span(&line, 2);
        let statement = &body[ls..le];
        if skip.match_at(statement, 0).is_some() {
            continue;
        }
        for p in finditer(&product, statement, 0, statement.len()) {
            let key = (group(statement, &p, 1).to_vec(), lower(group(statement, &p, 2)));
            let whole = &statement[p[0].unwrap()..p[1].unwrap()];
            let naming = re(&format!(r"\s*(?:[\w ]+\s)?\w+\s*=\s*{}\s*;", esc(whole)));
            if !named.contains(&key) || naming.match_at(statement, 0).is_some() {
                continue;
            }
            if used.contains(&key) || re(r"[+\[]\s*$").search(&statement[..p[0].unwrap()], 0).is_none() {
                continue;
            }
            used.insert(key);
            let (start, stop) = (base + ls, base + le);
            let original = &source[start..stop];
            let mut inner = original[..p[0].unwrap()].to_vec();
            inner.extend(cs("__product"));
            inner.extend_from_slice(&original[p[1].unwrap()..]);
            let mut replacement = cs("{ s32 __product = ");
            replacement.extend_from_slice(whole);
            replacement.extend(cs("; "));
            replacement.extend(inner);
            replacement.extend(cs(" }"));
            result.push(("product_temporary".to_string(), edit(source, &[(start, stop, replacement)])));
            break;
        }
        if result.len() >= limit {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_temporary_repairs.variants" => {
            let limit = a.get(2).map_or(4, |x| int(x).max(0) as usize);
            Some(answer(Some(variants(&text(a[0]), &text(a[1]), limit))))
        }
        _ => None,
    }
}
