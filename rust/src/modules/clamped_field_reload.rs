//! clamped_field_reload.py: reuse a saved smoothing axis for the subsequent clamp field reload.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings is handed back (`None`, `ni`), as is any literal Python's `int` rejects.
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "saved_clamped_field_reload";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_evidence(rows)`: (global name, load offset) witnesses; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<(Text, i128)>> {
    let addr = format!(r"({NUMBER})(\(\$\w+\))");
    let load_p = format!(r"lwc1 ({SAVED}), {addr}");
    let any_p = format!(r"lwc1 ({FPR}), {addr}");
    let store_p = format!(r"swc1 ({FPR}), {addr}");
    let global_p = format!(r"lwc1 ({FPR}), %lo\(({IDENT})\)\(\$at\)");
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[0], &r[1])).collect();
    let mut witnesses = BTreeSet::new();
    for j in 2..targets.len() {
        let (index, mark, line) = targets[j];
        let load = full(&load_p, line);
        let store = full(&store_p, targets[j - 1].2);
        let (Some(load), Some(store)) = (load, store) else { continue };
        let lg = |n: usize| group(line, &load, n).to_vec();
        if !(*mark != cs(" ") && group(targets[j - 1].2, &store, 2) == &lg(2)[..] && group(targets[j - 1].2, &store, 3) == &lg(3)[..]
            && targets[j - 2].2.starts_with(&cs("bc1tl "))) { continue; }
        let end = targets[(j + 13).min(targets.len() - 1)].0;
        let target: Vec<&Text> = targets[(j + 1).min(targets.len())..(j + 14).min(targets.len())].iter().map(|t| t.2).collect();
        for (follow, l) in target.iter().take(7).enumerate() {
            let Some(value) = full(&global_p, l) else { continue };
            if follow == 0 { continue; }
            let g = group(l, &value, 2).to_vec();
            let gs = g.iter().collect::<String>();
            let reg = group(l, &value, 1).iter().collect::<String>();
            if **target.get(follow - 1)? != cs(&format!("lui $at, %hi({gs})")) { continue; }
            let want = [
                cs(&format!("sub.s {reg}, {reg}, {}", lg(1).iter().collect::<String>())),
                cs(&format!("swc1 {reg}, %lo({gs})($at)")),
            ];
            let rest = &target[follow + 1..];
            if !want.iter().all(|w| rest.iter().any(|t| *t == w)) { continue; }
            let hit = rows[index..=end].iter().any(|r| {
                full(&any_p, &r[2]).is_some_and(|alt| group(&r[2], &alt, 1) != &lg(1)[..] && group(&r[2], &alt, 2) == &lg(2)[..] && group(&r[2], &alt, 3) == &lg(3)[..])
            });
            if hit {
                witnesses.insert((g, integer(&lg(2))?));
            }
        }
    }
    Some(witnesses)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = evidence(rows)?;
    let vis = if witness.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let locals = typed_locals(&part, r"(?:f32|float)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let snapshot = fresh(source, header, "repair_saved_axis");
    let lit = r"\d+\.\d+[fF]";
    let fld = r"\*[^;={}\n]+?";
    let src = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({fld})\s*;\s*({IDENT})\s*=\s*\(\(\s*({IDENT}|\({IDENT}\s*\*\s*{lit}\))\s*-\s*\1\)\s*\*\s*{lit}\)\s*\+\s*\1\s*;\s*\2\s*=\s*\3\s*;\s*if\s*\(\s*\3\s*<\s*\(-({lit})\)\s*\)\s*\{{\s*\2\s*=\s*-\5\s*;\s*\}}\s*else\s*if\s*\(\s*\3\s*>\s*\5\s*\)\s*\{{\s*\2\s*=\s*\5\s*;\s*\}}[ \t]*\n(?:[ \t]*{IDENT}\s*=\s*\*\(\(void\s*\*\*\)[^;={{}}\n]+;[ \t]*\n)?(([ \t]*)({IDENT})\s*-=\s*\2;)"
    ));
    let prefix = slice(&part.clean, 0, part.opening);
    let ident = re(IDENT);
    let mut sites: Vec<Edit> = vec![];
    for m in finditer(&src, &part.clean, part.opening + 1, part.end) {
        let (old, fld_t, result, axis_g) = (group(&part.clean, &m, 1), group(&part.clean, &m, 2), group(&part.clean, &m, 3), group(&part.clean, &m, 4));
        let (pad, global) = (group(&part.clean, &m, 7), group(&part.clean, &m, 8));
        let am = ident.search(axis_g, 0).unwrap();
        let axis = &axis_g[am[0].unwrap()..am[1].unwrap()];
        let Some(f) = field(fld_t, prefix)? else { continue };
        let Some(l) = local(&locals, axis) else { continue };
        if !witness.contains(&(global.to_vec(), f.1)) || axis == old || axis == result || escaped(part.body(), axis) || !in_scope(&part, l.1, m[0].unwrap()) { continue; }
        let (a, g) = (axis.iter().collect::<String>(), global.iter().collect::<String>());
        if re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b(?:{a}|{g})\b")).search(&context, 0).is_some() { continue; }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let whole = slice(&part.clean, ms, me);
        if re(IDENT).find_all(whole).iter().any(|id| macros.contains(group(whole, id, 0))) { continue; }
        let fs = span(&m, 2);
        let load_s = slice(source, fs.0, fs.1).iter().collect::<String>();
        let (pad_s, ty) = (pad.iter().collect::<String>(), l.0.iter().collect::<String>());
        let replacement = cs(&format!("{pad_s}{{ {ty} {snapshot} = {a};\n{pad_s}{a} = {load_s};\n{pad_s}{g} -= {a};\n{pad_s}{a} = {snapshot}; }}"));
        let r = span(&m, 6);
        sites.push((r.0, r.1, replacement));
        if sites.len() >= 4 { break; }
    }
    let options: Vec<Vec<Edit>> = if sites.len() > 1 {
        let mut o = vec![sites.clone()];
        o.extend(sites.iter().map(|s| vec![s.clone()]));
        o
    } else { vec![sites] };
    Some(options.iter().filter(|g| !g.is_empty()).map(|g| (FAMILY.to_string(), edit(source, g))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "clamped_field_reload.variants" => {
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
