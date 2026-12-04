//! pointer_result_repairs.py: share compatible constructor-result locals only across CFG-disjoint initialized lifetimes (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, refs, view};
use super::local_flow::{analyze_checked, disjoint};
use super::narrow_store_repairs::{self as narrow, IDENT};
use super::pattern_repairs::{group, re_m, re, slice, Edit};
use super::pointer_pair_repairs::{context, initialized};
use super::wave21a_util::*;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 1] = ["pointer_result_reuse"];

type Out = Vec<(&'static str, Text)>;

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some((part, ds, macros)) = context(source, name, header, true) else { return Ok(vec![]) };
    let _ = view;
    let mut macro_set: BTreeSet<Text> = macros.iter().map(|m| m.0.clone()).collect();
    let all = {
        let mut t = header.to_vec();
        t.push('\n');
        t.extend_from_slice(source);
        t
    };
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&all) {
        macro_set.insert(group(&all, &m, 1).to_vec());
    }
    let Some(flow) = analyze_checked(source, name, Some(&ds), false)? else { return Ok(vec![]) };
    let mut eligible = vec![];
    for d in &ds {
        let var = d.name(&part);
        if macro_set.contains(var) {
            continue;
        }
        if narrow::opaque_use(&part, var, header) || !initialized(&flow, var) {
            continue;
        }
        let definitions: Vec<_> = flow.nodes.iter().filter(|n| n.defines.contains(var) && !(n.start <= d.start && d.start < n.end)).collect();
        if definitions.is_empty() || refs(&part, d).is_empty() {
            continue;
        }
        let call = cs(&format!(r"\s*{}\s*=\s*{IDENT}\s*\([^;{{}}]*\)\s*;", esc(var)));
        if definitions.iter().any(|n| fullmatch(&[&call], 0, slice(&part.clean, n.start, n.end)).is_none()) {
            continue;
        }
        eligible.push(d.clone());
    }
    let squash = |t: &[char]| -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() };
    let mut result: Out = vec![];
    for (i, left) in eligible.iter().enumerate() {
        for right in &eligible[i + 1..] {
            if squash(left.type_(&part)) != squash(right.type_(&part)) || !disjoint(&flow, left, right) {
                continue;
            }
            let (a, b) = (block_path(&part, left.start), block_path(&part, right.start));
            let (keep, remove) = if narrow::starts_with_path(&b, &a) {
                (left, right)
            } else if narrow::starts_with_path(&a, &b) {
                (right, left)
            } else {
                continue;
            };
            if keep.start > remove.start {
                continue;
            }
            let scope = block_path(&part, keep.start);
            let uses = refs(&part, remove);
            if uses.iter().any(|h| !narrow::starts_with_path(&block_path(&part, h.0), &scope) || block_path(&part, h.0).len() < scope.len()) {
                continue;
            }
            let mut edits: Vec<Edit> = vec![(remove.start, remove.end, vec![])];
            for h in &uses {
                edits.push((h.0, h.1, keep.name(&part).to_vec()));
            }
            result.push((FAMILIES[0], edit(source, &edits)));
            if result.len() >= 3 {
                return Ok(result);
            }
        }
    }
    let _ = re;
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    Some(match name {
        "pointer_result_repairs.variants" => match variants(&text(a[0]), &text(a[1]), &header(2)) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        },
        _ => "ni".to_string(),
    })
}
