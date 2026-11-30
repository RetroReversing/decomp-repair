//! float_quotient_argument_stage.py: a float local's arithmetic done in place before the call that takes its integer value.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "float_quotient_argument_stage";
const LIMIT: usize = 6;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean;
    if re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(slice(body, part.opening, part.end), 0).is_some() { return vec![]; }
    let text = slice(body, part.opening, part.end);
    let mut floats: Vec<Text> = vec![];
    for m in re(&format!(r"\b(?:f32|f64|float|double)\s+({IDENT})\s*;")).find_all(text) {
        floats.push(group(text, &m, 1).to_vec());
    }
    let statement = re_m(r"^([ \t]*)([^\n{};]*;)[ \t]*$");
    let cast_re = re(&format!(r"\(\s*(?:s32|int|u32|unsigned\s+int)\s*\)\s*\(\s*({IDENT})\s*([/*+-])\s*({IDENT}(?:\s*(?:\.|->)\s*{IDENT})*|[0-9.]+f?)\s*\)"));
    let call_before = re(&format!(r"{IDENT}\s*\("));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&statement, body, part.opening + 1, part.end) {
        let st = group(body, &hit, 2);
        let (s2, hend) = (span(&hit, 2).0, span(&hit, 0).1);
        for cast in cast_re.find_all(st) {
            let x = group(st, &cast, 1);
            if !floats.iter().any(|f| f == x) || call_before.search(slice(st, 0, span(&cast, 0).0), 0).is_none() { continue; }
            let xs: String = escape(x).iter().collect();
            if re(&format!(r"\b{xs}\b")).search(slice(body, hend, part.end), 0).is_some() { continue; }
            let (c0, c1) = span(&cast, 0);
            let at = s2 + c0;
            let xt: String = x.iter().collect();
            let op: String = group(st, &cast, 2).iter().collect();
            let y: String = group(st, &cast, 3).iter().collect();
            let indent: String = group(body, &hit, 1).iter().collect();
            let line = cs(&format!("{xt} = {xt} {op} {y};\n{indent}"));
            let fixed = cs(&format!("(s32) {xt}"));
            let item = (FAMILY.to_string(), edit(source, &[(s2, s2, line), (at, at + c1 - c0, fixed)]));
            if !out.contains(&item) { out.push(item); }
        }
    }
    let _ = slice_from;
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_quotient_argument_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
