//! narrowed_only_local.py: a word local whose only read goes into a narrower variable, declared that narrow.
use super::csource::sub;
use super::integer_repair_support::{decl_regex, edit, locals_for, refs, view};
use super::pattern_repairs::{finditer, group, re, slice};
use super::wave5_l_util::*;
use super::cs;

const LIMIT: usize = 6;

fn is_one(t: &[char], names: &[&str]) -> bool {
    let s: String = t.iter().collect();
    names.contains(&s.as_str())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut narrow: Vec<(Text, Text)> = vec![];
    for hit in finditer(&decl_regex(), clean, part.opening + 1, part.end) {
        let (ty, nm) = (group(clean, &hit, 1), group(clean, &hit, 2));
        if is_one(ty, &["s16", "u16", "s8", "u8"]) {
            match narrow.iter_mut().find(|(n, _)| n == nm) {
                Some(d) => d.1 = ty.to_vec(),
                None => narrow.push((nm.to_vec(), ty.to_vec())),
            }
        }
    }
    if narrow.is_empty() {
        return vec![];
    }
    let write = re(r"\s*=(?!=)");
    let target_re = re(r"\s*(\w+)\s*=(?!=)");
    let parens = re(r"\([^()]*\)");
    let bad = re(r"[/%<>=!?&|,\[(]");
    let mut out = vec![];
    for decl in locals_for(&part) {
        if !is_one(decl.type_(&part), &["s32", "u32", "int"]) {
            continue;
        }
        let (mut writes, mut reads) = (vec![], vec![]);
        for hit in refs(&part, &decl) {
            if write.match_at(clean, hit.1).is_some() { writes.push(hit) } else { reads.push(hit) }
        }
        if writes.len() != 1 || reads.len() != 1 {
            continue;
        }
        let r0 = reads[0];
        let begin = [';', '{', '}'].iter().map(|&m| rfind_in(clean, m, part.opening, r0.0)).max().unwrap() + 1;
        let begin = begin as usize;
        let stop = find_from(clean, ';', r0.1);
        let head = slice(clean, begin, r0.0);
        let Some(target) = target_re.match_at(head, 0) else { continue };
        let tname = group(head, &target, 1);
        let Some(narrowed) = narrow.iter().find(|(n, _)| n == tname).map(|(_, t)| t.clone()) else { continue };
        let stop_ix = if stop < 0 { clean.len().saturating_sub(1) } else { stop as usize };
        let mut expression = slice(clean, begin + target[1].unwrap(), r0.0).to_vec();
        expression.push('_');
        expression.extend_from_slice(slice(clean, r0.1, stop_ix));
        loop {
            let n = parens.find_all(&expression).len();
            if n == 0 {
                break;
            }
            expression = sub(&parens, &expression, &cs("#"));
        }
        let mut arrows = vec![];
        let mut k = 0;
        while k < expression.len() {
            if expression[k] == '-' && expression.get(k + 1) == Some(&'>') {
                arrows.push('.');
                k += 2;
            } else {
                arrows.push(expression[k]);
                k += 1;
            }
        }
        if bad.search(&arrows, 0).is_some() {
            continue;
        }
        out.push(("narrowed_only_local".to_string(), edit(source, &[(decl.type_span.0, decl.type_span.1, narrowed)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrowed_only_local.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
