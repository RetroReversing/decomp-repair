//! measured_kmc_unsigned_indexed_byte.py: unsigned indexed byte reads when the target disagrees with signed drafts.
//! Complete; `ni` only where `target_call_arity_repairs.variants` answers `ni`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::target_call_arity_repairs;
use super::{cs, escape};

type Text = Vec<char>;

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0).is_some()
}

/// `variants(source, name, header, rows, asm)`: `rows` are the `(marker, left, right)` triples of the assembly difference.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let number = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let read = re(&format!(r"(\*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\))\s*\|\s*{number}"));
    let body = part.body();
    let matches = finditer(&read, body, 0, body.len());
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let hit = &matches[0];
    let table: Text = group(body, hit, 2).to_vec();
    let symbol: String = escape(&table).iter().collect();
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    if re(&format!(r"\bextern\s+char\s+{symbol}\s*\[\s*\]\s*;")).search(&context, 0).is_none() {
        return Some(vec![]);
    }
    let unsigned = format!(r"lbu\s+\$\w+,\s*%lo\({symbol}\)\(\$\w+\)");
    let signed = format!(r"lb\s+\$\w+,\s*%lo\({symbol}\)\(\$\w+\)");
    if !rows.iter().any(|(m, l, r)| m[..] != [' '] && fullmatch(&unsigned, l) && fullmatch(&signed, r)) {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (s, e) = span(hit, 1);
    let mut repl = cs("(u8) ");
    repl.extend_from_slice(group(body, hit, 1));
    let fixed = edit(source, &[(start + s, start + e, repl)]);
    let mut result = vec![("measured_unsigned_indexed_byte".to_string(), fixed.clone())];
    for (_, candidate) in target_call_arity_repairs::variants(&fixed, name, asm)? {
        result.push(("measured_unsigned_indexed_byte_arity".to_string(), candidate));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_unsigned_indexed_byte.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4]))
                .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
