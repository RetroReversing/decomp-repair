//! scaled_blend_input.py: keep a scaled input in a witnessed saved local before blending it.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects (or beyond `i128`), a float literal with non-ASCII digits and a function nested
//! too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_clamp_predicates::{bits, constant};
use super::balanced_sign_field_clamp::rows_of;
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "saved_scaled_blend_input";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const FPR: &str = r"\$f\d+";
const LITERAL: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

type Key = (i128, Option<i128>, Option<Text>, Text);

/// `_observed(rows)`; `None` where Python raises.
fn observed(rows: &[[Text; 3]]) -> Option<BTreeMap<Key, usize>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let mut measured: BTreeMap<Key, usize> = BTreeMap::new();
    let product = format!(r"mul\.s ({SAVED}), ({FPR}), ({FPR})");
    let candidate = format!(r"mul\.s ({FPR}), ({FPR}), ({FPR})");
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})\(\$\w+\)");
    let call_p = format!(r"jal ({IDENT})");
    for at in 7..rows.len().saturating_sub(4) {
        let (left, right) = (&rows[at][1], &rows[at][2]);
        let (Some(wanted), Some(actual)) = (full(&product, left), full(&candidate, right)) else { continue };
        if group(left, &wanted, 1) == group(right, &actual, 1) || group(left, &wanted, 3) != group(right, &actual, 3) {
            continue;
        }
        let (register, operand, factor) = (group(left, &wanted, 1).to_vec(), group(left, &wanted, 2).to_vec(), group(left, &wanted, 3).to_vec());
        let scratch = group(right, &actual, 1).to_vec();
        let (load, alternate) = (&rows[at + 1][1], &rows[at + 1][2]);
        let Some(fld) = full(&load_p, load) else { continue };
        if load != alternate {
            continue;
        }
        let f1 = group(load, &fld, 1).to_vec();
        let (subtract, other) = (&rows[at + 2][1], &rows[at + 2][2]);
        let Some(form) = full(&format!(r"sub\.s ({FPR}), {}, {}", esc(&register), esc(&f1)), subtract) else { continue };
        let result = st(group(subtract, &form, 1));
        if *other != cs(&format!("sub.s {result}, {}, {}", st(&scratch), st(&f1))) {
            continue;
        }
        let blend = cs(&format!("mul.s {result}, {result}, {}", st(&factor)));
        let finish = cs(&format!("add.s {result}, {result}, {}", st(&f1)));
        if !(rows[at + 3][1] == blend && rows[at + 3][2] == blend && rows[at + 4][1] == finish && rows[at + 4][2] == finish) {
            continue;
        }
        let rs = st(&register);
        let ss = st(&scratch);
        let cast = operand == register
            && group(right, &actual, 2) == &scratch[..]
            && rows[at - 1][1] == cs(&format!("cvt.s.w {rs}, {rs}"))
            && rows[at - 1][2] == cs(&format!("cvt.s.w {ss}, {ss}"));
        let callee: Option<Text>;
        if cast {
            let Some(mv) = full(&format!(r"mtc1 (\$\w+), {}", esc(&register)), &rows[at - 3][1]) else { continue };
            if rows[at - 3][2] != cs(&format!("mtc1 {}, {ss}", st(group(&rows[at - 3][1], &mv, 1)))) {
                continue;
            }
            callee = None;
        } else if operand == cs("$f0") && group(right, &actual, 2) == &cs("$f0")[..] {
            let call = rows[at - 7..at].iter().rev().find_map(|r| {
                if r[1] == r[2] { full(&call_p, &r[1]).map(|m| group(&r[1], &m, 1).to_vec()) } else { None }
            });
            let Some(call) = call else { continue };
            callee = Some(call);
        } else {
            continue;
        }
        let mut high = None;
        let want = cs(&format!("mtc1 $at, {}", st(&factor)));
        for start in at - 5..at {
            if rows[start][1] == want && rows[start][2] == want {
                high = target.iter().position(|(row, _)| *row == start);
                break;
            }
        }
        let Some(high) = high else { continue };
        if let Some(b) = constant(&target, high + 1, &factor)? {
            *measured.entry((integer(group(load, &fld, 2))?, Some(b), callee, register)).or_insert(0) += 1;
        }
    }
    Some(measured)
}

/// `_confirmed_global_loads(targets)` as `(index, register, offset, symbol)`; `None` where Python raises.
fn global_loads(targets: &[(usize, &Text, &Text)]) -> Option<Vec<(usize, Text, i128, Text)>> {
    let load_p = format!(r"lwc1 ({SAVED}), ({NUMBER})(\(\$\w+\))");
    let global_p = format!(r"lwc1 ({FPR}), %lo\(({IDENT})\)\(\$at\)");
    let mut out = vec![];
    for j in 0..targets.len() {
        let (index, op, right) = targets[j];
        let Some(load) = full(&load_p, op) else { continue };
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
                out.push((index, register.clone(), integer(offset)?, group(window[n].1, &rel, 2).to_vec()));
            }
        }
    }
    Some(out)
}

fn source_re() -> crate::pyre::Regex {
    re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(\*[^;={{}}\n]+)\s*;\s*{IDENT}\s*=\s*\(\(\s*(\(\s*({IDENT}|\(\s*\(\s*(f32|float)\s*\)\s*({IDENT})\s*\))\s*\*\s*({LITERAL})\s*\))\s*-\s*\2\s*\)\s*\*\s*\8\s*\)\s*\+\s*\2\s*;"
    ))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let measured = observed(rows)?;
    let total: usize = measured.values().sum();
    let vis = if (1..=4).contains(&total) { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let typedefs = re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context);
    if typedefs.iter().any(|m| strip(group(&context, m, 1)) != cs("float")) {
        return Some(vec![]);
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let ints = typed_locals(&part, r"(?:s32|int|s8|s16|u8|u16)");
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(&floats, &n).is_some_and(|o| m[0].unwrap() == o.1) {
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
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1], &r[2])).collect();
    let evidence: BTreeSet<(Text, i128, Text)> = global_loads(&targets)?.into_iter().map(|(_, r, o, s)| (r, o, s)).collect();
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clash = |a: usize, b: usize| {
        let w = slice(c, a, b);
        re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0)))
    };
    let prefix = slice(c, 0, part.opening);
    let mut requests: Vec<((i128, Option<i128>, Option<Text>), Caps)> = vec![];
    for hit in finditer(&source_re(), c, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let before = rstrip(slice(c, part.opening + 1, hs));
        let fld = field(group(c, &hit, 3), prefix)?;
        let Some(fld) = fld else { continue };
        if before.is_empty() || !";{}:".contains(*before.last().unwrap()) || clash(hs, he) {
            continue;
        }
        let callee: Option<Text>;
        if hit[12].is_some() {
            let value = group(c, &hit, 7);
            let Some(d) = local(&ints, value) else { continue };
            if macros.contains(&d.0) || !in_scope(&part, d.1, hs) {
                continue;
            }
            callee = None;
        } else {
            let input = group(c, &hit, 5);
            let Some(d) = local(&floats, input) else { continue };
            if macros.contains(&d.0) || !in_scope(&part, d.1, hs) {
                continue;
            }
            let Some(prior) = re(&format!(r"\b{}\s*=\s*({IDENT})\([^;{{}}\n]+\);$", esc(input))).search(before, 0) else { continue };
            let p = group(before, &prior, 1);
            if macros.contains(p) {
                continue;
            }
            callee = Some(p.to_vec());
        }
        requests.push(((fld.1, bits(group(c, &hit, 8))?, callee), hit));
    }
    let prior_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*({IDENT})\s*-=\s*\1\s*;"));
    let mut proposals: Vec<(String, Text)> = vec![];
    for donor in finditer(&prior_re, c, part.opening + 1, part.end) {
        let holder = group(c, &donor, 1);
        let fld = field(group(c, &donor, 2), prefix)?;
        let Some(fld) = fld else { continue };
        if !flow.names.contains(holder) {
            continue;
        }
        let held_type = local(&floats, holder).map(|d| d.0.clone())?;
        if macros.contains(&held_type) || clash(donor[0].unwrap(), donor[1].unwrap()) {
            continue;
        }
        for (register, offset, symbol) in &evidence {
            if (*offset, &symbol[..]) != (fld.1, group(c, &donor, 3)) {
                continue;
            }
            let wanted: BTreeMap<(i128, Option<i128>, Option<Text>), usize> =
                measured.iter().filter(|(k, _)| k.3 == *register).map(|(k, v)| ((k.0, k.1, k.2.clone()), *v)).collect();
            let selected: Vec<&((i128, Option<i128>, Option<Text>), Caps)> = requests.iter().filter(|(k, _)| wanted.contains_key(k)).collect();
            let mut counted: BTreeMap<(i128, Option<i128>, Option<Text>), usize> = BTreeMap::new();
            for (k, _) in &selected {
                *counted.entry(k.clone()).or_insert(0) += 1;
            }
            if wanted.is_empty() || counted != wanted {
                continue;
            }
            let decl = &declarations.iter().find(|(k, _)| k == holder)?.1;
            let mut changes: Vec<Edit> = vec![];
            let mut broke = false;
            for (_, hit) in &selected {
                let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
                if donor[1].unwrap() >= hs || !in_scope(&part, decl.start, hs) || !flow.dead(holder, span(hit, 2).0)
                    || re(&format!(r"\b{}\b", esc(holder))).search(slice(c, hs, he), 0).is_some()
                {
                    broke = true;
                    break;
                }
                let pad = st(group(c, hit, 1));
                let h = st(holder);
                let binding = if hit[12].is_some() {
                    format!("{pad}{h} = ({}) {};\n{pad}{h} *= {};\n", st(group(c, hit, 6)), st(group(c, hit, 7)), st(group(c, hit, 8)))
                } else {
                    format!("{pad}{h} = {};\n", st(&source[span(hit, 4).0..span(hit, 4).1]))
                };
                changes.push((hs, hs, cs(&binding)));
                changes.push((span(hit, 4).0, span(hit, 4).1, holder.to_vec()));
            }
            if !broke {
                let candidate = (FAMILY.to_string(), edit(source, &changes));
                if !proposals.contains(&candidate) {
                    proposals.push(candidate);
                }
                if proposals.len() == 4 {
                    return Some(proposals);
                }
            }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scaled_blend_input.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
