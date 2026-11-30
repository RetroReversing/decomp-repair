//! wide_update_before_flags.py: stage a widened field update across byte stores when the target orders it that way.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings is handed back (`None`, `ni`), as is any literal Python's `int` rejects.
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::visible;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, sub};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "wide_update_before_flags";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const FIELD: &str = r"\*[^;={}\n]+?";
const BYTE_CAST: &str = r"(?:s8|u8|signed\s+char|unsigned\s+char)";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn byte_field() -> String {
    format!(r"\*\s*\(\s*\(\s*{BYTE_CAST}\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{IDENT}\s*\)\s*\+\s*{NUMBER}\s*\)\s*\)")
}

type Witness = (i128, i128, i128, Text);

/// `_witnesses(rows)`; `None` where Python raises.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<Witness>> {
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let wide_p = format!(r"ldc1 ({FPR}), %lo\(({IDENT})\)\(\$at\)");
    let store_p = format!(r"sb (\$\w+), ({NUMBER})\((\$\w+)\)");
    let targets: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut out = BTreeSet::new();
    if targets.len() < 9 { return Some(out); }
    for i in 0..targets.len() - 8 {
        let (index, op) = targets[i];
        let (Some(load), Some(wide), Some(first), Some(second)) =
            (full(&load_p, op), full(&wide_p, targets[i + 2].1), full(&store_p, targets[i + 5].1), full(&store_p, targets[i + 6].1)) else { continue };
        let g = |t: &Text, m: &Vec<Option<usize>>, n: usize| group(t, m, n).to_vec();
        let (reg, fld, base) = (g(op, &load, 1), g(op, &load, 2), g(op, &load, 3));
        let (wide_reg, symbol) = (g(targets[i + 2].1, &wide, 1), g(targets[i + 2].1, &wide, 2));
        let (f5, f6) = (targets[i + 5].1, targets[i + 6].1);
        let second_reg = g(f6, &second, 1);
        if g(f5, &first, 1) != cs("$zero") || second_reg == cs("$zero") || g(f5, &first, 3) != base || g(f6, &second, 3) != base { continue; }
        let (fo, o1, o2) = (integer(&fld)?, integer(group(f5, &first, 2))?, integer(group(f6, &second, 2))?);
        if o1 == o2 || [o1, o2].iter().any(|o| fo <= *o && *o < fo + 4) { continue; }
        let group_ops: Vec<&Text> = targets[i..i + 9].iter().map(|t| t.1).collect();
        let (rg, wr, sy, fs, bs) = (st(&reg), st(&wide_reg), st(&symbol), st(&fld), st(&base));
        if *group_ops[1] != cs(&format!("lui $at, %hi({sy})"))
            || *group_ops[3] != cs(&format!("cvt.d.s {rg}, {rg}"))
            || *group_ops[4] != cs(&format!("add.d {rg}, {rg}, {wr}"))
            || *group_ops[7] != cs(&format!("cvt.s.d {rg}, {rg}"))
            || *group_ops[8] != cs(&format!("swc1 {rg}, {fs}({bs})")) { continue; }
        let want = cs(&format!("addiu {}, $zero, 1", st(&second_reg)));
        if !targets[i.saturating_sub(4)..i].iter().any(|t| *t.1 == want) { continue; }
        let end = targets[i + 8].0;
        let candidate: Vec<&Text> = rows[index..=end].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let mut expect: Vec<&Text> = vec![group_ops[0], group_ops[5], group_ops[6]];
        expect.extend_from_slice(&group_ops[1..5]);
        expect.extend_from_slice(&group_ops[7..]);
        if candidate == expect {
            out.insert((fo, o1, o2, symbol));
        }
    }
    Some(out)
}

fn st(t: &[char]) -> String { t.iter().collect() }

/// `_record_field(expression, prefix, spellings)`.
pub fn record_field(expression: &[char], prefix: &[char], spellings: &str) -> Option<Option<(Text, i128)>> {
    let canonical = sub(&re(&format!(r"\(\s*{spellings}\s*\*")), &cs("(f32 *"), expression, 1);
    field(&canonical, prefix)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let wits = witnesses(rows)?;
    let vis = if wits.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\b(?:f32|f64|s8|u8)\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let prefix = slice(&part.clean, 0, part.opening);
    let temporary = fresh(source, header, "repair_wide_update");
    let bf = byte_field();
    let src = re_m(&format!(
        r"^([ \t]*)({bf})\s*=\s*0[uU]?\s*;\s*({bf})\s*=\s*1[uU]?\s*;\n([ \t]*)({FIELD})\s*=\s*\((?:f32|float)\)\s*(\(\s*(\(\((f64|double)\)\s*\(({FIELD})\)\s*\)\s*\+\s*({IDENT}))\s*\))\s*;"
    ));
    // groups: 1 pad, 2 first, 3 second, 4 outputpad, 5 out, 6 narrow_expr, 7 wide_expr (inner), 8 wide, 9 read, 10 symbol
    let mut proposals = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let Some(f) = record_field(group(c, &m, 9), prefix, "float")? else { continue };
        let Some(first) = record_field(group(c, &m, 2), prefix, BYTE_CAST)? else { continue };
        let Some(second) = record_field(group(c, &m, 3), prefix, BYTE_CAST)? else { continue };
        let Some(out) = record_field(group(c, &m, 5), prefix, "float")? else { continue };
        let symbol = group(c, &m, 10);
        if !(f == out && f.0 == first.0 && first.0 == second.0 && group(c, &m, 1) == group(c, &m, 4)) { continue; }
        if !wits.contains(&(f.1, first.1, second.1, symbol.to_vec())) { continue; }
        let (wide, sy) = (st(group(c, &m, 8)), st(symbol));
        if re(&format!(r"\b(?:extern\s+)(?:const\s+)?{wide}\s+{sy}\s*;")).search(&context, 0).is_none()
            || re(&format!(r"\b(?:volatile|_Atomic)\b[^;\n]*\b{sy}\b")).search(&context, 0).is_some() { continue; }
        let whole = slice(c, ms, me);
        if re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0))) || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let preceding = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = preceding.last() { if !";{}:".contains(*l) { continue; } }
        let pad = st(group(c, &m, 1));
        let stage = format!("{pad}{{ {wide} {temporary} = {};\n", st(group(c, &m, 7)));
        let ne = span(&m, 6);
        proposals.push((FAMILY.to_string(), edit(source, &[
            (ms, ms, cs(&stage)),
            (ne.0, ne.1, cs(&temporary)),
            (me, me, cs(&format!("\n{pad}}}"))),
        ])));
        if proposals.len() == 4 { break; }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "wide_update_before_flags.variants" => {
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
