//! measured_list_head_insert.py: recover a previous-head link from a target list insertion sequence.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over.
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, finditer, group, re, span};
use super::wave6m_util::*;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &Rows) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(20..=45).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let t_re = re(&format!(
        r"lui \$a1, %hi\(({IDENT})\)\naddiu \$a1, \$a1, %lo\(\1\)\nsw \$s1, 4\(\$s0\)\nlw \$v1, \(\$a1\)\nmove \$a0, \$v0\nsh \$s2, 8\(\$s0\)\nsw \$v1, \(\$s0\)\njal ({IDENT})\nsw \$s0, \(\$a1\)"
    ));
    let Some(hit) = t_re.search(&target, 0) else { return none };
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = join_lines(&normalized_integer_lines(&rights)?);
    let (h_head, h_callee) = (group(&target, &hit, 1), group(&target, &hit, 2));
    let need: String = cat(&[&chars("sw $s0, %lo("), h_head, &chars(")($at)")]).iter().collect();
    if !contains(&candidate, &need) || !contains(&candidate, "sw $s0, ($s0)") {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_head)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    part.end = end;
    let body = part.body().to_vec();
    // groups: word1 type2 node3 arg1 4 half5 arg2 6 head7 link8 callee9 saved10
    let src_re = re(&format!(
        r"(\(\(({IDENT})\s*\*\)\s*({IDENT})\)->field_4\s*=\s*({IDENT})\s*;)\s*(\(\(\2\s*\*\)\s*\3\)->field_8\s*=\s*({IDENT})\s*;)\s*({IDENT})\s*=\s*\3\s*;\s*(\(\(\2\s*\*\)\s*\3\)->field_0)\s*=\s*\(void\s*\*\)\s*\7\s*;\s*({IDENT})\s*\(\s*({IDENT})\s*,\s*&\s*\7\s*\)\s*;"
    ));
    let matches = src_re.find_all(&body);
    if matches.len() != 1 {
        return none;
    }
    let d = &matches[0];
    let g = |k: usize| group(&body, d, k);
    let (word, ty, node, arg1, half, arg2, head, link, callee, saved) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9), g(10));
    if head != h_head || callee != h_callee {
        return none;
    }
    let nm = esc(name);
    let prefix = &part.clean[..part.opening];
    let signature = format!(r"\bvoid\s+{nm}\s*\(void\s*\*\s*{}\s*,\s*s32\s+{}\s*,\s*s16\s+{}\s*\)\s*$", esc(node), esc(arg1), esc(arg2));
    if re(&signature).search(prefix, 0).is_none() {
        return none;
    }
    let typedef = format!(r"typedef\s+struct\s*\{{\s*void\s*\*\s*field_0\s*;\s*int\s+field_4\s*;\s*short\s+field_8\s*;\s*\}}\s*{}\s*;", esc(ty));
    if re(&typedef).search(prefix, 0).is_none() || re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", esc(head))).search(prefix, 0).is_none() {
        return none;
    }
    let (d0, d1) = span(d, 0);
    if re(&format!(r"\b{}\b", esc(head))).search(&body[..d0], 0).is_some() {
        return none;
    }
    let start = part.opening + 1;
    let original = &source[start + d0..start + d1];
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return none;
    }
    let indent = chars("\n    ");
    let fixed_body = cat(&[
        word, &indent, link, &chars(" = (void *) *__repair_head;"), &indent, half, &indent, &chars("*__repair_head = "), node, &chars(";"), &indent, callee,
        &chars("("), saved, &chars(", __repair_head);"),
    ]);
    let stmt = re(&format!(r"\b{}\s*=\s*{}\s*\(", esc(saved), esc(callee)));
    let statements = finditer(&stmt, &body, 0, d0);
    if statements.len() != 1 {
        return none;
    }
    let at = start + statements[0][0].unwrap();
    let fixed = edit(
        source,
        &[
            (start, start, chars("\n    void **__repair_head;")),
            (at, at, cat(&[&chars("__repair_head = &"), head, &chars(";\n    ")])),
            (start + d0, start + d1, fixed_body),
        ],
    );
    Some(vec![("measured_list_head_insert".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "measured_list_head_insert.variants" => Some(encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
