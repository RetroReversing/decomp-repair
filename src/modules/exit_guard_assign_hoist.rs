//! exit_guard_assign_hoist.py: a value computed just after an early exit, computed before it. Complete (`Flow` nesting beyond
//! `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::integer_repair_support::{edit, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, re, re_m};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "exit_guard_assign_hoist";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_pure(rhs)`: no call, dereference, address, increment or assignment.
fn pure(rhs: &[char]) -> bool {
    let text = strip(rhs);
    let pat = format!(r"(?:\s|{IDENT}|0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|<<|>>|[+\-*&|^~()])+");
    if fullmatch(&[&cs(&pat)], 0, text).is_none() || text.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
        return false;
    }
    if re(&format!(r"{IDENT}\s*\(")).search(text, 0).is_some() {
        return false;
    }
    re(r"(?:^|[+\-*&|^~(]|<<|>>)\s*[*&]").search(text, 0).is_none()
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    let (f, mut out, mut i) = (cs(from), vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(&f) {
            out.extend(cs(to));
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`; `None`: nesting the Python may answer or raise on (hand back).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|volatile)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let guard = re(&format!(
        r"(?<=[;{{}}])\s*(if\s*\(([^(){{}};]*)\)\s*\{{\s*(goto\s+({IDENT})|return\b([^;{{}}]*))\s*;\s*\}})(\s*)(({IDENT})\s*=(?!=)\s*([^;{{}}=]+);)"
    ));
    let hits = finditer(&guard, &part.clean, part.opening, part.end);
    if hits.is_empty() {
        return Some(vec![]);
    }
    let flow = analyze_checked(source, name, None, false).ok()?;
    let Some(flow) = flow else { return Some(vec![]) };
    let clean = &part.clean;
    let mut sites = vec![];
    for hit in &hits {
        let sp = |k: usize| hit[2 * k].map(|a| (a, hit[2 * k + 1].unwrap()));
        let gs = |k: usize| sp(k).map(|(a, b)| &clean[a..b]);
        let dest = gs(8).unwrap();
        let test = gs(2).unwrap();
        let cleaned = replace_all(&replace_all(&replace_all(&replace_all(test, "==", ""), "!=", ""), "<=", ""), ">=", "");
        if !flow.names.contains(dest) || !pure(gs(9).unwrap()) || re(r"\+\+|--|=(?!=)").search(&cleaned, 0).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{}\b", esc(dest)));
        if word.search(test, 0).is_some() {
            continue;
        }
        match gs(4) {
            Some(label) if !label.is_empty() => {
                match flow.labels.iter().find(|(l, _)| l == label) {
                    None => continue,
                    Some((_, index)) => {
                        if flow.nodes[*index].live.contains(dest) {
                            continue;
                        }
                    }
                }
            }
            _ => {
                if word.search(gs(5).unwrap_or(&[]), 0).is_some() {
                    continue;
                }
            }
        }
        sites.push(hit.clone());
    }
    let build = |chosen: &[Vec<Option<usize>>]| -> Text {
        let mut edits = vec![];
        for hit in chosen {
            let (gstart, gend) = (hit[2].unwrap(), hit[3].unwrap());
            let (astart, aend) = (hit[14].unwrap(), hit[15].unwrap());
            let line = source[..gstart].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent = &source[line..gstart];
            let between: Text = if strip(indent).is_empty() { let mut b = vec!['\n']; b.extend_from_slice(indent); b } else { vec![' '] };
            let mut r = source[astart..aend].to_vec();
            r.extend(between);
            r.extend_from_slice(&source[gstart..gend]);
            edits.push((gstart, aend, r));
        }
        edit(source, &edits)
    };
    let mut results: Vec<(Text, Text)> = vec![];
    let mut groups: Vec<Vec<Vec<Option<usize>>>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.clone());
    }
    groups.extend(sites.iter().map(|s| vec![s.clone()]));
    for chosen in groups {
        if chosen.is_empty() {
            continue;
        }
        let text = build(&chosen);
        let entry = (cs(FAMILY), text);
        if !results.contains(&entry) {
            results.push(entry);
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_guard_assign_hoist.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
