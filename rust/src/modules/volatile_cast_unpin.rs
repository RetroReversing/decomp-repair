//! volatile_cast_unpin.py: a `volatile` cast written plain. `variants` offers every `(volatile T *)` cast of the function
//! written `(T *)` all at once, then each alone (at most `LIMIT` proposals).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};

const FAMILY: &str = "volatile_cast_unpin";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let cast = re(r"\(\s*volatile\s+((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*(?:\s*\*)+)\s*\)");
    let hits = finditer(&cast, &part.clean, part.opening + 1, part.end);
    if hits.is_empty() {
        return vec![];
    }
    let rewrite = |hit: &Vec<Option<usize>>| {
        let (s, e) = span(hit, 0);
        let mut r: Text = vec!['('];
        r.extend_from_slice(group(&part.clean, hit, 1));
        r.push(')');
        (s, e, r)
    };
    let mut out = vec![edit(source, &hits.iter().map(rewrite).collect::<Vec<_>>())];
    if hits.len() > 1 {
        for h in &hits {
            out.push(edit(source, &[rewrite(h)]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_cast_unpin.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
