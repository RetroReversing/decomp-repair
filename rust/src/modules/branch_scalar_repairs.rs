//! branch_scalar_repairs.py: split dead scalar phases inside braced arms (`variants`). Complete for every argument; a
//! flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support::facts;
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, refs};
use super::pattern_repairs::{close, close_paren, re, slice, slice_from, Edit};
use super::wave21a_util::*;
use super::cs;

const LIMIT: usize = 6;
const FAMILY: &str = "branch_scalar_lifetime";

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(f) = facts(source, name, header, arch)? else { return Ok(vec![]) };
    let sh = {
        let mut t = source.to_vec();
        t.extend_from_slice(header);
        t
    };
    if st(&sh).contains("__repair_branch_") {
        return Ok(vec![]);
    }
    let (part, flow) = (&f.part, &f.flow);
    let clean = &part.clean;
    let mut arms: Vec<(usize, usize)> = vec![];
    let body = part.body();
    let block_re = re(r"\b(?:if\s*\(|else\s*\{)");
    let brace_re = re(r"\s*\{");
    let skip_re = re(r"[{}]|\b(?:if|for|while|do|switch|goto|return|break|continue)\b|(?<!:):(?!:)");
    for hit in block_re.find_all(body) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let start = part.opening + 1 + hs;
        let opening;
        if body[hs] == 'i' {
            let Some(paren) = clean[start..].iter().position(|&c| c == '(').map(|p| p + start) else { continue };
            let Some(stop) = close_paren(clean, paren) else { continue };
            let Some(arm) = brace_re.match_at(slice_from(clean, stop), 0) else { continue };
            opening = stop + arm[1].unwrap() - 1;
        } else {
            opening = part.opening + he;
        }
        let Some(stop) = close(clean, opening, '{', '}') else { continue };
        let inner = slice(clean, opening + 1, stop.saturating_sub(1));
        if skip_re.search(inner, 0).is_some() {
            continue;
        }
        arms.push((opening, stop));
    }
    let mut result: Vec<(&'static str, Text)> = vec![];
    for decl in &flow.locals {
        let variable = decl.name(part);
        let mut groups: Vec<Vec<Edit>> = vec![];
        if flow.locals.iter().filter(|d| d.name(part) == variable).count() != 1 {
            continue;
        }
        let v = esc(variable);
        let uses_all = refs(part, decl);
        let assign_re = re(&format!(r"\b{v}\s*(?:=(?!=)|[+\-]=)"));
        let member_re = re(&format!(r"(?:\.|->)\s*{v}\b"));
        let kill_re = re(r"\s*=(?!=)\s*([^;]+);");
        let word = word_re(variable);
        for &(opening, stop) in &arms {
            if decl.end >= opening {
                continue;
            }
            let nodes: Vec<&super::local_flow::Node> = flow.nodes.iter().filter(|n| opening < n.start && n.end < stop).collect();
            if nodes.is_empty() {
                continue;
            }
            if nodes.iter().any(|n| {
                n.successors.iter().any(|&c| {
                    let child = &flow.nodes[c];
                    child.live.contains(variable) && !(opening < child.start && child.start < stop)
                })
            }) {
                continue;
            }
            let uses: Vec<(usize, usize)> = uses_all.iter().copied().filter(|&(s, _)| opening < s && s < stop).collect();
            if uses.is_empty() || assign_re.search(slice(clean, opening + 1, stop.saturating_sub(1)), 0).is_none() {
                continue;
            }
            if nodes.iter().any(|n| member_re.search(&clean[n.start..n.end], 0).is_some()) {
                continue;
            }
            let first = uses[0];
            let tail = slice(clean, first.1, stop);
            let kill = kill_re.match_at(tail, 0);
            let incoming = match &kill {
                None => true,
                Some(k) => word.search(&tail[k[2].unwrap()..k[3].unwrap()], 0).is_some(),
            };
            let fresh = format!("__repair_branch_{}_{}", st(variable), groups.len());
            if st(&sh).contains(&fresh) {
                continue;
            }
            let mut prefix: Text = cs("\n");
            prefix.extend_from_slice(decl.type_(part));
            prefix.push(' ');
            prefix.extend(cs(&fresh));
            if incoming {
                prefix.extend(cs(" = "));
                prefix.extend_from_slice(variable);
            }
            prefix.extend(cs(";\n"));
            let mut changes: Vec<Edit> = uses.iter().map(|&(s, e)| (s, e, cs(&fresh))).collect();
            changes.push((opening + 1, opening + 1, prefix));
            let path = block_path(part, decl.start);
            if !block_path(part, opening).starts_with(&path) {
                continue;
            }
            groups.push(changes);
        }
        if groups.len() > 1 {
            let all: Vec<Edit> = groups.iter().flatten().cloned().collect();
            result.push((FAMILY, edit(source, &all)));
        }
        for g in &groups {
            result.push((FAMILY, edit(source, g)));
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
        "branch_scalar_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
