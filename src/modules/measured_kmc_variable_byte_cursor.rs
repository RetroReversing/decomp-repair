//! measured_kmc_variable_byte_cursor.py: recover a KMC input cursor for a one- or two-byte value.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or a number `int` rejects or that does not fit an `i128`.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, py_int, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }
fn collapse(t: &[char]) -> Text {
    let s: String = t.iter().collect();
    s.split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().collect()
}
fn has(changes: &[Vec<Text>], a: &str, b: &str) -> bool {
    changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b))
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 13 { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(
        r"(?:lbu \$a2, \(\$a1\)\nandi \$v0, \$a2, 128\nbeqz \$v0, 36\naddiu \$a1, \$a1, 1\nlbu \$v1, \(\$a1\)\naddiu \$a1, \$a1, 1\nandi \$v0, \$a2, 127\nsll \$v0, \$v0, 8\nor \$a2, \$v1, \$v0\nsh \$a2, (?P<field>\d+)\(\$a0\)\njr \$ra\nmove \$v0, \$a1)\Z");
    let observed = target_re.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    let Some(o) = observed else { return none };
    if !has(&changes, "addiu $a1, $a1, 1", "addiu $a3, $a1, 1") || !has(&changes, "addiu $a1, $a1, 1", "") { return none; }
    let ofield = named(&target_re, &target, &o, "field").unwrap().to_vec();
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    part.end = end;
    let shp = shape(
        "short @value; void *@cursor; @value = M2C_FIELD(@input, u8 *, 0); @cursor = @input + 1; if (@value & 0x80) { @cursor += 1; @value = M2C_FIELD(@input, u8 *, 1) | ((@value & 0x7F) << 8); } M2C_FIELD(@dest, s16 *, @field) = (s16) @value; return @cursor;",
        &["field"]);
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    if integer(&dg("field"))? != py_int(&ofield, 10)? { return none; }
    let sig_re = re(&format!(r"\bvoid \*{}\(void \*({IDENT}), void \*({IDENT})\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(slice(&part.clean, 0, part.opening), 0) else { return none };
    let sg = |k: usize| slice(&part.clean, sig[2 * k].unwrap(), sig[2 * k + 1].unwrap()).to_vec();
    let mut set: Vec<Text> = vec![];
    for k in ["dest", "input", "cursor", "value"] { let v = dg(k); if !set.contains(&v) { set.push(v); } }
    if sg(1) != dg("dest") || sg(2) != dg("input") || set.len() != 4
        || re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() { return none; }
    let (dest, cursor, value) = (st(&dg("dest")), st(&dg("input")), st(&dg("value")));
    let new_body = cs(&format!(
        "\n    short {value};\n\n    {value} = *{cursor}++;\n    if ({value} & 0x80) {{\n        {value} = *{cursor}++ | (({value} & 0x7F) << 8);\n    }}\n    M2C_FIELD({dest}, s16 *, {f}) = (s16) {value};\n    return {cursor};\n", f = st(&dg("field"))));
    let second_type = sig[4].unwrap() - 6;
    let fixed = edit(source, &[(second_type, second_type + 4, cs("u8")), (part.opening + 1, part.end - 1, new_body)]);
    Some(vec![("measured_variable_byte_cursor".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_variable_byte_cursor.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
