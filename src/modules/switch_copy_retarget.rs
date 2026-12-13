//! switch_copy_retarget.py: move a byte copy's reads from one switch case to another. Complete.
use super::case_temporary_repairs::{depth_at, groups, switches};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "switch_copy_retarget";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}

fn writes(var: &[char]) -> Regex {
    let v = esc(var);
    re(&format!(r"(?:\+\+\s*|--\s*)\b{v}\b|\b{v}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))"))
}

/// `pattern.search(text, pos, endpos)`.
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

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let region = slice(&clean, opening, end).to_vec();
    if re(r"\b(?:goto|volatile)\b").search(&region, 0).is_some() {
        return vec![];
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re_m(r"^\s*#\s*(?:define|undef)\s+u8\b|\btypedef\b[^;]*\bvolatile\b[^;]*\bu8\s*;").search(&context, 0).is_some() {
        return vec![];
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let declarations: Vec<Text> = finditer(&declaration, &clean, opening + 1, end).iter().map(|m| group(&clean, m, 3).to_vec()).collect();
    let mut names: Vec<Text> = vec![];
    for m in finditer(&declaration, &clean, opening + 1, end) {
        let ty = strip(group(&clean, &m, 2));
        if depth_at(&clean, opening + 1, m[0].unwrap()) == 0 && (ty == &cs("u8")[..] || ty == &cs("unsigned char")[..]) {
            let n = group(&clean, &m, 3).to_vec();
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let count_decl = |n: &Text| declarations.iter().filter(|d| *d == n).count();
    let loops = re(r"\b(?:for|while|do)\b");
    let leaves = re(r"(?:^|[;}])\s*(?:break|return(?:\s+[^;{}]+)?)\s*;\s*$");
    let mut result = vec![];
    for copy in &names {
        let pattern = re_m(&format!(r"^[ \t]*{}\s*=\s*([A-Za-z_]\w*)\s*;", esc(copy)));
        for assignment in pattern.find_all(&region) {
            let a = opening + assignment[0].unwrap();
            let b = opening + assignment[1].unwrap();
            let original = group(&region, &assignment, 1).to_vec();
            if original == *copy || !names.contains(&original) || depth_at(&clean, opening + 1, a) != 0 {
                continue;
            }
            if count_decl(copy) != 1 || count_decl(&original) != 1 {
                continue;
            }
            let blocked = [copy, &original].iter().any(|v| {
                re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{}\b", esc(v))).search(&context, 0).is_some()
                    || re_m(&format!(r"(?:^|[;{{}}])[ \t]*[A-Za-z_][\w \t*]*[ \t*]{}\s*[;=]", esc(v))).find_all(&region).len() != 1
            });
            if blocked {
                continue;
            }
            if re(&format!(r"(?&)\s*(?:{}|{})\b", esc(copy), esc(&original))).search(&region, 0).is_some() {
                continue;
            }
            if search_range(&writes(copy), &clean, b, end).is_some() {
                continue;
            }
            let sws = switches(&clean, opening, end);
            for body in &sws {
                if body.0 <= b || search_range(&writes(&original), &clean, b, body.0).is_some() {
                    continue;
                }
                let Some(switch_at) = rfind_range(&clean, "switch", b, body.0) else { continue };
                if depth_at(&clean, opening + 1, switch_at) != 0 || loops.search(slice(&clean, b, switch_at), 0).is_some() {
                    continue;
                }
                let nested: Vec<(usize, usize)> = sws.iter().filter(|s| body.0 < s.0 && s.1 < body.1).copied().collect();
                let Some(grps) = groups(&clean, *body, &nested) else { continue };
                if grps.is_empty() {
                    continue;
                }
                let copy_uses = finditer(&mentions(copy), &clean, b, end);
                let old: Vec<usize> = (0..grps.len()).filter(|&j| copy_uses.iter().any(|x| grps[j].start <= x[0].unwrap() && x[0].unwrap() < grps[j].end)).collect();
                if old.len() != 1 || copy_uses.iter().any(|x| !(grps[old[0]].start <= x[0].unwrap() && x[0].unwrap() < grps[old[0]].end)) {
                    continue;
                }
                let oi = old[0];
                if search_range(&writes(&original), &clean, grps[oi].start, grps[oi].end).is_some() {
                    continue;
                }
                for (ni, g) in grps.iter().enumerate() {
                    if ni == oi || search_range(&writes(&original), &clean, g.start, g.end).is_some() {
                        continue;
                    }
                    if ni > 0 {
                        let p = &grps[ni - 1];
                        if leaves.search(slice(&clean, p.start, p.end), 0).is_none() {
                            continue;
                        }
                    }
                    let uses = finditer(&mentions(&original), &clean, g.start, g.end);
                    if uses.is_empty() {
                        continue;
                    }
                    let mut edits: Vec<Edit> = copy_uses.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), original.clone())).collect();
                    edits.extend(uses.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), copy.clone())));
                    edits.sort();
                    edits.reverse();
                    result.push((cs(FAMILY), splice(source.to_vec(), &edits)));
                    if result.len() >= 24 {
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
        "switch_copy_retarget.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
