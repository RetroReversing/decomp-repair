//! conditional_field_subtract.py: reuse a proven saved field local in a later conditional double and subtract.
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

pub const FAMILY: &str = "conditional_saved_field_subtract";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

type T3<'a> = (usize, &'a Text, &'a Text);

/// `_evidence(rows)`: `None` where Python raises (an `int` it rejects).
fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, Text, Text)>> {
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))");
    let guard_p = format!(r"lbu (\$\w+), %lo\(({IDENT})\)\(\1\)");
    let global_p = format!(r"lwc1 (\$f\d+), %lo\(({IDENT})\)\(\$at\)");
    let saved_p = SAVED;
    let targets: Vec<T3> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1], &r[2])).collect();
    // _confirmed_global_loads (trig_axis_reuse's own pattern for the saved registers)
    let sload_p = format!(r"lwc1 ({saved_p}), ({NUMBER})(\(\$\w+\))");
    let mut prior: Vec<(usize, Text, i128, Text)> = vec![];
    for j in 0..targets.len() {
        let (index, op, right) = targets[j];
        let Some(load) = full(&sload_p, op) else { continue };
        if op != right {
            continue;
        }
        let (register, offset) = (group(op, &load, 1).to_vec(), group(op, &load, 2));
        let window = &targets[(j + 1).min(targets.len())..(j + 11).min(targets.len())];
        for n in 0..window.len().min(5) {
            let Some(rel) = full(&global_p, window[n].1) else { continue };
            let r1 = st(group(window[n].1, &rel, 1));
            let subtract = cs(&format!("sub.s {r1}, {r1}, {}", st(&register)));
            if window[n + 1..].iter().any(|(_, l, r)| **l == subtract && **r == subtract) {
                prior.push((index, register.clone(), integer(offset)?, group(window[n].1, &rel, 2).to_vec()));
            }
        }
    }
    let mut witnessed = BTreeSet::new();
    let n = targets.len();
    if n < 6 {
        return Some(witnessed);
    }
    for j in 1..n - 5 {
        let (position, op, right) = targets[j];
        let (Some(lm), Some(om)) = (full(&load_p, op), full(&load_p, right)) else { continue };
        let Some(gm) = full(&guard_p, targets[j - 1].1) else { continue };
        let lreg = group(op, &lm, 1);
        let oreg = group(right, &om, 1);
        if full(saved_p, lreg).is_none() || lreg == oreg || group(op, &lm, 2) != group(right, &om, 2) || group(op, &lm, 3) != group(right, &om, 3) {
            continue;
        }
        let left: Vec<&Text> = targets[j + 1..j + 6].iter().map(|e| e.1).collect();
        let greg = st(group(targets[j - 1].1, &gm, 1));
        let l = st(lreg);
        if !st(left[0]).starts_with(&format!("bnel {greg}, ")) || *left[1] != cs(&format!("add.s {l}, {l}, {l}")) {
            continue;
        }
        let Some(rel) = full(&global_p, left[3]) else { continue };
        let r1 = st(group(left[3], &rel, 1));
        if *left[4] != cs(&format!("sub.s {r1}, {r1}, {l}")) {
            continue;
        }
        let o = st(oreg);
        let cand: BTreeSet<Text> = targets[j + 1..j + 6].iter().map(|e| e.2.clone()).collect();
        if !(cand.contains(&cs(&format!("add.s {o}, {o}, {o}"))) && cand.contains(&cs(&format!("sub.s {r1}, {r1}, {o}")))) {
            continue;
        }
        let offset = integer(group(op, &lm, 2))?;
        let symbol = group(left[3], &rel, 2).to_vec();
        if prior.iter().any(|(start, register, old, sym)| *start < position && register == lreg && *old == offset && *sym == symbol) {
            witnessed.insert((offset, group(targets[j - 1].1, &gm, 2).to_vec(), symbol));
        }
    }
    Some(witnessed)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = evidence(rows)?;
    let vis = if !witness.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let ordinary = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(&ordinary, &n).is_some_and(|o| m[0].unwrap() == o.1) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(slot) => slot.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let decls: Vec<Decl> = declarations.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clash = |a: usize, b: usize| {
        let w = slice(c, a, b);
        re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0)))
    };
    let prefix = slice(c, 0, part.opening);
    let fld = r"\*[^;={}\n]+?";
    let prior_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*({IDENT})\s*-=\s*\1\s*;"));
    let mut prior: Vec<(Caps, (Text, i128))> = vec![];
    for m in finditer(&prior_re, c, part.opening + 1, part.end) {
        if let Some(f) = field(group(c, &m, 2), prefix)? {
            prior.push((m, f));
        }
    }
    let src = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*if\s*\(\s*({IDENT})\s*!=\s*0\s*\)\s*\{{\s*\1\s*\*=\s*2\.0[fF]\s*;\s*\}}\s*(?:{IDENT}\s*=\s*0\s*;\s*)?({IDENT})\s*-=\s*(\1)\s*;"
    ));
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&src, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let old = group(c, &m, 1);
        let f = field(group(c, &m, 2), prefix)?;
        let finish = flow.at(span(&m, 4).0);
        let begin = rstrip(slice(c, part.opening + 1, ms));
        let Some(f) = f else { continue };
        let Some(finish) = finish else { continue };
        if !witness.contains(&(f.1, group(c, &m, 3).to_vec(), group(c, &m, 4).to_vec())) || !flow.names.contains(old) || f.0 == old || clash(ms, me) {
            continue;
        }
        if let Some(l) = begin.last() {
            if !";{}:".contains(*l) {
                continue;
            }
        }
        if finish.successors.iter().any(|i| flow.nodes[*i].live.contains(old)) {
            continue;
        }
        let whole = slice(c, ms, me);
        let uses = re(&format!(r"\b{}\b", st(old))).find_all(whole);
        if uses.len() != 3 {
            continue;
        }
        for (first, earlier) in &prior {
            let carry = group(c, first, 1);
            if first[1].unwrap() >= ms || group(c, first, 3) != group(c, &m, 4) || *earlier != f || !flow.names.contains(carry) || re(&format!(r"\b{}\b", st(carry))).search(whole, 0).is_some() || clash(first[0].unwrap(), first[1].unwrap()) {
                continue;
            }
            let d = declarations.iter().find(|(k, _)| k == carry).map(|(_, d)| d)?;
            if !in_scope(&part, d.start, ms) || !flow.dead(carry, span(&m, 1).0) {
                continue;
            }
            let bits: Vec<Edit> = uses.iter().map(|u| (ms + u[0].unwrap(), ms + u[1].unwrap(), carry.to_vec())).collect();
            let changed = edit(source, &bits);
            if proposals.iter().all(|(_, o)| *o != changed) {
                proposals.push((FAMILY.to_string(), changed));
            }
            if proposals.len() == 4 {
                return Some(proposals);
            }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "conditional_field_subtract.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') {
                return Some("ni".into());
            }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') {
                    return Some("ni".into());
                }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) {
                    return Some("ni".into());
                }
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
