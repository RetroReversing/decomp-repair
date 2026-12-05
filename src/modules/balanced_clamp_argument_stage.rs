//! balanced_clamp_argument_stage.py: pair a float argument reload with two earlier witnessed predicate stages.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, a code constant beyond 2^100, non-ASCII digits in a float literal and a
//! function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_projection_scale::earlier;
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, split_args, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "balanced_clamp_argument_stage";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

/// `_callee_matches(rendered, source)`.
fn callee_matches(rendered: &[char], source: &[char]) -> bool {
    if rendered == source { return true; }
    let (Some(base), Some(named)) = (full(r"func_([0-9a-fA-F]{8})\+0x([0-9a-f]+)", rendered), full(r"func_([0-9a-fA-F]{8})", source)) else { return false };
    let hex = |t: &[char]| u128::from_str_radix(&st(t), 16).ok();
    match (hex(group(source, &named, 1)), hex(group(rendered, &base, 1)), hex(group(rendered, &base, 2))) {
        (Some(n), Some(b), Some(o)) => b.checked_add(o) == Some(n),
        _ => false,
    }
}

/// `_arguments(rows, target)` as (row index, rendered callee, offset); `None` where Python raises.
fn arguments(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, Text, i128)>> {
    let load_p = format!(r"lwc1 ({SAVED}), ({NUMBER})(\(\$\w+\))");
    let store_p = format!(r"swc1 (\$f\d+), ({NUMBER})(\(\$\w+\))");
    let call_p = format!(r"jal ({IDENT}(?:\+0x[0-9a-f]+)?)");
    let mut out = vec![];
    if target.len() < 7 { return Some(out); }
    for j in 2..target.len() - 4 {
        let (index, op) = target[j];
        let (Some(load), Some(store)) = (full(&load_p, op), full(&store_p, target[j - 1].1)) else { continue };
        let sl = target[j - 1].1;
        if group(sl, &store, 2) != group(op, &load, 2) || group(sl, &store, 3) != group(op, &load, 3)
            || !target[j - 2].1.starts_with(&cs("bc1tl ")) || rows[index][0] == cs(" ") { continue; }
        let window = &target[j + 1..(j + 14).min(target.len())];
        let wl = window.len().saturating_sub(2);
        for k in 0..wl {
            if *window[k].1 != cs(&format!("mfc1 $a3, {}", st(group(op, &load, 1)))) || *window[k + 1].1 != cs("nop") { continue; }
            let Some(call) = full(&call_p, window[k + 2].1) else { continue };
            let end = window[k + 2].0;
            let ca = cs(&format!("lw $a3, {}{}", st(group(op, &load, 2)), st(group(op, &load, 3))));
            let cj = cs(&format!("jal {}", st(group(window[k + 2].1, &call, 1))));
            let (mut has_a, mut has_j) = (false, false);
            for r in &rows[index..=end] { has_a |= r[2] == ca; has_j |= r[2] == cj; }
            if has_a && has_j {
                out.push((index, group(window[k + 2].1, &call, 1).to_vec(), integer(group(op, &load, 2))?));
            }
        }
    }
    Some(out)
}

/// `_stage_predicate(source, guard, first_decl, temporary)`: the three edits, or `None` when the declaration shares its line.
fn stage_predicate(source: &[char], c: &[char], guard: &Caps, decl: &(Text, usize), temporary: &str) -> Option<Vec<Edit>> {
    let position = decl.1;
    let line = source[..position.min(source.len())].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
    let indent = &source[line.min(position)..position.min(source.len()).max(line.min(position))];
    if indent.iter().any(|ch| !crate::scan::py_isspace(*ch)) { return None; }
    let (pad, placement) = (st(group(c, guard, 4)), span(guard, 4).0);
    let inv = span(guard, 6);
    Some(vec![
        (position, position, cs(&format!("{} {temporary};\n{}", st(&decl.0), st(indent)))),
        (placement, placement, cs(&format!("{pad}{temporary} = {} ^ 1;\n", st(group(c, guard, 1))))),
        (inv.0, inv.1, cs(temporary)),
    ])
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let args_found = arguments(rows, &target)?;
    let vis = if args_found.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let inversions = earlier(rows, &target)?;
    let ints = typed_locals(&part, r"(?:s32|int)");
    let floats = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        if local(&floats, group(c, &m, 2)).is_some_and(|o| m[0].unwrap() == o.1) {
            decls.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) });
        }
    }
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let idents = |t: &[char]| -> Vec<Text> { re(IDENT).find_all(t).iter().map(|id| group(t, id, 0).to_vec()).collect() };
    // groups: 1 first 2 value 3 limit 4 pad 5 second 6 inverted
    let lit = r"\d+\.\d+[fF]";
    let predicates = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({lit})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*^([ \t]*)({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\(\(\s*\5\s*\^\s*1\)\s*\|\s*(\(\s*\1\s*\^\s*1\))\s*\)\s*[!=]=\s*0\s*\)"
    ));
    let mut guards: Vec<(Caps, i128)> = vec![];
    for guard in finditer(&predicates, c, part.opening + 1, part.end) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let flags = [group(c, &guard, 1), group(c, &guard, 5)];
        if flags[0] == flags[1] || flags.iter().any(|f| !local(&ints, f).is_some_and(|o| in_scope(&part, o.1, gs)) || escaped(part.body(), f)) { continue; }
        if idents(slice(c, gs, ge)).iter().any(|i| macros.contains(i)) || re(r"/[*/]|#").search(slice(source, gs, ge), 0).is_some() { continue; }
        let lt = group(c, &guard, 3);
        let digits = st(&lt[..lt.len() - 1]);
        if !digits.is_ascii() { return None; }
        let x: f64 = digits.parse().ok()?;
        if x.is_finite() && (x as f32).is_infinite() { continue; }
        guards.push((guard, (x as f32).to_bits() as i128));
    }
    let temporaries = [fresh(source, header, "repair_bound_result"), fresh(source, header, "repair_second_bound")];
    // groups: 1 field 2 result 3 bound 4 pad 5 callee 6 args
    let clamp = re_m(&format!(
        r"^[ \t]*(\*[^;={{}}\n]+?)\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\2\s*<\s*\(-({lit})\)\s*\)\s*\{{\s*\1\s*=\s*-\3\s*;\s*\}}\s*else\s*if\s*\(\s*\2\s*>\s*\3\s*\)\s*\{{\s*\1\s*=\s*\3\s*;\s*\}}\s*^([ \t]*)({IDENT})\(([^;{{}}\n]+)\)\s*;"
    ));
    let prefix = slice(c, 0, part.opening);
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&clamp, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let g = |k: usize| group(c, &m, k);
        let loc = g(2);
        let Some(fld) = field(g(1), prefix)? else { continue };
        let Some(fl) = local(&floats, loc) else { continue };
        if loc == &fld.0[..] || escaped(part.body(), loc) || !in_scope(&part, fl.1, ms)
            || !flow.names.contains(loc) || !flow.dead(loc, span(&m, 5).0) { continue; }
        if idents(slice(c, ms, me)).iter().any(|i| macros.contains(i)) || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let args = split_args(g(6));
        if args.len() != 6 { continue; }
        let callee = st(g(5));
        let protos = re(&format!(r"\b(?:int|s32|void|f32|float)\s+{callee}\s*\(([^();]+)\)\s*;")).find_all(&context);
        let float_arg = protos.iter().any(|p| {
            let params: Vec<&[char]> = group(&context, p, 1).split(|&ch| ch == ',').collect();
            params.len() == args.len() && full(&format!(r"\s*(?:f32|float)(?:\s+{IDENT})?\s*"), params[3]).is_some()
        });
        if !float_arg { continue; }
        let (start, stop) = args[3];
        if field(slice(g(6), start, stop), prefix)? != Some(fld.clone()) { continue; }
        if re(&format!(r"\b{}\b", st(loc))).search(g(6), 0).is_some() || re(r"[=]|\+\+|--").search(g(6), 0).is_some() { continue; }
        let Some(call) = args_found.iter().find(|(_, rendered, offset)| *offset == fld.1 && callee_matches(rendered, g(5))).map(|a| a.0) else { continue };
        let counts = |bits: i128| inversions.iter().filter(|(s, _, b)| *s < call && *b == bits).count();
        let matching0: Vec<&(Caps, i128)> = guards.iter().filter(|(gd, bits)| gd[1].unwrap() < ms && counts(*bits) > 0).collect();
        let related: BTreeSet<i128> = matching0.iter().map(|(_, b)| *b).filter(|b| matching0.iter().filter(|(_, v)| v == b).count() <= counts(*b)).collect();
        let matching: Vec<&(Caps, i128)> = matching0.into_iter().filter(|(_, b)| related.contains(b)).collect();
        for a in 0..matching.len() {
            for b in a + 1..matching.len() {
                let (earliest, latest) = (&matching[a].0, &matching[b].0);
                let four: BTreeSet<&[char]> = [group(c, earliest, 1), group(c, earliest, 5), group(c, latest, 1), group(c, latest, 5)].into_iter().collect();
                if four.len() != 4 { continue; }
                let (Some(d1), Some(d2)) = (local(&ints, group(c, earliest, 1)), local(&ints, group(c, latest, 1))) else { continue };
                let Some(before) = stage_predicate(source, c, earliest, &(d1.0.clone(), d1.1), &temporaries[0]) else { continue };
                let Some(after) = stage_predicate(source, c, latest, &(d2.0.clone(), d2.1), &temporaries[1]) else { continue };
                let fs = span(&m, 1);
                let field_text = slice(source, fs.0, fs.1);
                let (pad, place) = (st(g(4)), span(&m, 4).0);
                let absolute = span(&m, 6).0;
                let argument = slice(g(6), start, stop);
                let begin_text = absolute + start + argument.len() - lstrip(argument).len();
                let end_text = absolute + start + rstrip(argument).len();
                let mut edits: Vec<Edit> = before;
                edits.extend(after);
                edits.push((place, place, cs(&format!("{pad}{} = {};\n", st(loc), st(field_text)))));
                edits.push((begin_text, end_text, loc.to_vec()));
                proposals.push((FAMILY.to_string(), edit(source, &edits)));
                if proposals.len() == 4 { return Some(proposals); }
            }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "balanced_clamp_argument_stage.variants" => {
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
