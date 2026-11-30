//! saved_range_probe.py: reuse a completed saved float lifetime for a later two-bound probe.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings is handed back (`None`, `ni`), as is any literal Python's `int` rejects.
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "saved_float_range_probe";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

type Pair = (Text, i128, Text);

/// `_evidence(rows)`; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<Pair>> {
    let load_p = format!(r"lwc1 ({SAVED}), ({NUMBER})(\(\$\w+\))");
    let call_p = format!(r"jal ({IDENT})");
    let move_p = format!(r"mov\.s ({SAVED}), \$f0");
    let cand_p = r"mov\.s (\$f(?:[02468]|1[02468])), \$f0";
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1], &r[2])).collect();
    let mut restores: Vec<(usize, Text, i128, Text)> = vec![];
    let mut probes: Vec<(usize, Text, Text)> = vec![];
    for j in 0..targets.len() {
        let (index, line, right) = targets[j];
        if let Some(load) = full(&load_p, line) {
            if line == right {
                let store = cs(&format!("swc1 {}, {}{}", st(group(line, &load, 1)), st(group(line, &load, 2)), st(group(line, &load, 3))));
                let mut calls: Vec<Text> = vec![];
                for &(_, left, current) in &targets[(j + 1).min(targets.len())..(j + 8).min(targets.len())] {
                    if let Some(call) = full(&call_p, left) { calls.push(group(left, &call, 1).to_vec()); }
                    if *left == store && *current == store && calls.len() == 1 {
                        restores.push((index, calls[0].clone(), integer(group(line, &load, 2))?, group(line, &load, 1).to_vec()));
                        break;
                    }
                }
            }
        }
        let (Some(mv), Some(other)) = (full(&move_p, line), full(cand_p, right)) else { continue };
        if j + 1 == targets.len() { continue; }
        let (_, left_cmp, right_cmp) = targets[j + 1];
        let (m1, o1) = (group(line, &mv, 1), group(right, &other, 1));
        if !left_cmp.starts_with(&cs(&format!("c.le.s {}, ", st(m1)))) { continue; }
        let replaced = replace_first(left_cmp, m1, o1);
        if *right_cmp != replaced { continue; }
        let before = &targets[j.saturating_sub(8)..j];
        let call = before.iter().rev().find_map(|(_, op, _)| full(&call_p, op).map(|m| group(op, &m, 1).to_vec()));
        let Some(call) = call else { continue };
        let a = cs(&format!("c.le.s $f0, {}", st(m1)));
        let b = cs(&format!("c.le.s $f0, {}", st(o1)));
        if targets[(j + 2).min(targets.len())..(j + 16).min(targets.len())].iter().any(|(_, l, r)| **l == a && **r == b) {
            probes.push((index, call, m1.to_vec()));
        }
    }
    let mut out = BTreeSet::new();
    for (start, before_call, offset, saved) in &restores {
        for (end, after_call, register) in &probes {
            if start < end && saved == register { out.insert((before_call.clone(), *offset, after_call.clone())); }
        }
    }
    Some(out)
}

/// `text.replace(old, new, 1)`.
fn replace_first(text: &[char], old: &[char], new: &[char]) -> Text {
    if old.is_empty() { let mut o = new.to_vec(); o.extend_from_slice(text); return o; }
    match text.windows(old.len()).position(|w| w == old) {
        Some(p) => { let mut o = text[..p].to_vec(); o.extend_from_slice(new); o.extend_from_slice(&text[p + old.len()..]); o }
        None => text.to_vec(),
    }
}

fn ordinary(part: &View, context: &[char], name: &[char], decls: &[(Text, (Text, usize))], extent: (usize, usize), count: usize) -> bool {
    let Some(d) = local(decls, name) else { return false };
    let n = st(name);
    if !in_scope(part, d.1, extent.0) || escaped(part.body(), name)
        || re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{n}\b")).search(context, 0).is_some() { return false; }
    let refs: Vec<usize> = re(&format!(r"\b{n}\b")).find_all(part.body()).iter().map(|m| part.opening + 1 + m[0].unwrap()).collect();
    refs.len() == count + 1 && refs[0] >= d.1 && refs[0] < extent.0 && refs[1..].iter().all(|p| extent.0 <= *p && *p < extent.1)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let pairs = evidence(rows)?;
    let vis = if pairs.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let decls = typed_locals(&part, r"(?:f32|float)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let clash = |a: usize, b: usize| { let w = slice(c, a, b); re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0))) };
    let restore_re = re_m(&format!(
        r"^\s*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*(?:{IDENT}\s*=\s*(?:-?\d+\.\d+[fF]|\d+)\s*;\s*){{0,2}}({IDENT})\([^;{{}}\n]*\)\s*;\s*(\*[^;={{}}\n]+?)\s*=\s*\1\s*;"
    ));
    let mut restores: Vec<(Vec<Option<usize>>, i128)> = vec![];
    for m in finditer(&restore_re, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if clash(ms, me) || !ordinary(&part, &context, group(c, &m, 1), &decls, (ms, me), 2) { continue; }
        let f = field(group(c, &m, 2), prefix)?;
        if let Some(f) = f {
            if Some(f.clone()) == field(group(c, &m, 4), prefix)? { restores.push((m.clone(), f.1)); }
        }
    }
    let probe_re = re_m(&format!(
        r"^\s*({IDENT})\s*=\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\1\s*<=\s*(\d+\.\d+[fF])\)\)\s*\{{\s*\3\s*=\s*0\s*;\s*\}}\s*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\1\s*>=\s*\(-\4\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}"
    ));
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&probe_re, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let loc = group(c, &m, 1);
        let prefix2 = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = prefix2.last() { if !";{}:".contains(*l) { continue; } }
        if clash(ms, me) || !ordinary(&part, &context, loc, &decls, (ms, me), 3) { continue; }
        for (before, offset) in &restores {
            let reuse = group(c, before, 1);
            let d = local(&decls, reuse)?;
            if before[1].unwrap() >= ms || !pairs.contains(&(group(c, before, 3).to_vec(), *offset, group(c, &m, 2).to_vec())) || !in_scope(&part, d.1, ms) { continue; }
            let whole = slice(c, ms, me);
            let edits: Vec<Edit> = re(&format!(r"\b{}\b", st(loc))).find_all(whole).iter().map(|u| (ms + u[0].unwrap(), ms + u[1].unwrap(), reuse.to_vec())).collect();
            result.push((FAMILY.to_string(), edit(source, &edits)));
            if result.len() == 4 { return Some(result); }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "saved_range_probe.variants" => {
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
