//! sibling_arm_scope.py: a pointer set afresh in sibling arms, and a count that must out-rank it: the split and the weight
//! in one child. Complete.
use super::integer_repair_support::{edit, view, IDENT};
use super::local_web_split;
use super::csource::strip as strip_chars;
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::run_weight_scope::{match_close, statement_end, units};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const SPLIT: &str = "sibling_arm_pointer_scope";
const HELD: &str = "sibling_arm_held_count";
const LIMIT: usize = 96;
const BLOCKS: usize = 8;
const TAILS: usize = 6;

fn barred() -> crate::pyre::Regex {
    re(r"\b(?:break|continue|goto|case|default|asm|__asm__|volatile|setjmp|longjmp)\b|(?<![\w?])[A-Za-z_]\w*\s*:(?!:)")
}

/// `_pointers(source, name)`: locals declared as pointers that take the same symbol's address in two places or more.
fn pointers(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = slice(&part.clean, part.opening, part.end);
    let address = re(&format!(r"(?<![\w.>*])({IDENT})\s*=\s*(&\s*{IDENT}(?:\s*\[\s*0\s*\])?|{IDENT})\s*;"));
    let mut found: Vec<(Text, Vec<Text>)> = vec![];
    for m in finditer(&address, body, 0, body.len()) {
        let n = group(body, &m, 1).to_vec();
        let v: Text = group(body, &m, 2).iter().copied().filter(|&c| !py_isspace(c)).collect();
        if let Some(e) = found.iter_mut().find(|e| e.0 == n) { e.1.push(v); } else { found.push((n, vec![v])); }
    }
    found
        .into_iter()
        .filter(|(n, values)| {
            let uniq: BTreeSet<&Text> = values.iter().collect();
            let ne: String = escape(n).iter().collect();
            values.len() > uniq.len() && re(&format!(r"\*\s*{ne}\b[^;{{}}()=]*[;,=]")).search(body, 0).is_some()
        })
        .map(|(n, _)| n)
        .collect()
}

/// `_tails(source, name)`: every `if` that follows an `else`, wrappable in a one-shot scope.
fn tails(source: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let Some(part) = view(source, name) else { return vec![] };
    let region = slice(&part.clean, part.opening, part.end);
    let bar = barred();
    let mut found = vec![];
    for m in finditer(&re(r"\belse\s+(?=if\b)"), region, 0, region.len()) {
        let start = part.opening + m[1].unwrap();
        let end = statement_end(&part.clean, start, part.end - 1);
        if end > 0 && bar.search(slice(&part.clean, start, end as usize), 0).is_none() {
            found.push((start, end as usize));
        }
    }
    found
}

fn wrap(source: &[char], start: usize, end: usize) -> Text {
    let mut w = cs("do { ");
    w.extend_from_slice(strip_chars(slice(source, start, end)));
    w.extend(cs(" } while (0);"));
    edit(source, &[(start, end, w)])
}

fn weighted(source: &[char], name: &[char], pointers: &[Text]) -> Vec<Text> {
    let alts: Vec<String> = pointers.iter().map(|p| escape(p).iter().collect::<String>()).collect();
    let named = re(&format!(r"\b(?:{})(?:_\d+|_b\d+)?\b", alts.join("|")));
    let blocks: Vec<(usize, usize)> = units(source, name)
        .into_iter()
        .filter(|u| u.4 == 0 && named.search(&u.2, 0).is_some())
        .map(|u| (u.0, u.1))
        .collect();
    let mut tl: Vec<(usize, usize)> = tails(source, name).into_iter().filter(|&(a, b)| named.search(slice(source, a, b), 0).is_some()).collect();
    tl.sort_by_key(|&(a, b)| (b - a, a));
    tl.iter().take(TAILS).chain(blocks.iter().take(BLOCKS)).map(|&(a, b)| wrap(source, a, b)).collect()
}

/// (global, condition span, first arm span, where to declare)
type Guard = (Text, (usize, usize), (usize, usize), usize);

fn guard(source: &[char], name: &[char]) -> Option<Guard> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let head = re(&format!(r"(?<![\w.])if\s*\(\s*({IDENT})\s*(?:(?:!=|==|<=?|>=?)\s*-?\w+\s*)?\)\s*\{{"));
    let clip = &clean[..part.end.min(clean.len())];
    for m in finditer(&head, clip, part.opening + 1, part.end) {
        let g = group(clip, &m, 1).to_vec();
        let ge: String = escape(&g).iter().collect();
        if re(&format!(r"\bextern\s+(?:(?:unsigned|signed)\s+)?{IDENT}\s+{ge}\s*;")).search(source, 0).is_none() {
            continue;
        }
        let before = slice(clean, part.opening + 1, m[0].unwrap());
        if re(r"\b(?:if|for|while|do|switch|return|goto)\b|\b[A-Za-z_]\w*\s*\(").search(before, 0).is_some() {
            continue;
        }
        let brace = m[1].unwrap() - 1;
        let end = match_close(clean, brace, '{', '}');
        if end < 0 {
            continue;
        }
        let end = end as usize;
        let body = slice(clean, brace, end);
        if re(&format!(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b){IDENT}\s*\(")).search(body, 0).is_some() {
            continue;
        }
        let assign = format!(
            r"(?:\b{ge}|\]|->\s*\w+)\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ge}\b|\b{ge}\s*(?:\+\+|--)|(?<!&)&\s*{ge}\b|(?:^|[;{{}}])\s*\*"
        );
        if re(&assign).search(body, 0).is_some() {
            continue;
        }
        let eclip = &clean[..end.min(clean.len())];
        let Some(inner) = re(r"(?<![\w.])if\s*\(").search(eclip, brace + 1) else { continue };
        let close = match_close(clean, inner[1].unwrap() - 1, '(', ')');
        let opening = if close > 0 { re(r"\s*\{").match_at(clean, close as usize) } else { None };
        let stop = match &opening {
            Some(o) => match_close(clean, o[1].unwrap() - 1, '{', '}'),
            None => -1,
        };
        if stop < 0 {
            continue;
        }
        let o = opening.unwrap();
        if re(&format!(r"\b{ge}\b")).search(slice(clean, o[1].unwrap(), stop as usize), 0).is_none() {
            continue;
        }
        return Some((g, (m[0].unwrap(), brace), (o[1].unwrap() - 1, stop as usize), part.opening + 1));
    }
    None
}

fn hold(source: &[char], name: &[char]) -> Option<Text> {
    let (g, condition, arm, top) = guard(source, name)?;
    let mut held = cs("held_");
    held.extend_from_slice(&g);
    let he: String = escape(&held).iter().collect();
    if re(&format!(r"\b{he}\b")).search(source, 0).is_some() {
        return None;
    }
    let part = view(source, name)?;
    let rx = re(&format!(r"(?<![\w.>]){}\b", escape(&g).iter().collect::<String>()));
    let mut edits: Vec<Edit> = vec![];
    let mut decl = cs("\n    int ");
    decl.extend_from_slice(&held);
    decl.extend(cs(" = "));
    decl.extend_from_slice(&g);
    decl.push(';');
    edits.push((top, top, decl));
    for (a, b) in [condition, arm] {
        let region = slice(&part.clean, a, b);
        for m in finditer(&rx, region, 0, region.len()) {
            edits.push((a + m[0].unwrap(), a + m[1].unwrap(), held.clone()));
        }
    }
    Some(edit(source, &edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let pointers = pointers(source, name);
    if pointers.is_empty() {
        return vec![];
    }
    let mut bases: Vec<(Text, bool)> = vec![(source.to_vec(), false)];
    let unscoped: Vec<crate::pyre::Regex> = pointers
        .iter()
        .map(|p| re(&format!(r"\*\s*{}\s*;", escape(p).iter().collect::<String>())))
        .collect();
    for (_, child) in local_web_split::variants(source, name) {
        if unscoped.iter().any(|r| r.search(&child, 0).is_none()) {
            bases.push((child, true));
        }
    }
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    seen.insert(source.to_vec());
    let mut per_base: Vec<Vec<(String, Text)>> = vec![];
    for (base, was_split) in bases.iter().rev() {
        for held in [hold(base, name), None] {
            let start = held.clone().unwrap_or_else(|| base.clone());
            let family = if held.is_some() { HELD } else { SPLIT };
            let mut children: Vec<Text> = vec![];
            if let (Some(h), true) = (&held, *was_split) {
                children.push(h.clone());
            }
            children.extend(weighted(&start, name, &pointers));
            let fresh: Vec<(String, Text)> = children.into_iter().filter(|c| !seen.contains(c)).map(|c| (family.to_string(), c)).collect();
            seen.extend(fresh.iter().map(|f| f.1.clone()));
            per_base.push(fresh);
        }
    }
    let mut result = vec![];
    let mut at = 0;
    while result.len() < LIMIT && per_base.iter().any(|g| at < g.len()) {
        for g in &per_base {
            if at < g.len() {
                result.push(g[at].clone());
            }
        }
        at += 1;
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_arm_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
