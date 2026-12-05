//! narrow_negate_multiply.py: a negation in place, written as a multiply by -1 (and the other way round).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "narrow_negate_multiply";
const LIMIT: usize = 16;

fn place() -> String {
    format!(r"{i}(?:[ \t]*(?:->|\.)[ \t]*{i}|[ \t]*\[[ \t]*(?:{i}|\d+|0x[0-9A-Fa-f]+)[ \t]*\])*", i = IDENT)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let p = place();
    let negate = re(&format!(r"(?<![\w\].>])(?P<place>{p})[ \t]*=[ \t]*-[ \t]*(?P=place)[ \t]*;"));
    let multiply = re(&format!(r"(?<![\w\].>])(?P<place>{p})[ \t]*\*=[ \t]*-[ \t]*1[ \t]*;"));
    let mut edits = vec![];
    for (pattern, negating) in [(&negate, true), (&multiply, false)] {
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let before = rstrip(&part.clean[..hit[0].unwrap()]);
            // a statement of its own: not the tail of `*p = -p;`, `(s8) a = ...` or `if (x) a`
            if !matches!(before.last(), Some(';' | '{' | '}' | ')' | ':')) {
                continue;
            }
            let text = group(source, &hit, 1);
            let mut out: Text = vec![];
            if negating {
                out.extend_from_slice(text);
                out.extend(cs(" *= -1;"));
            } else {
                out.extend_from_slice(text);
                out.extend(cs(" = -"));
                out.extend_from_slice(text);
                out.push(';');
            }
            edits.push((hit[0].unwrap(), hit[1].unwrap(), out));
        }
    }
    edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "narrow_negate_multiply.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
