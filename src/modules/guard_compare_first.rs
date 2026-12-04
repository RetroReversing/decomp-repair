//! guard_compare_first.py: a guarded loop's counter initialised after the guard's compare: compare first, then the init, then the branch.
use super::csource::{blank, find, sl};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

const FAMILY: &str = "guard_compare_first";
const LIMIT: usize = 32;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"[-+]?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

/// `_python_close`: the index after the matching `right`, `None` when the depth never returns to 0.
fn close(clean: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == left) as i64 - (clean[pos] == right) as i64;
        if depth == 0 { return Some(pos + 1); }
    }
    None
}

fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0).find_all(text).iter().map(|c| c[0].unwrap()).collect()
}

fn assigned_first(text: &[char], name: &[char]) -> bool {
    let decl = rx(&[&cs(&format!(r"(?:^|[;{{}}])\s*(?:(?:unsigned|signed|register)\s+)*{ID}(?:\s*\*+)?$"))], 0);
    let eq = rx(&[&cs(r"=(?!=)")], 0);
    for at in mentions(text, name) {
        let before = rstrip(&text[..at]);
        let after = lstrip(&text[at + name.len()..]);
        if after.first() == Some(&';') && decl.search(before, 0).is_some() { continue; }
        return eq.match_at(after, 0).is_some();
    }
    true
}

fn declaration_end(clean: &[char], opening: usize) -> usize {
    let pos = opening + 1;
    let mut end = pos;
    let decl = rx(&[&cs(&format!(r"(?:(?:unsigned|signed|register|volatile|const)\s+)*{ID}(?:\s+|\s*\*+\s*){ID}(?:\[[^\]]*\])*\s*;$"))], 0);
    let stop = rx(&[&cs(r"(?:return|goto|else)\b")], 0);
    let rest = &clean[pos.min(clean.len())..];
    let mut at = 0;
    while at < rest.len() {
        let line_end = rest[at..].iter().position(|&c| c == '\n').map_or(rest.len(), |p| at + p + 1);
        let text = strip(&rest[at..line_end]);
        if text.is_empty() { end = pos + line_end; at = line_end; continue; }
        if decl.match_at(text, 0).is_some() && stop.match_at(text, 0).is_none() { end = pos + line_end; at = line_end; continue; }
        break;
    }
    end
}

type Found = (usize, usize, Vec<char>, Vec<char>, Vec<char>, usize, usize);

/// `variants(source, name, arch='mips')`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if arch != cs("mips").as_slice() { return vec![]; }
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(closing) = rfind_ch(&clean, '}', 0, sp.1) else { return vec![] };
    if closing < opening || rx(&[&cs(r"^\s*#")], MULTILINE).search(&clean[sp.0..sp.1], 0).is_some() { return vec![]; }
    let guard_re = rx(&[&cs(r"\bguard_value(?:_\d+)?\b")], 0);
    let inner = &clean[opening..closing];
    let taken: BTreeSet<Vec<char>> = guard_re.find_all(inner).iter().map(|c| inner[c[0].unwrap()..c[1].unwrap()].to_vec()).collect();
    let (if_re, brace_re) = (rx(&[&cs(r"\bif\s*\(")], 0), rx(&[&cs(r"\s*\{")], 0));
    let init_re = rx(&[&cs(&format!(r"\s*({ID})\s*=\s*({NUMBER})\s*;"))], 0);
    let effect = rx(&[&cs(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(")], 0);
    let rel = rx(&[&cs(r"[<>]=?")], 0);
    let ws = rx(&[&cs(r"\s+")], 0);
    let mut found: Vec<Found> = vec![];
    for guard in if_re.find_all(inner) {
        let at = opening + guard[0].unwrap();
        let paren = opening + guard[1].unwrap() - 1;
        let paren_end = close(&clean, paren, '(', ')');
        let brace = paren_end.and_then(|p| brace_re.match_at(&clean, p));
        let body_end = brace.as_ref().and_then(|b| close(&clean, b[1].unwrap() - 1, '{', '}'));
        let init = match (&brace, body_end) { (Some(b), Some(_)) => init_re.match_at(&clean, b[1].unwrap()), _ => None };
        let (Some(init), Some(brace), Some(body_end), Some(paren_end)) = (init, brace, body_end, paren_end) else { continue };
        let condition = sl(source, paren + 1, paren_end - 1);
        let variable = grp(&clean, &init, 1).unwrap();
        let txt: Vec<char> = condition.to_vec();
        let stripped = replace_all(&replace_all(&replace_all(&txt, "->"), "<<"), ">>");
        if effect.search(sl(&clean, paren + 1, paren_end - 1), 0).is_some() || !mentions(condition, variable).is_empty() || rel.search(&stripped, 0).is_none() { continue; }
        let outside = join(&[sl(&clean, opening + 1, brace[1].unwrap()), sl(&clean, body_end, closing)]);
        if mentions(&outside, variable).is_empty()
            || !assigned_first(sl(&clean, opening + 1, at), variable)
            || !assigned_first(sl(&clean, body_end, closing), variable) { continue; }
        let declared = rx(&[&cs(&format!(r"^[ \t]*(?:(?:unsigned|signed|register)\s+)*{ID}(?:\s+|\s*\*+\s*)")), variable, &cs(r"\s*;")], MULTILINE);
        if declared.search(&outside, 0).is_none() { continue; }
        let lit = sub(&ws, &[], grp(&clean, &init, 2).unwrap(), 0);
        found.push((at, paren_end, strip(condition).to_vec(), variable.to_vec(), lit, init[0].unwrap(), init[1].unwrap()));
    }
    if found.is_empty() { return vec![]; }
    let mut places = vec![opening + 1, declaration_end(&clean, opening)];
    places.sort();
    places.dedup();

    let build = |chosen: &[&Found], place: usize| -> Vec<char> {
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut names: Vec<Vec<char>> = vec![];
        let mut n = 0;
        for (at, paren_end, condition, variable, literal, init_start, init_end) in chosen.iter().map(|f| (&f.0, &f.1, &f.2, &f.3, &f.4, &f.5, &f.6)) {
            let mut local = cs("guard_value");
            while taken.contains(&local) || names.contains(&local) { n += 1; local = cs(&format!("guard_value_{}", n + 1)); }
            names.push(local.clone());
            let line = &source[rfind_ch(source, '\n', 0, *at).map_or(0, |x| x + 1)..*at];
            let pad: Vec<char> = if strip(line).is_empty() { line.to_vec() } else { line[..line.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(line.len())].to_vec() };
            let nl_pad = join(&[&cs(";\n"), &pad]);
            let text = join(&[&local, &cs(" = ("), condition, &cs(")"), &nl_pad, variable, &cs(" = "), literal, &nl_pad, &cs("if ("), &local, &cs(")")]);
            edits.push((*at, *paren_end, text));
            edits.push((*init_start, *init_end, vec![]));
        }
        let ins: Vec<char> = names.iter().flat_map(|l| join(&[&cs("\n  u32 "), l, &cs(";")])).collect();
        edits.push((place, place, ins));
        edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        let mut new = source.to_vec();
        for (a, b, t) in &edits { new = join(&[&new[..*a], t, &new[*b..]]); }
        new
    };

    let mut groups: Vec<Vec<&Found>> = found.iter().map(|f| vec![f]).collect();
    for i in 0..found.len().saturating_sub(1) { groups.push(found[i..(i + 2).min(found.len())].iter().collect()); }
    if found.len() > 2 { groups.push(found.iter().collect()); }
    let mut unique: Vec<(Vec<char>, Vec<char>)> = vec![];
    for place in &places {
        for g in &groups {
            let b = build(g, *place);
            if b != source && !unique.iter().any(|(_, c)| *c == b) { unique.push((cs(FAMILY), b)); }
        }
    }
    unique.truncate(LIMIT);
    unique
}

fn replace_all(t: &[char], pat: &str) -> Vec<char> {
    let p: Vec<char> = pat.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(&p) { i += p.len(); } else { out.push(t[i]); i += 1; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_compare_first.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            let r = variants(&text(a[0]), &text(a[1]), &arch);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
