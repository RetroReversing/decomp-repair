//! measured_kmc_two_byte_reader.py: recover ordered pointer updates in an evidenced two-byte reader.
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
    if rows.len() != 12 { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(
        r"(?:lw \$a1, (?P<field>\d+)\(\$a0\)\naddiu \$v0, \$a1, 1\nsw \$v0, (?P=field)\(\$a0\)\nlbu \$v0, \(\$a1\)\naddiu \$v1, \$a1, 2\nsw \$v1, (?P=field)\(\$a0\)\nlbu \$v1, 1\(\$a1\)\nsll \$v0, \$v0, 8\nor \$v0, \$v0, \$v1\nsll \$v0, \$v0, 16\njr \$ra\nsra \$v0, \$v0, 16)\Z");
    let observed = target_re.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    let Some(o) = observed else { return none };
    let ofield = named(&target_re, &target, &o, "field").unwrap().to_vec();
    if !has(&changes, "addiu $v1, $a1, 2", "") || !has(&changes, &format!("sw $v1, {}($a0)", st(&ofield)), "") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    part.end = end;
    let shp = shape(
        "void *@pointer; @pointer = M2C_FIELD(@arg, void **, @field); M2C_FIELD(@arg, void **, @field) = (void *) (@pointer + 2); M2C_FIELD(@arg, void **, @field) = (void *) (@pointer + 1); return (s16) ((M2C_FIELD(@pointer, u8 *, 0) << 8) | M2C_FIELD(@pointer, u8 *, 1));",
        &["field"]);
    let body = collapse(part.body());
    let d = shp.match_at(&body, 0);
    let sig_re = re(&format!(r"\bs16 {}\(void \*({IDENT})\)\s*$", esc(name)));
    let sig = sig_re.search(slice(&part.clean, 0, part.opening), 0);
    let (Some(d), Some(sig)) = (d, sig) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let sarg = slice(&part.clean, sig[2].unwrap(), sig[3].unwrap());
    if sarg != dg("arg").as_slice() { return none; }
    if integer(&dg("field"))? != py_int(&ofield, 10)? { return none; }
    if dg("arg") == dg("pointer")
        || re(r"\bvolatile\b|\b__repair_first\b|\b__repair_second\b").search(&part.clean, 0).is_some() { return none; }
    let (arg, pointer, field) = (st(&dg("arg")), st(&dg("pointer")), st(&dg("field")));
    let ptrfield = format!("M2C_FIELD({arg}, void **, {field})");
    let new_body = cs(&format!(
        "\n    void *{pointer};\n    s32 __repair_first;\n    s32 __repair_second;\n\n    {pointer} = {ptrfield};\n    {ptrfield} = (void *) ({pointer} + 1);\n    __repair_first = M2C_FIELD({pointer}, u8 *, 0);\n    {ptrfield} = (void *) ({pointer} + 2);\n    __repair_second = M2C_FIELD({pointer}, u8 *, 1);\n    return (s16) ((__repair_first << 8) | __repair_second);\n"));
    let fixed = edit(source, &[(part.opening + 1, part.end - 1, new_body)]);
    Some(vec![("measured_two_byte_reader_order".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_two_byte_reader.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
