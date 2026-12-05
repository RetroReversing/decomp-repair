//! measured_kmc_byte_or.py: expose byte truncation before a measured complement-and-OR sequence.
//! Public: [`variants`]`(source, name, header, rows)`. `None` (`ni`) only where Python raises (a non-ASCII hexadecimal digit in
//! `normalized_integer_lines`, an `int` it rejects).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{finditer, group, py_int, re, span, re_m, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

/// `_statement(part, position)` of target_memory_repairs.
pub fn statement(part: &super::integer_repair_support::View, position: usize) -> bool {
    let prefix = rstrip(slice(&part.clean, part.opening + 1, position));
    match prefix.last() {
        None => true,
        Some(c) if ";{}".contains(*c) => true,
        _ => re(&format!(r"(?:^|[;{{}}])\s*{IDENT}\s*:$")).search(prefix, 0).is_some(),
    }
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let candidate = normalized_integer_lines(&rights)?;
    let starts = |p: &str| target.iter().any(|l| l.starts_with(&cs(p)));
    if !starts("nor ") || !starts("or ") {
        return none;
    }
    let mut masks: Vec<i128> = vec![];
    for (tag, left, _) in rows {
        if *tag == cs(" ") {
            continue;
        }
        for line in normalized_integer_lines(&[left.clone()])? {
            if let Some(m) = fullmatch(&[&cs(r"ori \$\w+, \$\w+, (\d+)")], 0, &line) {
                let value = py_int(group(&line, &m, 1), 10)?;
                if (128..=255).contains(&value) {
                    let want = format!(r"addiu \$\w+, \$zero, {}", value - 256);
                    if candidate.iter().any(|op| fullmatch(&[&cs(&want)], 0, op).is_some()) {
                        masks.push(value);
                    }
                }
            }
        }
    }
    if masks.is_empty() {
        return none;
    }
    let part = match view(source, name) {
        Some(p) => p,
        None => return none,
    };
    let field = format!(r"M2C_FIELD\s*\(\s*{IDENT}\s*,\s*u8\s*\*\s*,\s*{NUMBER}\s*\)");
    let assign = rx(
        &[&cs(&format!(
            r"\b(?P<out>{IDENT})\s*=\s*(?P<expr>{field}\s*\|\s*~\s*{field})\s*\|\s*(?P<mask>{NUMBER})\s*;"
        ))],
        0,
    );
    for hit in finditer(&assign, &part.clean, part.opening + 1, part.end - 1) {
        let k = |n: &str| assign.names[n];
        let mask = integer(group(&part.clean, &hit, k("mask")))?;
        if !masks.contains(&mask) || !statement(&part, hit[0].unwrap()) {
            continue;
        }
        let out = group(&part.clean, &hit, k("out")).to_vec();
        let mut both = header.to_vec();
        both.push('\n');
        both.extend_from_slice(source);
        let define = format!(r"^\s*#\s*define\s+{}\b", escape(&out).iter().collect::<String>());
        if declared(&part, &out, hit[0].unwrap(), header) != Some((cs("u8"), vec![])) || re_m(&define).search(&both, 0).is_some() {
            continue;
        }
        let (a, b) = span(&hit, k("expr"));
        let expression: String = slice(source, a, b).iter().collect();
        return Some(vec![("byte_or_complement_narrow".to_string(), edit(source, &[(a, b, cs(&format!("(u8)({expression})")))]))]);
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_or.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
