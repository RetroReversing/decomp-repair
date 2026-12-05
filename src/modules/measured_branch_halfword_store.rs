//! measured_branch_halfword_store.py: store a selected halfword in each arm when target branch layout warrants it.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over, or a literal does not fit an `i128`.
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, py_int, re, re_m, span};
use super::escape;

type Text = Vec<char>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let target_re = re(
        r"bnez \$(\w+), [^\n]+\nsw \$\w+, \d+\(\$(\w+)\)\nj [^\n]+\naddiu \$(\w+), \$zero, (\d+)\naddiu \$\3, \$zero, (\d+)\nsh \$\3, \(\$\2\)",
    );
    let Some(witness) = target_re.search(&target, 0) else { return Some(vec![]) };
    if !(20..=80).contains(&rows.len()) {
        return Some(vec![]);
    }
    let (w_first, w_second) = (group(&target, &witness, 4).to_vec(), group(&target, &witness, 5).to_vec());
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = join_lines(&normalized_integer_lines(&rights)?);
    let shape = format!(
        r"addiu \$\w+, \$zero, {}\naddiu \$\w+, \$zero, {}\n",
        w_second.iter().collect::<String>(),
        w_first.iter().collect::<String>()
    );
    if re(&shape).search(&candidate, 0).is_none() {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|e| *e != 0) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let definitions = re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*").find_all(&both);
    if definitions.len() != 1 {
        return Some(vec![]);
    }
    let def = group(&both, &definitions[0], 0).to_vec();
    let macro_re = re(
        r"(?:\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*)\Z",
    );
    if macro_re.match_at(&def, 0).is_none() {
        return Some(vec![]);
    }
    let body = part.body().to_vec();
    let pattern = re(&format!(
        r"if\s*\(\s*({IDENT})\s*==\s*0\s*\)\s*{{\s*(({IDENT})\s*=\s*({NUMBER})\s*;)\s*}}\s*else\s*{{\s*(\3\s*=\s*({NUMBER})\s*;)\s*}}(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*s16\s*\*\s*,\s*0\s*\)\s*=\s*\3\s*;)"
    ));
    let hits = pattern.find_all(&body);
    if hits.len() != 1 {
        return Some(vec![]);
    }
    let hit = &hits[0];
    let (test, left, var, first) = (group(&body, hit, 1), span(hit, 2), group(&body, hit, 3), group(&body, hit, 4));
    let (right, second, tail, base) = (span(hit, 5), group(&body, hit, 6), span(hit, 7), group(&body, hit, 8));
    let wf = py_int(&w_first, 10)?;
    let ws = py_int(&w_second, 10)?;
    if integer(first)? != wf || integer(second)? != ws || base == var || test == var {
        return Some(vec![]);
    }
    let vn: String = escape(var).iter().collect();
    if re(&format!(r"\b{vn}\b")).find_all(&body).len() != 4 {
        return Some(vec![]);
    }
    if !locals_for(&part).iter().any(|d| d.name(&part) == var && d.type_(&part) == &chars("s16")[..]) {
        return Some(vec![]);
    }
    let offset = part.opening + 1;
    let (h0, h1) = span(hit, 0);
    let original = &source[offset + h0..offset + h1];
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return Some(vec![]);
    }
    let mut dst = chars("M2C_FIELD(");
    dst.extend_from_slice(base);
    dst.extend(", s16 *, 0)".chars());
    let mk = |value: &[char]| {
        let mut t = dst.clone();
        t.extend(" = ".chars());
        t.extend_from_slice(value);
        t.push(';');
        t
    };
    let fixed = edit(
        source,
        &[
            (offset + left.0, offset + left.1, mk(first)),
            (offset + right.0, offset + right.1, mk(second)),
            (offset + tail.0, offset + tail.1, vec![]),
        ],
    );
    Some(vec![("measured_branch_halfword_store".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_branch_halfword_store.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
