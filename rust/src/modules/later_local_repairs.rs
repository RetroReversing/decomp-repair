//! later_local_repairs.py: reuse a dead local's separate later lifetime to avoid unwanted allocator coalescing.
//! Public: [`operand_type`], [`variants`]`(source, name, header, arch, evidence)`; `FAMILY`, `FAMILIES`, `LIMIT`, `MARKER`.
//! `evidence` is the evidence dict as a [`Value`] tree (`Value::Null` is `None`). A flow nested beyond
//! `local_flow::MAX_DEPTH`, and the places the Python would raise (`later_local_phases.region`, `lifetime_donor_ranking.rank`,
//! `later_local_operations.subtotal_type`), are handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::integer_abi;
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, Decl, View, IDENT};
use super::later_local_operations::{parse, subtotal_type, Scalar};
use super::later_local_phases::{self, Node};
use super::lifetime_donor_ranking::{rank, Value};
use super::local_flow::Flow;
use super::pattern_repairs::{find_text, finditer, group, re, re_m, rstrip, slice};
use super::wave21a_util::{encode, esc, joined, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::{BTreeSet, HashMap};

pub const FAMILY: &str = "later_local_reuse";
pub const FAMILIES: [&str; 4] = [FAMILY, "later_operation_reuse", "later_call_reuse", "branch_local_reuse"];
pub const LIMIT: usize = 20;
pub const MARKER: &str = "__repair_subtotal";

/// `operand_type(part, flow, variable, header, arch, name)`: only ordinary scalar locals, parameters and explicit extern
/// scalar declarations.
pub fn operand_type(part: &View, flow: &Flow, variable: &[char], header: &[char], arch: Option<&[char]>, name: &[char]) -> Scalar {
    let context = joined(header, &part.source);
    for declaration in &flow.locals {
        if declaration.name(part) == variable {
            return integer_abi::scalar(declaration.type_(part), &context, arch, &[]);
        }
    }
    let v = esc(variable);
    if let Some(signature) = re(&format!(r"\b{}\s*\(([^{{}}]*)\)\s*$", esc(name))).search(slice(&part.clean, 0, part.opening), 0) {
        let text = slice(&part.clean, 0, part.opening);
        let args = group(text, &signature, 1);
        for (a, b) in split_args(args) {
            let piece = &args[a..b];
            if let Some(m) = fullmatch(&format!(r"\s*(.+?)\s+{v}\s*"), piece) {
                return integer_abi::scalar(group(piece, &m, 1), &context, arch, &[]);
            }
        }
    }
    let blank_context = &context;
    let types: Vec<Scalar> = re(&format!(r"\bextern\s+([^;{{}}]+?)\s+{v}\s*;"))
        .find_all(blank_context)
        .iter()
        .map(|m| integer_abi::scalar(group(blank_context, m, 1), &context, arch, &[]))
        .collect();
    if !types.is_empty() && types[0].is_some() && types.iter().all(|t| *t == types[0]) {
        types[0]
    } else {
        None
    }
}

fn cstr(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>, evidence: &Value) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut sh = source.to_vec();
    sh.extend_from_slice(header);
    if find_text(&sh, &cs(MARKER), 0).is_some() {
        return Ok(vec![]);
    }
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let both = joined(header, source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&both)
        .iter()
        .map(|m| group(&both, m, 1).to_vec())
        .collect();
    let body_idents: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if macros.intersection(&body_idents).next().is_some() {
        return Ok(vec![]);
    }
    let Some(flow) = Flow::build(part.clone(), &locals_for(&part))? else { return Ok(vec![]) };
    let part = &flow.part;
    let body = part.body();
    let scalar = |spelling: &[char]| integer_abi::scalar(spelling, &both, arch, &[]);
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for d in &flow.locals {
        let kind = scalar(d.type_(part));
        if kind == Some((32, true)) || kind == Some((32, false)) {
            let n = d.name(part).to_vec();
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = d.clone(),
                None => declarations.push((n, d.clone())),
            }
        }
    }
    let skip: [&str; 8] = ["return", "goto", "case", "break", "continue", "else", "do", "sizeof"];
    declarations.retain(|(variable, _)| {
        let pattern = re(&format!(r"\b({IDENT})(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", esc(variable)));
        let shadows = finditer(&pattern, body, 0, body.len()).iter().filter(|m| !skip.iter().any(|s| cs(s) == group(body, m, 1))).count();
        shadows == 1
    });
    declarations.retain(|(k, _)| !macros.contains(k));
    let decl = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let dom = dominators(&flow);
    let empty = BTreeSet::new();
    let wire_nodes: Vec<Node> = flow
        .nodes
        .iter()
        .map(|n| Node {
            start: n.start as isize,
            end: n.end as isize,
            successors: n.successors.iter().map(|&x| x as isize).collect(),
            defines: n.defines.iter().cloned().collect(),
            live: n.live.iter().cloned().collect(),
        })
        .collect();
    let wire_dom: HashMap<isize, Vec<isize>> = dom.iter().map(|(k, v)| (*k as isize, v.iter().map(|&x| x as isize).collect())).collect();
    let names: Vec<Text> = declarations.iter().map(|(k, _)| k.clone()).collect();
    let mut pools: Vec<Vec<(&'static str, Text)>> = vec![vec![]; FAMILIES.len()];
    let mut order: Vec<usize> = (0..flow.nodes.len()).collect();
    order.sort_by_key(|&i| flow.nodes[i].start);
    let as_spelling = |s: &[char]| scalar(s);
    let as_operand = |v: &[char]| operand_type(part, &flow, v, header, arch, name);
    for index in order {
        let node = &flow.nodes[index];
        let text = slice(&part.clean, node.start, node.end);
        let Some(assignment) = parse(text, &both, &as_spelling) else { continue };
        let Some(old_decl) = decl(&assignment.name) else { continue };
        let old = assignment.name.clone();
        let old_type = scalar(old_decl.type_(part));
        let Some(subtotal) = subtotal_type(&assignment, old_type, &as_operand, old_decl.type_(part)).ok_or(Bail)? else { continue };
        let prefix = rstrip(slice(&part.clean, part.opening + 1, node.start));
        if let Some(c) = prefix.last() {
            if !";{}".contains(*c) {
                continue;
            }
        }
        let compound = cstr(&assignment.compound);
        if (compound != "=" || node.uses.contains(&old))
            && !dom.get(&index).unwrap_or(&empty).iter().any(|&n| flow.nodes[n].defines.contains(&old) && n != index && flow.nodes[n].start >= old_decl.end)
        {
            continue;
        }
        let phase = later_local_phases::region(&part.clean, &wire_nodes, index as isize, &old, &wire_dom).ok_or(Bail)?;
        if phase.is_empty() {
            continue;
        }
        let uses: Vec<(usize, usize)> = refs(part, old_decl)
            .into_iter()
            .filter(|r| r.0 >= node.end && phase.iter().any(|&n| n != index && flow.nodes[n].start <= r.0 && r.0 < flow.nodes[n].end))
            .collect();
        if uses.is_empty() {
            continue;
        }
        let stop = phase.iter().map(|&n| flow.nodes[n].end).max().unwrap();
        let phase_wire: Vec<isize> = phase.iter().map(|&n| n as isize).collect();
        let donors = rank(&part.clean, &wire_nodes, &phase_wire, &names, evidence, source, header).ok_or(Bail)?;
        let branch = phase.iter().any(|&n| flow.nodes[n].successors.len() > 1);
        let operator = cstr(&assignment.operator);
        let family: &'static str = if branch {
            "branch_local_reuse"
        } else if operator == "call" {
            "later_call_reuse"
        } else if operator == "+" {
            FAMILY
        } else {
            "later_operation_reuse"
        };
        let slot = FAMILIES.iter().position(|f| *f == family).unwrap();
        for later in donors {
            let Some(d) = decl(&later) else { continue };
            if later == old
                || later == assignment.left
                || later == assignment.right
                || d.end > node.start
                || node.live.contains(&later)
                || phase.iter().any(|&n| flow.nodes[n].uses.contains(&later) || flow.nodes[n].defines.contains(&later))
                || scalar(d.type_(part)) != old_type
            {
                continue;
            }
            if !flow.nodes.iter().any(|n| n.start >= stop && n.defines.contains(&later)) {
                continue;
            }
            if !flow.nodes.iter().any(|n| n.start >= stop && n.uses.contains(&later)) {
                continue;
            }
            let path = block_path(part, d.start);
            if std::iter::once(node.start).chain(uses.iter().map(|r| r.0)).any(|pos| {
                let p = block_path(part, pos);
                p.len() < path.len() || p[..path.len()] != path[..]
            }) {
                continue;
            }
            let mut changes: Vec<(usize, usize, Text)> = uses.iter().map(|r| (r.0, r.1, later.clone())).collect();
            let statement: String;
            if compound != "=" {
                let op = &compound[..compound.len() - 1];
                let expression = if op == "+" { format!("{MARKER} + {}", cstr(&old)) } else { format!("{} {op} {MARKER}", cstr(&old)) };
                statement = format!("{MARKER} = {};\n{} = {expression};", cstr(&assignment.expression), cstr(&later));
                changes.push((old_decl.end, old_decl.end, cs(&format!("\n{} {MARKER};", cstr(&subtotal)))));
            } else {
                statement = format!("{} = {};", cstr(&later), cstr(&assignment.expression));
            }
            changes.push((node.start, node.end, cs(&statement)));
            let candidate = edit(source, &changes);
            let entry = (family, candidate);
            if !pools[slot].contains(&entry) && pools[slot].len() < LIMIT {
                pools[slot].push(entry);
            }
        }
    }
    let mut out: Vec<(&'static str, Text)> = pools[0].iter().take(4).cloned().collect();
    pools[0] = pools[0].iter().skip(4).cloned().collect();
    let longest = pools.iter().map(|p| p.len()).max().unwrap_or(0);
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

fn tree(a: &str) -> Value {
    use super::fmt::*;
    if a == "none" {
        return Value::Null;
    }
    let f = items(a);
    match String::from_utf8(text(f[0]).iter().map(|&c| c as u8).collect()).unwrap().as_str() {
        "n" => Value::Null,
        "b" => Value::Bool(f[1] == "1"),
        "i" => Value::Int(f[1].parse().unwrap()),
        "s" => Value::Str(text(f[1])),
        "l" => Value::List(items(f[1]).iter().map(|x| tree(x)).collect()),
        _ => Value::Dict(
            items(f[1])
                .iter()
                .map(|kv| {
                    let p = items(kv);
                    (text(p[0]), tree(p[1]))
                })
                .collect(),
        ),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "later_local_repairs.variants" => {
            if a.len() < 2 || a.len() > 5 || a[0] == "none" || a[1] == "none" || a.get(2) == Some(&"none") {
                return Some("ni".into());
            }
            let header = if a.len() >= 3 { text(a[2]) } else { vec![] };
            let arch = if a.len() >= 4 && a[3] != "none" { Some(text(a[3])) } else { None };
            // evidence: `none` or `[tree]` (the wire form of a dict in tests/modgen/lifetime_donor_ranking.py)
            let evidence = if a.len() == 5 && a[4] != "none" { tree(items(a[4])[0]) } else { Value::Null };
            Some(match variants(&text(a[0]), &text(a[1]), &header, arch.as_deref(), &evidence) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
