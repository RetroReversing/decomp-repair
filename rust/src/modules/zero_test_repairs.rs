//! zero_test_repairs.py: reuse a dead word local for zero-only tests (`variants(source, name, arch, header='')`) and keep an
//! initialized pointer live through a zero initializer (`pointer_zero_identity(source, name, arch, header='')`).
//! A flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, refs};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, group, re, Edit};
use super::pointer_pair_repairs::{context, initialized};
use super::wave21a_util::*;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

const FAMILIES: [&str; 2] = ["word_zero_test_reuse", "kmc_pointer_zero_identity"];
const WORD: [&str; 5] = ["s32", "u32", "int", "unsigned int", "signed int"];

pub fn pointer_zero_identity(source: &[char], name: &[char], arch: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    if arch != cs("mips").as_slice() || !has_u32(source, header) {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let part = &clean[span.0..span.1];
    let pattern = re(concat!(
        r"\b(?:char|s8|u8|void)\s*\*\s*(?P<pointer>[A-Za-z_]\w*)\s*=\s*",
        r"[A-Za-z_]\w*\s*;\s*(?:s32|u32|int|unsigned int)\s+[A-Za-z_]\w*\s*=\s*(?P<zero>0)\s*;"
    ));
    let mut result = vec![];
    for hit in finditer(&pattern, part, 0, part.len()) {
        let pointer = st(group(part, &hit, 1));
        let expression = format!("(u32){pointer} & ~(u32){pointer}");
        result.push((FAMILIES[1], edit(source, &[(span.0 + hit[4].unwrap(), span.0 + hit[5].unwrap(), cs(&expression))])));
        if result.len() == 4 {
            break;
        }
    }
    result
}

fn has_u32(source: &[char], header: &[char]) -> bool {
    { let mut t = source.to_vec(); t.extend_from_slice(header); word_re(&cs("u32")).search(&t, 0).is_some() }
}

pub fn variants(source: &[char], name: &[char], arch: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    if !["mips", "ppc", "x86", "arm", "thumb"].iter().any(|a| cs(a) == arch) {
        return Ok(vec![]);
    }
    if context(source, name, header, false).is_none() {
        return Ok(vec![]);
    }
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let mut out = pointer_zero_identity(source, name, arch, header);
    let mut predecessors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flow.nodes.len()];
    for (i, node) in flow.nodes.iter().enumerate() {
        for &s in &node.successors {
            predecessors[s].insert(i);
        }
    }
    let clean = &flow.part.clean;
    for old in &flow.locals {
        let old_name = old.name(&flow.part).to_vec();
        if !WORD.iter().any(|w| cs(w) == old.type_(&flow.part)) || !initialized(&flow, &old_name) {
            continue;
        }
        let on = escape(&old_name).iter().collect::<String>();
        let assignment_re = cs(&format!(r"\s*({on})\s*=(?!=).*;\s*"));
        let condition_re = cs(&format!(r"\s*{on}\s*(?:==|!=)\s*0\s*"));
        for (index, node) in flow.nodes.iter().enumerate() {
            let text = &clean[node.start..node.end];
            let Some(assignment) = fullmatch(&[&assignment_re], DOTALL, text) else { continue };
            let mut region: BTreeSet<usize> = BTreeSet::new();
            let mut pending: Vec<usize> = node.successors.iter().copied().collect();
            let mut uses: Vec<(usize, usize)> = vec![];
            let mut use_nodes: BTreeSet<usize> = BTreeSet::new();
            let mut valid = true;
            while !pending.is_empty() && region.len() < 128 {
                let current = pending.pop().unwrap();
                if region.contains(&current) {
                    continue;
                }
                let following = &flow.nodes[current];
                if following.defines.contains(&old_name) {
                    continue;
                }
                region.insert(current);
                if following.uses.contains(&old_name) {
                    let condition = &clean[following.start..following.end];
                    if fullmatch(&[&condition_re], 0, condition).is_none() {
                        valid = false;
                        break;
                    }
                    use_nodes.insert(current);
                    uses.extend(refs(&flow.part, old).into_iter().filter(|h| following.start <= h.0 && h.0 < following.end));
                }
                pending.extend(following.successors.iter().copied());
            }
            if !pending.is_empty() || !valid || uses.is_empty() {
                continue;
            }
            let mut active: BTreeSet<usize> = BTreeSet::new();
            let mut pending: Vec<usize> = use_nodes.iter().copied().collect();
            while let Some(current) = pending.pop() {
                if active.contains(&current) {
                    continue;
                }
                active.insert(current);
                pending.extend(predecessors[current].iter().copied().filter(|p| region.contains(p) && !active.contains(p)));
            }
            if active.iter().any(|&i| predecessors[i].iter().any(|p| !active.contains(p) && *p != index)) {
                continue;
            }
            let mut touched = active.clone();
            touched.insert(index);
            for target in &flow.locals {
                let tname = target.name(&flow.part);
                if tname == old_name.as_slice() || !WORD.iter().any(|w| cs(w) == target.type_(&flow.part)) {
                    continue;
                }
                if target.end > node.start
                    || touched.iter().any(|&i| {
                        let n = &flow.nodes[i];
                        n.live.contains(tname) || n.defines.contains(tname) || n.uses.contains(tname)
                    })
                {
                    continue;
                }
                let mut edits: Vec<Edit> = vec![(node.start + assignment[2].unwrap(), node.start + assignment[3].unwrap(), tname.to_vec())];
                edits.extend(uses.iter().map(|h| (h.0, h.1, tname.to_vec())));
                out.push((FAMILIES[0], edit(source, &edits)));
                if out.len() == 6 {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let arch = |s: &str| if s == "none" { vec!['\u{0}'] } else { text(s) };
    match name {
        "zero_test_repairs.variants" => {
            let h = text(a.get(3).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &arch(a[2]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        "zero_test_repairs.pointer_zero_identity" => {
            let h = text(a.get(3).copied().unwrap_or("-"));
            Some(encode(&pointer_zero_identity(&text(a[0]), &text(a[1]), &arch(a[2]), &h)))
        }
        _ => None,
    }
}
