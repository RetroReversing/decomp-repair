//! entry_base_init_repairs.py: a local that holds a symbol's address or a constant, read before the draft assigns it,
//! assigned at the function's entry.
//!
//! `None` (keep the Python): an assigned value with a non-ASCII character (`str.isidentifier` is Unicode-aware).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice, slice_from, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "entry_base_init";
const LIMIT: usize = 8;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

/// `_entry(clean, start, end)`: index of the first line after the declarations that open the body.
fn entry_of(clean: &[char], start: usize, end: usize) -> usize {
    let Some(at) = clean.iter().skip(start).position(|&c| c == '\n').map(|p| p + start) else { return end };
    let declaration = re(r"[ \t]*(?:volatile\s+)?[A-Za-z_][\w \t*]*[\w\]](?:\s*\[[^\]]*\])?\s*;[ \t]*\Z");
    let mut entry = at + 1;
    for line in slice(clean, entry, end).split(|&c| c == '\n') {
        let blank = super::csource::strip(line).is_empty();
        let plain = declaration.match_at(line, 0).is_some() && !line.contains(&'=') && !line.contains(&'(');
        if !blank && !plain {
            break;
        }
        entry += line.len() + 1;
    }
    entry.min(end)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let entry = entry_of(clean, opening + 1, end - 1);
    let signature = &clean[..opening];
    let paren = signature.iter().rposition(|&c| c == '(');
    let tail = match paren {
        Some(p) => &signature[p..],
        None => &signature[signature.len().saturating_sub(1)..],
    };
    let params: BTreeSet<Text> =
        re(&format!(r"({IDENT})\s*(?:,|\))")).find_all(tail).iter().map(|m| group(tail, m, 1).to_vec()).collect();
    let mut out: Vec<Text> = vec![];
    let rhs = format!(r"(?:(?&)\s*{IDENT}|{NUMBER}|{IDENT})");
    let assign_re = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({rhs})\s*;[ \t]*\n"));
    for assign in assign_re.find_all(slice(clean, 0, end - 1)) {
        let (a0, a1) = span(&assign, 0);
        if a0 < entry {
            continue;
        }
        let (var, value) = (group(clean, &assign, 2), group(clean, &assign, 3));
        if !value.iter().all(|c| c.is_ascii()) {
            return None;
        }
        let ident = !value.is_empty() && !value[0].is_ascii_digit() && value.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_');
        if ident && !params.contains(value) {
            continue;
        }
        let v: String = escape(var).iter().collect();
        // "a local": a global's store can't move past what runs before it
        if var.starts_with(&['D', '_']) || re(&format!(r"\bextern\b[^;()]*[\s*]{v}\s*[;\[]")).search(clean, 0).is_some() {
            continue;
        }
        let region = slice(clean, entry, end - 1);
        let mentions = re(&format!(r"(?<![\w.>]){v}\b")).find_all(region);
        let setter = re(r"\s*=(?!=)");
        let sets: Vec<&Vec<Option<usize>>> =
            mentions.iter().filter(|m| setter.match_at(slice_from(clean, entry + m[1].unwrap()), 0).is_some()).collect();
        if mentions.is_empty() || sets.len() != 1 || entry + sets[0][0].unwrap() != span(&assign, 2).0 {
            continue;
        }
        let first = entry + mentions[0][0].unwrap();
        if first >= a0 {
            continue;
        }
        if value[0] == '&' && re(&format!(r"(?&)\s*{v}\b")).search(slice(clean, entry, end), 0).is_some() {
            continue;
        }
        let statement = super::csource::strip(&source[span(&assign, 2).0..a1]).to_vec();
        let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let blanks = |t: &[char]| t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect::<Text>();
        let indent = blanks(&clean[line..first]);
        let mut gap = blanks(slice_from(clean, entry));
        if gap.is_empty() {
            gap = vec![' ', ' '];
        }
        for (target, lead) in [(entry, gap), (line, indent)] {
            let mut shown = lead;
            shown.extend_from_slice(&statement);
            shown.push('\n');
            out.push(edit(source, &[(a0, a1, vec![]), (target, target, shown)]));
        }
    }
    let mut result: Vec<Text> = vec![];
    for text in out {
        if text != source && !result.contains(&text) {
            result.push(text);
        }
    }
    Some(result.into_iter().take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_base_init_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod dec30_tests {
    use super::*;

    #[test]
    fn a_globals_store_stays_where_it_is() {
        let src = "void f(void) {\n    s32 v;\n    g(v);\n    v = 0;\n    h(v);\n}\n";
        let made = |s: &str| variants(&cs(s), &cs("f"), &cs("")).unwrap().len();
        assert!(made(src) > 0);
        assert_eq!(made(&src.replace("    s32 v;\n", "").replace("v = 0", "D_1 = 0").replace("(v)", "(D_1)")), 0);
        assert_eq!(made(&format!("extern s32 v;\n{}", src.replace("    s32 v;\n", ""))), 0);
    }
}
