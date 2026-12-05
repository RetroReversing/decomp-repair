//! target_indexed_base_reread.py: restore a target-observed indexed table reread after intervening calls.
//!
//! `None` (keep the Python): a literal Python's `int(text, 0)` rejects (a decimal with a leading zero) or one that does not fit an `i128`.
use super::csource::{splitlines, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, slice, span};
use super::escape;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "target_indexed_base_reread";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_sites(asm)`: `(table offset, byte offset, float offset)` triples.
fn sites(asm: &[char]) -> Option<BTreeSet<(i128, i128, i128)>> {
    let comment = re(r"/\*.*?\*/");
    let ws = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .iter()
        .map(|line| {
            let no_comment = super::csource::sub(&comment, line, &[]);
            let stripped = strip(&no_comment).to_vec();
            super::csource::sub(&ws, &stripped, &[' '])
        })
        .collect();
    let load_re = re(&format!(r"(?i:lw) (\$\w+),\s*({NUM})\(\$\w+\)\Z"));
    let jal = re(r"(?i:jalr?)\s");
    let shift_re = re(r"(?i:sll) (\$\w+),\s*\$\w+,\s*4\Z");
    let mut out = BTreeSet::new();
    for i in 0..lines.len() {
        let Some(load) = load_re.match_at(&lines[i], 0) else { continue };
        if !lines[i.saturating_sub(16)..i].iter().any(|row| jal.match_at(row, 0).is_some()) {
            continue;
        }
        let (load_reg, load_off) = (group(&lines[i], &load, 1).to_vec(), group(&lines[i], &load, 2).to_vec());
        for j in i + 1..(i + 4).min(lines.len()) {
            let Some(shift) = shift_re.match_at(&lines[j], 0) else { continue };
            let shift_reg = group(&lines[j], &shift, 1).to_vec();
            let addr_re = re(&format!(r"(?i:addu) (\$\w+),\s*{},\s*{}\Z", esc(&shift_reg), esc(&load_reg)));
            for k in j + 1..(j + 4).min(lines.len()) {
                let Some(addr) = addr_re.match_at(&lines[k], 0) else { continue };
                let reg = esc(group(&lines[k], &addr, 1));
                let tail = &lines[(k + 1).min(lines.len())..(k + 9).min(lines.len())];
                let fl = re(&format!(r"(?i:lwc1) \$\w+,\s*({NUM})\({reg}\)\Z"));
                let by = re(&format!(r"(?i:lbu) \$\w+,\s*({NUM})\({reg}\)\Z"));
                let floats: Vec<Text> = tail.iter().filter_map(|r| fl.match_at(r, 0).map(|m| group(r, &m, 1).to_vec())).collect();
                let bytes: Vec<Text> = tail.iter().filter_map(|r| by.match_at(r, 0).map(|m| group(r, &m, 1).to_vec())).collect();
                for b in &bytes {
                    for f in &floats {
                        out.insert((int0(&load_off)?, int0(b)?, int0(f)?));
                    }
                }
            }
        }
    }
    Some(out)
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let sites = sites(asm)?;
    if sites.is_empty() {
        return Some(vec![]);
    }
    let setup = re(&format!(
        r"({IDENT})\s*=\s*\(u8\s*\*\)\s*({IDENT})\s*\+\s*({NUM})\s*;\s*\1\s*=\s*\*\(u8\s*\*\s*\*\)\s*\1\s*\+\s*({IDENT})\s*\*\s*(?:0x10|16)\s*;"
    ));
    let mut result = vec![];
    for m in finditer(&setup, &part.clean, part.opening + 1, part.end) {
        let (old_t, root, field, index) =
            (group(&part.clean, &m, 1), group(&part.clean, &m, 2), group(&part.clean, &m, 3), group(&part.clean, &m, 4));
        let old = esc(old_t);
        let tail = re(&format!(
            r"({IDENT})\s*=\s*({old})\s*;\s*{IDENT}\s*=\s*\(u8\)\s*\(\s*\(\s*\(u8\s*\*\)\s*({old})\s*\)\s*\[\s*({NUM})\s*\]\s*\)\s*;\s*[^;]*M2C_FIELD\s*\(\s*\1\s*,\s*f32\s*\*\s*,\s*({NUM})\s*\)"
        ));
        for end in finditer(&tail, &part.clean, m[1].unwrap(), part.end) {
            let key = (int0(field)?, int0(group(&part.clean, &end, 4))?, int0(group(&part.clean, &end, 5))?);
            if !sites.contains(&key) {
                continue;
            }
            let middle = slice(&part.clean, m[1].unwrap(), end[0].unwrap());
            if re(&format!(r"\b(?:M2C_FIELD\s*\([^;]+\)|{IDENT})\s*\(")).search(middle, 0).is_none() {
                continue;
            }
            if re(&format!(r"\b(?:{}|{})\s*(?:\+\+|--|[+\-*/]?=(?!=))", esc(root), esc(index))).search(middle, 0).is_some() {
                continue;
            }
            let mut reread: Text = "*(u8 **)((u8 *) ".chars().collect();
            reread.extend_from_slice(root);
            reread.extend(" + ".chars());
            reread.extend_from_slice(field);
            reread.extend(") + ".chars());
            reread.extend_from_slice(index);
            reread.extend(" * 0x10".chars());
            let (b0, b1) = span(&end, 3);
            let (a0, a1) = span(&end, 2);
            result.push((FAMILY.to_string(), edit(source, &[(b0, b1, group(&part.clean, &end, 1).to_vec()), (a0, a1, reread)])));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_indexed_base_reread.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
