//! wrap_reread_member.py: a member stepped and wrapped back into range, with the stepped value read again before the test.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::cs;

const FAMILY: &str = "wrap_reread_member";
const TYPES: &str = r"(?:f32|f64|float|double|u8|s8|u16|s16|u32|s32|int|short|char)";

type Text = Vec<char>;

fn st(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if find(source, name).is_none() { return vec![]; }
    let clean = &part.clean;
    let lvalue = format!(r"(?P<l>{IDENT}(?:\s*\[[^\[\];{{}}]*\]|\s*(?:\.|->)\s*{IDENT})*\s*(?:\.|->)\s*(?P<member>{IDENT}))");
    let value = r"[\w.]+";
    let shape = re(&format!(
        r"(?<=[;{{}}])(?P<lead>\s*){lvalue}\s*(?P<step>[+-])=\s*(?P<k>{value})\s*;(?P<gap>\s*)if\s*\(\s*(?P=l)\s*(?P<compare>[<>]=?)\s*(?P<c>-?{value})\s*\)\s*(?P<open>\{{\s*)?(?P=l)\s*(?P<back>[+-])=\s*(?P<c2>{value})\s*;(?(open)\s*\}})"));
    // groups: 1 lead, 2 l, 3 member, 4 step, 5 k, 6 gap, 7 compare, 8 c, 9 open, 10 back, 11 c2
    let mut results = vec![];
    for hit in finditer(&shape, clean, part.opening, part.end) {
        let member = group(clean, &hit, 3);
        let decl_re = re(&format!(r"(?<=[;{{}}])\s*(volatile\s+)?({TYPES})\s+{}\s*;", st(member)));
        let before = slice(clean, 0, part.opening);
        let declared = decl_re.find_all(before);
        if declared.len() != 1 || declared[0][2].is_some() { continue; }
        let mut local = String::from("stepped");
        let wr = |l: &str| re(&format!(r"\b{l}\b")).search(source, 0).is_some();
        while wr(&local) { local.push('_'); }
        let left = st(&source[span(&hit, 2).0..span(&hit, 2).1]);
        let lead = group(clean, &hit, 1);
        let indent = st(&lead[lead.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)..]);
        let g = |k| st(group(clean, &hit, k));
        let text = format!("{left} {s}= {k};\n{indent}{local} = {left};\n{indent}if ({local} {cmp} {c}) {{\n{indent}    {left} = {local} {b} {c2};\n{indent}}}",
            s = g(4), k = g(5), cmp = g(7), c = g(8), b = g(10), c2 = g(11));
        let kind = st(group(before, &declared[0], 2));
        let edits = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n    {kind} {local};"))), (span(&hit, 2).0, hit[1].unwrap(), cs(&text))];
        let at = span(&declared[0], 2).0;
        let mut with = vec![(at, at, cs("volatile "))];
        with.extend(edits.clone());
        results.push((FAMILY.to_string(), edit(source, &with)));
        results.push((FAMILY.to_string(), edit(source, &edits)));
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wrap_reread_member.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
