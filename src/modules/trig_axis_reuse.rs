//! trig_axis_reuse.py: reuse a witnessed saved float local across two projection calls.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects and a function nested too deeply for the flow analysis are handed back
//! (`None`, `ni`).
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "saved_projection_axis_reuse";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

type T3<'a> = (usize, &'a Text, &'a Text);
type Globals = BTreeSet<(i128, Text, i128, Text, Text)>;
type Guarded = BTreeSet<(i128, i128, Text, Text)>;

/// `_source_witnesses(rows)`; `None` where Python raises.
fn source_witnesses(rows: &[[Text; 3]]) -> Option<(Globals, Guarded)> {
    let load_p = format!(r"lwc1 ({SAVED}), ({NUMBER})(\(\$\w+\))");
    let call_p = format!(r"jal ({IDENT})");
    let global_p = format!(r"lwc1 (\$f\d+), %lo\(({IDENT})\)\(\$at\)");
    let store_p = format!(r"swc1 ({SAVED}), ({NUMBER})\(\$\w+\)");
    let targets: Vec<T3> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1], &r[2])).collect();
    // _confirmed_global_loads
    let mut earlier: Vec<(usize, Text, i128, Text)> = vec![];
    for j in 0..targets.len() {
        let (index, op, right) = targets[j];
        let Some(load) = full(&load_p, op) else { continue };
        if op != right { continue; }
        let (register, offset) = (group(op, &load, 1).to_vec(), group(op, &load, 2));
        let window = &targets[(j + 1).min(targets.len())..(j + 11).min(targets.len())];
        for n in 0..window.len().min(5) {
            let Some(rel) = full(&global_p, window[n].1) else { continue };
            let r1 = st(group(window[n].1, &rel, 1));
            let subtract = cs(&format!("sub.s {r1}, {r1}, {}", st(&register)));
            if window[n + 1..].iter().any(|(_, l, r)| **l == subtract && **r == subtract) {
                earlier.push((index, register.clone(), integer(offset)?, group(window[n].1, &rel, 2).to_vec()));
            }
        }
    }
    // _confirmed_guarded_loads
    let mut guarded_loads: Vec<(usize, Text, i128, Text, i128)> = vec![];
    for j in 0..targets.len().saturating_sub(1) {
        let (index, op, right) = targets[j];
        let Some(load) = full(&load_p, op) else { continue };
        if op != right { continue; }
        let (register, offset, base) = (group(op, &load, 1).to_vec(), group(op, &load, 2), group(op, &load, 3).to_vec());
        let (_, comparison, other) = targets[j + 1];
        if comparison != other || !comparison.starts_with(&cs(&format!("c.le.s {}, ", st(&register)))) { continue; }
        for &(_, line, other) in &targets[j + 2..(j + 34).min(targets.len())] {
            if let Some(store) = full(&store_p, line) {
                if line == other && group(line, &store, 1) == &register[..] {
                    guarded_loads.push((index, register.clone(), integer(offset)?, base.clone(), integer(group(line, &store, 2))?));
                }
            }
        }
    }
    // projections
    let mut projections: Vec<(usize, Text, i128, Text, Text, Text)> = vec![];
    for j in 0..targets.len() {
        let (index, op, right) = targets[j];
        let Some(load) = full(&load_p, op) else { continue };
        let (register, offset, base) = (group(op, &load, 1).to_vec(), group(op, &load, 2).to_vec(), group(op, &load, 3).to_vec());
        let Some(cand) = full(&load_p, right) else { continue };
        if group(right, &cand, 1) == &register[..] || group(right, &cand, 2) != &offset[..] || group(right, &cand, 3) != &base[..] { continue; }
        let alt_reg = group(right, &cand, 1).to_vec();
        let nearby = &targets[(j + 1).min(targets.len())..(j + 25).min(targets.len())];
        let first = nearby.iter().enumerate().find_map(|(n, (_, l, _))| full(&call_p, l).map(|m| (n, group(l, &m, 1).to_vec())));
        let Some((offset_one, name_one)) = first else { continue };
        if offset_one > 2 { continue; }
        let second = nearby.iter().enumerate().skip(offset_one + 1).find_map(|(n, (_, l, _))| full(&call_p, l).map(|m| (n, group(l, &m, 1).to_vec())));
        let Some((offset_two, name_two)) = second else { continue };
        if name_two == name_one { continue; }
        let multiply = cs(&format!("mul.s $f0, {}, $f0", st(&register)));
        let alternate = cs(&format!("mul.s $f0, {}, $f0", st(&alt_reg)));
        let first_targets = &nearby[offset_one..offset_two];
        let after = &nearby[offset_two..(offset_two + 12).min(nearby.len())];
        let start = nearby[offset_one].0;
        let stop = nearby[offset_two].0;
        let end = after.last()?.0;
        let first_candidate: BTreeSet<&Text> = rows[start..stop].iter().map(|r| &r[2]).collect();
        let second_candidate: BTreeSet<&Text> = rows[stop..=end].iter().map(|r| &r[2]).collect();
        let (j1, j2) = (cs(&format!("jal {}", st(&name_one))), cs(&format!("jal {}", st(&name_two))));
        if first_targets.iter().any(|t| *t.1 == multiply) && after.iter().any(|t| *t.1 == multiply)
            && first_candidate.contains(&j1) && first_candidate.contains(&alternate)
            && second_candidate.contains(&j2) && second_candidate.contains(&alternate) {
            projections.push((index, register, integer(&offset)?, base, name_one, name_two));
        }
    }
    let mut globals_used = Globals::new();
    for (begin, saved, old_offset, symbol) in &earlier {
        for (end, register, fld, _, first, second) in &projections {
            if begin < end && saved == register { globals_used.insert((*old_offset, symbol.clone(), *fld, first.clone(), second.clone())); }
        }
    }
    let mut guarded_used = Guarded::new();
    for (begin, saved, offset, old_base, store) in &guarded_loads {
        for (end, register, fld, base, first, second) in &projections {
            if begin < end && saved == register && offset == fld && old_base == base { guarded_used.insert((*fld, *store, first.clone(), second.clone())); }
        }
    }
    Some((globals_used, guarded_used))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let (witnesses, guarded) = source_witnesses(rows)?;
    let vis = if !witnesses.is_empty() || !guarded.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let ordinary = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(&ordinary, &n).is_some_and(|o| m[0].unwrap() == o.1) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
            match declarations.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = d, None => declarations.push((n, d)) }
        }
    }
    let decls: Vec<Decl> = declarations.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clash = |a: usize, b: usize| { let w = slice(c, a, b); re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0))) };
    let prefix = slice(c, 0, part.opening);
    let fld = r"\*[^;={}\n]+?";
    let prior_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*({IDENT})\s*-=\s*\1\s*;"));
    let mut prior: Vec<(Caps, Option<(Text, i128)>)> = vec![];
    for m in finditer(&prior_re, c, part.opening + 1, part.end) {
        let f = field(group(c, &m, 2), prefix)?;
        prior.push((m, f));
    }
    let guarded_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*{IDENT}\s*=\s*1\s*;\s*if\s*\(!\(\1\s*<=\s*\d+\.\d+[fF]\)\)"));
    let store_re = re_m(&format!(r"^\s*\*[^;={{}}\n]+\+\s*({NUMBER})\)+\s*=\s*({IDENT})\s*;"));
    let mut guarded_list: Vec<(Caps, (Text, i128), BTreeSet<i128>)> = vec![];
    if !guarded.is_empty() {
        for m in finditer(&guarded_re, c, part.opening + 1, part.end) {
            let Some(f) = field(group(c, &m, 2), prefix)? else { continue };
            let mut stores = BTreeSet::new();
            for s in finditer(&store_re, c, m[1].unwrap(), (m[1].unwrap() + 850).min(part.end)) {
                if group(c, &s, 2) == group(c, &m, 1) { stores.insert(integer(group(c, &s, 1))?); }
            }
            guarded_list.push((m, f, stores));
        }
    }
    let src = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*({IDENT})\s*\+=\s*(\()?\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+?\)\s*(?(4)\))\s*;\s*({IDENT})\s*\+=\s*(\()?\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+?\)\s*(?(7)\))\s*;"
    ));
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&src, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let axis = group(c, &m, 1);
        let before = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = before.last() { if !";{}:".contains(*l) { continue; } }
        let f = field(group(c, &m, 2), prefix)?;
        let at = span(&m, 6).0;
        let last = flow.nodes.iter().find(|n| n.start <= at && at < n.end);
        let (Some(f), Some(last)) = (f, last) else { continue };
        if !flow.names.contains(axis) || last.successors.iter().any(|i| flow.nodes[*i].live.contains(axis)) { continue; }
        if axis == group(c, &m, 3) || axis == group(c, &m, 6) || clash(ms, me) { continue; }
        let whole = slice(c, ms, me);
        let positions = re(&format!(r"\b{}\b", st(axis))).find_all(whole);
        if positions.len() != 3 { continue; }
        let (c1, c2) = (group(c, &m, 5).to_vec(), group(c, &m, 8).to_vec());
        let mut donors: Vec<&Caps> = vec![];
        for (prev, held) in &prior {
            if let Some(h) = held {
                let g = group(c, prev, 3).to_vec();
                if witnesses.contains(&(h.1, g, f.1, c1.clone(), c2.clone())) { donors.push(prev); }
            }
        }
        for (prev, held, stores) in &guarded_list {
            if *held == f && stores.iter().any(|s| guarded.contains(&(f.1, *s, c1.clone(), c2.clone()))) { donors.push(prev); }
        }
        for previous in donors {
            let carry = group(c, previous, 1);
            if carry == axis || previous[1].unwrap() >= ms || !flow.names.contains(carry) { continue; }
            let d = declarations.iter().find(|(k, _)| k == carry).map(|(_, d)| d)?;
            if !in_scope(&part, d.start, ms) || !flow.dead(carry, span(&m, 1).0) { continue; }
            if re(&format!(r"\b{}\b", st(carry))).search(whole, 0).is_some() || clash(previous[0].unwrap(), previous[1].unwrap()) { continue; }
            let bits: Vec<Edit> = positions.iter().map(|u| (ms + u[0].unwrap(), ms + u[1].unwrap(), carry.to_vec())).collect();
            let changed = edit(source, &bits);
            if proposals.iter().all(|(_, o)| *o != changed) { proposals.push((FAMILY.to_string(), changed)); }
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "trig_axis_reuse.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') { return Some("ni".into()); }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
