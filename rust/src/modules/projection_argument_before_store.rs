//! projection_argument_before_store.py: capture the next projection input before the measured first-result store.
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

pub const FAMILY: &str = "projection_argument_before_store";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const FIELD: &str = r"\*[^;={}\n]+?";
const SCALE: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn st(t: &[char]) -> String { t.iter().collect() }

type Witness = (Text, Text, Text, i128, i128);

/// `_evidence(rows)`; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<Witness>> {
    let high_p = format!(r"lui \$at, %hi\(({IDENT})\)");
    let call_p = format!(r"jal ({IDENT})");
    let store_p = format!(r"swc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let targets: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut out = BTreeSet::new();
    if targets.len() < 7 { return Some(out); }
    for i in 3..targets.len() - 3 {
        let high = targets[i].1;
        let (Some(address), Some(call), Some(store)) =
            (full(&high_p, high), full(&call_p, targets[i + 2].1), full(&store_p, targets[i + 3].1)) else { continue };
        let (symbol, reg) = (group(high, &address, 1), group(targets[i + 3].1, &store, 1));
        let (sy, rg) = (st(symbol), st(reg));
        let low = cs(&format!("lwc1 $f12, %lo({sy})($at)"));
        if *targets[i + 1].1 != low || *targets[i - 1].1 != cs(&format!("add.s {rg}, {rg}, $f0")) { continue; }
        let (begin, finish) = (targets[i - 1].0, targets[i + 3].0);
        let candidate: Vec<&Text> = rows[begin..=finish].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let expect = [targets[i - 1].1, targets[i + 3].1, high, targets[i + 2].1, &low];
        if candidate.len() != 5 || !candidate.iter().zip(expect.iter()).all(|(a, b)| a == b) { continue; }
        let previous = &targets[i.saturating_sub(24)..i - 2];
        let mut first = None;
        for (position, (row, line)) in previous.iter().enumerate().rev() {
            if let Some(m) = full(&call_p, line) { first = Some((position, *row, *line, m)); break; }
        }
        let Some((j, call_row, call_line, first_call)) = first else { continue };
        if j == 0 || j + 1 >= previous.len() || group(call_line, &first_call, 1) == group(targets[i + 2].1, &call, 1)
            || rows[call_row][2] != *call_line || *previous[j - 1].1 != *high || *previous[j + 1].1 != low { continue; }
        let end = (i + 19).min(targets.len());
        for (row, line) in &targets[(i + 4).min(end)..end] {
            let Some(last) = full(&store_p, line) else { continue };
            if rows[*row][2] != **line || group(line, &last, 3) != group(targets[i + 3].1, &store, 3) { continue; }
            let (fo, so) = (integer(group(targets[i + 3].1, &store, 2))?, integer(group(line, &last, 2))?);
            if fo != so && fo % 4 == 0 && so % 4 == 0 {
                out.insert((group(call_line, &first_call, 1).to_vec(), group(targets[i + 2].1, &call, 1).to_vec(), symbol.to_vec(), fo, so));
                break;
            }
        }
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let wits = evidence(rows)?;
    let vis = if wits.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let prefix = slice(&part.clean, 0, part.opening);
    let result = fresh(source, header, "repair_projection_value");
    let argument = fresh(source, header, "repair_projection_argument");
    // groups: 1 pad 2 first 3 expr 4 type 5 input1 6 call1 7 arg 8 scale 9 second 10 input2 11 call2 12 arg2
    let src = re_m(&format!(
        r"^([ \t]*)({FIELD})\s*=\s*(\(\s*(f32|float)\s*\)\s*\(\s*\(\s*{IDENT}\s*\+\s*\(\s*({FIELD})\s*\)\s*\)\s*\+\s*\(\s*({IDENT})\(\s*({IDENT})\s*\)\s*\*\s*({SCALE})\s*\)\s*\))\s*;\n\1({FIELD})\s*=\s*\(\s*\4\s*\)\s*\(\s*\(\s*{IDENT}\s*\+\s*\(\s*({FIELD})\s*\)\s*\)\s*\+\s*\(\s*({IDENT})\(\s*(\7)\s*\)\s*\*\s*\8\s*\)\s*\)\s*;"
    ));
    let mut proposals = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let mut f = vec![];
        for k in [2, 9, 5, 10] {
            f.push(record_field(group(c, &m, k), prefix, "float")?);
        }
        let [Some(first), Some(second), Some(input1), Some(input2)] = [f[0].clone(), f[1].clone(), f[2].clone(), f[3].clone()] else { continue };
        if first.0 != second.0 || input1.0 != input2.0 { continue; }
        let key = (group(c, &m, 6).to_vec(), group(c, &m, 11).to_vec(), group(c, &m, 7).to_vec(), first.1, second.1);
        if !wits.contains(&key) { continue; }
        let (kind, arg) = (st(group(c, &m, 4)), st(group(c, &m, 7)));
        let whole = slice(c, ms, me);
        if re(&format!(r"\bextern\s+(?:const\s+)?{kind}\s+{arg}\s*;")).search(&context, 0).is_none()
            || re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0)))
            || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let prior = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = prior.last() { if !";{}:".contains(*l) { continue; } }
        let pad = st(group(c, &m, 1));
        let capture = format!("{pad}{{ {kind} {result}; {kind} {argument};\n{pad}{result} = {};\n{pad}{argument} = {arg};\n", st(group(c, &m, 3)));
        let (es, ee) = span(&m, 3);
        let (as_, ae) = span(&m, 12);
        proposals.push((FAMILY.to_string(), edit(source, &[
            (ms, ms, cs(&capture)),
            (es, ee, cs(&result)),
            (as_, ae, cs(&argument)),
            (me, me, cs(&format!("\n{pad}}}"))),
        ])));
        if proposals.len() == 4 { break; }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "projection_argument_before_store.variants" => {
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
