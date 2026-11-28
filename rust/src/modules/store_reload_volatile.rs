//! store_reload_volatile.py: a field stored and read back at once, the read kept as a load through a volatile lvalue.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, slice};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "store_reload_volatile";
const LIMIT: usize = 4;

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = close(&clean, opening, '{', '}').unwrap_or(sp.1);
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    let pair = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<lvalue>(?:\*[^;=\n]+?|[^;=\n]*?(?:->|\.)\s*{IDENT}))[ \t]*=(?!=)[ \t]*[^;\n]+;[ \t]*\n(?P=indent)(?P<dest>{IDENT})[ \t]*=[ \t]*(?P<again>[^;\n]+?)[ \t]*;"
    ));
    let mut result = vec![];
    for m in finditer(&pair, &clean, opening, end) {
        let lvalue = super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(group(&clean, &m, 2)));
        let again = group(&clean, &m, 4);
        if squeeze(again) != squeeze(lvalue) || super::pattern_repairs::contains(lvalue, "volatile") {
            continue;
        }
        let mut reload = cs("*(volatile __typeof__ (");
        reload.extend_from_slice(lvalue);
        reload.extend(cs(") *) &("));
        reload.extend_from_slice(lvalue);
        reload.push(')');
        let (a, b) = span(&m, 4);
        result.push((cs(FAMILY), edit(source, &[(a, b, reload)])));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "store_reload_volatile.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
