//! float_cfg_local_reuse.py: reuse ordinary float locals whose values are disjoint in the full control-flow graph.
//! Complete (`Flow` nesting beyond `local_flow::MAX_DEPTH` is handed back as `ni`).
use super::csource::find;
use super::integer_repair_support::{edit, view, Decl, IDENT};
use super::local_flow::{Flow, TooDeep};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "float_cfg_local_reuse";
const LIMIT: usize = 128;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header='')`; `Err(TooDeep)`: the Python may answer or raise, keep it.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(Text, Text)>, TooDeep> {
    let (Some(part), Some(span)) = (view(source, name), find(source, name)) else { return Ok(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let clean = part.clean.clone();
    let fun = slice(&clean, span.0, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(fun, 0).is_some() {
        return Ok(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some()
    {
        return Ok(vec![]);
    }
    let decl_re = re_m(&format!(r"^[ \t]*f32\s+({IDENT})\s*;[ \t]*\n"));
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&decl_re, &clean, part.opening + 1, part.end) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (0, 0), name_span: (m[2].unwrap(), m[3].unwrap()) };
        let local = d.name(&part);
        let e = esc(local);
        let prefix = slice(&clean, part.opening + 1, d.start);
        if prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count()
            || re(&format!(r"\b[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?\s+\**\s*{e}\s*(?=[;=,\[])")).find_all(fun).len() != 1
            || re(&format!(r"(?:\.|->)\s*{e}\b")).search(fun, 0).is_some()
            || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{e}\b")).search(&macros, 0).is_some()
        {
            continue;
        }
        decls.push(d);
    }
    if decls.len() < 2 || decls.len() > 128 {
        return Ok(vec![]);
    }
    let Some(flow) = Flow::build(part.clone(), &decls)? else { return Ok(vec![]) };
    let mut refs: BTreeMap<Text, Vec<(usize, usize)>> = BTreeMap::new();
    for d in &decls {
        let local = d.name(&part).to_vec();
        if !flow.names.contains(&local) {
            continue;
        }
        let region = slice(&clean, d.end, part.end);
        let hits: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){}\b", esc(&local)))
            .find_all(region)
            .iter()
            .map(|m| (d.end + m[0].unwrap(), d.end + m[1].unwrap()))
            .collect();
        if !hits.is_empty() {
            refs.insert(local, hits);
        }
    }
    let mut conflicts: BTreeSet<(Text, Text)> = BTreeSet::new();
    let mut definitions: BTreeMap<Text, usize> = BTreeMap::new();
    let key = |a: &Text, b: &Text| if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
    for node in &flow.nodes {
        if decls.iter().any(|d| d.start <= node.start && node.start < d.end) {
            continue;
        }
        let mut outgoing: BTreeSet<&Text> = BTreeSet::new();
        for &i in &node.successors {
            outgoing.extend(flow.nodes[i].live.iter());
        }
        let live: Vec<&Text> = node.live.iter().collect();
        for (i, a) in live.iter().enumerate() {
            for b in &live[i + 1..] {
                conflicts.insert(key(a, b));
            }
        }
        for a in &node.defines {
            for b in &outgoing {
                if a != *b {
                    conflicts.insert(key(a, b));
                }
            }
        }
        for local in &node.defines {
            *definitions.entry(local.clone()).or_insert(0) += 1;
        }
    }
    let sp = cs(r"sp[0-9A-Fa-f]+");
    let mut candidates: Vec<((bool, bool, usize, Text, Text), usize)> = vec![];
    for (k, early) in decls.iter().enumerate() {
        let a = early.name(&part).to_vec();
        let Some(ra) = refs.get(&a) else { continue };
        for donor in &decls {
            let b = donor.name(&part).to_vec();
            let Some(rb) = refs.get(&b) else { continue };
            if a == b || ra.last().unwrap().1 >= rb[0].0 {
                continue;
            }
            if conflicts.contains(&key(&a, &b)) {
                continue;
            }
            let defs = definitions.get(&b).copied().unwrap_or(0);
            let plain = fullmatch(&[&sp], 0, &b).is_none();
            let distance = rb[0].0 - ra.last().unwrap().1;
            candidates.push(((plain, defs < 2, distance, a.clone(), b), k));
        }
    }
    candidates.sort_by(|x, y| x.0.cmp(&y.0));
    let mut out = vec![];
    for (rank, k) in candidates.into_iter().take(LIMIT) {
        let decl = &decls[k];
        let mut changes = vec![(decl.start, decl.end, vec![])];
        changes.extend(refs[&rank.3].iter().map(|&(s, e)| (s, e, rank.4.clone())));
        out.push((cs(FAMILY), edit(source, &changes)));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cfg_local_reuse.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => None,
    }
}
