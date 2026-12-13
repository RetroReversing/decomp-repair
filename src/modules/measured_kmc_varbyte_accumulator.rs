//! measured_kmc_varbyte_accumulator.py: a full-width accumulator and return for a variable-byte decoder.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{group, re};
use super::wave5_l_util::*;
use super::cs;

fn lines(v: &[&[char]]) -> Option<Vec<Text>> {
    normalized_integer_lines(&v.iter().map(|x| x.to_vec()).collect::<Vec<_>>())
}

/// `variants(source, name, header, rows)`. `None`: `normalized_integer_lines` met a non-ASCII hex digit (keep the Python).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(15..=35).contains(&rows.len()) {
        return Some(vec![]);
    }
    let mut changed = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] {
            changed.push(lines(&[left, right])?);
        }
    }
    let t = |a: &str, b: &str| vec![cs(a), cs(b)];
    if !changed.contains(&t("addu $a0, $a0, $v0", "or $a0, $a0, $v0")) || !changed.contains(&t("move $v0, $a0", "andi $v0, $a0, 255")) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let update = re(&format!(
        r"\b(?P<acc>{IDENT})\s*=\s*\(\s*(?P=acc)\s*<<\s*7\s*\)\s*\+\s*\(\s*(?P<byte>{IDENT})\s*&\s*0[xX]7[fF]\s*\)\s*;"
    ));
    let body = part.body();
    let matches = update.find_all(body);
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let acc = esc(group(body, &matches[0], 1));
    let declaration = re(&format!(r"\bu8\s+{acc}\s*;")).find_all(body);
    let returned = re(&format!(r"\breturn\s+{acc}\s*;")).find_all(body);
    let n = esc(name);
    let before = &part.clean[..part.opening];
    let signature = re(&format!(r"\bu8\s+{n}\s*\([^;{{}}]*\)\s*$")).search(before, 0);
    let Some(signature) = signature else { return Some(vec![]) };
    let sig_start = signature[0].unwrap();
    let mut hay = header.to_vec();
    hay.push('\n');
    hay.extend_from_slice(&part.clean[..sig_start]);
    if declaration.len() != 1
        || returned.len() != 1
        || re(&format!(r"\b{n}\s*\(")).search(&hay, 0).is_some()
        || re(&format!(r"(?&)\s*{acc}\b")).search(body, 0).is_some()
    {
        return Some(vec![]);
    }
    let left_rows: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&left_rows)?;
    if !["sll $a0, $a0, 7", "andi $v0, $v1, 127"].iter().all(|l| target.contains(&cs(l))) {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let decl_start = declaration[0][0].unwrap();
    let u32_ = cs("u32");
    let fixed = edit(source, &[(sig_start, sig_start + 2, u32_.clone()), (start + decl_start, start + decl_start + 2, u32_)]);
    Some(vec![("measured_varbyte_accumulator".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_varbyte_accumulator.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])))),
        _ => None,
    }
}
