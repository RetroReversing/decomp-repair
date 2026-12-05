//! measured_kmc_flag_update.py: recover a bit update that KMC joins at a shared store.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, py_int, re, span};
use super::{cs, escape};

const FAMILY: &str = "measured_direct_flag_update";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None`: a non-ASCII hexadecimal digit reached
/// Python's `int` in `normalized_integer_lines`, or a literal does not fit an `i128` (keep the Python).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(Vec<char>, Vec<char>, Vec<char>)]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let none = Some(vec![]);
    if rows.len() != 19 && rows.len() != 22 {
        return none;
    }
    let lefts: Vec<Vec<char>> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Vec<char> = normalized_integer_lines(&lefts)?.join(&'\n');
    let target_rx = re(&format!(
        r"(?P<branch>bne \$v1, \$v0|beqz \$v0), \d+\naddiu \$v1, \$zero, -5\nlw \$v0, (?P<field>\d+)\(\$a0\)\nj (?P<name>{IDENT})\+\d+\nori \$v0, \$v0, 4\nlw \$v0, (?P=field)\(\$a0\)\nand \$v0, \$v0, \$v1\n(?:jr \$ra\nsw \$v0, (?P=field)\(\$a0\)|sw \$v0, (?P=field)\(\$a0\)\njr \$ra\nnop)"
    ));
    let target_hit = target_rx.search(&target, 0);
    let mut changes = vec![];
    for (tag, left, right) in rows {
        if tag.as_slice() != [' '] {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changes.push((n[0].clone(), n[1].clone()));
        }
    }
    let Some(hit) = target_hit else { return none };
    if group(&target, &hit, target_rx.names["name"]) != name
        || changes.len() != 4
        || !changes.iter().any(|(l, r)| *l == cs("addiu $v1, $zero, -5") && *r == cs("addiu $v0, $zero, -5"))
    {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return none };
    if end == 0 {
        return none;
    }
    part.end = end;
    let body = part.body().to_vec();
    let source_rx = re(&format!(
        r"(?P<set>(?P<value>{IDENT}) = M2C_FIELD\((?P<object>{IDENT}), s32 \*, (?P<field>{NUMBER})\) \| 4;)\s*\}}\s*else\s*\{{\s*(?P<clear>(?P=value) = M2C_FIELD\((?P=object), s32 \*, (?P=field)\) & ~4;)\s*\}}\s*(?P<store>M2C_FIELD\((?P=object), s32 \*, (?P=field)\) = (?P=value);)"
    ));
    let Some(draft) = source_rx.search(&body, 0) else { return none };
    let n = &source_rx.names;
    let g = |k: &str| group(&body, &draft, n[k]);
    let draft_field = integer(g("field"))?;
    let target_field = py_int(group(&target, &hit, target_rx.names["field"]), 10)?;
    if draft_field != target_field {
        return none;
    }
    let (value, object) = (esc(g("value")), esc(g("object")));
    if finditer(&re(&format!(r"\b{value}\b")), &body, 0, body.len()).len() != 4
        || re(&format!(r"\bs32 {value};")).search(&body, 0).is_none()
        || re(&format!(r"\bvoid {}\(void \*{object}\)\s*$", esc(name))).search(&part.clean[..part.opening], 0).is_none()
    {
        return none;
    }
    let field: Vec<char> = [cs("M2C_FIELD("), g("object").to_vec(), cs(", s32 *, "), g("field").to_vec(), cs(")")].concat();
    let start = part.opening + 1;
    let mut edits = vec![];
    for (key, tail) in [("set", " |= 4;"), ("clear", " &= ~4;"), ("store", "")] {
        let (a, b) = span(&draft, n[key]);
        let mut replacement = if tail.is_empty() { vec![] } else { field.clone() };
        replacement.extend_from_slice(&cs(tail));
        edits.push((start + a, start + b, replacement));
    }
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_flag_update.variants" => {
            let rows: Vec<_> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
