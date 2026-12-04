//! narrow_call_repairs.py: stage an existing narrow call conversion through a proven-dead, unescaped word local
//! (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support::{call, facts, prototype};
use super::call_lifetime_repairs::block_path;
use super::integer_abi::scalar;
use super::integer_repair_support::edit;
use super::pattern_repairs::Edit;
use super::wave21a_util::*;
use super::cs;

const LIMIT: usize = 6;
const FAMILY: &str = "narrow_call_destination";

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(f) = facts(source, name, header, arch)? else { return Ok(vec![]) };
    let (part, flow, scalars) = (&f.part, &f.flow, &f.scalars);
    let context = joined(header, source);
    let mut groups: Vec<((Text, Text), Vec<Edit>)> = vec![];
    let mut nodes: Vec<&super::local_flow::Node> = flow.nodes.iter().collect();
    nodes.sort_by_key(|n| n.start);
    for node in nodes {
        let Some((assigned, callee, args)) = call(part, node) else { continue };
        if !boundary(&part.clean, node.start) {
            continue;
        }
        let Some(proto) = prototype(&context, &callee, arch) else { continue };
        if proto.1.len() != args.len() {
            continue;
        }
        for (index, (argument, formal)) in args.iter().zip(proto.1.iter()).enumerate() {
            let narrow = scalar(formal, &context, arch, &[]);
            let Some(narrow) = narrow else { continue };
            if narrow.0 != 8 && narrow.0 != 16 {
                continue;
            }
            let Some((_, arg_type)) = scalars.iter().find(|(n, _)| n == argument) else { continue };
            // Python: `scalar(...)[0]` raises on None
            let Some(arg_bits) = scalar(arg_type, &context, arch, &[]) else { return Err(Bail) };
            if arg_bits.0 != 32 {
                continue;
            }
            let aw = word_re(argument);
            if args.iter().enumerate().any(|(i, a)| i != index && aw.search(a, 0).is_some()) {
                continue;
            }
            for decl in &flow.locals {
                let donor = decl.name(part);
                if donor == argument.as_slice() || decl.end > node.start || node.live.contains(donor) {
                    continue;
                }
                if narrow.1 && scalar(decl.type_(part), &context, arch, &[]) != Some((32, true)) {
                    continue;
                }
                if flow.locals.iter().filter(|d| d.name(part) == donor).count() != 1 {
                    continue;
                }
                let dw = word_re(donor);
                if args.iter().any(|a| dw.search(a, 0).is_some()) {
                    continue;
                }
                let path = block_path(part, decl.start);
                if !block_path(part, node.start).starts_with(&path) {
                    continue;
                }
                let mut updated = args.clone();
                updated[index] = donor.to_vec();
                let mut assignment: Text = vec![];
                if let Some(a) = &assigned {
                    assignment.extend_from_slice(a);
                    assignment.extend(cs(" = "));
                }
                assignment.extend_from_slice(&callee);
                assignment.push('(');
                assignment.extend(updated.join(&cs(", ")[..]));
                assignment.extend(cs(");"));
                let mut replacement: Text = donor.to_vec();
                replacement.extend(cs(" = ("));
                replacement.extend_from_slice(formal);
                replacement.push(')');
                replacement.extend_from_slice(argument);
                replacement.extend(cs(";\n"));
                replacement.extend(assignment);
                let key = (donor.to_vec(), formal.clone());
                let change = (node.start, node.end, replacement);
                match groups.iter_mut().find(|(k, _)| *k == key) {
                    Some(g) => g.1.push(change),
                    None => groups.push((key, vec![change])),
                }
            }
        }
    }
    let count = |d: &[char]| word_re(d).find_all(part.body()).len();
    let mut ranked: Vec<&((Text, Text), Vec<Edit>)> = groups.iter().collect();
    ranked.sort_by(|a, b| {
        let (ca, cb) = (count(&a.0 .0) as i64, count(&b.0 .0) as i64);
        (-ca, &a.0).cmp(&(-cb, &b.0))
    });
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (_, changes) in ranked {
        let mut seen: Vec<usize> = vec![];
        let mut selected: Vec<Edit> = vec![];
        for c in changes {
            if !seen.contains(&c.0) {
                selected.push(c.clone());
                seen.push(c.0);
            }
        }
        result.push((FAMILY, edit(source, &selected)));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "narrow_call_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
