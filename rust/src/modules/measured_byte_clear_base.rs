//! measured_byte_clear_base.py: stage an indexed byte-clear base before the loop as the target does.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, find_text, finditer, group, re, slice, span};
use super::{cs, escape, rx};

type Text = Vec<char>;
pub use super::measured_kmc_split_table_index::Row;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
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

/// `variants(source, name, header, rows)`. `None`: Python's `normalized_integer_lines` reads a number in its own way
/// (a non-ASCII hexadecimal digit): keep the Python.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    if !(15..=30).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_lines(normalized_integer_lines(&lefts)?);
    let target_re = re(&r"move \$a1, \$zero\nandi \$a0, \$a0, 255\nlui \$v1, %hi\((@I)\)\naddiu \$v1, \$v1, %lo\(\1\)\nsll \$v0, \$a0, 3\nsubu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 1\naddu \$v1, \$v0, \$v1\nandi \$v0, \$a1, 255\naddu \$v0, \$v1, \$v0\nsb \$zero, \(\$v0\)".replace("@I", IDENT));
    let Some(witness) = target_re.search(&target, 0) else { return Some(vec![]) };
    let witness_table = group(&target, &witness, 1).to_vec();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let candidate = join_lines(normalized_integer_lines(&rights)?);
    if re(r"andi \$v0, \$v1, 255\naddu \$v0, \$a0, \$v0").search(&candidate, 0).is_none() {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__|__repair_base)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let source_re = rx(
        &[&cs(&r"(?P<init>(?P<index>@I)\s*=\s*0\s*;)\s*do\s*{\s*\*\(\(\(\s*(?P<arg>@I)\s*&\s*0xFF\s*\)\s*\*\s*0x[Ee]\s*\)\s*\+\s*(?P<table>@I)\s*\+\s*\(\s*(?P=index)\s*&\s*0xFF\s*\)\s*\)\s*=\s*0\s*;\s*(?P=index)\s*\+=\s*1\s*;\s*}\s*while\s*\(\s*\(u32\)\s*\(\s*(?P=index)\s*&\s*0xFF\s*\)\s*<\s*0x[Ee]U\s*\)\s*;".replace("@I", IDENT))],
        0,
    );
    let body = part.body().to_vec();
    let hits = finditer(&source_re, &body, 0, body.len());
    if hits.len() != 1 {
        return Some(vec![]);
    }
    let hit = &hits[0];
    let g = |n: &str| group(&body, hit, source_re.names[n]).to_vec();
    let (init, index, arg, table) = (g("init"), g("index"), g("arg"), g("table"));
    let before = slice(&part.clean, 0, part.opening);
    if table != witness_table
        || arg == index
        || re(&format!(r"\bvoid\s+{}\s*\(\s*s32\s+{}\s*\)\s*$", esc(name), esc(&arg))).search(before, 0).is_none()
        || re(&format!(r"\b{}\b", esc(&arg))).find_all(&body).len() != 1
        || re(&format!(r"\bs32\s+{}\s*;", esc(&index))).search(&body, 0).is_none()
        || re(&format!(r"\bextern\s+char\s+{}\s*\[\s*\]\s*;", esc(&table))).search(before, 0).is_none()
    {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (hs, he) = span(hit, 0);
    let original = slice(source, start + hs, start + he).to_vec();
    for bad in ["/*", "//", "#"] {
        if find_text(&original, &cs(bad), 0).is_some() {
            return Some(vec![]);
        }
    }
    let s = |t: &[char]| -> String { t.iter().collect() };
    let setup = cs(&format!(
        "{}\n    {} &= 0xFF;\n    do {{ __repair_base = {}; __repair_base += {} * 14; }} while (0);",
        s(&init), s(&arg), s(&table), s(&arg)
    ));
    let sub_re = re(&format!(
        r"\(\(\({}\s*&\s*0xFF\)\s*\*\s*0x[Ee]\)\s*\+\s*{}\s*\+\s*\({}\s*&\s*0xFF\)\)",
        esc(&arg), esc(&table), esc(&index)
    ));
    let mut replacement = sub(&sub_re, &original, &cs(&format!("(__repair_base + ({} & 0xFF))", s(&index))));
    if replacement == original {
        return Some(vec![]);
    }
    if let Some(at) = find_text(&replacement, &init, 0) {
        let mut r = replacement[..at].to_vec();
        r.extend_from_slice(&setup);
        r.extend_from_slice(&replacement[at + init.len()..]);
        replacement = r;
    }
    let fixed = edit(source, &[(start, start, cs("\n    char *__repair_base;")), (start + hs, start + he, replacement)]);
    Some(vec![(cs("measured_byte_clear_base"), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_byte_clear_base.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
