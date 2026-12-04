//! narrow_copy_web.py: a wider local copied from a byte (or halfword) value, and the copy's reads moved to a local of that narrow type
//! (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::integer_repair_support::{address_taken, edit, locals_for, view, Decl, View};
use super::local_flow::{Flow, TooDeep};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

const FAMILY: &str = "narrow_copy_web";
const IDENT: &str = r"[A-Za-z_]\w*";
const NARROW: [&str; 4] = ["u8", "s8", "u16", "s16"];
const MASKS: [(&str, &str); 6] = [("0xFF", "u8"), ("0xff", "u8"), ("255", "u8"), ("0xFFFF", "u16"), ("0xffff", "u16"), ("65535", "u16")];

fn cast_of(k: &[char]) -> Option<&'static str> {
    let k = st(k);
    Some(match k.as_str() {
        "u8" | "unsigned char" => "u8",
        "s8" | "signed char" => "s8",
        "u16" | "unsigned short" => "u16",
        "s16" | "signed short" => "s16",
        _ => return None,
    })
}

fn narrow_name(t: &[char]) -> Option<&'static str> {
    let t = st(t);
    NARROW.iter().find(|n| **n == t).copied()
}

/// `_member_type(source, field)`.
fn member_type(source: &[char], field: &[char]) -> Option<&'static str> {
    let pat = format!(
        r"\b((?:unsigned|signed)\s+(?:char|short)|[su](?:8|16|32)|int|long|char|short|f32|f64)\s+{}\s*(?:\[[^\]]*\])?\s*;",
        esc(field)
    );
    let mut kinds: Vec<Text> = vec![];
    for m in re(&pat).find_all(source) {
        let k = collapse(group(source, &m, 1));
        let k = match cast_of(&k) {
            Some(c) => cs(c),
            None => k,
        };
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    if kinds.len() == 1 { narrow_name(&kinds[0]) } else { None }
}

/// `_narrow_source(source, clean, body_start, body_end, decl)`.
fn narrow_source(source: &[char], clean: &[char], bs: usize, be: usize, part: &View, decl: &Decl) -> Option<&'static str> {
    if let Some(n) = narrow_name(decl.type_(part)) {
        return Some(n);
    }
    let name = esc(decl.name(part));
    let text = &clean[bs..be];
    let sets = re(&format!(r"(?<![\w.>]){name}\s*=(?!=)([^;]*);")).find_all(text);
    let others = re(&format!(
        r"(?<![\w.>]){name}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{name}\b"
    ))
    .find_all(text);
    if sets.len() != 1 || !others.is_empty() {
        return None;
    }
    let value = strip(group(text, &sets[0], 1));
    let cast = cs(r"\(\s*(unsigned char|signed char|unsigned short|signed short|[su]8|[su]16)\s*\)\s*(.+)");
    if let Some(c) = fullmatch(&[&cast], DOTALL, value) {
        return cast_of(&value[c[2].unwrap()..c[3].unwrap()]);
    }
    let masks: Vec<String> = MASKS.iter().map(|(k, _)| k.to_string()).collect();
    let mask = cs(&format!(r"(.+?)\s*&\s*({})", masks.join("|")));
    if let Some(m) = fullmatch(&[&mask], DOTALL, value) {
        if !value[m[2].unwrap()..m[3].unwrap()].contains(&'|') {
            let k = st(&value[m[4].unwrap()..m[5].unwrap()]);
            return MASKS.iter().find(|(a, _)| *a == k).map(|(_, v)| *v);
        }
    }
    let member = cs(&format!(r"[\w\s\[\]*().+-]*?(?:->|\.)\s*({IDENT})"));
    if let Some(m) = fullmatch(&[&member], DOTALL, value) {
        let without: Text = st(value).replace("(*", "").chars().collect();
        if !without.contains(&'(') {
            return member_type(source, &value[m[2].unwrap()..m[3].unwrap()]);
        }
    }
    None
}

/// `_reachable(flow, start_nodes, name)`.
fn reachable(flow: &Flow, start: &BTreeSet<usize>, name: &[char]) -> BTreeSet<usize> {
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut stack: Vec<usize> = start.iter().copied().collect();
    let mut reads = BTreeSet::new();
    while let Some(index) = stack.pop() {
        if !seen.insert(index) {
            continue;
        }
        let node = &flow.nodes[index];
        if node.uses.contains(name) {
            reads.insert(index);
        }
        if node.defines.contains(name) && !node.uses.contains(name) {
            continue;
        }
        if node.defines.contains(name) {
            reads.insert(index);
        }
        stack.extend(node.successors.iter().copied());
    }
    reads
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let flow = match Flow::build(part.clone(), &locals_for(&part)) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(vec![]),
        Err(TooDeep) => return Err(Bail),
    };
    let clean = &part.clean;
    let (bs, be) = (part.opening + 1, part.end - 1);
    let decls: Vec<(Text, Decl)> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).collect();
    let find = |n: &[char]| decls.iter().rev().find(|(k, _)| k == n).map(|(_, d)| d);
    let mut result = vec![];
    let outside: Text = [&source[..part.opening], &source[part.end..]].concat();
    let copy_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*;"));
    for copy in copy_re.find_all(&clean[bs..be]) {
        let wide = group(&clean[bs..be], &copy, 1).to_vec();
        let byte = group(&clean[bs..be], &copy, 2).to_vec();
        let (Some(wd), Some(bd)) = (find(&wide), find(&byte)) else { continue };
        if wide == byte {
            continue;
        }
        if narrow_name(wd.type_(&part)).is_some() || address_taken(part.body(), &wide) {
            continue;
        }
        let Some(narrow) = narrow_source(&outside, clean, bs, be, &part, bd) else { continue };
        let at = bs + copy[0].unwrap();
        let copy_nodes: Vec<usize> =
            flow.nodes.iter().enumerate().filter(|(_, n)| n.start <= at && at < n.end && n.defines.contains(&wide)).map(|(i, _)| i).collect();
        if copy_nodes.is_empty() {
            continue;
        }
        let assign = re(&format!(r"\s*{}\s*=(?!=)", esc(&wide)));
        let other_defs: Vec<usize> = flow
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.defines.contains(&wide) && !copy_nodes.contains(i) && assign.match_at(&clean[n.start..n.end], 0).is_some())
            .map(|(i, _)| i)
            .collect();
        if other_defs.is_empty() {
            continue;
        }
        let mut web = BTreeSet::new();
        for &i in &copy_nodes {
            web.extend(reachable(&flow, &flow.nodes[i].successors, &wide));
        }
        if web.is_empty() {
            continue;
        }
        let mut rest = BTreeSet::new();
        for &i in &other_defs {
            rest.extend(reachable(&flow, &flow.nodes[i].successors, &wide));
        }
        if web.intersection(&rest).next().is_some() {
            continue;
        }
        let w = esc(&wide);
        let write = re(&format!(r"(?:\+\+|--)\s*{w}\b|(?<![\w.>]){w}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=|=(?!=))"));
        if web.iter().any(|&i| write.search(&clean[flow.nodes[i].start..flow.nodes[i].end], 0).is_some()) {
            continue;
        }
        let mut fresh = wide.clone();
        fresh.push('_');
        fresh.extend_from_slice(&byte);
        if word_re(&fresh).search(source, 0).is_some() {
            continue;
        }
        let g1 = span(&copy, 1);
        let mut edits: Vec<Edit> = vec![(bs + g1.0, bs + g1.1, fresh.clone())];
        let hit = re(&format!(r"(?<![\w.>]){w}\b"));
        for &i in &web {
            let node = &flow.nodes[i];
            for h in finditer(&hit, &clean[node.start..node.end], 0, node.end - node.start) {
                edits.push((node.start + h[0].unwrap(), node.start + h[1].unwrap(), fresh.clone()));
            }
        }
        let mut d = cs("\n  ");
        d.extend(cs(narrow));
        d.push(' ');
        d.extend_from_slice(&fresh);
        d.push(';');
        edits.push((wd.end, wd.end, d));
        result.push((FAMILY, edit(source, &edits)));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "narrow_copy_web.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
