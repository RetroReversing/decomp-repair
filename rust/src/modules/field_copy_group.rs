//! field_copy_group.py: a new record's fields copied from another record, written together before the constants stored beside them.
//! `variants` answers `None` (ni) where Python raises (a literal index past 128 bits or `int()` failing in `_cell`).
use super::integer_repair_support::view;
use super::pattern_repairs::{group, lstrip, re, re_m, rstrip, slice};
use super::store_run_order::{cell_of, find_records, gather_names, rebuild, segments, Cell, EKind, Group, Key, Node, Parser, Records, Val};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::{BTreeSet, HashSet};

type Text = Vec<char>;
const FAMILY: &str = "field_copy_group";
const LIMIT: usize = 8;
const RUNS: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }

/// `_fresh(body)`: the names every assignment of which is a call's result, 0 / NULL, or another such name.
fn fresh_names(body: &[char]) -> HashSet<Text> {
    let assigned = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;]*);"));
    let mut order: Vec<Text> = vec![];
    let mut values: Vec<Vec<Text>> = vec![];
    for m in assigned.find_all(body) {
        let name = group(body, &m, 1).to_vec();
        let value = strip_(group(body, &m, 2)).to_vec();
        match order.iter().position(|n| *n == name) {
            Some(i) => values[i].push(value),
            None => { order.push(name); values.push(vec![value]); }
        }
    }
    let call = |v: &[char]| fullmatch(&[&cs(&format!(r"(?:\([^()]*\)\s*)?{IDENT}\s*\(.*\)"))], crate::pyre::DOTALL, v).is_some();
    let mut found: HashSet<Text> = HashSet::new();
    loop {
        let mut more: Vec<Text> = vec![];
        for (name, given) in order.iter().zip(values.iter()) {
            if found.contains(name) { continue; }
            let ok_all = given.iter().all(|v| v == &cs("0") || v == &cs("NULL") || found.contains(v) || call(v));
            let ok_any = given.iter().any(|v| found.contains(v) || call(v));
            if !(ok_all && ok_any) { continue; }
            let n: String = name.iter().collect();
            let bad = re(&format!(r"(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)"));
            if bad.search(body, 0).is_some() { continue; }
            more.push(name.clone());
        }
        if more.is_empty() { return found; }
        found.extend(more);
    }
}

fn uncast(mut node: &Node) -> &Node {
    while let Node::Cast(_, inner) = node { node = inner; }
    node
}

#[derive(Clone, PartialEq)]
enum Kind { Copy, Literal }
type Fam = (u8, Val, Val);
type Placed = (Text, Fam, Kind);

fn store_cell(item: &(usize, usize, super::store_run_order::Effects)) -> Option<Cell> {
    if item.2.kind != EKind::Store { return None; }
    match item.2.writes.iter().next() { Some(Key::C(c)) => Some(c.clone()), _ => None }
}

/// `_kind`: (base, cell, kind) of a store this module may move.
fn kind_of(source: &[char], item: &(usize, usize, super::store_run_order::Effects), records: &Records, fresh: &HashSet<Text>) -> Result<Option<Placed>, ()> {
    let Some(cell) = store_cell(item) else { return Ok(None) };
    if !fresh.contains(&cell.base) { return Ok(None); }
    let mut text = strip_(&source[item.0..item.1]).to_vec();
    while text.last() == Some(&';') { text.pop(); }
    let tree = match Parser::new(&text).and_then(|mut p| p.parse()) { Ok(t) => t, Err(_) => return Ok(None) };
    let Node::Assign(op, _, right) = &tree else { return Ok(None) };
    if *op != cs("=") { return Ok(None); }
    let value = uncast(right);
    let literal = match value { Node::Num(_) => true, Node::Un(_, x) => matches!(uncast(x), Node::Num(_)), _ => false };
    let fam: Fam = (cell.fam, cell.lo.clone(), cell.hi.clone());
    if literal { return Ok(Some((cell.base.clone(), fam, Kind::Literal))); }
    if let Some(read) = cell_of(value, records, &HashSet::new())? {
        if read.base != cell.base && !fresh.contains(&read.base) && (read.fam, read.lo.clone(), read.hi.clone()) == fam {
            return Ok(Some((cell.base.clone(), fam, Kind::Copy)));
        }
    }
    Ok(None)
}

fn overlaps(one: &Fam, other: &Fam) -> bool {
    if one.0 != other.0 { return true; }
    if one.0 == 0 {
        return match (&one.1, &one.2, &other.1, &other.2) {
            (Val::I(a), Val::I(b), Val::I(c), Val::I(d)) => a < d && c < b,
            _ => false,
        };
    }
    one.1 == other.1
}

type Run = Vec<(usize, Kind)>;

fn runs_of(source: &[char], group_: &Group, records: &Records, fresh: &HashSet<Text>) -> Result<Vec<Run>, ()> {
    let (mut found, mut current): (Vec<Run>, Run) = (vec![], vec![]);
    let mut base: Option<Text> = None;
    let mut cells: Vec<Fam> = vec![];
    for (index, item) in group_.iter().enumerate() {
        let kind = kind_of(source, item, records, fresh)?;
        if let Some((b, cell, k)) = &kind {
            if Some(b) == base.as_ref() && !cells.iter().any(|c| overlaps(cell, c)) {
                current.push((index, k.clone()));
                cells.push(cell.clone());
                continue;
            }
        }
        found.push(std::mem::take(&mut current));
        match kind {
            Some((b, cell, k)) => { current = vec![(index, k)]; base = Some(b); cells = vec![cell]; }
            None => { current = vec![]; base = None; cells = vec![]; }
        }
    }
    found.push(current);
    Ok(found.into_iter().filter(|run| run.iter().any(|(_, k)| *k == Kind::Copy) && run.iter().any(|(_, k)| *k == Kind::Literal)).collect())
}

fn orders(run: &Run) -> Vec<Vec<usize>> {
    let copies: Vec<usize> = run.iter().filter(|(_, k)| *k == Kind::Copy).map(|r| r.0).collect();
    let literals: Vec<usize> = run.iter().filter(|(_, k)| *k == Kind::Literal).map(|r| r.0).collect();
    let mut first = copies.clone();
    first.extend(&literals);
    let mut out = vec![first];
    if literals.len() > 1 {
        let mut second = copies;
        second.extend(literals.iter().rev());
        out.push(second);
    }
    out
}

fn write(source: &[char], groups: &[Group], chosen: &[(usize, &Run, Vec<usize>)]) -> Text {
    let mut by_group: Vec<(usize, Vec<usize>)> = vec![];
    for (number, run, order) in chosen {
        let at = match by_group.iter().position(|g| g.0 == *number) {
            Some(i) => i,
            None => { by_group.push((*number, (0..groups[*number].len()).collect())); by_group.len() - 1 }
        };
        for ((place, _), index) in run.iter().zip(order.iter()) { by_group[at].1[*place] = *index; }
    }
    by_group.sort_by(|a, b| b.0.cmp(&a.0));
    let mut text = source.to_vec();
    for (number, whole) in by_group { text = rebuild(&text, &groups[number], &whole); }
    text
}

/// `variants(source, name, header='')`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, header).ok()
}

fn run(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(body, 0).is_some() { return Ok(vec![]); }
    let fresh = fresh_names(body);
    if fresh.is_empty() { return Ok(vec![]); }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let records = find_records(&both);
    let groups = segments(source, &part, &gather_names(&part, source), &records, &HashSet::new(), &HashSet::new())?;
    let mut runs: Vec<(usize, Run)> = vec![];
    for (number, g) in groups.iter().enumerate() {
        for r in runs_of(source, g, &records, &fresh)? { runs.push((number, r)); }
    }
    let together: Vec<&(usize, Run)> = runs.iter().take(RUNS).collect();
    let sizes: Vec<usize> = together.iter().map(|(_, r)| orders(r).len()).collect();
    let mut picks: Vec<Vec<usize>> = vec![vec![]];
    for &size in &sizes {
        picks = picks.into_iter().flat_map(|p| (0..size).map(move |k| { let mut q = p.clone(); q.push(k); q })).collect();
    }
    picks.sort_by(|a, b| (a.iter().sum::<usize>(), a).cmp(&(b.iter().sum::<usize>(), b)));
    let mut chosen: Vec<Vec<(usize, &Run, Vec<usize>)>> = vec![];
    for picked in &picks {
        chosen.push(together.iter().zip(picked).map(|((n, r), &p)| (*n, r, orders(r)[p].clone())).collect());
    }
    for (number, r) in &runs {
        for order in orders(r) { chosen.push(vec![(*number, r, order)]); }
    }
    let mut result: Vec<Text> = vec![];
    for choice in &chosen {
        let child = if choice.is_empty() { source.to_vec() } else { write(source, &groups, choice) };
        if child != source && !result.contains(&child) { result.push(child); }
        if result.len() >= LIMIT { break; }
    }
    Ok(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_copy_group.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn _keep(_: BTreeSet<u8>) { let _ = re_m; }
