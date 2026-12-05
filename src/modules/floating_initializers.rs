//! floating_initializers.py: bounded reordering of independent, ordinary field loads into float locals. Complete for every argument.
use super::call_lifetime_repairs::block_path;
use super::cs;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::pointer_pair_repairs::qualified_types;
use super::wave24a_util::st;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;

const FAMILY: &str = "floating_initializer_order";
const LIMIT: usize = 8;
const FLOAT: &str = r"(?:float|double|f32|f64)";

fn field() -> String {
    format!(r"(?:{IDENT}\s*->\s*{IDENT})")
}

#[derive(Clone)]
struct Hit {
    start: usize,
    end: usize,
    ty: Option<Text>,
    name: Text,
    expr: Text,
}

fn first_ident(t: &[char]) -> Text {
    re(IDENT).match_at(t, 0).map(|m| t[..m[1].unwrap()].to_vec()).unwrap_or_default()
}

fn edits_of(source: &[char], group: &[Hit], order: &[usize]) -> Text {
    let e: Vec<Edit> = group.iter().enumerate().filter(|(i, _)| order[*i] != *i).map(|(i, old)| {
        let new = &group[order[i]];
        (old.start, old.end, source[new.start..new.end].to_vec())
    }).collect();
    edit(source, &e)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto|volatile)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let span = find(source, name).unwrap();
    let signature = &part.clean[span.0..part.opening];
    let qualified = qualified_types(&context);
    let macros: BTreeSet<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})")), &context, 0, context.len()).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    if re(r"\b__LINE__\b").search(&context, 0).is_some() {
        return vec![];
    }
    let qm: BTreeSet<Text> = qualified.union(&macros).cloned().collect();
    let bases: BTreeSet<Text> = finditer(&re(&format!(r"\b(?:struct\s+)?({IDENT})\s*\*\s*({IDENT})\s*(?=[,)])")), signature, 0, signature.len())
        .iter()
        .filter(|m| {
            let a = group(signature, m, 1);
            !qualified.contains(a) && !macros.contains(a)
        })
        .map(|m| group(signature, m, 2).to_vec())
        .collect();
    let clean = &part.clean;
    let decl = re(&format!(r"{FLOAT}\s+(?P<name>{IDENT})\s*;"));
    let mut locals: HashMap<Text, usize> = HashMap::new();
    for m in finditer(&decl, clean, part.opening + 1, part.end - 1) {
        if block_path(&part, m[0].unwrap()) == [part.opening] {
            locals.insert(group(clean, &m, 1).to_vec(), m[1].unwrap());
        }
    }
    let is_top_level = |start: usize| -> bool {
        let before = rstrip(&clean[part.opening + 1..start]);
        (before.is_empty() || before.last() == Some(&';')) && block_path(&part, start) == [part.opening]
    };
    let ident = re(IDENT);
    let ordinary_load = |text: &[char], expr: &[char]| -> bool {
        if !bases.contains(&first_ident(expr)) {
            return false;
        }
        let idents: BTreeSet<Text> = ident.find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        idents.is_disjoint(&qm)
    };
    let load = re(&format!(r"(?:(?P<type>{FLOAT})\s+)?(?P<name>{IDENT})\s*=\s*(?P<expr>{})\s*;", field()));
    let grouped_re = re(&format!(r"\b(?P<type>{FLOAT})\s+(?P<items>{IDENT}\s*=\s*{f}(?:\s*,\s*{IDENT}\s*=\s*{f})+)\s*;", f = field()));
    let declarator = re(&format!(r"(?P<name>{IDENT})\s*=\s*(?P<expr>{})", field()));
    let mut groups: Vec<Vec<Hit>> = vec![];
    let mut grouped: Vec<(Option<Text>, usize, usize, Vec<Hit>)> = vec![];
    for m in finditer(&load, clean, part.opening + 1, part.end - 1) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let hit = Hit {
            start,
            end,
            ty: m[2].map(|_| group(clean, &m, 1).to_vec()),
            name: group(clean, &m, 2).to_vec(),
            expr: group(clean, &m, 3).to_vec(),
        };
        if !is_top_level(start) || !ordinary_load(&clean[start..end], &hit.expr) || (hit.ty.is_none() && *locals.get(&hit.name).unwrap_or(&part.end) >= start) {
            continue;
        }
        if let Some(last) = groups.last_mut() {
            let prev_end = last.last().unwrap().end;
            if super::csource::strip(&source[prev_end.min(source.len())..start.max(prev_end).min(source.len())]).is_empty() && prev_end <= start {
                last.push(hit);
                continue;
            }
        }
        groups.push(vec![hit]);
    }
    for statement in finditer(&grouped_re, clean, part.opening + 1, part.end - 1) {
        let (s0, s1) = (statement[0].unwrap(), statement[1].unwrap());
        let ty = group(clean, &statement, 1).to_vec();
        if !is_top_level(s0) || qm.contains(&ty) {
            continue;
        }
        let (i0, i1) = (statement[4].unwrap(), statement[5].unwrap());
        let items: Vec<Hit> = finditer(&declarator, clean, i0, i1)
            .iter()
            .map(|m| Hit { start: m[0].unwrap(), end: m[1].unwrap(), ty: None, name: group(clean, m, 1).to_vec(), expr: group(clean, m, 2).to_vec() })
            .collect();
        if items.iter().all(|h| ordinary_load(&clean[h.start..h.end], &h.expr)) {
            groups.push(items.clone());
            grouped.push((Some(ty), s0, s1, items));
        }
    }
    groups.sort_by_key(|g| g[0].start);
    let mut candidates: Vec<Text> = vec![];
    for w in grouped.windows(2) {
        let (left, right) = (&w[0], &w[1]);
        if left.0 != right.0 || !super::csource::strip(&source[left.2.min(right.1)..right.1.max(left.2).min(source.len())]).is_empty() || left.2 > right.1 {
            continue;
        }
        let (first, second) = (&left.3, &right.3);
        let all: Vec<Hit> = first.iter().chain(second.iter()).cloned().collect();
        let names: BTreeSet<&Text> = all.iter().map(|h| &h.name).collect();
        let bases_of: BTreeSet<Text> = all.iter().map(|h| first_ident(&h.expr)).collect();
        if names.len() != all.len() || names.iter().any(|n| bases_of.contains(*n)) {
            continue;
        }
        let f = first.len();
        for position in [f - 2, f - 1] {
            // first[:position] + [second[-1]] + first[position:-1] + second[:-1] + [first[-1]]
            let mut order: Vec<usize> = (0..position).collect();
            order.push(f + second.len() - 1);
            order.extend(position..f - 1);
            order.extend(f..f + second.len() - 1);
            order.push(f - 1);
            let cand = edits_of(source, &all, &order);
            if !candidates.contains(&cand) {
                candidates.push(cand);
            }
        }
        if candidates.len() >= LIMIT / 2 {
            break;
        }
    }
    for g in &groups {
        if g.len() < 2 {
            continue;
        }
        let names: BTreeSet<&Text> = g.iter().map(|h| &h.name).collect();
        if names.len() != g.len() {
            continue;
        }
        let bases_of: BTreeSet<Text> = g.iter().map(|h| first_ident(&h.expr)).collect();
        if names.iter().any(|n| bases_of.contains(*n)) {
            continue;
        }
        let n = g.len();
        let mut orders: Vec<Vec<usize>> = vec![];
        for i in 1..n.min(5) {
            let mut o = vec![i];
            o.extend(0..i);
            o.extend(i + 1..n);
            orders.push(o);
        }
        for i in 1..n.min(5) {
            let mut o: Vec<usize> = (0..n).collect();
            o.swap(i - 1, i);
            orders.push(o);
        }
        for o in orders {
            let changed = edits_of(source, g, &o);
            if !candidates.contains(&changed) {
                candidates.push(changed);
            }
            if candidates.len() >= LIMIT {
                return candidates.into_iter().map(|c| (cs(FAMILY), c)).collect();
            }
        }
    }
    let _ = (slice, st);
    candidates.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "floating_initializers.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
