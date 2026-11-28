//! measured_halfword_switch.py: recover a halfword switch state addressed by a byte stride.
//! Domain: `rows` are (marker, left, right) triples; a hexadecimal operand with a non-ASCII digit makes
//! `normalized_integer_lines` answer `None` (the Python reads it in its own way), so `variants` answers `None` (`ni`).
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`; `None`: keep the Python (see the module note).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(50..=160).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let load = re(&format!(
        r"andi \$v1, \$a1, 65535\nsll \$v0, \$v1, 1\naddu \$v0, \$v0, \$v1\nsll \$v0, \$v0, 3\naddu \$v0, \$v0, \$v1\nsll \$v0, \$v0, 2\nlui \$v1, %hi\(({IDENT})\)\naddu \$v1, \$v1, \$v0\nlhu \$v1, %lo\(\1\)\(\$v1\)"
    ))
    .search(&target, 0);
    let store = re(&format!(
        r"addiu \$v0, \$zero, 1\nlui \$at, %hi\(({IDENT})\)\naddu \$at, \$at, \$v1\nj {IDENT}\+\d+\nsh \$v0, %lo\(\1\)\(\$at\)"
    ))
    .search(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    let (Some(load), Some(store)) = (load, store) else { return none };
    let table = st(group(&target, &load, 1));
    if group(&target, &load, 1) != group(&target, &store, 1)
        || !has("sll $v0, $v0, 2", "sll $v0, $v0, 4")
        || !has(&format!("sh $v0, %lo({table})($at)"), &format!("sw $v0, %lo({table})($at)"))
    {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    part.end = end;
    let mut decl_ctx = slice(&part.clean, 0, part.opening).to_vec();
    decl_ctx.extend_from_slice(header);
    if re(&format!(r"\bextern M2C_UNK {table}\s*;")).search(&decl_ctx, 0).is_none() {
        return none;
    }
    let body = part.body().to_vec();
    let expr = re(&format!(r"\*\(&{table} \+ \(\(({IDENT}) & 0xFFFF\) \* 0x64\)\)"));
    let hits = finditer(&expr, &body, 0, body.len());
    if hits.len() != 2 || group(&body, &hits[0], 1) != group(&body, &hits[1], 1) {
        return none;
    }
    let between = slice(&body, hits[0][1].unwrap(), hits[1][0].unwrap());
    if re(r"^\s*;\s*switch\s*\([^{}]+\)\s*\{\s*case 0:").search(between, 0).is_none() {
        return none;
    }
    if re(r"\s*=\s*1\s*;").match_at(slice_from(&body, hits[1][1].unwrap()), 0).is_none() {
        return none;
    }
    let arg = group(&body, &hits[0], 1).to_vec();
    let sig = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\b{}\([^{{;]*,\s*s32 {}\)\s*$", st(&escape(name)), st(&arg))).search(sig, 0).is_none() {
        return none;
    }
    let mut edits = vec![];
    for hit in &hits {
        let (s, e) = span(hit, 0);
        edits.push((
            part.opening + 1 + s,
            part.opening + 1 + e,
            cs(&format!("*(u16 *)((char *)&{table} + (({} & 0xFFFF) * 0x64))", st(&arg))),
        ));
    }
    Some(vec![("measured_halfword_switch_stride".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_halfword_switch.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
