//! shared_projection_lifetime.py: share the selected float and final projection result when their lifetimes permit it.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, a code constant beyond 2^100 and a function nested too deeply for the flow
//! analysis are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, refs, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, span};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "shared_projection_lifetime";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

/// `_predecessor(rows, index, wanted, previous)`; `None` where Python raises.
fn predecessor(code: &[(&Text, &Text)], index: usize, wanted: &[char], previous: &[char]) -> Option<bool> {
    let branch_p = r"bnez \$\w+, (0x[0-9a-f]+)(?: \[bytes [0-9a-f]+\])?";
    let move_p = format!(r"mov\.s ({SAVED}), (\$f\d+)");
    for j in index + 1..code.len().saturating_sub(1) {
        let (Some(branch), Some(mv), Some(other)) = (full(branch_p, code[j].0), full(&move_p, code[j + 1].0), full(&move_p, code[j + 1].1)) else { continue };
        if integer(group(code[j].0, &branch, 1))? != 4 * index as i128 { continue; }
        if group(code[j + 1].0, &mv, 1) != wanted || group(code[j + 1].1, &other, 1) != previous { continue; }
        let want = cs(&format!("mtc1 $zero, {}", st(group(code[j + 1].0, &mv, 2))));
        if code[j.saturating_sub(64)..j].iter().any(|(l, _)| **l == want) { return Some(true); }
    }
    Some(false)
}

type Witness = (i128, i128, Text, Text);

/// `_witnesses(rows)`; `None` where Python raises.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<Witness>> {
    let code: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (&r[1], &r[2])).collect();
    let lui_p = format!(r"lui \$at, ({NUMBER})");
    let ori_p = format!(r"ori \$at, \$at, ({NUMBER})");
    let store_p = format!(r"swc1 ({SAVED}), ({NUMBER})(\(\$\w+\))");
    let call_p = format!(r"jal ({IDENT})");
    let mut evidence = BTreeSet::new();
    if code.len() < 13 { return Some(evidence); }
    for j in 4..code.len() - 8 {
        let (left, right) = code[j];
        let (Some(store), Some(cand)) = (full(&store_p, left), full(&store_p, right)) else { continue };
        if group(left, &store, 1) == group(right, &cand, 1) || group(left, &store, 2) != group(right, &cand, 2) || group(left, &store, 3) != group(right, &cand, 3) { continue; }
        let (preferred, prior) = (group(left, &store, 1), group(right, &cand, 1));
        let (hi, lo, mv, nop) = (code[j - 4].0, code[j - 3].0, code[j - 2].0, code[j - 1].0);
        let (Some(upper), Some(lower)) = (full(&lui_p, hi), full(&ori_p, lo)) else { continue };
        if *mv != cs(&format!("mtc1 $at, {}", st(preferred))) || *nop != cs("nop") { continue; }
        let Some(first) = full(&call_p, code[j + 1].0) else { continue };
        let Some(next_call) = (j + 2..j + 8).find(|&k| full(&call_p, code[k].0).is_some()) else { continue };
        if next_call + 1 >= code.len() { continue; }
        let second = full(&call_p, code[next_call].0)?;
        let (f1, s1) = (group(code[j + 1].0, &first, 1), group(code[next_call].0, &second, 1));
        if f1 == s1 { continue; }
        let (p, q) = (st(preferred), st(prior));
        let pair = (cs(&format!("mul.s $f0, {p}, $f0")), cs(&format!("mul.s $f0, {q}, $f0")));
        if code[j + 2..next_call].iter().any(|(l, r)| **l == pair.0 && **r == pair.1) {} else { continue; }
        let last = (cs(&format!("mul.s {p}, {p}, $f0")), cs(&format!("mul.s {p}, {q}, $f0")));
        let window = &code[next_call + 1..(next_call + 10).min(code.len())];
        if window.iter().any(|(l, r)| **l == last.0 && **r == last.1) && predecessor(&code, j, preferred, prior)? {
            let (u, l) = (integer(group(hi, &upper, 1))?, integer(group(lo, &lower, 1))?);
            if !(0..1i128 << 100).contains(&u) { return None; }
            evidence.insert((integer(group(left, &store, 2))?, (u << 16) | l, f1.to_vec(), s1.to_vec()));
        }
    }
    Some(evidence)
}

fn separate_except_final_projection(flow: &Flow, seed: &[char], result: &[char], sink: usize) -> bool {
    for (i, node) in flow.nodes.iter().enumerate() {
        let both = [seed, result].iter().all(|n| node.live.iter().any(|x| x == n) || node.defines.iter().any(|x| x == n));
        if !both { continue; }
        if i != sink || !node.defines.contains(result) || node.live.contains(result) { return false; }
        if node.successors.iter().any(|s| flow.nodes[*s].live.contains(seed)) { return false; }
    }
    true
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let evidence = witnesses(rows)?;
    let vis = if evidence.is_empty() { None } else { visible(source, name, header) };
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
    let find = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let src = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\d+\.\d+[fF])\s*;\s*({IDENT})\s*:\s*(\*[^;={{}}\n]+?)\s*=\s*\1\s*;\s*{IDENT}\s*=\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*({IDENT})\s*=\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*;"
    ));
    let prefix = slice(c, 0, part.opening);
    let mut proposals = vec![];
    for m in finditer(&src, c, part.opening + 1, part.end) {
        let (seed, result) = (group(c, &m, 1), group(c, &m, 6));
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let whole = slice(c, ms, me);
        if seed == result || !flow.names.contains(seed) || !flow.names.contains(result)
            || re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0)))
            || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let Some(f) = field(group(c, &m, 4), prefix)? else { continue };
        if f.0 == seed || f.0 == result { continue; }
        let literal = group(c, &m, 2);
        let digits = st(&literal[..literal.len() - 1]);
        if !digits.is_ascii() { return None; }
        let x: f64 = digits.parse().ok()?;
        if x.is_finite() && (x as f32).is_infinite() { continue; }
        let bits = (x as f32).to_bits() as i128;
        if !evidence.contains(&(f.1, bits, group(c, &m, 5).to_vec(), group(c, &m, 7).to_vec())) { continue; }
        let (Some(seed_decl), Some(result_decl)) = (find(seed), find(result)) else { continue };
        let references = refs(&part, seed_decl);
        if references.len() != 5 || !references.iter().all(|u| in_scope(&part, result_decl.start, u.0)) { continue; }
        let Some(alt) = references.iter().find(|u| u.0 >= me) else { continue };
        if re(r"\s*=\s*0\.0[fF]\s*;").match_at(slice_from(c, alt.1), 0).is_none() { continue; }
        let suffix = slice(c, alt.1, part.end);
        if re(&format!(r"\bgoto\s+{}\s*;", st(group(c, &m, 3)))).search(suffix, 0).is_none() { continue; }
        let at = span(&m, 6).0;
        let Some(sink) = flow.nodes.iter().position(|n| n.start <= at && at < n.end) else { continue };
        if !separate_except_final_projection(&flow, seed, result, sink) { continue; }
        let edits: Vec<_> = references.iter().map(|u| (u.0, u.1, result.to_vec())).collect();
        proposals.push((FAMILY.to_string(), edit(source, &edits)));
        if proposals.len() == 4 { break; }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "shared_projection_lifetime.variants" => {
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
