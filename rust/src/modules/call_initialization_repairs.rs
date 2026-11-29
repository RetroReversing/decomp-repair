//! call_initialization_repairs.py: place an unescaped constant local reset in an existing call argument. Complete (`Flow`
//! nesting beyond `local_flow::MAX_DEPTH` is handed back as `ni`).
//!
//! The Python walks `predecessors[...]`, a `set` of node numbers, in the set's own order and memoises on the way; that order
//! (CPython's open-addressing table) is reproduced by [`set_order`] so the answers agree even where the memo makes them depend on it.
use super::integer_repair_support::{edit, split_args, NUMBER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close_paren, re};
use super::wave3_m_util::{fullmatch, Caps};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const LIMIT: usize = 8;

/// The order CPython 3.12 iterates a `set` of small non-negative ints built by `add` in the given order.
pub fn set_order(inserted: &[usize]) -> Vec<usize> {
    const LINEAR: usize = 9;
    struct Table {
        slots: Vec<Option<usize>>,
        fill: usize,
    }
    fn put(table: &mut Table, key: usize) {
        let mask = table.slots.len() - 1;
        let (mut i, mut perturb) = (key & mask, key);
        loop {
            let probes = if i + LINEAR <= mask { LINEAR } else { 0 };
            for k in 0..=probes {
                if table.slots[i + k].is_none() {
                    table.slots[i + k] = Some(key);
                    return;
                }
            }
            perturb >>= 5;
            i = (i * 5 + 1 + perturb) & mask;
        }
    }
    let mut table = Table { slots: vec![None; 8], fill: 0 };
    let mut members: BTreeSet<usize> = BTreeSet::new();
    for &key in inserted {
        if !members.insert(key) {
            continue;
        }
        put(&mut table, key);
        table.fill += 1;
        let mask = table.slots.len() - 1;
        if table.fill * 5 >= mask * 3 {
            let used = members.len();
            let minused = if used > 50000 { used * 2 } else { used * 4 };
            let mut size = 8;
            while size <= minused {
                size <<= 1;
            }
            let old: Vec<usize> = table.slots.iter().flatten().copied().collect();
            table = Table { slots: vec![None; size], fill: 0 };
            for k in old {
                put(&mut table, k);
                table.fill += 1;
            }
        }
    }
    table.slots.iter().flatten().copied().collect()
}

fn assignment(flow: &Flow, start: usize, end: usize, name: &[char]) -> Option<Text> {
    let pat = cs(&format!(r"\s*{}\s*=\s*({NUMBER})\s*;\s*", escape(name).iter().collect::<String>()));
    let text = &flow.part.clean[start..end];
    let m: Caps = fullmatch(&[&pat], 0, text)?;
    Some(text[m[2].unwrap()..m[3].unwrap()].to_vec())
}

fn call(flow: &Flow, index: usize, variable: &[char]) -> Option<(Text, usize, usize)> {
    let node = &flow.nodes[index];
    let clean = &flow.part.clean;
    let text = &clean[node.start..node.end];
    let m = fullmatch(&[&cs(r"\s*([A-Za-z_]\w*)\s*\((.*)\)\s*;\s*")], crate::pyre::DOTALL, text)?;
    let callee = &text[m[2].unwrap()..m[3].unwrap()];
    if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| cs(k) == callee) || node.uses.contains(variable) {
        return None;
    }
    let opening = clean[node.start..node.end].iter().position(|&c| c == '(')? + node.start;
    let end = close_paren(clean, opening)?;
    if end != node.end - 1 || re(&format!(r"\b{}\b", escape(variable).iter().collect::<String>())).search(text, 0).is_some() {
        return None;
    }
    let args = split_args(&clean[opening + 1..end - 1]);
    let first = args.first()?;
    Some((callee.to_vec(), opening + 1 + first.0, opening + 1 + first.1))
}

fn proves(
    flow: &Flow,
    predecessors: &BTreeMap<usize, Vec<usize>>,
    variable: &[char],
    value: &[char],
    memo: &mut BTreeMap<usize, bool>,
    previous: usize,
    visiting: &BTreeSet<usize>,
) -> bool {
    if let Some(&v) = memo.get(&previous) {
        return v;
    }
    if visiting.contains(&previous) || memo.len() + visiting.len() > 64 {
        return false;
    }
    let prior = &flow.nodes[previous];
    let result = if prior.defines.contains(variable) {
        matches!(assignment(flow, prior.start, prior.end, variable), Some(d) if d == value)
    } else {
        let parents = &predecessors[&previous];
        let mut deeper = visiting.clone();
        deeper.insert(previous);
        !parents.is_empty() && parents.iter().all(|&p| proves(flow, predecessors, variable, value, memo, p, &deeper))
    };
    memo.insert(previous, result);
    result
}

/// `variants(source, name)`; `None`: hand back to the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let flow = match analyze_checked(source, name, None, false) {
        Err(_) => return None,
        Ok(None) => return Some(vec![]),
        Ok(Some(f)) => f,
    };
    let clean = &flow.part.clean;
    let mut result: Vec<(Text, Text)> = vec![];
    let mut inserted: BTreeMap<usize, Vec<usize>> = (0..flow.nodes.len()).map(|i| (i, vec![])).collect();
    for (i, node) in flow.nodes.iter().enumerate() {
        for &s in &node.successors {
            inserted.get_mut(&s).unwrap().push(i);
        }
    }
    let predecessors: BTreeMap<usize, Vec<usize>> = inserted.iter().map(|(k, v)| (*k, set_order(v))).collect();
    let dedupe = |r: &[(Text, Text)]| -> Vec<(Text, Text)> {
        let mut out: Vec<(Text, Text)> = vec![];
        for e in r {
            if !out.contains(e) {
                out.push(e.clone());
            }
        }
        out.truncate(LIMIT);
        out
    };
    for decl in &flow.locals {
        let variable = decl.name(&flow.part).to_vec();
        for (index, node) in flow.nodes.iter().enumerate() {
            let Some(value) = assignment(&flow, node.start, node.end, &variable) else { continue };
            let prefix = super::pattern_repairs::rstrip(&clean[..node.start]);
            if !matches!(prefix.last(), Some(';' | '{' | '}')) {
                continue;
            }
            let mut pending: Vec<usize> = node.successors.iter().copied().collect();
            let mut seen: BTreeSet<usize> = BTreeSet::new();
            let mut targets: Vec<(usize, (Text, usize, usize))> = vec![];
            let mut valid = true;
            while !pending.is_empty() && valid {
                let current = pending.pop().unwrap();
                if seen.contains(&current) {
                    continue;
                }
                seen.insert(current);
                let following = &flow.nodes[current];
                if seen.len() > 48 || !(node.end <= following.start && following.start <= node.end + 1600) {
                    valid = false;
                } else if let Some(target) = call(&flow, current, &variable) {
                    targets.push((current, target));
                } else if following.uses.contains(&variable) || following.defines.contains(&variable) || following.successors.is_empty() {
                    valid = false;
                } else {
                    pending.extend(following.successors.iter().copied());
                }
            }
            let callees: BTreeSet<&Text> = targets.iter().map(|t| &t.1 .0).collect();
            if !valid || targets.is_empty() || callees.len() != 1 {
                continue;
            }
            let mut edits: Vec<(usize, usize, Text)> = vec![(node.start, node.end, vec![])];
            for (_, (_, start, end)) in &targets {
                let mut r = cs("(");
                r.extend_from_slice(&variable);
                r.extend(cs(" = "));
                r.extend_from_slice(&value);
                r.extend(cs(", "));
                r.extend_from_slice(&source[*start..*end]);
                r.push(')');
                edits.push((*start, *end, r));
            }
            result.push((cs("call_initialization"), edit(source, &edits)));
            for (other, later) in flow.nodes.iter().enumerate() {
                let Some(reset) = assignment(&flow, later.start, later.end, &variable) else { continue };
                if other == index || reset != value || later.start <= node.end {
                    continue;
                }
                let mut memo: BTreeMap<usize, bool> = BTreeMap::new();
                let parents = &predecessors[&other];
                let none = BTreeSet::new();
                let proven = !parents.is_empty() && parents.iter().all(|&p| proves(&flow, &predecessors, &variable, &value, &mut memo, p, &none));
                if proven {
                    let mut more = edits.clone();
                    more.push((later.start, later.end, vec![]));
                    result.push((cs("call_initialization"), edit(source, &more)));
                }
            }
            if result.len() >= LIMIT {
                return Some(dedupe(&result));
            }
        }
    }
    Some(dedupe(&result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_initialization_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
