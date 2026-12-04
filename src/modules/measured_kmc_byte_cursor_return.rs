//! measured_kmc_byte_cursor_return.py: advance a byte cursor at its read when the target schedules it early.
//! Domain: `rows` are (marker, left, right) triples; a hexadecimal operand with a non-ASCII digit makes
//! `normalized_integer_lines` answer `None` (the Python reads it in its own way), so `variants` answers `None` (`ni`).
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`; `None`: keep the Python (see the module note).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let body = part.body().to_vec();
    let read = re(&format!(r"\b({IDENT})\s*=\s*\*\s*({IDENT})\s*;"));
    let hits = finditer(&read, &body, 0, body.len());
    if hits.len() != 1 {
        return none;
    }
    let hit = &hits[0];
    let byte = group(&body, hit, 1).to_vec();
    let cursor_t = group(&body, hit, 2).to_vec();
    let hit_end = hit[1].unwrap();
    let cursor = esc(&cursor_t);
    let sig = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\b(?:u8|unsigned\s+char)\s*\*\s*{cursor}\b")).search(sig, 0).is_none() {
        return none;
    }
    let rets = finditer(&re(&format!(r"\breturn\s+{cursor}\s*\+\s*1\s*;")), &body, 0, body.len());
    if rets.len() != 1 || rets[0][0].unwrap() <= hit_end {
        return none;
    }
    let (rs, re_) = span(&rets[0], 0);
    let word = re(&format!(r"\b{cursor}\b"));
    if word.search(slice(&body, hit_end, rs), 0).is_some()
        || word.find_all(&body).len() != 2
        || re(&format!(r"\b(?:u8|unsigned\s+char)\s+{}\s*\[", esc(&byte))).search(&body, 0).is_some()
    {
        return none;
    }
    let mut changed: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            changed.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changed.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    if !has("addiu $a1, $a1, 1", "") || !has("move $v0, $a1", "addiu $v0, $a1, 1") {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    if !target.contains(&cs("lbu $v0, ($a1)")) && !target.contains(&cs("lbu $v0, 0($a1)")) {
        return none;
    }
    let start = part.opening + 1;
    let fixed = edit(
        source,
        &[
            (start + hit_end - 1, start + hit_end - 1, cs("++")),
            (start + rs, start + re_, cs(&format!("return {};", st(&cursor_t)))),
        ],
    );
    let _ = slice_from;
    Some(vec![("measured_byte_cursor_return".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_cursor_return.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
