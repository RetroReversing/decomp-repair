//! integer_constant_repairs.py: stage genuinely consumed integer-one operands inside a proven conditional phase.
//! Public: [`variants`]`(source, name, header, language, int_bits)`; `FAMILY`, `LIMIT`. Complete; a flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{re, re_m, rstrip, slice};
use super::wave21a_util::{dedup, encode, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "branch_integer_constant";
pub const LIMIT: usize = 6;

pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i128>) -> Result<Vec<(&'static str, Text)>, Bail> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) {
        return Ok(vec![]);
    }
    let mut sh = source.to_vec();
    sh.push('\n');
    sh.extend_from_slice(header);
    if re(r"\b(?:__LINE__|__COUNTER__|__FILE__|typeof|_Generic)\b|\\\n").search(&sh, 0).is_some() {
        return Ok(vec![]);
    }
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let part = &flow.part;
    let dom = dominators(&flow);
    let names: Vec<Text> = flow.locals.iter().map(|d| d.name(part).to_vec()).collect();
    if !macros_safe(source, header, part.body(), &names) {
        return Ok(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&sh)
        .iter()
        .map(|m| sh[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    if macros.contains(&cs("int")) {
        return Ok(vec![]);
    }
    let sizeof = re(r"\b(?:sizeof|_Alignof|_Static_assert)\b");
    let ident = re(IDENT);
    let one = re(r"(?<![\w.])1(?![\w.])");
    let member_left = format!(r"\s*{IDENT}\s*->\s*{IDENT}\s*=\s*");
    let mut uses: Vec<(usize, usize, usize)> = vec![];
    for (index, node) in flow.nodes.iter().enumerate() {
        let text = slice(&part.clean, node.start, node.end);
        if sizeof.search(text, 0).is_some() {
            continue;
        }
        if rstrip(text).last() != Some(&';') {
            continue;
        }
        if ident.find_all(text).iter().any(|m| macros.contains(&text[m[0].unwrap()..m[1].unwrap()].to_vec())) {
            continue;
        }
        for hit in one.find_all(text) {
            let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
            let left = rstrip(&text[..a]);
            let right = super::pattern_repairs::lstrip(&text[b..]);
            let argument = matches!(left.last(), Some('(' | ',')) && matches!(right.first(), Some(')' | ','));
            let member = fullmatch(&member_left, left).is_some() && right == [';'];
            if argument || member {
                uses.push((node.start + a, node.start + b, index));
            }
        }
    }
    let mut groups: Vec<(usize, Vec<(usize, usize, usize)>)> = vec![];
    let guard = re(r"(?:if\s*\([^{};]*\)|else)\s*$");
    for use_ in &uses {
        for &scope in block_path(part, use_.0).iter().skip(1) {
            let from = part.opening.max(scope.saturating_sub(256));
            if guard.search(slice(&part.clean, from, scope), 0).is_some() {
                match groups.iter_mut().find(|g| g.0 == scope) {
                    Some(g) => g.1.push(*use_),
                    None => groups.push((scope, vec![*use_])),
                }
            }
        }
    }
    let mut fresh = "__repair_integer_one".to_string();
    while super::wave21a_util::word_re(&cs(&fresh)).search(&sh, 0).is_some() {
        fresh.push('_');
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    let ordered = groups;
    let empty = BTreeSet::new();
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (scope, hits) in &ordered {
        if hits.len() < 2 {
            continue;
        }
        let first = hits.iter().map(|h| h.0).min().unwrap();
        let mut placements: Vec<(usize, usize)> = vec![];
        for (i, n) in flow.nodes.iter().enumerate() {
            if *scope < n.start
                && n.start <= first
                && block_path(part, n.start).last() == Some(scope)
                && hits.iter().all(|h| dom.get(&h.2).unwrap_or(&empty).contains(&i))
            {
                placements.push((n.start, i));
            }
        }
        placements.sort_by_key(|p| p.0);
        for (start, _) in placements.into_iter().take(3) {
            let f = cs(&fresh);
            let mut decl = cs("\n  int ");
            decl.extend_from_slice(&f);
            decl.push(';');
            let mut set = f.clone();
            set.extend(cs(" = 1;\n  "));
            let mut changes = vec![(part.opening + 1, part.opening + 1, decl), (start, start, set)];
            for h in hits {
                changes.push((h.0, h.1, f.clone()));
            }
            result.push((FAMILY, edit(source, &changes)));
            if result.len() >= LIMIT {
                return Ok(dedup(result));
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "integer_constant_repairs.variants" => {
            if a.len() != 5 || a[0] == "none" || a[1] == "none" || a[2] == "none" || (a[4] != "none" && a[4].parse::<i128>().is_err()) {
                return Some("ni".into());
            }
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { a[4].parse::<i128>().ok() };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
