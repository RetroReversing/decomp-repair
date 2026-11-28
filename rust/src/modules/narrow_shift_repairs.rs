//! narrow_shift_repairs.py: m2c's shift pair for a narrow variable, written as the `s16` (or `s8`) variable it was.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, span};
use super::cs;

const FAMILY: &str = "narrow_shift_pair";

type Text = Vec<char>;

fn amount(k: &[char]) -> i64 {
    match k.iter().collect::<String>().as_str() { "0x10" | "16" => 16, _ => 24 }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let mut result = vec![];
    let declared_re = re_m(&format!(r"^([ \t]*)(?:s32|u32|int)\s+({IDENT})\s*;[ \t]*\n"));
    for declared in finditer(&declared_re, body, 0, body.len()) {
        let var: String = group(body, &declared, 2).iter().collect();
        let sets = re(&format!(r"(?<![\w.>]){var}\s*=(?!=)\s*([^;]*?)\s*<<\s*(0x10|16|0x18|24)\s*;")).find_all(body);
        let reads = re(&format!(r"(?<![\w.>]){var}\s*>>\s*(0x10|16|0x18|24)\b")).find_all(body);
        let mentions = re(&format!(r"(?<![\w.>]){var}\b")).find_all(body);
        if sets.is_empty() || reads.is_empty() || mentions.len() != 1 + sets.len() + reads.len() { continue; }
        let mut amounts: Vec<i64> = sets.iter().map(|m| amount(group(body, m, 2))).chain(reads.iter().map(|m| amount(group(body, m, 1)))).collect();
        amounts.sort();
        amounts.dedup();
        if amounts.len() != 1 || !(amounts[0] == 16 || amounts[0] == 24) { continue; }
        let kind = if amount(group(body, &sets[0], 2)) == 16 { "s16" } else { "s8" };
        let indent_len = group(body, &declared, 1).len();
        let mut edits: Vec<(usize, usize, Text)> = vec![(declared[0].unwrap() + indent_len, declared[1].unwrap(), cs(&format!("{kind} {var};\n")))];
        for m in &sets {
            let (vs, ve) = span(m, 1);
            let value: String = strip(&source[(opening + vs).min(source.len())..(opening + ve).min(source.len())]).iter().collect();
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("{var} = {value};"))));
        }
        for m in &reads { edits.push((m[0].unwrap(), m[1].unwrap(), cs(&var))); }
        edits.sort_by(|a, b| b.cmp(a));
        let shifted: Vec<(usize, usize, Text)> = edits.into_iter().map(|(a, b, n)| (opening + a, opening + b, n)).collect();
        result.push((FAMILY.to_string(), splice(source.to_vec(), &shifted)));
    }
    result.truncate(3);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_shift_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
