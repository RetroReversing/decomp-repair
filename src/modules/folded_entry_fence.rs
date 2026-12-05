//! folded_entry_fence.py: a derived value whose constant entry value the compiler folds, computed from a fenced variable instead.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re_m, span};

type Text = Vec<char>;

const FAMILY: &str = "folded_entry_fence";
const LIMIT: usize = 8;
const OPERATORS: &str = r"\*|<<|>>|&|\||\+|-|/";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`; `None` when a literal does not fit an `i128` (Python would still answer): keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let folded_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<target>{IDENT})[ \t]*=[ \t]*(?P<left>{NUMBER})[ \t]*(?P<op>{OPERATORS})[ \t]*(?P<right>{NUMBER})[ \t]*;"
    ));
    let entry_re = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<name>{IDENT})[ \t]*=[ \t]*(?P<value>{NUMBER})[ \t]*;"));
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for folded in finditer(&folded_re, clean, part.opening, part.end) {
        let (fs, fe) = span(&folded, 0);
        // `_pair`: the entry statement beside FOLDED, and whether it follows it
        let mut pair = None;
        if clean.get(fe) == Some(&'\n') {
            if let Some(m) = entry_re.match_at(clean, fe + 1) {
                pair = Some((m, true));
            }
        }
        if pair.is_none() && fs > 0 && clean[fs - 1] == '\n' {
            let at = clean[..fs - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if let Some(m) = entry_re.match_at(clean, at) {
                if m[1] == Some(fs - 1) {
                    pair = Some((m, false));
                }
            }
        }
        let Some((entry, follows)) = pair else { continue };
        let g = |k: usize| group(clean, &folded, k);
        let e = |k: usize| group(clean, &entry, k);
        if e(2) == g(2) || e(2) == g(3) || e(2) == g(5) {
            continue;
        }
        let value = integer(e(3))?;
        let derived = if integer(g(3))? == value {
            cat(&[e(2), &chars(" "), g(4), &chars(" "), g(5)])
        } else if integer(g(5))? == value {
            cat(&[g(3), &chars(" "), g(4), &chars(" "), e(2)])
        } else {
            continue;
        };
        let (start, end) = if follows { (fs, entry[1].unwrap()) } else { (entry[0].unwrap(), fe) };
        let text = cat(&[e(1), &chars("do { "), e(2), &chars(" = "), e(3), &chars("; } while (0);\n"), g(1), g(2), &chars(" = "), &derived, &chars(";")]);
        found.push((start, end, text));
    }
    found.truncate(LIMIT);
    Some(found.into_iter().map(|one| (FAMILY.to_string(), edit(source, &[one]))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_entry_fence.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)])))),
        _ => None,
    }
}
