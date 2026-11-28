//! member_address_respell.py: a local holding an address inside a parameter, respelled as that address per statement.
//! All inputs return `Vec` cleanly without `"ni"` fallbacks.
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "member_address_respell";
const LIMIT: usize = 40;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn writes(body: &[char], word: &[char]) -> usize {
    let w = esc(word);
    re(&format!(
        r"(?<![\w.>]){w}\b\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{w}\b(?!\s*(?:->|\.|\[))|(?<![&\w)\]] )(?<![&\w)\]])&\s*{w}\b(?!\s*(?:->|\.|\[))"
    ))
    .find_all(body)
    .len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sig_re = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name)));
    let Some(signature) = sig_re.search(&clean[..part.opening], 0) else {
        return vec![];
    };
    let ident_re = re(IDENT);
    let mut params: BTreeSet<Text> = BTreeSet::new();
    for p in group(clean, &signature, 1).split(|&c| c == ',') {
        let words = ident_re.find_all(p);
        if words.len() > 1 {
            let last = words.last().unwrap();
            params.insert(group(p, last, 0).to_vec());
        }
    }
    let cast = format!(r"(?:\(\s*{IDENT}(?:\s+{IDENT})?\s*\**\s*\)\s*)?");
    let shapes = [
        format!(r"&\s*(?P<a>{IDENT})(?:\s*->\s*{IDENT}(?:\s*\.\s*{IDENT})*|\s*\[\s*{NUM}\s*\])"),
        format!(r"(?P<b>{IDENT})\s*\+\s*{NUM}"),
        format!(r"\(\s*(?P<b>{IDENT})\s*\+\s*{NUM}\s*\)"),
    ];
    let assign_patterns: Vec<_> = shapes
        .iter()
        .map(|shape| re_m(&format!(r"^[ \t]*(?P<local>{IDENT})[ \t]*=[ \t]*(?P<value>{cast}{shape})[ \t]*;")))
        .collect();
    let body = &clean[part.opening..part.end];
    let mut result: Vec<(String, Text)> = Vec::new();
    for pattern in &assign_patterns {
        for hit in pattern.find_all(body) {
            let local = gn(body, &hit, pattern, "local");
            let base = if pattern.names.contains_key("a") { gn(body, &hit, pattern, "a") } else { gn(body, &hit, pattern, "b") };
            if !params.contains(&base) || params.contains(&local) || writes(body, &local) != 1 || writes(body, &base) != 0 {
                continue;
            }
            let (vs, ve) = gspan(&hit, pattern, "value").unwrap();
            let mut value = vec!['('];
            value.extend_from_slice(&source[part.opening + vs..part.opening + ve]);
            value.push(')');
            let hit_end = hit[1].unwrap();
            let use_re = re(&format!(r"(?<![\w.>]){}\b", esc(&local)));
            let mut statements: Vec<(usize, Vec<Edit>)> = Vec::new();
            for u in use_re.find_all(&body[hit_end..]) {
                let at = part.opening + hit_end + u[0].unwrap();
                let start = (rfind_char(clean, ';', at)
                    .max(rfind_char(clean, '{', at))
                    .max(rfind_char(clean, '}', at))
                    + 1) as usize;
                let ed = (at, at + local.len(), value.clone());
                if let Some(entry) = statements.iter_mut().find(|(s, _)| *s == start) {
                    entry.1.push(ed);
                } else {
                    statements.push((start, vec![ed]));
                }
            }
            for (_, uses) in statements {
                result.push((FAMILY.to_string(), edit(source, &uses)));
                if result.len() >= LIMIT {
                    return result;
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_address_respell.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
