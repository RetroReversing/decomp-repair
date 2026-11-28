//! measured_kmc_list_count.py: restore a missing return counter in a simple linked-list walk.
//! Domain: `rows` are (marker, target, candidate) triples of str. A non-ASCII hexadecimal digit in a row's integer (Python's `int`
//! accepts it) makes `variants` answer `None` (keep the Python), as `mips::normalized_integer_lines` does.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{re, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name);
    let Some(part) = part else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let pat = format!(
        r"\s*void\s*\*\s*(?P<cursor>{IDENT})\s*;\s*(?P=cursor)\s*=\s*\*\s*(?P<head>{IDENT})\s*;\s*if\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*\{{\s*do\s*\{{\s*(?P<step>(?P=cursor)\s*=\s*M2C_FIELD\(\s*(?P=cursor)\s*,\s*void\s*\*\*\s*,\s*{NUMBER}\s*\)\s*;)\s*\}}\s*while\s*\(\s*(?P=cursor)\s*!=\s*NULL\s*\)\s*;\s*\}}\s*"
    );
    let body_text = part.body().to_vec();
    let Some(body) = fullmatch(&[&cs(&pat)], 0, &body_text) else { return Some(vec![]) };
    let head = grp(&body_text, &body, 2).unwrap().to_vec();
    let step_start = span(&body, 3).0;
    let esc_name: String = escape(name).iter().collect();
    let esc_head: String = escape(&head).iter().collect();
    let before = &part.clean[..part.opening];
    let definition = re(&format!(r"\bvoid\s+{esc_name}\s*\(\s*void\s*\*\*\s*{esc_head}\s*\)\s*$")).search(before, 0);
    let call = re(&format!(r"\b{esc_name}\s*\("));
    let Some(definition) = definition else { return Some(vec![]) };
    let dstart = definition[0].unwrap();
    if call.search(header, 0).is_some() || call.search(&part.clean[..dstart], 0).is_some() {
        return Some(vec![]);
    }
    let mut joined = part.clean.clone();
    joined.push('\n');
    joined.extend_from_slice(header);
    if re(r"\b__repair_count\b").search(&joined, 0).is_some() {
        return Some(vec![]);
    }
    let mut changed: Vec<(Text, Text)> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changed.push((n[0].clone(), n[1].clone()));
        }
    }
    if !changed.contains(&(cs("move $v0, $zero"), cs("nop"))) || !changed.contains(&(cs("addiu $v0, $v0, 1"), cs("nop"))) {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let edits: Vec<Edit> = vec![
        (dstart, dstart + 4, cs("u32")),
        (start, start, cs("\n    u32 __repair_count = 0;")),
        (start + step_start, start + step_start, cs("__repair_count++;\n            ")),
        (part.end - 1, part.end - 1, cs("    return __repair_count;\n")),
    ];
    Some(vec![(cs("measured_linked_list_count"), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_list_count.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
