//! measured_guarded_byte.py: recover a measured signed-byte check after a bounded cursor advance.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`, or a marker that Python's `int` rejects or that does not fit an `i128`.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{py_int, re, re_m, slice};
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

fn contains_re(p: &str, t: &[char]) -> bool { re(p).search(t, 0).is_some() }

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_re = re(&format!(
        r"jal (?P<callee>{IDENT})\nmove \$s1, \$a2\nmove \$a0, \$v0\nsltu \$v0, \$a0, \$s0\nbnez \$v0, \d+\naddiu \$v0, \$zero, (?P<marker>\d+)\nsb \$zero, \(\$s1\)\nj [^\n]+\nmove \$a0, \$s0\nlb \$v1, \(\$a0\)\nbne \$v1, \$v0, \d+\naddiu \$v0, \$zero, 1"));
    let Some(m) = target_re.search(&target, 0) else { return none };
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    if !has(&changes, "lb $v1, ($a0)", "lw $v1, ($a0)") { return none; }
    let Some(part) = view(source, name) else { return none };
    let shp = shape(
        "u32 @cursor; @cursor = @callee(); if (@cursor >= @end) { *@flag = 0; @cursor = @end; } else if (*(s32 *)@cursor == @marker) { *@flag = 0; } else { *@flag = 1; } return @cursor;",
        &["marker"]);
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let mg = |n: &str| named(&target_re, &target, &m, n).unwrap().to_vec();
    if dg("callee") != mg("callee") || integer(&dg("marker"))? != py_int(&mg("marker"), 10)? { return none; }
    let marker = integer(&dg("marker"))?;
    if !(0..=127).contains(&marker) { return none; }
    let (cursor, end, flag, callee) = (st(&dg("cursor")), st(&dg("end")), st(&dg("flag")), st(&dg("callee")));
    let sig_re = re(&format!(
        r"\bu32\s+{}\s*\(\s*s32\s+(?P<arg>{IDENT})\s*,\s*u32\s+{end}\s*,\s*s8\s*\*\s*{flag}\s*\)\s*$", esc(name)));
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = sig_re.search(head, 0) else { return none };
    let arg = named(&sig_re, head, &sig, "arg").unwrap().to_vec();
    let mut set: Vec<Text> = vec![];
    for v in [arg, dg("cursor"), dg("end"), dg("flag"), dg("callee")] { if !set.contains(&v) { set.push(v); } }
    if set.len() != 5 { return none; }
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{cursor}|{end}|{flag}|{callee})\b")).search(&context, 0).is_some() { return none; }
    let mut decl_ctx = head.to_vec();
    decl_ctx.push('\n');
    decl_ctx.extend_from_slice(header);
    if !contains_re(&format!(r"\bu32\s+{callee}\s*\(\s*\)\s*;"), &decl_ctx) { return none; }
    let pbody = part.body();
    let byte = re(&format!(r"\*\(s32\s*\*\)\s*{cursor}\b")).search(pbody, 0);
    let assignment = re(&format!(r"\b{cursor}\s*=\s*{end}\s*;")).search(pbody, 0);
    let (Some(byte), Some(assignment)) = (byte, assignment) else { return none };
    let start = part.opening + 1;
    let edits = [
        (start + byte[0].unwrap(), start + byte[1].unwrap(), cs(&format!("*(s8 *){cursor}"))),
        (start + assignment[0].unwrap(), start + assignment[1].unwrap(), cs(&format!("do {{ {cursor} = {end}; }} while (0);"))),
    ];
    Some(vec![("measured_guarded_byte".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_guarded_byte.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
