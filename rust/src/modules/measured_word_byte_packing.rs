//! measured_word_byte_packing.py: widen a measured word argument split across four byte stores.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or an offset that Python's `int` rejects or that does not fit an `i128`.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::{named, named_span};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{py_int, re, re_m, slice, slice_from};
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
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(
        r"srl \$v0, \$a0, 8\nsb \$v0, (?P<eight>\d*)\(\$a1\)\nsrl \$v0, \$a0, 16\nsb \$a0, (?P<zero>\d*)\(\$a1\)\nsrl \$a0, \$a0, 24\nsb \$v0, (?P<sixteen>\d*)\(\$a1\)\njr \$ra\nsb \$a0, (?P<twentyfour>\d*)\(\$a1\)");
    let measured = target_re.search(&target, 0);
    let part = view(source, name);
    let (Some(measured), Some(part)) = (measured, part) else { return none };
    let shp = shape(
        "M2C_FIELD(@dst, s8 *, @offeight) = (s8) (@value >> 8); M2C_FIELD(@dst, u8 *, @offzero) = @value; M2C_FIELD(@dst, s8 *, @offsixteen) = (s8) (@value >> 0x10); M2C_FIELD(@dst, s8 *, @offtwentyfour) = (s8) (@value >> 0x18);",
        &["offeight", "offzero", "offsixteen", "offtwentyfour"]);
    let body = collapse(part.body());
    let Some(m) = shp.match_at(&body, 0) else { return none };
    let mg = |n: &str| named(&shp, &body, &m, n).unwrap().to_vec();
    let (value, dst) = (mg("value"), mg("dst"));
    if value == dst { return none; }
    let sig_re = re(&format!(
        r"\bvoid\s+{}\s*\(\s*(?P<type>u8)\s+{}\s*,\s*void\s*\*\s*{}\s*\)\s*$", esc(name), st(&value), st(&dst)));
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = sig_re.search(head, 0) else { return none };
    let mut outside: Text = slice(&part.clean, 0, sig[0].unwrap()).to_vec();
    outside.extend_from_slice(slice_from(&part.clean, part.end));
    outside.push('\n');
    outside.extend_from_slice(&blank(header));
    if re(&format!(r"\b{}\s*\(", esc(name))).search(&outside, 0).is_some() { return none; }
    let mut all: Text = source.to_vec();
    all.push('\n');
    all.extend_from_slice(header);
    let macros = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    for c in super::pattern_repairs::finditer(&macros, &all, 0, all.len()) {
        let t = &all[c[2].unwrap()..c[3].unwrap()];
        if t == value.as_slice() || t == dst.as_slice() || t == name { return none; }
    }
    for (suffix, key) in [("eight", "eight"), ("zero", "zero"), ("sixteen", "sixteen"), ("twentyfour", "twentyfour")] {
        let off = mg(&format!("off{suffix}"));
        let got = named(&target_re, &target, &measured, key).unwrap();
        let want = if got.is_empty() { 0 } else { py_int(got, 10)? };
        if integer(&off)? != want { return none; }
    }
    let (a, b) = named_span(&sig_re, &sig, "type").unwrap();
    Some(vec![("measured_word_byte_packing".to_string(), edit(source, &[(a, b, cs("u32"))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_word_byte_packing.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
