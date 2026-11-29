//! store_adjacent_gather.py: a store to the next field of a record, gathered beside the store before it.
//! `variants` answers `None` (ni) where Python raises (`int(count, 0)` of an array length with a leading zero, a
//! literal index past 128 bits, `_segments` without a closing brace).
use super::integer_repair_support::view;
use super::pattern_repairs::{group, lstrip, re, re_m, rstrip, slice};
use super::store_run_order::{clash, find_records, gather_names, rebuild, segments, EKind, Effects, Group, Key, Apart, WIDTH};
use super::wave3_m_util::{int0, join};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::{HashMap, HashSet};

type Text = Vec<char>;
const FAMILY: &str = "store_adjacent_gather";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn s(t: &[char]) -> String { t.iter().collect() }
fn words(t: &[char]) -> Vec<&[char]> { t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect() }

fn width_of(word: &[char]) -> Option<i128> {
    let w = s(word);
    WIDTH.iter().find(|(k, _)| *k == w).map(|(_, v)| *v)
}

fn size(type_text: &[char], pointer: bool) -> Option<i128> {
    if pointer { return Some(4); }
    let ws: Vec<&[char]> = words(type_text).into_iter().filter(|w| !["const", "volatile", "unsigned", "signed", "struct"].contains(&s(w).as_str())).collect();
    for w in ws.iter().rev() {
        if let Some(v) = width_of(w) { return Some(v); }
    }
    let first = words(type_text);
    if matches!(first.first().map(|w| s(w)).as_deref(), Some("unsigned") | Some("signed")) { return Some(4); }
    None
}

type Members = HashMap<Text, (i128, i128)>;

/// `layouts(text)`; `Err` when Python raises.
fn layouts(text: &[char]) -> Result<HashMap<Text, Members>, ()> {
    let mut found: HashMap<Text, Members> = HashMap::new();
    let comments = crate::modules::csource::sub(&super::rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], DOTALL), text, &cs(" "));
    let structure = re(&format!(r"(?:typedef\s+)?struct\s*({IDENT})?\s*\{{([^{{}}]*)\}}\s*({IDENT})?\s*;"));
    let member_re = re(&format!(r"([^()\[\]]*?)[\s*]+({IDENT})\s*(?:\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\])?\Z"));
    let pointer_re = re(&format!(r"\(\s*\*\s*({IDENT})\s*\)"));
    for hit in structure.find_all(&comments) {
        let body = group(&comments, &hit, 2);
        let (mut members, mut offset, mut ok) = (Members::new(), 0i128, true);
        for declaration in body.split(|&c| c == ';') {
            let declaration = strip_(declaration);
            if declaration.is_empty() { continue; }
            let (name, count, width): (Text, Option<Text>, i128);
            if let Some(p) = pointer_re.search(declaration, 0) {
                name = group(declaration, &p, 1).to_vec();
                count = None;
                width = 4;
            } else {
                let Some(m) = member_re.match_at(declaration, 0) else { ok = false; break };
                name = group(declaration, &m, 2).to_vec();
                count = if m[6].is_some() { Some(group(declaration, &m, 3).to_vec()) } else { None };
                let before = declaration.windows(name.len()).position(|w| w == &name[..]).map_or(declaration.len(), |p| p);
                let w = size(group(declaration, &m, 1), declaration[..before].contains(&'*'));
                match w { Some(w) => width = w, None => { ok = false; break } }
            }
            let align = width.min(4);
            offset += (align - offset % align) % align;
            members.insert(name, (offset, width));
            let n = match &count { Some(c) => match int0(c) { Ok(Some(v)) if v < (1 << 60) => v as i128, _ => return Err(()) }, None => 1 };
            offset += width * n;
        }
        if ok {
            for k in [2usize, 6] {
                if let (Some(a), Some(b)) = (hit[k], hit[k + 1]) { found.insert(comments[a..b].to_vec(), members.clone()); }
            }
        }
    }
    Ok(found)
}

fn variable_types(part: &super::integer_repair_support::View, source: &[char]) -> HashMap<Text, Text> {
    let head = &source[..part.opening];
    let signature: Text = match head.iter().rposition(|&c| c == '(') { Some(p) => slice(head, p, part.opening).to_vec(), None => vec![] };
    let mut joined = signature;
    joined.push('\n');
    joined.extend_from_slice(slice(&part.clean, part.opening, part.end));
    let mut out = HashMap::new();
    for m in re(&format!(r"(?:struct\s+)?({IDENT})\s*\*\s*({IDENT})\s*(?=[,;)=])")).find_all(&joined) {
        out.insert(group(&joined, &m, 2).to_vec(), group(&joined, &m, 1).to_vec());
    }
    let _ = join;
    out
}

fn cell_of_effects(e: &Effects) -> Option<&super::store_run_order::Cell> {
    if e.kind != EKind::Store { return None; }
    match e.writes.iter().next() { Some(Key::C(c)) => Some(c), _ => None }
}

/// `_placed`: (base, low, high) of a store's cell.
fn placed(e: &Effects, types: &HashMap<Text, Text>, records: &HashMap<Text, Members>) -> Option<(Text, i128, i128)> {
    use super::store_run_order::Val;
    let c = cell_of_effects(e)?;
    match c.fam {
        0 => match (&c.lo, &c.hi) { (Val::I(a), Val::I(b)) => Some((c.base.clone(), *a, *b)), _ => None },
        1 => {
            let Val::T(member) = &c.lo else { return None };
            let r = records.get(types.get(&c.base)?)?;
            let m = r.get(member)?;
            Some((c.base.clone(), m.0, m.0 + m.1))
        }
        _ => None,
    }
}

fn fresh_pointers(part: &super::integer_repair_support::View) -> HashSet<Text> {
    let body = slice(&part.clean, part.opening, part.end);
    let mut found = HashSet::new();
    for m in re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(?:\([^()]*\)\s*)?{IDENT}\s*\(")).find_all(body) {
        let name = group(body, &m, 1).to_vec();
        let n = s(&name);
        if re(&format!(r"(?<![\w.>])\s*{n}\s*=(?!=)")).find_all(body).len() == 1 { found.insert(name); }
    }
    found
}

fn commutes(one: &Effects, other: &Effects, fresh: &HashSet<Text>) -> bool {
    let apart: Apart = HashSet::new();
    let c = |a: &Key, b: &Key| -> bool {
        if let (Key::C(x), Key::C(y)) = (a, b) {
            if x.base != y.base && (fresh.contains(&x.base) || fresh.contains(&y.base)) { return false; }
        }
        clash(a, b, &apart)
    };
    !(one.writes.iter().any(|w| other.writes.iter().chain(other.reads.iter()).any(|k| c(w, k)))
        || other.writes.iter().any(|w| one.reads.iter().any(|k| c(w, k))))
}

fn children(source: &[char], groups: &[Group], types: &HashMap<Text, Text>, records: &HashMap<Text, Members>, fresh: &HashSet<Text>) -> Vec<Text> {
    let mut ranked: Vec<(usize, usize, Vec<usize>, &Group)> = vec![];
    for (number, group_) in groups.iter().enumerate() {
        let effects: Vec<&Effects> = group_.iter().map(|i| &i.2).collect();
        let cells: Vec<Option<(Text, i128, i128)>> = effects.iter().map(|e| if e.kind == EKind::Store { placed(e, types, records) } else { None }).collect();
        for (index, mine) in cells.iter().enumerate() {
            let Some(mine) = mine else { continue };
            for (other, theirs) in cells.iter().enumerate() {
                let Some(theirs) = theirs else { continue };
                if other == index || theirs.0 != mine.0 { continue; }
                let after = if mine.1 == theirs.2 { true } else if mine.2 == theirs.1 { false } else { continue };
                let mut order: Vec<usize> = (0..group_.len()).collect();
                order.remove(index);
                let anchor = order.iter().position(|&x| x == other).unwrap();
                order.insert(if after { anchor + 1 } else { anchor }, index);
                if order.windows(2).all(|w| w[0] <= w[1]) { continue; }
                let pos = |k: usize| order.iter().position(|&x| x == k).unwrap();
                let crossed: Vec<usize> = (0..group_.len()).filter(|&k| k != index && (pos(k) < pos(index)) != (k < index)).collect();
                if !crossed.iter().all(|&k| commutes(effects[index], effects[k], fresh)) { continue; }
                ranked.push((crossed.len(), number, order, group_));
            }
        }
    }
    ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    let mut result: Vec<Text> = vec![];
    for (_, _, order, g) in ranked {
        let child = rebuild(source, g, &order);
        if child != source && !result.contains(&child) { result.push(child); }
        if result.len() >= LIMIT { break; }
    }
    result
}

/// `variants(source, name, header='')`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() { return Some(vec![]); }
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    let records = layouts(&text).ok()?;
    let names = gather_names(&part, source);
    let groups = segments(source, &part, &names, &find_records(&text), &HashSet::new(), &HashSet::new()).ok()?;
    let types = variable_types(&part, source);
    Some(children(source, &groups, &types, &records, &fresh_pointers(&part)).into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_adjacent_gather.variants" => {
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
