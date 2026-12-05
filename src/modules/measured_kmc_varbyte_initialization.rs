//! measured_kmc_varbyte_initialization.py: recover a variable-byte accumulator from a draft with a missing initial value.
//! Domain: `rows` are (marker, target, candidate) triples of str; a hexadecimal digit Python's `int` accepts that is not
//! ASCII (inside `normalized_integer_lines`) answers `None` (keep the Python).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{group, re, re_m, slice, span};
use super::{cs, escape, rx};
use crate::pyre::VERBOSE;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "measured_varbyte_initialization";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`: `[(family, source)]`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let mut changed: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if *marker != [' '] {
            changed.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changed.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    if !has("andi $s0, $v0, 255", "move $v1, $v0") || !has("andi $v0, $v0, 255", "") {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let args = format!(r"(?:{IDENT}(?:\s*,\s*{IDENT})*)?");
    let pattern = format!(
        r"
    \s*s32\s+(?P<first>{IDENT})\s*;\s*s32\s+(?P<byte>{IDENT})\s*;
    \s*s32\s+(?P<acc>{IDENT})\s*;\s*s32\s+(?P<unused>{IDENT})\s*;
    \s*(?P=first)\s*=\s*(?P<call>{IDENT})\s*\(\s*(?P<firstargs>{args})\s*\)\s*&\s*0[xX][fF][fF]\s*;
    \s*(?P=unused)\s*=\s*(?P=first)\s*;
    \s*if\s*\(\s*(?P=first)\s*&\s*0[xX]80\s*\)\s*{{
        \s*(?P=acc)\s*=\s*(?P=first)\s*&\s*0[xX]7[fF]\s*;
        \s*do\s*{{
            \s*(?P=byte)\s*=\s*(?P=call)\s*\(\s*(?P<args>{args})\s*\)\s*&\s*0[xX][fF][fF]\s*;
            \s*(?P=acc)\s*=\s*\(\s*(?P=acc)\s*<<\s*7\s*\)\s*\+\s*\(\s*(?P=byte)\s*&\s*0[xX]7[fF]\s*\)\s*;
        \s*}}\s*while\s*\(\s*(?P=byte)\s*&\s*0[xX]80\s*\)\s*;
        \s*(?P=unused)\s*=\s*(?P=acc)\s*;
    \s*}}\s*return\s+(?P=acc)\s*;\s*
"
    );
    let body_re = rx(&[&cs(&format!("(?:{pattern})\\Z"))], VERBOSE);
    let body = part.body();
    let Some(m) = body_re.match_at(body, 0) else { return none };
    let g = |k: &str| group(body, &m, body_re.names[k]);
    let keys = ["first", "byte", "acc", "unused"];
    let mut distinct: Vec<&[char]> = keys.iter().map(|k| g(k)).collect();
    distinct.sort();
    distinct.dedup();
    if distinct.len() != 4 {
        return none;
    }
    let sig = re(&format!(r"\bs32\s+{}\s*\([^;{{}}]*\)\s*$", st(&escape(name))));
    if sig.search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return none;
    }
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    for k in ["first", "byte", "acc", "unused", "call"] {
        if re_m(&format!(r"^\s*#\s*define\s+{}\b", st(&escape(g(k))))).search(&context, 0).is_some() {
            return none;
        }
    }
    let (fs, fe) = span(&m, body_re.names["firstargs"]);
    let (as_, ae) = span(&m, body_re.names["args"]);
    let first_args = st(slice(source, part.opening + 1 + fs, part.opening + 1 + fe));
    let args = st(slice(source, part.opening + 1 + as_, part.opening + 1 + ae));
    let (acc, byte, call) = (st(g("acc")), st(g("byte")), st(g("call")));
    let fixed = format!(
        "\n    s32 {byte};\n    s32 {acc};\n\n    {acc} = (u8) {call}({first_args});\n    if ({acc} & 0x80) {{\n        {acc} &= 0x7F;\n        do {{\n            {byte} = (u8) {call}({args});\n            {acc} = ({acc} << 7) + ({byte} & 0x7F);\n        }} while ({byte} & 0x80);\n    }}\n    return {acc};\n"
    );
    Some(vec![(cs(FAMILY), edit(source, &[(part.opening + 1, part.end - 1, cs(&fixed))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_varbyte_initialization.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
