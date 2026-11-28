//! lost_store_restore.py: stores an old field-load hoist turned into assignments to its own local, written back.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "lost_store_restore";

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!("(?:{p})\\Z")).match_at(t, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let region = slice(&clean, opening, end);
    let mut locals: Vec<Text> = finditer(&re(r"\b__repair_hoisted\w*"), region, 0, region.len())
        .iter()
        .map(|m| slice(region, m[0].unwrap(), m[1].unwrap()).to_vec())
        .collect();
    locals.sort();
    locals.dedup();
    let mut result = vec![];
    for local in locals {
        let mut declaration: Option<usize> = None;
        let mut assigns: Vec<(usize, usize, usize, Text)> = vec![];
        let mut read = false;
        let pat = re(&format!(r"\b{}\b", local.iter().collect::<String>()));
        for usage in finditer(&pat, region, 0, region.len()) {
            let at = opening + usage[0].unwrap();
            let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let before = &clean[line..at];
            let after = slice(&clean, at + local.len(), end);
            if fullmatch(r"[ \t]*(?:[A-Za-z_]\w*[ \t]+)+[ \t*]*", before) && re(r"[ \t]*;").match_at(after, 0).is_some() {
                declaration = Some(line);
                continue;
            }
            let assigned = re(r"[ \t]*=(?!=)[ \t]*").match_at(after, 0);
            let semi = after.iter().position(|&c| c == ';');
            if let (Some(a), true, Some(semi)) = (&assigned, strip(before).is_empty(), semi) {
                let base = at + local.len();
                let value = slice(source, base + a[1].unwrap(), base + semi).to_vec();
                assigns.push((line, at, base + semi + 1, value));
                continue;
            }
            read = true;
            break;
        }
        if read || declaration.is_none() || assigns.len() < 2 || re(r"M2C_FIELD\s*\(").match_at(&assigns[0].3, 0).is_none() {
            continue;
        }
        let declaration = declaration.unwrap();
        let field = strip(&assigns[0].3).to_vec();
        let mut edits: Vec<Edit> = assigns[1..].iter().map(|(_, at, _, _)| (*at, at + local.len(), field.clone())).collect();
        let (line, _, stop, _) = &assigns[0];
        edits.push((*line, stop + (source.get(*stop) == Some(&'\n')) as usize, vec![]));
        // `source.find('\n', declaration)`: -1 when absent, so the end is 0
        let newline = slice_from(source, declaration).iter().position(|&c| c == '\n').map(|p| p + declaration);
        edits.push((declaration, newline.map_or(0, |n| n + 1), vec![]));
        edits.sort();
        edits.reverse();
        // Python applies `text[:first] + new + text[last:]` one edit at a time, as `splice` does
        result.push((cs(FAMILY), splice(source.to_vec(), &edits)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "lost_store_restore.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
