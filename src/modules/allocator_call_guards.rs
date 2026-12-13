//! allocator_call_guards.py: equivalent call branches for an initialized, unescaped pointer; the CFG proves every added read.
//!
//! Public API (Python names kept), used by the modules that import this one:
//! * [`context`]`(source, name, header) -> Option<(View, Vec<Decl>, Macros)>`: `None` is the Python's `(None, [], {})`.
//! * [`declarations`]`(part) -> Vec<Decl>`: initialized pointer storage, including pointers to char/byte arrays.
//! * [`dominators`]`(flow) -> Dominators`: block index to the set of blocks that dominate it (reachable blocks only; empty
//!   when the flow has no entry). Python's per-flow memo is not ported (callers keep their own `Flow` or recompute).
//! * [`variants`]`(source, name, header)`; `LIMIT`, `MARKER`.
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::integer_repair_support::{edit, view, Decl, View, IDENT};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice};
use super::pointer_pair_repairs::{self, Macros};
use super::wave21a_util::{encode, esc, Bail};
use super::{cs, wave21a_util::Text};
use std::collections::{BTreeMap, BTreeSet};

pub const LIMIT: usize = 24;
pub const MARKER: &str = "__repair_pointer_balance";
/// Block index to the blocks that dominate it.
pub type Dominators = BTreeMap<usize, BTreeSet<usize>>;

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `context(source, name, header)`.
pub fn context(source: &[char], name: &[char], header: &[char]) -> Option<(View, Vec<Decl>, Macros)> {
    let (part, pointers, macros) = pointer_pair_repairs::context(source, name, header, false)?;
    let invoked = idents(part.body());
    if macros.iter().any(|(key, _, body)| invoked.contains(key) && (body.contains(&'\\') || body.contains(&'#'))) {
        return None;
    }
    Some((part, pointers, macros))
}

fn pointer_array() -> crate::pyre::Regex {
    re(&format!(r"\b(char|[su]8)\s*\(\s*\*\s*({IDENT})\s*\)\s*\[\s*\d+\s*\]\s*;"))
}

/// `declarations(part)`.
pub fn declarations(part: &View) -> Vec<Decl> {
    let mut pointers = pointer_pair_repairs::declarations(part, false);
    let pattern = pointer_array();
    let body = part.body();
    let clean = &part.clean;
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let name = group(clean, &m, 2).to_vec();
        let e = esc(&name);
        let from = clean[..part.opening].iter().rposition(|c| ";{}".contains(*c)).map_or(0, |p| p + 1);
        let signature = &clean[from..part.opening];
        if re(&format!(r"\b{e}\b")).search(signature, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b(?:{IDENT})\s+\**\s*{e}\s*(?=[;=,\[])")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?&)\s*\(*\s*{e}\b")).search(body, 0).is_some() {
            continue;
        }
        let same = finditer(&pattern, body, 0, body.len()).iter().filter(|x| group(body, x, 2) == name.as_slice()).count();
        if same != 1 {
            continue;
        }
        let prefix = rstrip(slice(clean, part.opening + 1, m[0].unwrap()));
        if prefix.is_empty() || ";{}".contains(prefix[prefix.len() - 1]) {
            pointers.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) });
        }
    }
    let plain = re(&format!(r"\b((?:struct\s+)?{IDENT}\s*\*+)\s*({IDENT})\s*;"));
    pointers
        .into_iter()
        .filter(|d| {
            let n = d.name(part);
            let a = finditer(&plain, body, 0, body.len()).iter().filter(|m| group(body, m, 2) == n).count();
            let b = finditer(&pattern, body, 0, body.len()).iter().filter(|m| group(body, m, 2) == n).count();
            a + b == 1
        })
        .collect()
}

fn compute(flow: &Flow) -> Dominators {
    let (order, predecessors) = flow.reachability();
    let words = order.len().div_ceil(64).max(1);
    let position: BTreeMap<usize, usize> = order.iter().enumerate().map(|(bit, &i)| (i, bit)).collect();
    let mut everything = vec![!0u64; words];
    let spare = words * 64 - order.len();
    if spare > 0 {
        everything[words - 1] >>= spare;
    }
    let single = |bit: usize| {
        let mut v = vec![0u64; words];
        v[bit / 64] |= 1 << (bit % 64);
        v
    };
    let mut masks: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
    for &i in &order {
        masks.insert(i, if Some(i) == flow.entry { single(position[&i]) } else { everything.clone() });
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &index in order.iter().skip(1) {
            let mut value = everything.clone();
            for parent in &predecessors[&index] {
                for (w, x) in value.iter_mut().zip(&masks[parent]) {
                    *w &= *x;
                }
            }
            let own = single(position[&index]);
            for (w, x) in value.iter_mut().zip(&own) {
                *w |= *x;
            }
            if value != masks[&index] {
                masks.insert(index, value);
                changed = true;
            }
        }
    }
    masks
        .into_iter()
        .map(|(index, mask)| (index, (0..order.len()).filter(|&bit| mask[bit / 64] >> (bit % 64) & 1 == 1).map(|bit| order[bit]).collect()))
        .collect()
}

/// `dominators(flow)`: unknown/unreachable blocks cannot prove an initialization, including forward-jump entries.
pub fn dominators(flow: &Flow) -> Dominators {
    if flow.entry.is_none() {
        return BTreeMap::new();
    }
    compute(flow)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some((part, _, macros)) = context(source, name, header) else { return Ok(vec![]) };
    let mut sh = source.to_vec();
    sh.extend_from_slice(header);
    if super::pattern_repairs::contains(&sh, MARKER) {
        return Ok(vec![]);
    }
    let pointers = declarations(&part);
    let names: BTreeSet<Text> = pointers.iter().map(|d| d.name(&part).to_vec()).collect();
    for (_, params, body) in &macros {
        let free: BTreeSet<Text> = idents(body).difference(&idents(params.as_deref().unwrap_or(&[]))).cloned().collect();
        if names.intersection(&free).next().is_some() {
            return Ok(vec![]);
        }
    }
    let Some(flow) = analyze_checked(source, name, Some(&pointers), false)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let mut guards: Vec<(Text, usize)> = vec![];
    let body = part.body();
    for decl in &pointers {
        let variable = decl.name(&part).to_vec();
        let v = esc(&variable);
        let writes_text =
            re(&format!(r"\b{v}\s*(?:=(?!=)|[+\-*/%&|^]=|\+\+|--)|(?:\+\+|--)\s*\b{v}\b")).find_all(body).len();
        if writes_text != 1 {
            continue;
        }
        let writes: Vec<usize> = flow
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.defines.contains(&variable) && !(node.start <= decl.start && decl.start < node.end))
            .map(|(i, _)| i)
            .collect();
        if writes.len() != 1 {
            continue;
        }
        let index = writes[0];
        let text = slice(&part.clean, flow.nodes[index].start, flow.nodes[index].end);
        if super::wave24a_util::fullmatch(&format!(r"\s*{v}\s*=\s*&\s*{IDENT}\s*;\s*"), text).is_some() {
            guards.push((variable, index));
        }
    }
    let mut calls: Vec<(Text, usize, usize, usize)> = vec![];
    let skip: [&str; 6] = ["return", "if", "while", "for", "switch", "sizeof"];
    for (index, node) in flow.nodes.iter().enumerate() {
        let text = slice(&part.clean, node.start, node.end);
        let Some(hit) = re(&format!(r"\s*({IDENT})\s*\(")).match_at(text, 0) else { continue };
        let callee = group(text, &hit, 1).to_vec();
        if macros.iter().any(|m| m.0 == callee) || skip.iter().any(|s| cs(s) == callee) {
            continue;
        }
        let opening = node.start + hit[1].unwrap() - 1;
        if let Some(end) = close(&part.clean, opening, '(', ')') {
            let tail = slice(&part.clean, end, node.end);
            if super::wave24a_util::fullmatch(r"\s*;", tail).is_some() {
                calls.push((callee, index, node.start, node.end));
            }
        }
    }
    let mut frequency: BTreeMap<Text, usize> = BTreeMap::new();
    for c in &calls {
        *frequency.entry(c.0.clone()).or_insert(0) += 1;
    }
    calls.reverse();
    calls.sort_by_key(|c| std::cmp::Reverse(frequency[&c.0]));
    let mut pools: Vec<Vec<(&'static str, Text)>> = vec![];
    let empty = BTreeSet::new();
    for (variable, initialized) in guards.iter().take(2) {
        let mut pool = vec![];
        let eligible: Vec<&(Text, usize, usize, usize)> = calls.iter().filter(|c| dom.get(&c.1).unwrap_or(&empty).contains(initialized)).take(6).collect();
        let var = variable.iter().collect::<String>();
        for (_, _, start, end) in eligible {
            let statement = slice(source, *start, *end).iter().collect::<String>();
            for nested in [false, true] {
                let mut branch = format!("if ((unsigned long){var} & 0x100) {{\n{statement}\n}} else {{\n{statement}\n}}");
                if nested {
                    branch = format!("if ((unsigned long){var} & 0x10000) {{\n{branch}\n}} else {{\n{branch}\n}}");
                }
                pool.push(("balanced_pointer_calls", edit(source, &[(*start, *end, cs(&format!("/*{MARKER}*/{branch}")))])));
            }
        }
        pools.push(pool);
    }
    let longest = pools.iter().map(|p| p.len()).max().unwrap_or(0);
    let mut out = vec![];
    for k in 0..longest {
        for p in &pools {
            if let Some(item) = p.get(k) {
                out.push(item.clone());
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "allocator_call_guards.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        "allocator_call_guards.declarations" | "allocator_call_guards.dominators" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            use super::fmt::{list, tuple};
            let (source, n, header) = (text(a[0]), text(a[1]), text(a[2]));
            let Some((part, pointers, _)) = context(&source, &n, &header) else { return Some("[]".into()) };
            if name.ends_with("declarations") {
                let ds = declarations(&part);
                return Some(list(&ds, |d| {
                    tuple(&[super::fmt::s(d.type_(&part)), super::fmt::s(d.name(&part)), d.start.to_string(), d.end.to_string()])
                }));
            }
            let flow = match analyze_checked(&source, &n, Some(&pointers), false) {
                Ok(Some(f)) => f,
                Ok(None) => return Some("[]".into()),
                Err(_) => return Some("ni".into()),
            };
            let dom = dominators(&flow);
            Some(list(&dom.iter().collect::<Vec<_>>(), |(k, v)| {
                tuple(&[k.to_string(), list(&v.iter().collect::<Vec<_>>(), |x| x.to_string())])
            }))
        }
        _ => None,
    }
}
