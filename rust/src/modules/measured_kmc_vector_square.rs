//! measured_kmc_vector_square.py: recover directly squared vector fields when KMC schedules later reads early.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`.
use super::integer_repair_support::{edit, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, slice};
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

const TARGET: &str = "lw $v0, ($a0)\nmult $v0, $v0\nmflo $v0\nsw $v0, ($a1)\nnop\nlw $v0, 4($a0)\nmult $v0, $v0\nmflo $v0\nsw $v0, 4($a1)\nnop\nlw $v0, 8($a0)\nmult $v0, $v0\nmflo $v0\nnop\nnop\njr $ra\nsw $v0, 8($a1)";

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 20 { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    if target != cs(TARGET) || !has(&changes, "", "nop") || !has(&changes, "lw $v0, 4($a0)", "") || !has(&changes, "lw $v0, 8($a0)", "") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    part.end = end;
    let shp = shape(
        "s32 @first; s32 @second; s32 @third; @first = M2C_FIELD(@src, s32 *, 0); M2C_FIELD(@dst, s32 *, 0) = (s32) (@first * @first); @second = M2C_FIELD(@src, s32 *, 4); M2C_FIELD(@dst, s32 *, 4) = (s32) (@second * @second); @third = M2C_FIELD(@src, s32 *, 8); M2C_FIELD(@dst, s32 *, 8) = (s32) (@third * @third);",
        &[]);
    let body = collapse(part.body());
    let d = shp.match_at(&body, 0);
    let sig_re = re(&format!(r"\bvoid {}\(void \*({IDENT}), void \*({IDENT})\)\s*$", esc(name)));
    let sig = sig_re.search(slice(&part.clean, 0, part.opening), 0);
    let (Some(d), Some(sig)) = (d, sig) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let sg = |k: usize| slice(&part.clean, sig[2 * k].unwrap(), sig[2 * k + 1].unwrap()).to_vec();
    let mut set: Vec<Text> = vec![];
    for k in ["first", "second", "third", "src", "dst"] { let v = dg(k); if !set.contains(&v) { set.push(v); } }
    if sg(1) != dg("src") || sg(2) != dg("dst") || set.len() != 5
        || re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() { return none; }
    let mut lines = vec![];
    for offset in [0, 4, 8] {
        let field = format!("M2C_FIELD({}, s32 *, {offset})", st(&dg("src")));
        lines.push(format!("    M2C_FIELD({}, s32 *, {offset}) = (s32) ({field} * {field});", st(&dg("dst"))));
    }
    let new_body = cs(&format!("\n{}\n", lines.join("\n")));
    let fixed = edit(source, &[(part.opening + 1, part.end - 1, new_body)]);
    Some(vec![("measured_direct_vector_squares".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_vector_square.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
