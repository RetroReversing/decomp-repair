//! float_delta_load_order.py: capture a measured float difference's first field before its second field.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, target, candidate]` triples. Complete; a row that is not
//! three strings, or a literal Python's `int` rejects, is handed back (`None`, `ni`).
use super::csource::sub;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "float_delta_load_order";
const FRESH: &str = "repair_delta_input";
const REG: &str = r"\$\w+";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_targets(rows)`; `None` where Python raises.
fn targets(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, i128)>> {
    let load = format!(r"lwc1 ({REG}), ({NUMBER})\(({REG})\)");
    let sub_p = format!(r"sub\.s ({REG}), ({REG}), ({REG})");
    let mut order = BTreeSet::new();
    for k in 0..rows.len().saturating_sub(2) {
        let (a, b, c) = (&rows[k], &rows[k + 1], &rows[k + 2]);
        if a[0] == cs(" ") && b[0] == cs(" ") { continue; }
        let m = [full(&load, &a[1]), full(&load, &b[1]), full(&load, &a[2]), full(&load, &b[2])];
        let subtract = full(&sub_p, &c[1]);
        let (Some(high), Some(low), Some(prior_low), Some(prior_high)) = (&m[0], &m[1], &m[2], &m[3]) else { continue };
        let Some(subtract) = subtract else { continue };
        if c[1] != c[2] { continue; }
        let g = |t: &Text, m: &Vec<Option<usize>>, n: usize| group(t, m, n).to_vec();
        let hg: Vec<Text> = (1..=3).map(|n| g(&a[1], high, n)).collect();
        let phg: Vec<Text> = (1..=3).map(|n| g(&b[2], prior_high, n)).collect();
        let lg: Vec<Text> = (1..=3).map(|n| g(&b[1], low, n)).collect();
        let plg: Vec<Text> = (1..=3).map(|n| g(&a[2], prior_low, n)).collect();
        if hg != phg || lg != plg || lg[2] != hg[2] { continue; }
        if group(&c[1], &subtract, 2) == &hg[0][..] && group(&c[1], &subtract, 3) == &lg[0][..] && hg[0] != lg[0] && hg[1] != lg[1] {
            order.insert((integer(&hg[1])?, integer(&lg[1])?));
        }
    }
    Some(order)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let targets = targets(rows)?;
    let vis = if targets.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(&format!(r"\b{FRESH}\b|typedef[^;\n]*\bvolatile\b[^;\n]*\bf32\b")).search(&context, 0).is_some() { return Some(vec![]); }
    let locals = typed_locals(&part, r"(?:f32|float)");
    let src = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(\*\([^;\n]+\));[ \t]*\n\1({IDENT})\s*=\s*\(\(\s*(\*\([^;\n]+?\))\s*\)\s*-\s*\2\s*\)\s*\*\s*[-+]?\d+\.\d+[fF]\s*;"
    ));
    let field = format!(r"\*\(\(f32\*\)\(\(\(char\*\)({IDENT})\)\+({NUMBER})\)\)");
    let ws = re(r"\s+");
    let mut edits: Vec<Vec<Edit>> = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let (pad, low, low_read, delta, high_read) = (group(&part.clean, &m, 1), group(&part.clean, &m, 2), group(&part.clean, &m, 3), group(&part.clean, &m, 4), group(&part.clean, &m, 5));
        let start = m[0].unwrap();
        let ok = [low, delta].iter().all(|k| local(&locals, k).is_some_and(|l| in_scope(&part, l.1, start)));
        if low == delta || !ok { continue; }
        let hf = full(&field, &sub(&ws, high_read, &[]));
        let lf = full(&field, &sub(&ws, low_read, &[]));
        let (Some(_), Some(_)) = (&hf, &lf) else { continue };
        let (hs, ls) = (sub(&ws, high_read, &[]), sub(&ws, low_read, &[]));
        let (hf, lf) = (hf.unwrap(), lf.unwrap());
        if group(&hs, &hf, 1) != group(&ls, &lf, 1) { continue; }
        let key = (integer(group(&hs, &hf, 2))?, integer(group(&ls, &lf, 2))?);
        if !targets.contains(&key) { continue; }
        let before = rstrip(slice(&part.clean, part.opening + 1, start));
        if !before.is_empty() && !";{}:".contains(*before.last().unwrap()) { continue; }
        if re(r"/[*/]|#").search(slice(source, start, m[1].unwrap()), 0).is_some() { continue; }
        let hi: String = group(&hs, &hf, 1).iter().collect();
        let names = format!("{hi}|{}|{}|f32", low.iter().collect::<String>(), delta.iter().collect::<String>());
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{names})\b|\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{hi}\b")).search(&context, 0).is_some() { continue; }
        let hr = span(&m, 5);
        let mut text = pad.to_vec();
        text.extend(cs(FRESH));
        text.extend(cs(" = "));
        text.extend_from_slice(&source[hr.0..hr.1]);
        text.extend(cs(";\n"));
        edits.push(vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\n    f32 {FRESH};"))),
            (start, start, text),
            (hr.0, hr.1, cs(FRESH)),
        ]);
    }
    Some(if edits.len() == 1 { vec![(FAMILY.to_string(), edit(source, &edits[0]))] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "float_delta_load_order.variants" => {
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
