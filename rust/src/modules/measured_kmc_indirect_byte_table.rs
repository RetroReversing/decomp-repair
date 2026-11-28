//! measured_kmc_indirect_byte_table.py: a byte read through a pointer stored in an inferred byte table.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
pub use super::measured_kmc_split_table_index::Row;

fn fullmatch(pattern: &str, text: &[char]) -> Option<(crate::pyre::Regex, Vec<Option<usize>>)> {
    let r = super::rx(&[&cs(&format!(r"(?:{pattern})\Z"))], 0);
    let m = r.match_at(text, 0)?;
    Some((r, m))
}

fn changed(rows: &[Row], right: bool) -> Vec<&Text> {
    rows.iter().filter(|r| r.0.as_slice() != [' '] && !(if right { &r.2 } else { &r.1 }).is_empty()).map(|r| if right { &r.2 } else { &r.1 }).collect()
}

/// `variants(source, name, header, rows)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let read = re(&format!(
        r"\*\(\s*s32\s*\*\s*\)\s*\*\(\s*(?P<table>{IDENT})\s*\+\s*\(\s*(?P<index>{IDENT})\s*\*\s*(?P<stride>{NUMBER})\s*\)\s*\)"
    ));
    let body = part.body();
    let hits = finditer(&read, body, 0, body.len());
    if hits.len() != 1 {
        return vec![];
    }
    let hit = &hits[0];
    let (table, index, stride) = (group(body, hit, read.names["table"]), group(body, hit, read.names["index"]), group(body, hit, read.names["stride"]));
    let symbol: String = escape(table).iter().collect();
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    if re(&format!(r"\bextern\s+char\s+{symbol}\s*\[\s*\]\s*;")).search(&context, 0).is_none() {
        return vec![];
    }
    let target: Vec<&Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| &r.1).collect();
    let direct = format!(r"lw\s+\$(?P<reg>\w+),\s*%lo\({symbol}\)\(\$\w+\)");
    let mut found = false;
    for pos in 0..target.len().saturating_sub(1) {
        if let Some((r, m)) = fullmatch(&direct, target[pos]) {
            let reg: String = group(target[pos], &m, r.names["reg"]).iter().collect();
            if fullmatch(&format!(r"lbu\s+\${reg},\s*(?:0|0x0)?\(\${reg}\)"), target[pos + 1]).is_some() {
                found = true;
                break;
            }
        }
    }
    let wrong_byte = format!(r"lb\s+\$\w+,\s*%lo\({symbol}\)\(\$\w+\)");
    if !found || !changed(rows, true).iter().any(|l| fullmatch(&wrong_byte, l).is_some()) {
        return vec![];
    }
    let start = part.opening + 1;
    let mut replacement = cs("**(u8 **)(");
    replacement.extend_from_slice(table);
    replacement.extend(cs(" + ("));
    replacement.extend_from_slice(index);
    replacement.extend(cs(" * "));
    replacement.extend_from_slice(stride);
    replacement.extend(cs("))"));
    let (hs, he) = span(hit, 0);
    let change = (start + hs, start + he, replacement);
    let mut result = vec![(cs("measured_indirect_byte_table"), edit(source, &[change.clone()]))];
    // GCC may schedule the return-address save differently after changing the loads.
    let index_s: String = escape(index).iter().collect();
    let assignment = re(&format!(r"\b{index_s}\s*=\s*{IDENT}\s*&\s*(?:0[xX][fF]{{4}}|65535)\s*;"));
    let assignments = finditer(&assignment, body, 0, body.len());
    let save = r"sw\s+\$ra,\s*(?:0x[0-9a-f]+|\d+)\(\$sp\)";
    if assignments.len() == 1
        && changed(rows, false).iter().any(|l| fullmatch(save, l).is_some())
        && changed(rows, true).iter().any(|l| fullmatch(save, l).is_some())
    {
        let (as_, ae) = span(&assignments[0], 0);
        let mut text = cs("do { ");
        text.extend_from_slice(slice(body, as_, ae));
        text.extend(cs(" } while (0);"));
        let scope = (start + as_, start + ae, text);
        result.push((cs("measured_indirect_byte_table_scope"), edit(source, &[change, scope])));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_indirect_byte_table.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
