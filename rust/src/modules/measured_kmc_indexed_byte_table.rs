//! measured_kmc_indexed_byte_table.py: try an indexed byte read where a draft inferred a word-sized global.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::escape;

type Text = Vec<char>;

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0).is_some()
}

/// `variants(source, name, header, rows)`: `rows` are the `(marker, left, right)` triples of the assembly difference.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let indexed = re(&format!(
        r"\*\(\s*&\s*({IDENT})\s*\+\s*\(\s*({IDENT})\s*&\s*0[xX][fF][fF]\s*\)\s*\)"
    ));
    let body = part.body();
    let matches = finditer(&indexed, body, 0, body.len());
    if matches.len() != 1 {
        return vec![];
    }
    let hit = &matches[0];
    let table: Text = group(body, hit, 1).to_vec();
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let symbol: String = escape(&table).iter().collect();
    let table_s: String = table.iter().collect();
    if re(&format!(r"\bextern\s+(?:s32|u32|M2C_UNK|int)\s+{symbol}\s*;")).search(&context, 0).is_none() {
        return vec![];
    }
    let byte = format!(r"lbu\s+\$\w+,\s*%lo\({symbol}\)\(\$\w+\)");
    let word = format!(r"lw\s+\$\w+,\s*%lo\({symbol}\)\(\$\w+\)");
    let changes: Vec<&(Text, Text, Text)> = rows.iter().filter(|(m, _, _)| m[..] != [' ']).collect();
    if !changes.iter().any(|(_, l, r)| fullmatch(&byte, l) && fullmatch(&word, r)) {
        return vec![];
    }
    if !changes.iter().any(|(_, l, r)| l.is_empty() && fullmatch(r"sll\s+\$(\w+),\s*\$\1,\s*(?:2|0x2)", r)) {
        return vec![];
    }
    let start = part.opening + 1;
    let (s, e) = span(hit, 0);
    let index: String = group(body, hit, 2).iter().collect();
    let cast: Text = format!("*((u8 *)&{table_s} + ({index} & 0xFF))").chars().collect();
    let fixed = edit(source, &[(start + s, start + e, cast)]);
    vec![("measured_indexed_byte_table".to_string(), fixed)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_indexed_byte_table.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
