//! pointer_pair_repairs.py: typed pointer lifetime hypotheses and declaration-order bridges (`variants` and each family;
//! `inline_loads`, `conditional_loads`, `call_stages`, `reuse`, `declaration_orders` take `(source, name[, header])`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, sub, sub_with};
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, Decl, View};
use super::local_flow::{analyze_checked, disjoint, Flow};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 24;
const FAM: [&str; 5] = ["pointer_load_inline", "pointer_conditional_load_inline", "pointer_call_staging", "pointer_local_reuse", "paired_pointer_declarations"];
type Out = Vec<(&'static str, Text)>;
/// A macro: its parameter list text (`None`: object-like) and its body.
pub type Macros = Vec<(Text, Option<Text>, Text)>;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn ident_set(t: &[char]) -> BTreeSet<Text> {
    idents(t).into_iter().collect()
}

/// `max(part.clean.rfind(ch, 0, part.opening) for ch in ';{}') + 1`
fn signature_start(part: &View) -> usize {
    part.clean[..part.opening].iter().rposition(|c| ";{}".contains(*c)).map_or(0, |p| p + 1)
}

fn despace(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `declarations(part, nested=False)`.
pub fn declarations(part: &View, nested: bool) -> Vec<Decl> {
    let clean = &part.clean;
    let body = part.body();
    let sig_raw = &clean[signature_start(part)..part.opening];
    let signature = sub(&re_m(r"^\s*#.*$"), sig_raw, &[]);
    let pointer = re(&format!(r"\b((?:struct\s+)?{IDENT}\s*\*+)\s*({IDENT})\s*;"));
    let mut result = vec![];
    for m in finditer(&pointer, clean, part.opening + 1, part.end) {
        let name = group(clean, &m, 2).to_vec();
        let prefix = rstrip(&clean[part.opening + 1..m[0].unwrap()]);
        if let Some(&l) = prefix.last() {
            if !";{}".contains(l) {
                continue;
            }
        }
        if !nested && block_path(part, m[0].unwrap()) != vec![part.opening] {
            continue;
        }
        let e = esc(&name);
        let skip = ["return", "goto", "case", "break", "continue", "else", "do"];
        let shadows = finditer(&re(&format!(r"\b({IDENT})(?:\s+\**\s*|\s*\*+\s*){e}\s*(?=[;=,\[])")), body, 0, body.len())
            .iter()
            .filter(|s| !skip.iter().any(|k| cs(k) == group(body, s, 1)))
            .count();
        if shadows != 1 {
            continue;
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{e}\b")).search(body, 0).is_some() || re(&format!(r"\b{e}\b")).search(&signature, 0).is_some() {
            continue;
        }
        result.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) });
    }
    result
}

pub fn qualified_types(text: &[char]) -> BTreeSet<Text> {
    let mut qualified: BTreeSet<Text> = BTreeSet::new();
    let mut dependencies: Vec<(Text, BTreeSet<Text>)> = vec![];
    let volatile = re(r"\bvolatile\b");
    for alias in finditer(&re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+({IDENT})\s*(?:\[[^;{{}}]*\])?\s*;")), text, 0, text.len()) {
        let (a, b) = (group(text, &alias, 1), group(text, &alias, 2).to_vec());
        dependencies.push((b.clone(), ident_set(a)));
        if volatile.search(a, 0).is_some() {
            qualified.insert(b);
        }
    }
    for record in finditer(&re(&format!(r"\b(typedef\s+)?struct(?:\s+({IDENT}))?\s*\{{")), text, 0, text.len()) {
        let Some(ending) = close(text, record[1].unwrap() - 1, '{', '}') else { continue };
        let mut names: Vec<Text> = vec![];
        if record[4].is_some() {
            names.push(group(text, &record, 2).to_vec());
        }
        if record[2].is_some() {
            if let Some(alias) = re(&format!(r"\s*({IDENT})\s*;")).match_at(&text[ending..], 0) {
                let n = group(&text[ending..], &alias, 1).to_vec();
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
        let body = &text[record[1].unwrap()..ending - 1];
        for name in names {
            dependencies.push((name.clone(), ident_set(body)));
            if volatile.search(body, 0).is_some() {
                qualified.insert(name);
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for (name, types) in &dependencies {
            if !qualified.contains(name) && types.iter().any(|t| qualified.contains(t)) {
                qualified.insert(name.clone());
                changed = true;
            }
        }
    }
    qualified
}

/// `context(source, name, header, nested=False)`: `None` for `(None, [], {})`.
/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn context(source: &[char], name: &[char], header: &[char], nested: bool) -> Option<(View, Vec<Decl>, Macros)> {
    let key: String = "pointer_pair_repairs.context".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).chain(std::iter::once('\u{0}')).chain(header.iter().copied()).chain(std::iter::once(if nested { '1' } else { '0' })).collect();
    crate::index::cached(source, &key, || context_uncached(source, name, header, nested))
}

fn context_uncached(source: &[char], name: &[char], header: &[char], nested: bool) -> Option<(View, Vec<Decl>, Macros)> {
    let part = view(source, name)?;
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some() {
        return None;
    }
    let combined = joined(&blank(header), &part.clean);
    if re(r"::|\b(?:class|template|namespace)\b").search(&combined, 0).is_some() {
        return None;
    }
    let qualified = qualified_types(&combined);
    let active = &part.clean[signature_start(&part)..part.end];
    if ident_set(active).iter().any(|w| qualified.contains(w)) {
        return None;
    }
    let pointers = declarations(&part, nested);
    let mut local_names: BTreeSet<Text> = pointers.iter().map(|d| d.name(&part).to_vec()).collect();
    local_names.extend(locals_for(&part).iter().map(|d| d.name(&part).to_vec()));
    let mut definitions: Macros = vec![];
    for m in finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})(?:\(([^\n)]*)\))?[^\S\n]+([^\n]+)")), &combined, 0, combined.len()) {
        let key = group(&combined, &m, 1).to_vec();
        let params = if m[4].is_some() { Some(group(&combined, &m, 2).to_vec()) } else { None };
        let body = group(&combined, &m, 3).to_vec();
        match definitions.iter_mut().find(|d| d.0 == key) {
            Some(e) => {
                e.1 = params;
                e.2 = body;
            }
            None => definitions.push((key, params, body)),
        }
    }
    let known = |k: &Text| definitions.iter().any(|d| d.0 == *k);
    let mut pending: Vec<Text> = ident_set(part.body()).into_iter().filter(|w| known(w)).collect();
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let d = definitions.iter().find(|d| d.0 == key).unwrap();
        let params = d.1.clone().unwrap_or_default();
        let pset = ident_set(&params);
        let free: BTreeSet<Text> = ident_set(&d.2).into_iter().filter(|w| !pset.contains(w)).collect();
        if d.2.contains(&'#') || free.iter().any(|w| local_names.contains(w)) {
            return None;
        }
        pending.extend(free.into_iter().filter(|w| known(w)));
    }
    Some((part, pointers, definitions))
}

pub fn pure(expression: &[char], macros: &Macros, depth: usize) -> bool {
    if depth > 3 || re(r"[=;{}?:#]|\+\+|--|\b(?:volatile|sizeof|typeof)\b").search(expression, 0).is_some() {
        return false;
    }
    for (key, params, body) in macros {
        if params.is_none() && word_re(key).search(expression, 0).is_some() {
            if re(&format!(r"\b{}\s*\(", esc(key))).search(expression, 0).is_some() {
                return false;
            }
            let rep = cat(&[&cs("("), body, &cs(")")]);
            let expanded = sub_with(&word_re(key), expression, |_, _| rep.clone());
            return pure(&expanded, macros, depth + 1);
        }
    }
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*\(")), expression, 0, expression.len()) {
        let callee = group(expression, &hit, 1);
        let Some(m) = macros.iter().find(|m| m.0[..] == *callee) else { return false };
        let Some(end) = close_paren(expression, hit[1].unwrap() - 1) else { return false };
        let Some(params) = &m.1 else { return false };
        let inner = &expression[hit[1].unwrap()..end - 1];
        let args: Vec<Text> = split_args(inner).iter().map(|&(a, b)| expression[hit[1].unwrap() + a..hit[1].unwrap() + b].to_vec()).collect();
        let plist: Vec<Text> = params.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        let ident_only = cs(IDENT);
        if args.len() != plist.len() || !plist.iter().all(|p| fullmatch(&[&ident_only], 0, p).is_some()) {
            return false;
        }
        let expanded = sub_with(&re(IDENT), &m.2, |t, mm| {
            let w = &t[mm[0].unwrap()..mm[1].unwrap()];
            match plist.iter().rposition(|p| p[..] == *w) {
                Some(i) => cat(&[&cs("("), &args[i], &cs(")")]),
                None => w.to_vec(),
            }
        });
        if !pure(&expanded, macros, depth + 1) {
            return false;
        }
    }
    true
}

fn declaration_orders(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let ds = declarations(&part, false);
    let mut groups: Vec<Vec<Decl>> = vec![];
    for d in ds {
        let contiguous = match groups.last() {
            Some(g) => {
                let (a, b) = (g.last().unwrap().end, d.start);
                a >= b || strip(&part.clean[a..b]).is_empty()
            }
            None => false,
        };
        if contiguous {
            groups.last_mut().unwrap().push(d);
        } else {
            groups.push(vec![d]);
        }
    }
    let mut out: Vec<Text> = vec![];
    for group_ in &groups {
        if !(2..=8).contains(&group_.len()) {
            continue;
        }
        let name_of = |d: &Decl| d.name(&part).to_vec();
        let type_of = |d: &Decl| d.type_(&part).to_vec();
        let mut types: Vec<Text> = vec![];
        for d in group_ {
            let t = type_of(d);
            if !types.contains(&t) {
                types.push(t);
            }
        }
        types.sort();
        types.reverse();
        let by_name = |v: &[Decl]| -> Vec<Decl> {
            let mut s = v.to_vec();
            s.sort_by_key(|d| name_of(d));
            s
        };
        let mut orders: Vec<Vec<Decl>> = vec![];
        let mut first = vec![];
        for t in &types {
            for d in by_name(group_) {
                if type_of(&d) == *t {
                    first.push(d);
                }
            }
        }
        orders.push(first);
        for i in 0..(group_.len() - 1).min(4) {
            let mut changed = group_.clone();
            changed.swap(i, i + 1);
            orders.push(changed);
        }
        let mut reversed = group_.clone();
        reversed.reverse();
        orders.push(reversed);
        orders.push(by_name(group_));
        let mut keyed = group_.clone();
        keyed.sort_by_key(|d| (despace(&type_of(d)), name_of(d)));
        keyed.reverse();
        // sorted(..., reverse=True) keeps equal keys in their original order; keys are unique here (distinct names)
        orders.push(keyed);
        for order in &orders {
            let edits: Vec<Edit> = group_.iter().zip(order).map(|(slot, value)| (slot.start, slot.end, source[value.start..value.end].to_vec())).collect();
            let text = edit(source, &edits);
            if text != source && !out.contains(&text) {
                out.push(text);
            }
        }
        if !out.is_empty() {
            out.truncate(8);
            return out;
        }
    }
    out
}

fn flow_of(source: &[char], name: &[char], ds: &[Decl]) -> Result<Option<Flow>, Bail> {
    Ok(analyze_checked(source, name, Some(ds), false)?)
}

fn live_after(flow: &Flow, node: &super::local_flow::Node) -> BTreeSet<Text> {
    node.successors.iter().flat_map(|&i| flow.nodes[i].live.iter().cloned()).collect()
}

fn inline_loads(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some((part, ds, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    let Some(flow) = flow_of(source, name, &ds)? else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let scalars: Vec<Text> = locals_for(&part)
        .iter()
        .map(|d| d.name(&part).to_vec())
        .filter(|n| re(&format!(r"&\s*\(*\s*{}\b", esc(n))).search(body, 0).is_none())
        .collect();
    let mut out: Out = vec![];
    for decl in &ds {
        let variable = decl.name(&part).to_vec();
        let hits = refs(&part, decl);
        let assignments: Vec<&(usize, usize)> = hits.iter().filter(|h| re(r"\s*=(?!=)").match_at(&clean[h.1..], 0).is_some()).collect();
        for assignment in assignments.into_iter().take(3) {
            let Some(tail) = re(r"\s*=\s*([^;{}]+);").match_at(&clean[assignment.1..], 0) else { continue };
            let expr_text = group(&clean[assignment.1..], &tail, 1).to_vec();
            if !pure(&expr_text, &macros, 0) {
                continue;
            }
            let squeezed: Text = expr_text.iter().copied().filter(|&c| c != ' ').collect();
            let direct = expr_text.contains(&'*') || expr_text.windows(2).any(|w| w == ['-', '>']) || macros.iter().any(|m| {
                let mut k = m.0.clone();
                k.push('(');
                squeezed.windows(k.len()).any(|w| w == &k[..])
            });
            if !direct {
                continue;
            }
            let stop = assignment.1 + tail[1].unwrap();
            let mut last = stop;
            let mut uses: Vec<(usize, usize)> = vec![];
            let dependencies = ident_set(&expr_text);
            for _ in 0..4 {
                let rest = &clean[last..part.end];
                let Some(statement) = re(&format!(r"\s*({IDENT})\s*=(?!=)([^;{{}}]+);")).match_at(rest, 0) else { break };
                let target = group(rest, &statement, 1);
                if !scalars.iter().any(|s| s[..] == *target) || dependencies.contains(target) || !pure(group(rest, &statement, 2), &macros, 0) {
                    break;
                }
                let end = last + statement[1].unwrap();
                uses.extend(hits.iter().copied().filter(|h| last <= h.0 && h.0 < end));
                last = end;
            }
            if uses.is_empty() || block_path(&part, assignment.0) != block_path(&part, uses.last().unwrap().0) {
                continue;
            }
            let Some(node) = flow.at(last - 1) else { continue };
            if live_after(&flow, node).contains(&variable) {
                continue;
            }
            let e0 = assignment.1 + tail[2].unwrap();
            let e1 = assignment.1 + tail[3].unwrap();
            let expr = &source[e0..e1];
            let mut edits: Vec<Edit> = vec![(assignment.0, stop, vec![])];
            edits.extend(uses.iter().map(|h| (h.0, h.1, cat(&[&cs("("), expr, &cs(")")]))));
            out.push((FAM[0], edit(source, &edits)));
            if out.len() == 3 {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

fn conditional_loads(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some((part, ds, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    let Some(flow) = flow_of(source, name, &ds)? else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out: Out = vec![];
    for decl in &ds {
        let var = decl.name(&part).to_vec();
        let v = esc(&var);
        let pattern = re(&format!(
            r"(?<=[;{{}}])\s*{v}\s*=\s*({IDENT})\s*->\s*({IDENT})\s*;\s*if\s*\(\s*{v}\s*!=\s*(NULL|0)\s*\)\s*(\{{\s*)?\1\s*=\s*{v}\s*;"
        ));
        for hit in finditer(&pattern, clean, decl.end - 1, part.end - 1) {
            let (base, field, null) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec());
            let in_macros = |k: &[char]| macros.iter().any(|m| m.0[..] == *k);
            if base == var || in_macros(&base) || in_macros(&field) {
                continue;
            }
            if in_macros(&null) && !pure(&null, &macros, 0) {
                continue;
            }
            let brace = hit[8].is_some();
            if brace && re(r"\s*\}").match_at(&clean[hit[1].unwrap()..], 0).is_none() {
                continue;
            }
            let uses = refs(&part, decl);
            let selected = uses.iter().filter(|u| hit[0].unwrap() <= u.0 && u.0 < hit[1].unwrap()).count();
            let node = flow.at(hit[1].unwrap() - 1);
            let Some(node) = node else { continue };
            if selected != 3 || live_after(&flow, node).contains(&var) {
                continue;
            }
            let expr = cat(&[&base, &cs("->"), &field]);
            let replacement = cat(&[&cs("\nif ("), &expr, &cs(" != "), &null, &cs(") "), &cs(if brace { "{ " } else { "" }), &base, &cs(" = "), &expr, &cs(";")]);
            out.push((FAM[1], edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), replacement)])));
        }
    }
    out.truncate(4);
    Ok(out)
}

fn call_stages(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some((part, ds, macros)) = context(source, name, header, false) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let prefix = cat(&[&blank(header), &cs("\n"), &clean[..part.opening]]);
    let base = format!(r"(?:(?:unsigned|signed)\s+(?:char|short|int|long(?:\s+long)?)|long\s+long|(?:struct\s+)?{IDENT})");
    let pointer = format!(r"(?:(?:const|volatile)\s+)*{base}\s*\*+");
    let mut prototypes: Vec<(Text, Vec<Text>)> = vec![];
    for hit in finditer(&re(&format!(r"(?:^|(?<=[;{{}}]))\s*(?:(?:extern|static)\s+)?({pointer})\s*({IDENT})\s*\(([^;{{}}()]*)\)\s*;")), &prefix, 0, prefix.len()) {
        let (ret, fname) = (group(&prefix, &hit, 1).to_vec(), group(&prefix, &hit, 2).to_vec());
        match prototypes.iter_mut().find(|p| p.0 == fname) {
            Some(e) => e.1.push(ret),
            None => prototypes.push((fname, vec![ret])),
        }
    }
    let Some(flow) = flow_of(source, name, &ds)? else { return Ok(vec![]) };
    let in_macros = |k: &[char]| macros.iter().any(|m| m.0[..] == *k);
    let outer_p = cs(&format!(r"\s*({IDENT})\s*\((.*)\)\s*;"));
    let nested_p = cs(&format!(r"({IDENT})\s*\(([^;{{}}]*)\)"));
    let signature = &clean[signature_start(&part)..part.opening];
    let mut out: Out = vec![];
    for node in &flow.nodes {
        let statement = &clean[node.start..node.end];
        let Some(outer) = fullmatch(&[&outer_p], DOTALL, statement) else { continue };
        if in_macros(group(statement, &outer, 1)) {
            continue;
        }
        let opening = node.start + statement.iter().position(|&c| c == '(').unwrap();
        let Some(ending) = close_paren(clean, opening) else { continue };
        for (a, b) in split_args(&clean[opening + 1..ending - 1]) {
            let (left, right) = (opening + 1 + a, opening + 1 + b);
            let arg = strip(&clean[left..right]);
            let Some(nested) = fullmatch(&[&nested_p], 0, arg) else { continue };
            let callee = group(arg, &nested, 1).to_vec();
            let proto = prototypes.iter().find(|p| p.0 == callee).map(|p| p.1.clone()).unwrap_or_default();
            if in_macros(&callee) || proto.len() != 1 {
                continue;
            }
            let cw = esc(&callee);
            if re(&format!(r"\b{cw}\b")).search(signature, 0).is_some() || re(&format!(r"\(\s*\*\s*{cw}\b")).search(body, 0).is_some() {
                continue;
            }
            if !pure(group(arg, &nested, 2), &macros, 0) {
                continue;
            }
            let other = cat(&[&clean[opening + 1..left], &clean[right..ending - 1]]);
            if !pure(&other, &macros, 0) {
                continue;
            }
            let typ = proto[0].clone();
            let mut outgoing = live_after(&flow, node);
            outgoing.extend(node.live.iter().cloned());
            let available: Vec<Text> = ds
                .iter()
                .filter(|d| {
                    despace(d.type_(&part)) == despace(&typ)
                        && d.start < node.start
                        && !outgoing.contains(d.name(&part))
                        && re(&format!(r"\b{}\b", esc(d.name(&part)))).search(statement, 0).is_none()
                })
                .map(|d| d.name(&part).to_vec())
                .collect();
            let fresh = cs("__repair_pointer_call");
            let mut options: Vec<(Text, Text)> = available.into_iter().take(2).map(|n| (n, vec![])).collect();
            if !clean.windows(fresh.len()).any(|w| w == &fresh[..]) {
                options.push((fresh.clone(), cat(&[&typ, &cs(" "), &fresh, &cs(";\n")])));
            }
            for (variable, declaration) in options {
                let call = strip(&source[left..right]).to_vec();
                let text = &source[node.start..node.end];
                let text = cat(&[&text[..left - node.start], &variable, &text[right - node.start..]]);
                let pre = rstrip(&clean[part.opening + 1..node.start]);
                let content = cat(&[&variable, &cs(" = "), &call, &cs(";\n"), &text]);
                let replacement = if declaration.is_empty() && pre.last().map_or(true, |c| ";{}".contains(*c)) {
                    content
                } else {
                    cat(&[&cs("{\n"), &declaration, &content, &cs("\n}")])
                };
                out.push((FAM[2], edit(source, &[(node.start, node.end, replacement)])));
            }
            if out.len() >= 6 {
                out.truncate(6);
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn initialized(flow: &Flow, variable: &[char]) -> bool {
    if flow.entry.is_none() {
        return false;
    }
    let (order, predecessors) = flow.reachability();
    if !order.iter().any(|&i| flow.nodes[i].uses.contains(variable)) {
        return true;
    }
    let mut ordered = order.clone();
    ordered.sort();
    let assignment = cs(&format!(r"\s*{}\s*=(?!=).*;\s*", esc(variable)));
    let mut assigned: Vec<(usize, bool)> = vec![];
    for &i in &ordered {
        if flow.nodes[i].defines.contains(variable) {
            let t = &flow.part.clean[flow.nodes[i].start..flow.nodes[i].end];
            assigned.push((i, fullmatch(&[&assignment], DOTALL, t).is_some()));
        }
    }
    let mut outgoing: Vec<bool> = vec![true; flow.nodes.len()];
    let mut incoming: Vec<bool> = vec![true; flow.nodes.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for &i in &ordered {
            let preds = &predecessors[&i];
            let prior = Some(i) != flow.entry && !preds.is_empty() && preds.iter().all(|&p| outgoing[p]);
            let after = assigned.iter().find(|a| a.0 == i).map_or(prior, |a| a.1);
            if incoming[i] != prior || outgoing[i] != after {
                changed = true;
            }
            incoming[i] = prior;
            outgoing[i] = after;
        }
    }
    ordered.iter().all(|&i| !flow.nodes[i].uses.contains(variable) || incoming[i])
}

pub fn reuse(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some((part, ds, _)) = context(source, name, header, false) else { return Ok(vec![]) };
    let Some(flow) = flow_of(source, name, &ds)? else { return Ok(vec![]) };
    let ds: Vec<&Decl> = ds.iter().filter(|d| initialized(&flow, d.name(&part))).collect();
    let mut pairs: Vec<(bool, &Decl, &Decl)> = vec![];
    for (index, left) in ds.iter().enumerate() {
        for right in &ds[index + 1..] {
            if despace(left.type_(&part)) != despace(right.type_(&part)) || !disjoint(&flow, left, right) {
                continue;
            }
            if refs(&part, left).is_empty() || refs(&part, right).is_empty() {
                continue;
            }
            let phase = [left, right].iter().any(|d| d.name(&part).starts_with(&cs("__repair_")));
            pairs.push((!phase, left, right));
        }
    }
    pairs.sort_by_key(|p| p.0);
    let mut out: Out = vec![];
    for (_, left, right) in pairs {
        for (keep, remove) in [(left, right), (right, left)] {
            let mut edits: Vec<Edit> = vec![(remove.start, remove.end, vec![])];
            edits.extend(refs(&part, remove).iter().map(|h| (h.0, h.1, keep.name(&part).to_vec())));
            out.push((FAM[3], edit(source, &edits)));
            if out.len() >= LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let mut singles = inline_loads(source, name, header)?;
    singles.extend(conditional_loads(source, name, header)?);
    singles.extend(call_stages(source, name, header)?);
    singles.extend(reuse(source, name, header)?);
    let mut pools: Vec<Vec<(&'static str, Text)>> = vec![];
    for (_, text) in singles.iter().take(6) {
        pools.push(declaration_orders(text, name).into_iter().map(|c| (FAM[4], c)).collect());
    }
    let mut result: Out = singles.iter().take(8).cloned().collect();
    while pools.iter().any(|p| !p.is_empty()) && result.len() < LIMIT {
        for pool in pools.iter_mut() {
            if !pool.is_empty() && result.len() < LIMIT {
                result.push(pool.remove(0));
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text};
    let (src, n, h) = (|| text(a[0]), || text(a[1]), || text(a.get(2).copied().unwrap_or("-")));
    let wrap = |r: Result<Out, Bail>| match r {
        Ok(r) => encode(&r),
        Err(_) => "ni".to_string(),
    };
    Some(match name {
        "pointer_pair_repairs.variants" => wrap(variants(&src(), &n(), &h())),
        "pointer_pair_repairs.inline_loads" => wrap(inline_loads(&src(), &n(), &h())),
        "pointer_pair_repairs.conditional_loads" => wrap(conditional_loads(&src(), &n(), &h())),
        "pointer_pair_repairs.call_stages" => wrap(call_stages(&src(), &n(), &h())),
        "pointer_pair_repairs.reuse" => wrap(reuse(&src(), &n(), &h())),
        "pointer_pair_repairs.declaration_orders" => list(&declaration_orders(&src(), &n()), |t| s(t)),
        _ => "ni".to_string(),
    })
}
