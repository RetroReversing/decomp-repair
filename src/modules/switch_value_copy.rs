//! switch_value_copy.py: give a switch arm a separate copy of an incoming byte. Complete.
use super::case_temporary_repairs::{depth_at, groups, switches};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "switch_value_copy";
const LIMIT: usize = 40;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}

fn search_range(r: &Regex, t: &[char], a: usize, b: usize) -> Option<Vec<Option<usize>>> {
    if a > b || a > t.len() {
        return None;
    }
    r.search_from(&t[..b.min(t.len())], a, false)
}

fn rfind_range(t: &[char], needle: &str, a: usize, b: usize) -> Option<usize> {
    let n = cs(needle);
    let b = b.min(t.len());
    if b < a + n.len() {
        return None;
    }
    (a..=b - n.len()).rev().find(|&i| t[i..i + n.len()] == n[..])
}

fn rfind_ch(t: &[char], ch: char, a: usize, b: usize) -> Option<usize> {
    let b = b.min(t.len());
    if a >= b {
        return None;
    }
    (a..b).rev().find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let region = slice(&clean, opening, end).to_vec();
    if re(r"\bgoto\b").search(&region, 0).is_some() {
        return vec![];
    }
    let sws = switches(&clean, opening, end);
    let taken: Vec<Text> = re(r"[A-Za-z_]\w*").find_all(&clean).iter().map(|m| group(&clean, m, 0).to_vec()).collect();
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let loops = re(r"\b(?:for|while|do)\b");
    let leaves = re(r"(?:^|[;}])\s*(?:break|return(?:\s+[^;{}]+)?)\s*;\s*$");
    let mut result = vec![];
    for decl in finditer(&declaration, &clean, opening + 1, end) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        let var = group(&clean, &decl, 3).to_vec();
        let ty = strip(group(&clean, &decl, 2));
        if !(ty == &cs("u8")[..] || ty == &cs("unsigned char")[..]) || depth_at(&clean, opening + 1, ds) != 0 {
            continue;
        }
        let v = esc(&var);
        let mention = mentions(&var);
        let mens = finditer(&mention, &clean, opening + 1, end);
        if re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*[ \t*]{v}\s*[;=]")).find_all(&region).len() != 1 {
            continue;
        }
        let assignment = re_m(&format!(r"^[ \t]*{v}\s*=(?!=)[^;{{}}]*;"));
        let assigns = finditer(&assignment, &clean, de, end);
        let Some(init) = assigns.first() else { continue };
        let (is, ie) = (init[0].unwrap(), init[1].unwrap());
        let prior = [rfind_ch(&clean, ';', opening, is), rfind_ch(&clean, '}', opening, is), Some(opening)].into_iter().flatten().max().unwrap();
        let eq = (is..ie).find(|&i| clean[i] == '=').map_or(0, |i| i + 1);
        if re(r"\b(?:if|else|for|while|do|switch)\b").search(slice(&clean, prior + 1, is), 0).is_some()
            || depth_at(&clean, opening + 1, is) != 0
            || search_range(&mention, &clean, eq, ie).is_some()
        {
            continue;
        }
        if re(&format!(r"(?&)\s*{v}\b")).search(slice(&clean, ie, end), 0).is_some() {
            continue;
        }
        let write = re(&format!(r"(?:\+\+\s*|--\s*){v}\b|\b{v}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))"));
        if mens.iter().any(|m| m[0].unwrap() < is && !(ds <= m[0].unwrap() && m[0].unwrap() < de)) {
            continue;
        }
        for body in &sws {
            if body.0 <= ie {
                continue;
            }
            let Some(switch_at) = rfind_range(&clean, "switch", ie, body.0) else { continue };
            if depth_at(&clean, opening + 1, switch_at) != 0 || loops.search(slice(&clean, ie, switch_at), 0).is_some() {
                continue;
            }
            let nested: Vec<(usize, usize)> = sws.iter().filter(|s| body.0 < s.0 && s.1 < body.1).copied().collect();
            let Some(grps) = groups(&clean, *body, &nested) else { continue };
            if grps.len() < 2 {
                continue;
            }
            for (gi, g) in grps.iter().enumerate() {
                let (a, b) = (g.start, g.end);
                if gi > 0 {
                    let p = &grps[gi - 1];
                    if leaves.search(slice(&clean, p.start, p.end), 0).is_none() {
                        continue;
                    }
                }
                if search_range(&write, &clean, ie, body.0).is_some() || search_range(&write, &clean, a, b).is_some() {
                    continue;
                }
                let uses = finditer(&mention, &clean, a, b);
                if uses.len() < 2 || !mens.iter().any(|m| m[0].unwrap() >= ie && (m[0].unwrap() < a || m[0].unwrap() >= b)) {
                    continue;
                }
                let mut new = var.clone();
                new.extend(cs("_copy"));
                while taken.contains(&new) {
                    new.push('_');
                }
                let mut placements = vec![ie];
                if let Some(f) = re(r"\s*[A-Za-z_]\w*\s*=\s*[A-Za-z_]\w*\s*;").match_at(slice(&clean, ie, switch_at), 0) {
                    let text = slice(&clean, ie, switch_at)[..f[1].unwrap()].to_vec();
                    if write.search(&text, 0).is_none() {
                        placements.push(ie + f[1].unwrap());
                    }
                }
                for position in placements {
                    let indent = group(&clean, &decl, 1);
                    let mut d = indent.to_vec();
                    d.extend_from_slice(group(&clean, &decl, 2));
                    d.extend_from_slice(&new);
                    d.extend(cs(";\n"));
                    let mut c: Text = cs("\n");
                    c.extend_from_slice(indent);
                    c.extend_from_slice(&new);
                    c.extend(cs(" = "));
                    c.extend_from_slice(&var);
                    c.push(';');
                    let mut edits: Vec<Edit> = vec![(de, de, d), (position, position, c)];
                    edits.extend(uses.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), new.clone())));
                    edits.sort();
                    edits.reverse();
                    result.push((cs(FAMILY), splice(source.to_vec(), &edits)));
                    if result.len() >= LIMIT {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_value_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
