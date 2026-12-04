//! measured_kmc_byte_global_pointer.py: keep the address of a byte global for an observed KMC update and call.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or a number `int` rejects or that does not fit an `i128`.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::jutil::named;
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

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 13 { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"(?:addiu \$sp, \$sp, -24\nsw \$ra, 16\(\$sp\)\nlui \$v1, %hi\((?P<global>{IDENT})\)\naddiu \$v1, \$v1, %lo\((?P=global)\)\nlbu \$v0, \(\$v1\)\naddiu \$v0, \$v0, -(?P<amount>\d+)\nsb \$v0, \(\$v1\)\njal (?P<call>{IDENT})\naddiu \$a0, \$zero, (?P<argument>\d+)\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24)\Z"));
    let observed = target_re.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    let Some(o) = observed else { return none };
    let g = |n: &str| named(&target_re, &target, &o, n).unwrap().to_vec();
    let (o_global, o_amount, o_call, o_arg) = (g("global"), g("amount"), g("call"), g("argument"));
    let want = cs(&format!("addiu $v1, $v1, %lo({})", st(&o_global)));
    if !changes.iter().any(|c| c.len() == 2 && c[0] == want && c[1].is_empty()) { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    part.end = end;
    let shp = shape("@global -= @amount; @call(@argument);", &["amount", "argument"]);
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let (dglobal, damount, dcall, darg) = (dg("global"), dg("amount"), dg("call"), dg("argument"));
    if dglobal != o_global || dcall != o_call { return none; }
    if integer(&damount)? != py_int(&o_amount, 10)? { return none; }
    if integer(&darg)? != py_int(&o_arg, 10)? { return none; }
    let sig = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bextern\s+u8\s+{}\s*;", esc(&dglobal))).search(sig, 0).is_none()
        || re(&format!(r"\bvoid {}\(void\)\s*$", esc(name))).search(sig, 0).is_none()
        || re(r"\bvolatile\b|\b__repair_byte_ptr\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let new_body = cs(&format!(
        "\n    u8 *__repair_byte_ptr;\n\n    __repair_byte_ptr = &{g};\n    *__repair_byte_ptr -= {a};\n    {c}({r});\n",
        g = st(&dglobal), a = st(&damount), c = st(&dcall), r = st(&darg)));
    let fixed = edit(source, &[(part.opening + 1, part.end - 1, new_body)]);
    Some(vec![("measured_byte_global_pointer".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_global_pointer.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
