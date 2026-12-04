//! field_copy_before_clear.py: read a field before the second clear of a measured call setup.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings is handed back (`None`, `ni`), as is any literal Python's `int` rejects.
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::wide_update_before_flags::record_field;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "field_copy_before_clear";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const FIELD: &str = r"\*[^;={}\n]+?";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn st(t: &[char]) -> String { t.iter().collect() }

type Shape = (i128, i128, i128, i128, Text, i128);

/// `_witnesses(rows)`; `None` where Python raises.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<Shape>> {
    let zero_p = format!(r"sw \$zero, ({NUMBER})\((\$\w+)\)");
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let store_p = format!(r"swc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let call_p = format!(r"jal ({IDENT})");
    let arg_p = format!(r"addiu \$a1, \$zero, ({NUMBER})");
    let targets: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut shapes = BTreeSet::new();
    if targets.len() < 7 { return Some(shapes); }
    for i in 0..targets.len() - 6 {
        let (index, op) = targets[i];
        let g: Vec<&Text> = targets[i..i + 7].iter().map(|t| t.1).collect();
        let (Some(first), Some(load), Some(second), Some(call), Some(write)) =
            (full(&zero_p, op), full(&load_p, g[1]), full(&zero_p, g[4]), full(&call_p, g[5]), full(&store_p, g[6])) else { continue };
        let (f2, s2, w3, l3) = (group(op, &first, 2), group(g[4], &second, 2), group(g[6], &write, 3), group(g[1], &load, 3));
        if !(f2 == s2 && s2 == w3) || group(g[1], &load, 1) != group(g[6], &write, 1) || l3 == f2 { continue; }
        let (fo, so, co) = (integer(group(op, &first, 1))?, integer(group(g[4], &second, 1))?, integer(group(g[6], &write, 2))?);
        if fo == so || so == co || fo == co || fo % 4 != 0 || so % 4 != 0 || co % 4 != 0 { continue; }
        let Some(argument) = full(&arg_p, g[3]) else { continue };
        if *g[2] != cs(&format!("move $a0, {}", st(f2))) { continue; }
        let end = targets[i + 6].0;
        let candidate: Vec<&Text> = rows[index..=end].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let expect = [g[0], g[4], g[1], g[2], g[3], g[5], g[6]];
        if candidate.len() == 7 && candidate.iter().zip(expect.iter()).all(|(a, b)| a == b) {
            shapes.insert((fo, integer(group(g[1], &load, 2))?, so, co, group(g[5], &call, 1).to_vec(), integer(group(g[3], &argument, 1))?));
        }
    }
    Some(shapes)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let shapes = witnesses(rows)?;
    let vis = if shapes.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let prefix = slice(&part.clean, 0, part.opening);
    let snapshot = fresh(source, header, "repair_field_snapshot");
    // groups: 1 first 2 record 3 pad 4 second 5 out 6 type 7 read 8 field 9 call 10 first_arg 11 argument
    let src = re_m(&format!(
        r"^[ \t]*({FIELD})\s*=\s*0\.0[fF]\s*;\s*(?:({IDENT})\s*\.\s*{IDENT}\s*=\s*0[uU]?\s*;\s*)?^([ \t]*)({FIELD})\s*=\s*(?:0\.0[fF]|\2\s*\.\s*{IDENT})\s*;\s*({FIELD})\s*=\s*\((f32|float)\)\s*(\(\s*({FIELD})\s*\))\s*;\s*({IDENT})\(\s*({IDENT})\s*,\s*({NUMBER})\s*\)\s*;"
    ));
    let mut proposals = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let mut fields = vec![];
        for k in [1, 8, 4, 5] {
            fields.push(record_field(group(c, &m, k), prefix, "float")?);
        }
        let [Some(first), Some(load), Some(second), Some(copy)] = [fields[0].clone(), fields[1].clone(), fields[2].clone(), fields[3].clone()] else { continue };
        let first_arg = group(c, &m, 10);
        if !(first.0 == second.0 && second.0 == copy.0 && copy.0 == first_arg) || load.0 == first.0 { continue; }
        let key = (first.1, load.1, second.1, copy.1, group(c, &m, 9).to_vec(), integer(group(c, &m, 11))?);
        if !shapes.contains(&key) { continue; }
        let whole = slice(c, ms, me);
        if re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0))) || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let prior = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = prior.last() { if !";{}:".contains(*l) { continue; } }
        let pad = st(group(c, &m, 3));
        let capture = format!("{pad}{{ {} {snapshot} = {};\n", st(group(c, &m, 6)), st(group(c, &m, 7)));
        let (ps, _) = span(&m, 3);
        let (rs, re_) = span(&m, 7);
        let (cs_, _) = span(&m, 9);
        proposals.push((FAMILY.to_string(), edit(source, &[
            (ps, ps, cs(&capture)),
            (rs, re_, cs(&snapshot)),
            (cs_, cs_, cs(&format!("}}\n{pad}"))),
        ])));
        if proposals.len() == 4 { break; }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "field_copy_before_clear.variants" => {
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
