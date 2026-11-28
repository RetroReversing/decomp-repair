//! measured_byte_search_loop.py: recover a measured zero-terminated byte search with a byte-sized key.
use super::csource::sub;
use super::fmt::*;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, slice};
use super::wave3_m_util::fullmatch;
use super::wave5_l_util::rows;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const TARGET: &str = r"lbu \$v1, \(\$a0\)\nandi \$a1, \$a1, 0xff\nandi \$v0, \$v1, 0xff\nbeq \$v0, \$a1, [^\n]+\nmove \$v0, \$a0\nbnez \$v1, [^\n]+\naddiu \$a0, \$a0, 1\nj [^\n]+\nmove \$v0, \$zero\nlbu \$v1, \(\$a0\)\nbne \$v1, \$a1, [^\n]+\nmove \$v0, \$a0";
const CANDIDATE: &str = r"move \$v0, \$a0\nlbu \$a0, \(\$v0\)\nandi \$a1, \$a1, 0xff\nbeq \$a0, \$a1, [^\n]+\nmove \$v1, \$v0";

/// `' '.join(text.split())`.
fn normal(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, left, right)` triples.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Vec<(String, Text)> {
    let join = |pick: &dyn Fn(&(Text, Text, Text)) -> Text| -> Text {
        let lines: Vec<Text> = rows.iter().map(|r| pick(r)).filter(|t| !t.is_empty()).map(|t| normal(&t)).collect();
        lines.join(&'\n')
    };
    let target = join(&|r| r.1.clone());
    let candidate = join(&|r| r.2.clone());
    if re(TARGET).search(&target, 0).is_none() || re(CANDIDATE).search(&candidate, 0).is_none() {
        return vec![];
    }
    let Some(mut part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    part.end = end;
    let sig = re(&format!(r"\bu8\s*\*\s*{}\s*\(\s*u8\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*\)", esc(name)));
    let head = slice(&part.clean, 0, part.opening);
    let Some(signature) = sig.search(head, 0) else { return vec![] };
    let (sstr, skey) = (group(head, &signature, 1).to_vec(), group(head, &signature, 2).to_vec());
    let pattern = format!(
        r"\s*s32\s+({IDENT})\s*;\s*u8\s*\*\s*({IDENT})\s*;\s*u8\s*\*\s*({IDENT})\s*;\s*u8\s+({IDENT})\s*;\s*\2\s*=\s*{s}\s*;\s*\4\s*=\s*\*\s*\2\s*;\s*\1\s*=\s*{k}\s*&\s*0[xX][fF][fF]\s*;\s*\3\s*=\s*\2\s*;\s*if\s*\(\s*\(\s*\4\s*&\s*0[xX][fF][fF]\s*\)\s*!=\s*\1\s*\)\s*\{{\s*({IDENT})\s*:\s*\2\s*\+=\s*1\s*;\s*if\s*\(\s*\4\s*==\s*0\s*\)\s*\{{\s*return\s+NULL\s*;\s*\}}\s*\4\s*=\s*\*\s*\2\s*;\s*\3\s*=\s*\2\s*;\s*if\s*\(\s*\4\s*==\s*\1\s*\)\s*\{{\s*return\s+\3\s*;\s*\}}\s*goto\s+\5\s*;\s*\}}\s*return\s+\3\s*;\s*",
        s = esc(&sstr),
        k = esc(&skey)
    );
    let body = part.body();
    let Some(m) = fullmatch(&[&cs(&pattern)], 0, body) else { return vec![] };
    let (needle, cursor, result, byte) = (group(body, &m, 1).to_vec(), group(body, &m, 2).to_vec(), group(body, &m, 3).to_vec(), group(body, &m, 4).to_vec());
    let names: Vec<&Text> = vec![&sstr, &skey, &needle, &cursor, &result, &byte];
    if names.iter().copied().collect::<BTreeSet<_>>().len() != 6 {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if names.iter().any(|x| super::pattern_repairs::re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(&both, 0).is_some()) {
        return vec![];
    }
    let original = slice(source, part.opening + 1, part.end - 1).to_vec();
    let original = sub(&re(r"/\*\s*Duplicate return node #[0-9]+\. Try simplifying control flow for better match\s*\*/"), &original, &[]);
    if re(r"/\*|//|#").search(&original, 0).is_some() {
        return vec![];
    }
    let (c, b, n) = (st(&cursor), st(&byte), st(&needle));
    let replacement = format!(
        "\n    u8 {n};\n    u8 *{c};\n    u8 {b};\n\n    {c} = {s};\n    {b} = *{c};\n    {n} = {k} & 0xFF;\n    if ({b} != {n}) {{\n        do {{\n            if ({b} == 0) {{\n                return NULL;\n            }}\n            {c} += 1;\n            {b} = *{c};\n        }} while ({b} != {n});\n    }}\n    return {c};\n",
        s = st(&sstr),
        k = st(&skey)
    );
    vec![("measured_byte_search_loop".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&replacement))]))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "measured_byte_search_loop.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
