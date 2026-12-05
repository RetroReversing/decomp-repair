//! narrow_expression_repairs.py: inline repeated pure narrow scalar expressions, retaining assignment conversion at
//! every use (`variants`). Complete for every argument.
use super::branch_call_support::{pure, FORBIDDEN};
use super::call_lifetime_repairs::block_path;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, split_args, view, IDENT};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

const LIMIT: usize = 4;
const FAMILY: &str = "narrow_expression_inline";

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(FORBIDDEN).search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let context = joined(header, source);
    let declarations = locals_for(&part);
    let mut types: BTreeMap<Text, Option<(u32, bool)>> = BTreeMap::new();
    for d in &declarations {
        types.insert(d.name(&part).to_vec(), scalar(d.type_(&part), &context, arch, &[]));
    }
    let signature = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", esc(name))).search(slice(clean, 0, part.opening), 0);
    if let Some(sig) = signature {
        let params = clean[sig[2].unwrap()..sig[3].unwrap()].to_vec();
        for (a, b) in split_args(&params) {
            let seg = &params[a..b];
            let Some(p) = fullmatch(&[&cs(&format!(r"\s*(.+?)\s+({IDENT})\s*"))], 0, seg) else { continue };
            let ty = &seg[p[2].unwrap()..p[3].unwrap()];
            let pname = &seg[p[4].unwrap()..p[5].unwrap()];
            let shadow = re(&format!(r"\b{IDENT}\s+\**\s*{}\s*(?=[;=,\[])", esc(pname))).search(part.body(), 0);
            types.insert(pname.to_vec(), if shadow.is_some() { None } else { scalar(ty, &context, arch, &[]) });
        }
    }
    let ident = re(IDENT);
    let ident_word = re(&format!(r"\b{IDENT}\b"));
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&context)
        .iter()
        .map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let keyword = re(r"\b(?:if|else|for|while|do|switch|goto|return)\b");
    let deref = re(r"(?:^|[(+\-*/%|^~<>])\s*[*&]|\([^)]*\*\s*\)");
    let casts = ["unsigned", "signed", "int", "short", "char"];
    let mut result: Vec<(&'static str, Text)> = vec![];
    for d in &declarations {
        let dname = d.name(&part);
        let Some(&Some(bits)) = types.get(dname) else { continue };
        if bits.0 != 8 && bits.0 != 16 {
            continue;
        }
        let hits = refs(&part, d);
        if !(3 <= hits.len() && hits.len() <= 7) {
            continue;
        }
        if hits.iter().any(|h| block_path(&part, h.0) != vec![part.opening]) {
            continue;
        }
        let assigned = hits[0];
        let after = &clean[assigned.1..];
        let Some(assignment) = re(r"\s*=(?!=)\s*([^;]+);").match_at(after, 0) else { continue };
        if !boundary(clean, assigned.0) {
            continue;
        }
        let rhs = strip(&after[assignment[2].unwrap()..assignment[3].unwrap()]).to_vec();
        let stop = assigned.1 + assignment[1].unwrap();
        if !pure(&rhs) || deref.search(&rhs, 0).is_some() {
            continue;
        }
        let words: BTreeSet<Text> = ident_word.find_all(&rhs).iter().map(|m| rhs[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let operands: BTreeSet<Text> = words.iter().filter(|w| types.contains_key(*w)).cloned().collect();
        let other: BTreeSet<Text> = words.difference(&operands).cloned().collect();
        if words.contains(dname)
            || !macros.is_disjoint(&words)
            || operands.is_empty()
            || operands.iter().any(|w| types[w].is_none())
            || other.iter().any(|w| scalar(w, &context, arch, &[]).is_none() && !casts.iter().any(|c| cs(c) == *w))
        {
            continue;
        }
        let span = slice(clean, stop, hits.last().unwrap().1);
        if keyword.search(span, 0).is_some() {
            continue;
        }
        let span_idents: BTreeSet<Text> = ident.find_all(span).iter().map(|m| span[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if !macros.is_disjoint(&span_idents) {
            continue;
        }
        let mut names = operands.clone();
        names.insert(dname.to_vec());
        if names.iter().any(|v| re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{}\b", esc(v))).search(part.body(), 0).is_some()) {
            continue;
        }
        if names.iter().any(|v| {
            let e = esc(v);
            re(&format!(r"(?<![\w.>]){e}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b{e}\b")).search(span, 0).is_some()
        }) {
            continue;
        }
        let mut replacement: Text = cs("((");
        replacement.extend_from_slice(d.type_(&part));
        replacement.extend(cs(")("));
        replacement.extend_from_slice(&rhs);
        replacement.extend(cs("))"));
        let mut changes: Vec<Edit> = vec![(assigned.0, stop, vec![])];
        changes.extend(hits[1..].iter().map(|h| (h.0, h.1, replacement.clone())));
        result.push((FAMILY, edit(source, &changes)));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "narrow_expression_repairs.variants" => {
            let arch = arch_of(a[3]);
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
