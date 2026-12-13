//! phase_lifetime_repairs.py: split a fully dominated value phase, then try an existing disjoint-lifetime merge.
//!
//! Public API (Python names kept): [`reaching`], [`splits`], [`variants`], [`python_set_order`], `FAMILY`, `LIMIT`.
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
//! `phase_lifetime_repairs` and `integer_lifetime_repairs` import each other: this one calls the other's
//! `variants` and `strip_number_suffix`, the other calls [`reaching`] and [`python_set_order`] here.
use super::allocator_call_guards::{context, dominators};
use super::call_lifetime_repairs::block_path;
use super::integer_lifetime_repairs;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, INTEGER};
use super::local_flow::{analyze_checked, disjoint, Flow, TooDeep};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, Edit};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

pub const FAMILY: &str = "paired_integer_lifetimes";
pub const LIMIT: usize = 16;

const INTEGER_TYPES: &[&str] = &["s32", "u32", "int", "unsigned int", "signed int"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `reaching(flow, variable, reachable)`: the definitions of `variable` (node numbers, -1 for the function's entry) that
/// reach each reachable node (the least fixpoint, whatever the visiting order).
pub fn reaching(flow: &Flow, variable: &[char], reachable: &BTreeSet<usize>) -> BTreeMap<usize, BTreeSet<i64>> {
    let mut parents: BTreeMap<usize, BTreeSet<usize>> = reachable.iter().map(|&i| (i, BTreeSet::new())).collect();
    let mut children: BTreeMap<usize, Vec<usize>> = reachable.iter().map(|&i| (i, vec![])).collect();
    for &i in reachable {
        for &child in &flow.nodes[i].successors {
            if reachable.contains(&child) {
                parents.get_mut(&child).unwrap().insert(i);
                children.get_mut(&i).unwrap().push(child);
            }
        }
    }
    let mut incoming: BTreeMap<usize, BTreeSet<i64>> = reachable.iter().map(|&i| (i, BTreeSet::new())).collect();
    let mut outgoing = incoming.clone();
    let mut pending: BTreeSet<usize> = reachable.clone();
    while let Some(&i) = pending.iter().next() {
        pending.remove(&i);
        let mut value: BTreeSet<i64> = BTreeSet::new();
        for p in &parents[&i] {
            value.extend(outgoing[p].iter().copied());
        }
        if flow.entry == Some(i) {
            value.insert(-1);
        }
        let after: BTreeSet<i64> = if flow.nodes[i].defines.contains(variable) { BTreeSet::from([i as i64]) } else { value.clone() };
        if value != incoming[&i] || after != outgoing[&i] {
            let changed_out = after != outgoing[&i];
            incoming.insert(i, value);
            outgoing.insert(i, after);
            if changed_out {
                pending.extend(children[&i].iter().copied());
            }
        }
    }
    incoming
}

/// The iteration order of Python's `set(d)` for a dict `d` whose keys (non-negative ints) are given in insertion order
/// (CPython 3.12's open-addressing table, including its one big resize for a dict argument).
pub fn python_set_order(keys: &[usize]) -> Vec<usize> {
    struct Table {
        slots: Vec<Option<usize>>,
        fill: usize,
        used: usize,
    }
    fn place(slots: &mut [Option<usize>], key: usize) {
        let mask = slots.len() - 1;
        let mut i = key & mask;
        let mut perturb = key;
        loop {
            let probes = if i + 9 <= mask { 9 } else { 0 };
            for k in 0..=probes {
                if slots[i + k].is_none() {
                    slots[i + k] = Some(key);
                    return;
                }
            }
            perturb >>= 5;
            i = (i.wrapping_mul(5).wrapping_add(1).wrapping_add(perturb)) & mask;
        }
    }
    impl Table {
        fn resize(&mut self, minused: usize) {
            let mut size = 8;
            while size <= minused {
                size <<= 1;
            }
            let mut slots = vec![None; size];
            for key in self.slots.iter().flatten() {
                place(&mut slots, *key);
            }
            self.slots = slots;
            self.fill = self.used;
        }
        fn add(&mut self, key: usize) {
            place(&mut self.slots, key);
            self.fill += 1;
            self.used += 1;
            let mask = self.slots.len() - 1;
            if self.fill * 5 < mask * 3 {
                return;
            }
            let minused = if self.used > 50000 { self.used * 2 } else { self.used * 4 };
            self.resize(minused);
        }
    }
    let mut table = Table { slots: vec![None; 8], fill: 0, used: 0 };
    if (table.fill + keys.len()) * 5 >= (table.slots.len() - 1) * 3 {
        let minused = (table.used + keys.len()) * 2;
        table.resize(minused);
    }
    for &k in keys {
        table.add(k);
    }
    table.slots.iter().flatten().copied().collect()
}

fn wide_decl() -> crate::pyre::Regex {
    re(&format!(
        r"\b((?:f32|f64|float|double)|(?:{INTEGER}|f32|f64|float|double|void|struct\s+{IDENT}|{IDENT})\s*\*+)\s*({IDENT})\s*;"
    ))
}

/// `_float_pointer_locals(part)`: top-level float and pointer locals with one declaration and no address taken.
pub fn float_pointer_locals(part: &View) -> Vec<Decl> {
    let mut found = vec![];
    let clean = &part.clean;
    let body = part.body();
    for m in finditer(&wide_decl(), clean, part.opening + 1, part.end) {
        let start = m[0].unwrap();
        let prefix = rstrip(slice(clean, part.opening + 1, start));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let decl = Decl { start, end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
        let name = esc(decl.name(part));
        let declared = re(&format!(
            r"(?:\b(?:{INTEGER}|f32|f64|float|double|void)\s*\**|\b{IDENT}\s*\*+)\s*{name}\s*(?=[;=,\[])"
        ))
        .find_all(body)
        .len();
        if declared != 1 || re(&format!(r"(?&)\s*{name}\b")).search(body, 0).is_some() {
            continue;
        }
        found.push(decl);
    }
    found
}

/// `splits(source, name, header='')`: up to four sources with one fully dominated phase of a local renamed.
pub fn splits(source: &[char], name: &[char], header: &[char]) -> Result<Vec<Text>, TooDeep> {
    if context(source, name, header).is_none() {
        return Ok(vec![]);
    }
    let part = view(source, name);
    let wide = part.as_ref().map(float_pointer_locals).unwrap_or_default();
    let wide_names: BTreeSet<Text> = match &part {
        Some(p) => wide.iter().map(|d| d.name(p).to_vec()).collect(),
        None => BTreeSet::new(),
    };
    let declarations: Option<Vec<Decl>> = if wide.is_empty() {
        None
    } else {
        let mut all = locals_for(part.as_ref().unwrap());
        all.extend(wide.iter().cloned());
        Some(all)
    };
    let Some(flow) = analyze_checked(source, name, declarations.as_deref(), false)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let reachable: BTreeSet<usize> = dom.keys().copied().collect();
    let fp = &flow.part;
    let mut result: Vec<(bool, Text, Text)> = vec![];
    'locals: for decl in &flow.locals {
        if block_path(fp, decl.start) != vec![fp.opening] {
            continue;
        }
        let variable = decl.name(fp).to_vec();
        let mut fresh: Text = cs("__repair_phase_");
        fresh.extend_from_slice(&variable);
        let ty = decl.type_(fp);
        let integer_type = INTEGER_TYPES.iter().any(|t| ty.iter().copied().eq(t.chars()));
        if contains(source, &fresh) || (!integer_type && !wide_names.contains(&variable)) {
            continue;
        }
        let definitions: Vec<usize> = flow
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.defines.contains(&variable) && !(n.start <= decl.start && decl.start < n.end))
            .map(|(i, _)| i)
            .collect();
        if definitions.len() < 2 {
            continue;
        }
        let incoming = reaching(&flow, &variable, &reachable);
        let assign = re(&format!(r"\s*{}\s*=(?!=)[^;]*;\s*\Z", esc(&variable)));
        for &initial in &definitions {
            let node = &flow.nodes[initial];
            if assign.match_at(slice(&fp.clean, node.start, node.end), 0).is_none() {
                continue;
            }
            if node.uses.contains(&variable) {
                continue;
            }
            let mut reached: BTreeSet<usize> = BTreeSet::from([initial]);
            let mut pending: Vec<usize> = node.successors.iter().copied().collect();
            let mut valid = true;
            while let Some(index) = pending.pop() {
                if reached.contains(&index) {
                    continue;
                }
                let current = &flow.nodes[index];
                if current.defines.contains(&variable) {
                    // A self-update consumes this phase; leave it to the general CFG families.
                    if current.uses.contains(&variable) {
                        valid = false;
                    }
                    continue;
                }
                reached.insert(index);
                if current.uses.contains(&variable) && incoming.get(&index) != Some(&BTreeSet::from([initial as i64])) {
                    valid = false;
                }
                pending.extend(current.successors.iter().copied());
            }
            if !valid {
                continue;
            }
            let all_refs = refs(fp, decl);
            let uses: Vec<(usize, usize)> = all_refs
                .iter()
                .copied()
                .filter(|&(s, _)| reached.iter().any(|&i| flow.nodes[i].start <= s && s < flow.nodes[i].end))
                .collect();
            if uses.len() < 2 || uses.len() == all_refs.len() {
                continue;
            }
            let mut insert: Text = cs("\n");
            insert.extend_from_slice(ty);
            if !ty.ends_with(&['*']) {
                insert.push(' ');
            }
            insert.extend_from_slice(&fresh);
            insert.push(';');
            let mut edits: Vec<Edit> = vec![(decl.end, decl.end, insert)];
            edits.extend(uses.iter().map(|&(s, e)| (s, e, fresh.clone())));
            // A scalar later reused for cast address arithmetic is a useful phase boundary.
            let address_shape = re(r"\(\s*(?:[su]32|unsigned\s+(?:int|long))\s*\).*\+")
                .search(slice(&fp.clean, node.start, node.end), 0)
                .is_some();
            result.push((!address_shape, variable.clone(), edit(source, &edits)));
            if result.len() >= 24 {
                break 'locals;
            }
        }
    }
    let mut ranked: Vec<&(bool, Text, Text)> = result.iter().collect();
    ranked.sort_by_key(|item| item.0);
    let (mut selected, mut variables): (Vec<Text>, BTreeSet<Text>) = (vec![], BTreeSet::new());
    for (_, variable, candidate) in &ranked {
        if variables.insert(variable.clone()) {
            selected.push(candidate.clone());
        }
    }
    for (_, _, candidate) in &ranked {
        if !selected.contains(candidate) {
            selected.push(candidate.clone());
        }
    }
    selected.truncate(4);
    Ok(selected)
}

fn contains(text: &[char], needle: &[char]) -> bool {
    needle.is_empty() || text.windows(needle.len()).any(|w| w == needle)
}

/// `variants(source, name, header='')`: `(family, new_source)` pairs, at most [`LIMIT`].
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let mut result: Vec<(&'static str, Text)> = vec![];
    for first in splits(source, name, header)? {
        result.push(("split_integer_phase", first.clone()));
        let merges: Vec<Text> = integer_lifetime_repairs::variants(&first, name, &[])?
            .into_iter()
            .filter(|(f, _)| *f == "merge_integer_lifetimes" || *f == "cfg_integer_lifetimes")
            .map(|(_, t)| t)
            .collect();
        let flow = analyze_checked(&first, name, None, false)?;
        let mut preferred: Vec<Text> = vec![];
        if let Some(flow) = &flow {
            let phase = re(r"__repair_phase_(\w+)").search(&first, 0);
            let stem: Text = match phase {
                Some(m) => integer_lifetime_repairs::strip_number_suffix(group(&first, &m, 1)).to_vec(),
                None => vec![],
            };
            let fp = &flow.part;
            let marker = cs("__repair_phase_");
            let candidates: Vec<&Decl> = flow
                .locals
                .iter()
                .filter(|d| !d.name(fp).starts_with(&marker) && block_path(fp, d.start) == vec![fp.opening])
                .collect();
            for (index, left) in candidates.iter().enumerate() {
                for right in &candidates[index + 1..] {
                    if left.type_(fp) != right.type_(fp) || !disjoint(flow, left, right) {
                        continue;
                    }
                    if integer_lifetime_repairs::strip_number_suffix(left.name(fp)) != stem.as_slice()
                        || integer_lifetime_repairs::strip_number_suffix(right.name(fp)) != stem.as_slice()
                    {
                        continue;
                    }
                    let mut edits: Vec<Edit> = vec![(right.start, right.end, vec![])];
                    edits.extend(refs(fp, right).into_iter().map(|(s, e)| (s, e, left.name(fp).to_vec())));
                    preferred.push(edit(&first, &edits));
                }
            }
        }
        let mut seconds: Vec<Text> = vec![];
        for t in preferred.into_iter().chain(merges) {
            if !seconds.contains(&t) {
                seconds.push(t);
            }
        }
        for second in seconds.into_iter().take(3) {
            result.push((FAMILY, second));
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "phase_lifetime_repairs.variants" | "phase_lifetime_repairs.splits" if a.len() == 3 => {
            let (source, n, header) = (text(a[0]), text(a[1]), text(a[2]));
            if name.ends_with("splits") {
                return Some(match splits(&source, &n, &header) {
                    Ok(r) => list(&r, |t| s(t)),
                    Err(_) => "ni".into(),
                });
            }
            Some(match variants(&source, &n, &header) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(_) => "ni".into(),
            })
        }
        // Test wrapper: `reaching(analyze(source, name), variable, set(dominators(...)))` as sorted (node, sorted defs).
        "phase_lifetime_repairs.reaching" if a.len() == 3 => {
            let (source, n, variable) = (text(a[0]), text(a[1]), text(a[2]));
            let flow = match analyze_checked(&source, &n, None, false) {
                Ok(Some(f)) => f,
                Ok(None) => return Some("none".into()),
                Err(_) => return Some("ni".into()),
            };
            let reachable: BTreeSet<usize> = dominators(&flow).keys().copied().collect();
            let got = reaching(&flow, &variable, &reachable);
            Some(list(&got.iter().collect::<Vec<_>>(), |(k, v)| {
                tuple(&[k.to_string(), list(&v.iter().collect::<Vec<_>>(), |x| x.to_string())])
            }))
        }
        "phase_lifetime_repairs.python_set_order" if a.len() == 1 => {
            let keys: Vec<usize> = items(a[0]).iter().map(|x| int(x) as usize).collect();
            Some(list(&python_set_order(&keys), |x| x.to_string()))
        }
        _ => Some("ni".into()),
    }
}
