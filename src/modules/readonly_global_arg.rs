//! readonly_global_arg.py: `extern s32 G;` becomes `extern const s32 G;` for a global only passed to calls.
//! Complete (no keep-Python domain).
use super::call_global_stage::plain_calls;
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{group, re, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "readonly_global_arg";
const LIMIT: usize = 4;

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    // name -> (start, end, type), first hit per name
    let mut declared: Vec<(Text, usize, usize, Text)> = vec![];
    for hit in re(&format!(r"\bextern\s+(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*;")).find_all(source) {
        let n = group(source, &hit, 2).to_vec();
        let esc: String = escape(&n).iter().collect();
        if re(&format!(r"\b(?:const|volatile)\s+{INTEGER}\s+{esc}\b")).search(source, 0).is_none()
            && !declared.iter().any(|d| d.0 == n)
        {
            declared.push((n, hit[0].unwrap(), hit[1].unwrap(), group(source, &hit, 1).to_vec()));
        }
    }
    if declared.is_empty() {
        return vec![];
    }
    let mut passed: Vec<Text> = vec![];
    let (open, shut) = (cs(r"\s*("), cs(r")\s*"));
    let ident = cs(IDENT);
    for (_, _, _, spans) in plain_calls(&part, &[]) {
        for (a, b) in spans {
            let t = slice(&part.clean, a, b);
            if let Some(m) = fullmatch(&[&open, &ident, &shut], 0, t) {
                let w = group(t, &m, 1).to_vec();
                if declared.iter().any(|d| d.0 == w) && !passed.contains(&w) {
                    passed.push(w);
                }
            }
        }
    }
    let mut words: Vec<Text> = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    for w in passed {
        let ws: String = w.iter().collect();
        let write = format!(
            r"(?<![\w.>])(?:\+\+|--)?\s*{ws}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{ws}\b|(?&)\s*{ws}\b"
        );
        if re(&write).search(region, 0).is_none() {
            words.push(w);
        }
    }
    words.truncate(LIMIT);
    let make = |chosen: &[Text]| -> Text {
        let edits: Vec<Edit> = chosen
            .iter()
            .map(|w| {
                let d = declared.iter().find(|d| &d.0 == w).unwrap();
                let mut r = cs("extern const ");
                r.extend_from_slice(&d.3);
                r.push(' ');
                r.extend_from_slice(w);
                r.push(';');
                (d.1, d.2, r)
            })
            .collect();
        edit(source, &edits)
    };
    let mut children: Vec<(String, Text)> = words.iter().map(|w| (FAMILY.to_string(), make(std::slice::from_ref(w)))).collect();
    if words.len() > 1 {
        children.push((FAMILY.to_string(), make(&words)));
    }
    let _ = span;
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "readonly_global_arg.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => Some("ni".to_string()),
    }
}
