//! counted_for_guarded_do.py: a counted `for` loop written as the guarded `do { } while` it can differ from.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "counted_for_guarded_do";
const LIMIT: usize = 6;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let for_re = re(&format!(
        r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;\s*(?:\1)\s*<(?![<=])\s*([^;{{}}]+?)\s*;\s*(?:(?:\1)\s*\+\+|\+\+\s*(?:\1)|(?:\1)\s*\+=\s*1)\s*\)\s*\{{"
    ));
    let call_re = re(&format!(r"{IDENT}\s*\("));
    let continue_re = re(r"\bcontinue\b");
    let mut results = vec![];
    for hit in finditer(&for_re, &part.clean, part.opening, part.end) {
        let brace = hit[1].unwrap() - 1;
        let bound_c = group(&part.clean, &hit, 2);
        let done = match close(&part.clean, brace, '{', '}') {
            Some(d) if d != 0 => d,
            _ => continue,
        };
        if call_re.search(bound_c, 0).is_some() || continue_re.search(slice(&part.clean, brace, done), 0).is_some() {
            continue;
        }
        let start = span(&hit, 0).0;
        let before = rstrip(slice(&part.clean, part.opening, start));
        match before.last() {
            Some(';') | Some('{') | Some('}') => {}
            _ => continue,
        }
        let v: String = group(&part.clean, &hit, 1).iter().collect();
        let (bs, be) = span(&hit, 2);
        let bound: String = source[bs..be].iter().collect();
        let inside: String = rstrip(slice(source, brace + 1, done - 1)).iter().collect();
        let text = format!("{v} = 0;\nif ({v} < {bound}) {{\ndo {{{inside}\n{v}++;\n}} while ({v} < {bound});\n}}");
        results.push((FAMILY.to_string(), edit(source, &[(start, done, text.chars().collect())])));
        if results.len() == LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counted_for_guarded_do.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
