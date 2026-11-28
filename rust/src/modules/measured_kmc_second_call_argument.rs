//! measured_kmc_second_call_argument.py: supply a constant second call argument evidenced in the KMC target.
//! `rows` are the diff rows `(marker, left, right)`. `None` from `variants`: `normalized_integer_lines` met a
//! non-ASCII hexadecimal digit (Python's `int` accepts it): keep the Python.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, span};

type Text = Vec<char>;

fn esc(name: &[char]) -> String {
    super::escape(name).iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(20 <= rows.len() && rows.len() <= 200) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let normal = normalized_integer_lines(&lefts)?;
    let mut target: Text = vec![];
    for (i, l) in normal.iter().enumerate() {
        if i > 0 {
            target.push('\n');
        }
        target.extend_from_slice(l);
    }
    let observed = re(&format!(r"move \$a0, \$s0\njal ({IDENT})\naddiu \$a1, \$zero, 3")).search(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows {
        if r.0 != [' '] {
            changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
        }
    }
    let want: Vec<char> = "addiu $a1, $zero, 3".chars().collect();
    let Some(observed) = observed else { return Some(vec![]) };
    if !changes.iter().any(|c| c[0] == want && c[1].is_empty()) {
        return Some(vec![]);
    }
    let call: Text = group(&target, &observed, 1).to_vec();
    let jal: Text = format!("jal {}", call.iter().collect::<String>()).chars().collect();
    if !changes.iter().any(|c| c[0] == jal && c[1].is_empty()) {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let c = esc(&call);
    if re(&format!(r"\b{c}\b")).search(&blank(header), 0).is_some()
        || re(&format!(r"\bs32\s+{c}\s*\(\s*\)\s*;")).search(&part.clean[..part.opening], 0).is_none()
    {
        return Some(vec![]);
    }
    let body = part.body().to_vec();
    let calls = finditer(&re(&format!(r"\b{c}\s*\(\s*({IDENT})\s*\)")), &body, 0, body.len());
    if calls.len() != 1 || re(&format!(r"\b{c}\s*\(")).find_all(&body).len() != 1 {
        return Some(vec![]);
    }
    let at = part.opening + 1 + span(&calls[0], 1).1;
    Some(vec![("measured_constant_second_call_argument".into(), edit(source, &[(at, at, ", 3".chars().collect())]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_second_call_argument.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| {
                list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))
            }))
        }
        _ => None,
    }
}
