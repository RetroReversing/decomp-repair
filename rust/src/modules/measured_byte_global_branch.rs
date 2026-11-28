//! measured_byte_global_branch.py: a byte global's addressed branch update recovered from MIPS instructions.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, py_int, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
pub use super::measured_kmc_split_table_index::Row;

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

fn join_lines(lines: Vec<Text>) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `str.rstrip('uUlL')`.
fn rstrip_suffix(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && matches!(t[e - 1], 'u' | 'U' | 'l' | 'L') {
        e -= 1;
    }
    &t[..e]
}

/// `variants(source, name, header, rows)`. `None`: Python's `normalized_integer_lines` or `int` would read a number in
/// its own way (a non-ASCII hexadecimal digit, a value beyond 128 bits): keep the Python.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    if !(10..=20).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_lines(normalized_integer_lines(&lefts)?);
    let witness_re = super::rx(
        &[&cs(&format!(
            r"(?:lui \$v1, %hi\((?P<global>{IDENT})\)\naddiu \$v1, \$v1, %lo\((?P=global)\)\nlbu \$v0, \(\$v1\)\nsltiu \$v0, \$v0, (?P<limit>\d+)\nbeqz \$v0, [^\n]+\naddiu \$v0, \$zero, (?P=limit)\nlbu \$v0, \(\$v1\)\naddiu \$v0, \$v0, (?P<increment>\d+)\njr \$ra\nsb \$v0, \(\$v1\))\Z"
        ))],
        0,
    );
    let Some(w) = witness_re.match_at(&target, 0) else { return Some(vec![]) };
    let wg = |n: &str| group(&target, &w, witness_re.names[n]);
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = join_lines(normalized_integer_lines(&rights)?);
    let wglobal: String = wg("global").iter().collect();
    if !contains(&candidate, &format!("lui $v0, %hi({wglobal})")) || !contains(&candidate, &format!("sb $v1, %lo({wglobal})($at)")) {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_byte_ptr)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let draft_re = super::rx(
        &[&cs(&format!(
            r"(?:\s*u8\s+(?P<local>{IDENT})\s*;\s*(?P=local)\s*=\s*(?P<limit>{NUMBER})\s*;\s*if\s*\(\s*\(u8\)\s*(?P<global>{IDENT})\s*<\s*(?P<test>{NUMBER})[uU]?\s*\)\s*{{\s*(?P=local)\s*=\s*(?P=global)\s*\+\s*(?P<increment>{NUMBER})\s*;\s*}}\s*(?P=global)\s*=\s*(?P=local)\s*;\s*)\Z"
        ))],
        0,
    );
    let body = part.body();
    let Some(d) = draft_re.match_at(body, 0) else { return Some(vec![]) };
    let dg = |n: &str| group(body, &d, draft_re.names[n]);
    if dg("global") != wg("global") {
        return Some(vec![]);
    }
    let (wlimit, wincrement) = (py_int(wg("limit"), 10)?, py_int(wg("increment"), 10)?);
    // Python evaluates these left to right and stops at the first that fails
    if integer(dg("limit"))? != wlimit {
        return Some(vec![]);
    }
    if integer(dg("test"))? != wlimit || integer(dg("increment"))? != wincrement {
        return Some(vec![]);
    }
    let esc_name: String = escape(name).iter().collect();
    let before = slice(&part.clean, 0, part.opening);
    if !(0 < wlimit && wlimit <= 255)
        || re(&format!(r"\bvoid\s+{esc_name}\s*\(\s*void\s*\)\s*$")).search(before, 0).is_none()
        || re(&format!(r"\bextern\s+u8\s+{wglobal}\s*;")).search(before, 0).is_none()
    {
        return Some(vec![]);
    }
    let original = slice(source, part.opening + 1, part.end - 1);
    if contains(original, "/*") || contains(original, "//") || contains(original, "#") {
        return Some(vec![]);
    }
    let (local, limit_raw, increment) = (dg("local"), dg("limit"), dg("increment"));
    let limit: String = rstrip_suffix(limit_raw).iter().collect();
    let (local, limit_raw, increment): (String, String, String) =
        (local.iter().collect(), limit_raw.iter().collect(), increment.iter().collect());
    let body_text = format!(
        "\n    u8 *__repair_byte_ptr;\n    u8 {local};\n\n    __repair_byte_ptr = &{wglobal};\n    if (*__repair_byte_ptr >= {limit}U) {{\n        {local} = {limit_raw};\n    }} else {{\n        {local} = *__repair_byte_ptr + {increment};\n    }}\n    *__repair_byte_ptr = {local};\n"
    );
    Some(vec![(cs("measured_byte_global_branch"), edit(source, &[(part.opening + 1, part.end - 1, cs(&body_text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_global_branch.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
