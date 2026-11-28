//! flag_local_negated_mask.py: `x &= -(a < b);` through a local `flag`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "flag_local_negated_mask";
const LIMIT: usize = 6;

/// `_top_level(text)`: `text` with everything inside brackets blanked.
pub fn top_level(text: &[char]) -> Text {
    let (mut depth, mut out) = (0i64, vec![]);
    for &ch in text {
        match ch {
            '(' | '[' => {
                depth += 1;
                out.push(' ');
            }
            ')' | ']' => {
                depth -= 1;
                out.push(' ');
            }
            _ => out.push(if depth == 0 { ch } else { ' ' }),
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let site = re(&format!(r"(?P<lhs>\b{IDENT})[ \t]*&=[ \t]*-[ \t]*\("));
    let banned = re(r"&&|\|\||\?|,|\+\+|--|(?<![=!<>])=(?!=)");
    let compare = re(r"==|!=|<=|>=|<|>");
    let blanks = re(r"[ \t]*;");
    let mut sites: Vec<(usize, usize, Text, Text)> = vec![];
    for hit in finditer(&site, clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(past) = close_paren(clean, opening) else { continue };
        let Some(tail) = blanks.match_at(&clean[past..part.end.min(clean.len())], 0) else { continue };
        let top = top_level(&clean[opening + 1..past - 1]);
        if banned.search(&top, 0).is_some() || compare.find_all(&top).len() != 1 {
            continue;
        }
        sites.push((hit[0].unwrap(), past + tail[1].unwrap(), group(clean, &hit, 1).to_vec(), super::csource::strip(&source[opening + 1..past - 1]).to_vec()));
    }
    if sites.is_empty() {
        return vec![];
    }
    let (mut local, mut number) = ("flag".to_string(), 1);
    while re(&format!(r"\b{}\b", escape(&cs(&local)).iter().collect::<String>())).search(clean, 0).is_some() {
        number += 1;
        local = format!("flag{number}");
    }
    let edits: Vec<(usize, usize, Text)> = sites
        .iter()
        .map(|(start, end, lhs, expr)| {
            let mut t = cs(&format!("{{ s32 {local} = "));
            t.extend_from_slice(expr);
            t.extend(cs("; "));
            t.extend_from_slice(lhs);
            t.extend(cs(&format!(" &= -{local}; }}")));
            (*start, *end, t)
        })
        .collect();
    let mut groups: Vec<Vec<(usize, usize, Text)>> = edits.iter().map(|e| vec![e.clone()]).collect();
    if edits.len() > 1 {
        groups.push(edits.clone());
    }
    groups.into_iter().take(LIMIT).map(|g| (cs(FAMILY), edit(source, &g))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "flag_local_negated_mask.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
