//! measured_nibble_tables.py: recover byte and halfword table widths from a nibble dispatch target.
//! Domain: `rows` are (marker, left, right) triples of str. `None` (`ni`, keep the Python): a hexadecimal operand with a
//! non-ASCII digit in `normalized_integer_lines`.
use super::integer_repair_support::{edit, view};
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
#[allow(dead_code)]
fn has(changes: &[Vec<Text>], a: &str, b: &str) -> bool {
    changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b))
}

fn contains(t: &[char], s: &str) -> bool { super::pattern_repairs::contains(t, s) }
/// `str.count`: non-overlapping occurrences.
fn count(t: &[char], s: &str) -> usize {
    let n = cs(s);
    let (mut i, mut c) = (0, 0);
    while i + n.len() <= t.len() { if t[i..i + n.len()] == n[..] { c += 1; i += n.len(); } else { i += 1; } }
    c
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(20..=45).contains(&rows.len()) { return none; }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate: Text = normalized_integer_lines(&rights)?.join(&'\n');
    if count(&target, "sll $v0, $v0, 1") != 3 || count(&candidate, "sll $v0, $a1, 3") != 2
        || !contains(&target, "andi $v1, $a0, 15") || !contains(&target, "srl $v0, $a0, 4") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() { return none; }
    part.end = end;
    let shp = shape(
        "u32 @upper; u8 @value; @value = *(&@bytes + M2C_FIELD(&@record, u8 *, 0)); @upper = @value >> 4; if ((@value & 0xF) == 6) { M2C_FIELD(&@record, u16 *, 5) = (u16) *(&@tablea + (@upper * 2)); } else { @outa = *(&@tableb + (@upper * 2)); } @outb = *(&@tablec + ((@value & 0xF) * 2));",
        &[]);
    let body = collapse(part.body());
    let head = slice(&part.clean, 0, part.opening);
    let d = shp.match_at(&body, 0);
    let (Some(d), true) = (d, re(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\)\s*$", esc(name))).search(head, 0).is_some()) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let keys = ["bytes", "record", "tablea", "tableb", "tablec"];
    let mut set: Vec<Text> = vec![];
    for k in keys { let v = dg(k); if !set.contains(&v) { set.push(v); } }
    if set.len() != keys.len() { return none; }
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for key in keys {
        let sym = dg(key);
        let sy = st(&sym);
        if re(&format!(r"\b{}\b", esc(&sym))).search(header, 0).is_some()
            || !contains(&target, &format!("%hi({sy})")) || !contains(&target, &format!("%lo({sy})")) { return none; }
        let Some(decl) = re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(&sym))).search(head, 0) else { return none };
        let (a, b) = (decl[0].unwrap(), decl[1].unwrap());
        if slice(source, a, b) != &head[a..b] { return none; }
        let kind = if key == "bytes" || key == "record" { "u8" } else { "u16" };
        edits.push((a, b, cs(&format!("extern {kind} {sy}[];"))));
    }
    for key in ["outa", "outb"] {
        let sym = dg(key);
        if !contains(&target, &format!("%hi({})", st(&sym)))
            || re(&format!(r"\bextern\s+u16\s+{}\s*;", esc(&sym))).search(head, 0).is_none() { return none; }
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") { return none; }
    let (v, by, rec) = (st(&dg("value")), st(&dg("bytes")), st(&dg("record")));
    let new_body = cs(&format!(
        "\n    u8 {v};\n\n    {v} = {by}[{rec}[0]];\n    if (({v} & 0xF) == 6) {{\n        *(u16 *) ({rec} + 5) = {ta}[{v} >> 4];\n    }} else {{\n        {oa} = {tb}[{v} >> 4];\n    }}\n    {ob} = {tc}[{v} & 0xF];\n",
        ta = st(&dg("tablea")), oa = st(&dg("outa")), tb = st(&dg("tableb")), ob = st(&dg("outb")), tc = st(&dg("tablec"))));
    edits.push((part.opening + 1, part.end - 1, new_body));
    Some(vec![("measured_nibble_tables".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_nibble_tables.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
