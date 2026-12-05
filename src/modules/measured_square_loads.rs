//! measured_square_loads.py: adjacent nonvolatile word loads used twice in component-wise products.
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave3_m_util::{fullmatch, strip};
use super::wave5_l_util::{answer, esc, rows, Text};
use super::cs;

const FAMILY: &str = "measured_square_loads";

fn join_text(a: &[&[char]]) -> Text {
    a.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header, rows)`. `None`: `normalized_integer_lines` met a non-ASCII hex digit (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let macros = join_text(&[source, &cs("\n"), header]);
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bs32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b").find_all(&macros).len() != 1
    {
        return none;
    }
    if re(r"#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)")
        .search(&macros, 0)
        .is_none()
    {
        return none;
    }
    let mut lines: Vec<Vec<Text>> = vec![];
    for (_, l, r) in rows {
        lines.push(normalized_integer_lines(&[l.clone(), r.clone()])?);
    }
    let mut stalls = 0;
    if lines.len() >= 3 {
        for i in 1..lines.len() - 1 {
            let (left, right) = (&lines[i][0], &lines[i][1]);
            if left.is_empty() && right.as_slice() == cs("nop").as_slice()
                && lines[i - 1][0] == lines[i - 1][1]
                && lines[i + 1][0] == lines[i + 1][1]
            {
                let lw = cs(r"lw (\$\w+), .*");
                if let Some(load) = fullmatch(&[&lw], 0, &lines[i - 1][0]) {
                    let reg = group(&lines[i - 1][0], &load, 1);
                    let want = join_text(&[&cs("mult "), reg, &cs(", "), reg]);
                    if lines[i + 1][0] == want {
                        stalls += 1;
                    }
                }
            }
        }
    }
    if stalls < 2 {
        return none;
    }
    let pattern = re(&format!(
        r"(?P<local>{IDENT})\s*=\s*(?P<load>M2C_FIELD\(\s*(?P<base>{IDENT})\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\))\s*;\s*(?P<store>M2C_FIELD\(\s*{IDENT}\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\)\s*=\s*\(\s*s32\s*\)\s*\()(?P=local)\s*\*\s*(?P=local)\s*\)\s*;"
    ));
    let decls = locals_for(&part);
    let hits = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if !(2..=8).contains(&hits.len()) {
        return none;
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    if end == 0 {
        return none;
    }
    let mut remainder: Text = part.clean[part.opening + 1..end - 1].to_vec();
    for hit in hits.iter().rev() {
        let (hs, he) = span(hit, 0);
        let (a, b) = (hs - part.opening - 1, he - part.opening - 1);
        let mut r = remainder[..a].to_vec();
        r.extend_from_slice(&remainder[b..]);
        remainder = r;
    }
    let stripped = re(&format!(r"\bs32\s+{IDENT}\s*;")).find_all(&remainder);
    let mut rest: Text = vec![];
    let mut last = 0;
    for m in stripped {
        rest.extend_from_slice(&remainder[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    rest.extend_from_slice(&remainder[last..]);
    if !strip(&rest).is_empty() {
        return none;
    }
    let mut edits = vec![];
    for hit in &hits {
        let local = group(&part.clean, hit, 1);
        let base = group(&part.clean, hit, 3);
        if re_m(&format!(r"^\s*#\s*define\s+(?:s32|{})\b", esc(base))).search(&macros, 0).is_some() {
            return none;
        }
        let decl = decls.iter().rev().find(|d| d.name(&part) == local);
        let (hs, he) = span(hit, 0);
        let body = part.body();
        let count = re(&format!(r"\b{}\b", esc(local))).find_all(body).len();
        match decl {
            Some(d) if d.type_(&part) == cs("s32").as_slice() => {}
            _ => return none,
        }
        if count != 4
            || re(r"/[*/]|#").search(&source[hs..he], 0).is_some()
            || re_m(&format!(r"^\s*#\s*define[^\n]*\b{}\b", esc(local))).search(&macros, 0).is_some()
        {
            return none;
        }
        let expression = &source[span(hit, 2).0..span(hit, 2).1];
        let store = &source[span(hit, 4).0..span(hit, 4).1];
        edits.push((hs, he, join_text(&[store, expression, &cs(" * "), expression, &cs(");\n    ")])));
    }
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_square_loads.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])))),
        _ => None,
    }
}
