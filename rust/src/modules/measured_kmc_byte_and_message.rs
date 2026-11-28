//! measured_kmc_byte_and_message.py: two KMC byte and stack-pointer scheduling repairs from measured mismatches.
use super::adjacent_halfword_fields::int_base0;
use super::cs;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, find_text, group, re, slice};

type Row = (Vec<char>, Vec<char>, Vec<char>);

/// `str.replace(old, new)` for a non-empty `old`.
fn replace_all(t: &[char], old: &[char], new: &[char]) -> Vec<char> {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if i + old.len() <= t.len() && t[i..i + old.len()] == *old {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `None` when Python raises or `normalized_integer_lines` keeps the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let lefts: Vec<Vec<char>> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let mut target: Vec<char> = vec![];
    for (i, line) in normalized_integer_lines(&lefts)?.iter().enumerate() {
        if i > 0 {
            target.push('\n');
        }
        target.extend_from_slice(line);
    }
    let mut changed: Vec<Vec<Vec<char>>> = vec![];
    for (tag, left, right) in rows {
        if tag.as_slice() != [' '] {
            changed.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changed.iter().any(|c| c[0] == cs(a) && c[1] == cs(b));
    let mut result = vec![];
    let clean = &part.clean;
    let body = part.body();
    let load = re(&format!(r"lbu (\$\w+), %lo\(({IDENT})\)\(\$\w+\)"));
    for m in finditer(&load, &target, 0, target.len()) {
        let (reg, symbol) = (group(&target, &m, 1), group(&target, &m, 2));
        let r: String = reg.iter().collect();
        if !has("", &format!("sll {r}, {r}, 24")) || !has("", &format!("sra {r}, {r}, 24")) {
            continue;
        }
        let sym = esc(symbol);
        let Some(decl) = re(&format!(r"\bextern\s+char\s+{sym}\s*\[\s*\]\s*;")).search(&clean[..part.opening], 0) else { continue };
        let word = re(&format!(r"\b{sym}\b"));
        if word.search(header, 0).is_some() || word.search(body, 0).is_none() {
            continue;
        }
        let matched = slice(clean, decl[0].unwrap(), decl[1].unwrap());
        let pos = decl[0].unwrap() + find_text(matched, &cs("char"), 0).unwrap();
        result.push((cs("measured_unsigned_byte_array"), edit(source, &[(pos, pos, cs("unsigned "))])));
    }
    if rows.len() != 25 || changed.len() != 8 {
        return Some(result);
    }
    let required = [
        ("", "andi $v0, $v0, 65534"),
        ("", "sh $v0, 14($s0)"),
        ("lw $v1, 16($sp)", "lw $v0, 16($sp)"),
        ("andi $v0, $v0, 65534", ""),
        ("sh $v0, 14($s0)", "nop"),
    ];
    if !required.iter().all(|(a, b)| has(a, b)) {
        return Some(result);
    }
    let pattern = re(&format!(
        r"(?P<call>{IDENT}\([^;]*&(?P<slot>{IDENT})\s*,\s*1\s*\);)\s*(?P<clear>M2C_FIELD\((?P<arg>{IDENT}), u16 \*, (?P<offset>{NUMBER})\) = \(u16\) \(M2C_FIELD\((?P=arg), u16 \*, (?P=offset)\) & 0xFFFE\);)\s*if \((?P=slot) == NULL\) \{{ goto (?P<label>{IDENT}); \}}\s*return \*(?P=slot);"
    ));
    let Some(hit) = pattern.search(body, 0) else { return Some(result) };
    if int_base0(group(body, &hit, 5))? != 14 {
        return Some(result);
    }
    let slot = group(body, &hit, 2);
    let s = esc(slot);
    if re(&format!(r"\b{s}\b")).find_all(body).len() != 4
        || re(&format!(r"\bs32\s*\*{s}\s*;")).search(body, 0).is_none()
        || re(r"\bvolatile\b|\b__repair_message\b").search(clean, 0).is_some()
    {
        return Some(result);
    }
    let start = part.opening + 1;
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let whole = slice(body, hs, he);
    let clear = group(body, &hit, 3);
    let mut replacement = cs("__repair_message = ");
    replacement.extend_from_slice(slot);
    replacement.extend(cs(";\n    "));
    replacement.extend_from_slice(clear);
    let mut text = replace_all(whole, clear, &replacement);
    let mut old = cs("if (");
    old.extend_from_slice(slot);
    old.extend(cs(" == NULL)"));
    text = replace_all(&text, &old, &cs("if (__repair_message == NULL)"));
    let mut old = cs("return *");
    old.extend_from_slice(slot);
    old.push(';');
    text = replace_all(&text, &old, &cs("return *__repair_message;"));
    let fixed = edit(source, &[(start, start, cs("\n    s32 *__repair_message;")), (start + hs, start + he, text)]);
    result.push((cs("measured_stack_message_schedule"), fixed));
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_byte_and_message.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
