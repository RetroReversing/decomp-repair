//! call_assignment_repairs.py: staged and embedded scalar call arguments (`variants`). Complete for every argument; a
//! flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support::{call, facts, local_expression};
use super::call_lifetime_repairs::block_path;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, IDENT};
use super::local_flow::Node;
use super::pattern_repairs::{re, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

const LIMIT: usize = 6;
const FAMILIES: [&str; 2] = ["embedded_call_assignment", "extracted_call_assignment"];

fn call_text(assigned: &Option<Text>, callee: &[char], updated: &[Text]) -> Text {
    let mut out: Text = vec![];
    if let Some(a) = assigned {
        out.extend_from_slice(a);
        out.extend(cs(" = "));
    }
    out.extend_from_slice(callee);
    out.push('(');
    out.extend(updated.join(&cs(", ")[..]));
    out.extend(cs(");"));
    out
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(f) = facts(source, name, header, arch)? else { return Ok(vec![]) };
    let (part, flow, scalars) = (&f.part, &f.flow, &f.scalars);
    let context = joined(header, source);
    let clean = &part.clean;
    let mut result: Vec<(&'static str, Text)> = vec![];
    let mut nodes: Vec<&Node> = flow.nodes.iter().collect();
    nodes.sort_by_key(|n| n.start);
    let in_scalars = |n: &[char]| scalars.iter().any(|(k, _)| k == n);
    let type_of = |n: &[char]| scalars.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let embedded_re = cs(&format!(r"\(\s*({IDENT})\s*=(?!=)\s*(.+)\)"));
    let word_ident = re(&format!(r"\b{IDENT}\b"));
    for (pos, node) in nodes.iter().enumerate() {
        let Some((assigned, callee, args)) = call(part, node) else { continue };
        for (index, var) in args.iter().enumerate() {
            if !in_scalars(var) || assigned.as_ref() == Some(var) {
                continue;
            }
            let vw = word_re(var);
            let others: Vec<&Text> = args.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, a)| a).collect();
            if others.iter().any(|a| vw.search(a, 0).is_some() || !local_expression(a, part, scalars, &context, arch, false)) {
                continue;
            }
            let mut prefix: Vec<(&Node, Text, Text)> = vec![];
            let lo = pos.saturating_sub(2);
            for previous in nodes[lo..pos].iter().rev() {
                if block_path(part, previous.start) != block_path(part, node.start) {
                    break;
                }
                let pat = cs(&format!(r"\s*{}\s*(=|\+=|-=)\s*(.+);\s*", esc(var)));
                let text = &clean[previous.start..previous.end];
                let Some(m) = fullmatch(&[&pat], DOTALL, text) else { break };
                let op = text[m[2].unwrap()..m[3].unwrap()].to_vec();
                let rhs = text[m[4].unwrap()..m[5].unwrap()].to_vec();
                if !local_expression(&rhs, part, scalars, &context, arch, true) {
                    break;
                }
                let eq = op == cs("=");
                prefix.insert(0, (previous, op, rhs));
                if eq {
                    break;
                }
            }
            if prefix.is_empty() || !boundary(clean, prefix[0].0.start) {
                continue;
            }
            if prefix.windows(2).any(|w| !strip(&clean[w[0].0.end.min(w[1].0.start)..w[1].0.start]).is_empty() && w[0].0.end < w[1].0.start) {
                continue;
            }
            if !strip(&clean[prefix.last().unwrap().0.end.min(node.start)..node.start]).is_empty() {
                continue;
            }
            let mut expression = strip(&prefix[0].2).to_vec();
            if vw.search(&expression, 0).is_some() {
                continue;
            }
            if prefix[0].1 != cs("=") {
                let mut e = var.clone();
                e.push(' ');
                e.push(prefix[0].1[0]);
                e.extend(cs(" ("));
                e.extend(expression);
                e.push(')');
                expression = e;
            }
            let vtype = type_of(var).unwrap();
            for (_, op, rhs) in &prefix[1..] {
                let mut e: Text = cs("((");
                e.extend_from_slice(&vtype);
                e.extend(cs(")("));
                e.extend(expression);
                e.extend(cs(")) "));
                e.push(op[0]);
                e.extend(cs(" ("));
                e.extend_from_slice(strip(rhs));
                e.push(')');
                expression = e;
            }
            let operands: BTreeSet<Text> = word_ident
                .find_all(&expression)
                .iter()
                .map(|m| expression[m[0].unwrap()..m[1].unwrap()].to_vec())
                .filter(|w| in_scalars(w))
                .collect();
            let base = scalar(&vtype, &context, arch, &[]);
            if operands.iter().any(|v| scalar(&type_of(v).unwrap(), &context, arch, &[]) != base) {
                continue;
            }
            let mut updated = args.clone();
            let mut arg: Text = cs("(");
            arg.extend_from_slice(var);
            arg.extend(cs(" = "));
            arg.extend(expression);
            arg.push(')');
            updated[index] = arg;
            let replacement = call_text(&assigned, &callee, &updated);
            let mut edits: Vec<Edit> = prefix.iter().map(|(n, _, _)| (n.start, n.end, vec![])).collect();
            edits.push((node.start, node.end, replacement));
            result.push((FAMILIES[0], edit(source, &edits)));
        }
        for (index, arg) in args.iter().enumerate() {
            let Some(m) = fullmatch(&[&embedded_re], DOTALL, arg) else { continue };
            let var = arg[m[2].unwrap()..m[3].unwrap()].to_vec();
            let expression = arg[m[4].unwrap()..m[5].unwrap()].to_vec();
            if !in_scalars(&var) || assigned.as_ref() == Some(&var) {
                continue;
            }
            if !local_expression(&expression, part, scalars, &context, arch, true) {
                continue;
            }
            let vw = word_re(&var);
            if args.iter().enumerate().any(|(i, a)| i != index && (vw.search(a, 0).is_some() || !local_expression(a, part, scalars, &context, arch, false))) {
                continue;
            }
            let mut updated = args.clone();
            updated[index] = var.clone();
            let mut replacement = var.clone();
            replacement.extend(cs(" = "));
            replacement.extend_from_slice(&expression);
            replacement.extend(cs(";\n"));
            replacement.extend(call_text(&assigned, &callee, &updated));
            if !boundary(clean, node.start) {
                continue;
            }
            result.push((FAMILIES[1], edit(source, &[(node.start, node.end, replacement)])));
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    let mut r = dedup(result);
    r.truncate(LIMIT);
    Ok(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "call_assignment_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
