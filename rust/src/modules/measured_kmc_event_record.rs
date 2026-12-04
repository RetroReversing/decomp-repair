//! measured_kmc_event_record.py: recover an event record when separately guessed stack locals lose two bytes.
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
    let target_re = re(&format!(
        r"(?:addiu \$sp, \$sp, -40\naddiu \$v0, \$zero, (?P<code>\d+)\naddiu \$a0, \$a0, (?P<queue>\d+)\nsb \$a1, 20\(\$sp\)\naddiu \$a1, \$sp, 16\nsb \$a2, 21\(\$sp\)\nmove \$a2, \$zero\nsw \$ra, 32\(\$sp\)\njal (?P<post>{IDENT})\nsh \$v0, 16\(\$sp\)\nlw \$ra, 32\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 40)\Z"));
    let hit = target_re.match_at(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] { changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?); }
    }
    let Some(hit) = hit else { return none };
    if !has(&changes, "sb $a1, 20($sp)", "") || !has(&changes, "sb $a2, 21($sp)", "") { return none; }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return none };
    part.end = end;
    let shp = shape("s16 @event; s8 @first; s8 @second; @first = @argone; @second = @argtwo; @event = @code; @post(@queue + @offset, &@event, 0);", &["code", "offset"]);
    let body = collapse(part.body());
    let Some(d) = shp.match_at(&body, 0) else { return none };
    let dg = |n: &str| named(&shp, &body, &d, n).unwrap().to_vec();
    let hg = |n: &str| named(&target_re, &target, &hit, n).unwrap().to_vec();
    if dg("post") != hg("post") { return none; }
    if integer(&dg("code"))? != py_int(&hg("code"), 10)? { return none; }
    if integer(&dg("offset"))? != py_int(&hg("queue"), 10)? { return none; }
    if re(r"\b__repair_event\b").search(&part.clean, 0).is_some() { return none; }
    let sig_re = re(&format!(r"\bvoid {}\(s32 ({IDENT}), s8 ({IDENT}), s8 ({IDENT})\)\s*$", esc(name)));
    let Some(sig) = sig_re.search(slice(&part.clean, 0, part.opening), 0) else { return none };
    let sg = |k: usize| slice(&part.clean, sig[2 * k].unwrap(), sig[2 * k + 1].unwrap()).to_vec();
    if sg(1) != dg("queue") || sg(2) != dg("argone") || sg(3) != dg("argtwo") { return none; }
    let new_body = cs(&format!(
        "\n    struct {{ s16 code; s16 pad; s8 first; s8 second; s8 tail[4]; }} __repair_event;\n\n    __repair_event.first = {a1};\n    __repair_event.second = {a2};\n    __repair_event.code = {code};\n    {post}({queue} + {off}, &__repair_event.code, 0);\n",
        a1 = st(&dg("argone")), a2 = st(&dg("argtwo")), code = st(&dg("code")), post = st(&dg("post")), queue = st(&dg("queue")), off = st(&dg("offset"))));
    let fixed = edit(source, &[(part.opening + 1, part.end - 1, new_body)]);
    Some(vec![("measured_stack_event_record".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_event_record.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
