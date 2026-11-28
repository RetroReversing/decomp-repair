//! measured_kmc_field_pointer.py: keep a field pointer live across the observed KMC branch and call.
//! Domain: `rows` are (marker, left, right) triples; a hexadecimal operand with a non-ASCII digit makes
//! `normalized_integer_lines` answer `None` (the Python reads it in its own way), so `variants` answers `None` (`ni`).
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span};
use super::wave3_m_util::count_sub;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `None`: keep the Python (see the module note).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 30 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    if re(r"\baddiu \$s1, \$v1, 4\b").search(&target, 0).is_none()
        || re(r"(?m)^jal ").search(&target, 0).is_none()
        || count_sub(&target, &cs("sb $zero, 7($s1)")) != 2
        || !has("sb $zero, 7($s1)", "sb $zero, 11($s1)")
        || !has("addiu $s1, $v1, 4", "slti $v0, $a0, 4")
    {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    part.end = end;
    let body = part.body().to_vec();
    let field = re(&format!(r"M2C_FIELD\((\(\s*({IDENT})\s*\+\s*4\s*\)),\s*s8\s*\*,\s*7\s*\)")).search(&body, 0);
    let Some(field) = field else { return none };
    if re(r"\bvolatile\b|\b__repair_field_ptr\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let base = group(&body, &field, 2).to_vec();
    let b = esc(&base);
    if re(&format!(r"\bvoid\s*\*\s*{b}\s*;")).search(&body, 0).is_none() {
        return none;
    }
    let assigns = finditer(&re(&format!(r"\b{b}\s*=\s*M2C_FIELD\([^;]+\);")), &body, 0, body.len());
    if assigns.len() != 1 {
        return none;
    }
    let a_end = assigns[0][1].unwrap();
    let f_start = field[0].unwrap();
    if a_end >= f_start
        || re(&format!(r"\b{b}\s*(?:[+*/&|^-]?=|\+\+|--)")).search(slice_from(&body, a_end), 0).is_some()
        || re(&format!(r"(?:&|\+\+|--)\s*{b}\b")).search(&body, 0).is_some()
        || re(r"\b[A-Za-z_]\w*\s*\(").search(slice(&body, a_end, f_start), 0).is_none()
    {
        return none;
    }
    let start = part.opening + 1;
    let (ad_s, ad_e) = span(&field, 1);
    let fixed = edit(
        source,
        &[
            (start, start, cs("\n    void *__repair_field_ptr;")),
            (start + a_end, start + a_end, cs(&format!("\n    __repair_field_ptr = {} + 4;", base.iter().collect::<String>()))),
            (start + ad_s, start + ad_e, cs("__repair_field_ptr")),
        ],
    );
    Some(vec![("measured_live_field_pointer".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_field_pointer.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
