//! oscillator_phase_hold.py: keep computed axes across a witnessed input call and reuse the consumed float.
//!
//! Texts are `&[char]`; `rows` are the `[mark, target, candidate]` triples. `None` / `ni` (keep the Python): a helper Python raises
//! in (`_witnesses` of quadratic_sign_holder, `_bits`, `integer`), or nesting beyond `local_flow`'s depth limit.
use super::balanced_clamp_predicates::bits;
use super::call_lifetime_repairs::block_path;
use super::csource::strip;
use super::integer_repair_support::{edit, integer, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, span, Edit};
use super::quadratic_sign_holder::{aliased, call_of, macros_of, prepare, witnesses as sample_witnesses};
use super::wave6m_util::*;
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

const FAMILY: &str = "oscillator_phase_hold";
const FRESH: &str = "repair_axis_z";
const PRODUCT: &str = "saved_oscillator_product_holder";
const SAVED: &str = r"\$s[0-7]|\$fp";
const FLOAT_REGISTER: &str = r"\$f(?:[0-9]|[12][0-9]|3[01])";
const SAVED_FLOAT: &str = r"\$f(?:2[02468]|30)";
const LITERAL: &str = r"\d+(?:\.\d+)?[fF]";

type R<T> = Result<T, ()>;
type Row = [Text; 3];

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    s(&super::escape(t))
}

/// `pattern.fullmatch(text)`.
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn publish_p() -> String {
    format!(r"swc1 ({SAVED_FLOAT}), %lo\(({IDENT})\)\(\$at\)")
}
fn call_p() -> String {
    format!(r"jal ({IDENT})")
}

/// `_accumulators(tail)`: `(gpr, axis, changed)`.
fn accumulators(tail: &[(bool, &Text)]) -> Vec<(Text, Text, bool)> {
    let to_float = format!(r"mtc1 ({SAVED}), ({FLOAT_REGISTER})");
    let accumulate = format!(r"add\.s ({FLOAT_REGISTER}), \1, ({SAVED_FLOAT})");
    let to_word = format!(r"mfc1 ({SAVED}), ({FLOAT_REGISTER})");
    let mut out = vec![];
    for (i, (_, line)) in tail.iter().enumerate() {
        let Some(begin) = full(&to_float, line) else { continue };
        let (gpr, scratch) = (group(line, &begin, 1).to_vec(), group(line, &begin, 2).to_vec());
        let before = &tail[(i + 1).min(tail.len())..(i + 8).min(tail.len())];
        for (j, (changed, op)) in before.iter().enumerate() {
            let Some(add) = full(&accumulate, op) else { continue };
            if group(op, &add, 1) != scratch.as_slice() {
                continue;
            }
            let end = chars(&format!("mfc1 {}, {}", s(&gpr), s(&scratch)));
            if before[j + 1..].iter().any(|(_, t)| full(&to_word, t).is_some() && **t == end) {
                out.push((gpr.clone(), group(op, &add, 2).to_vec(), *changed));
            }
            break;
        }
    }
    out
}

/// `_witnesses(rows)`: `(global, callee)` pairs.
fn witnesses(rows: &[Row]) -> BTreeSet<(Text, Text)> {
    let target: Vec<(bool, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (r[0] != [' '], &r[1])).collect();
    let mut out = BTreeSet::new();
    for (i, (changed, line)) in target.iter().enumerate() {
        let Some(store) = full(&publish_p(), line) else { continue };
        let (z, global) = (group(line, &store, 1).to_vec(), group(line, &store, 2).to_vec());
        let mut call: Option<(usize, Text)> = None;
        for k in (i + 1)..(i + 6).min(target.len()) {
            if let Some(m) = full(&call_p(), target[k].1) {
                call = Some((k, group(target[k].1, &m, 1).to_vec()));
                break;
            }
        }
        let Some((at, callee)) = call else { continue };
        let lo = (at + 2).min(target.len());
        let pairs = accumulators(&target[lo..(at + 22).min(target.len())]);
        if pairs.len() == 2 && pairs[0].0 != pairs[1].0 && pairs[0].1 != z && pairs[1].1 == z && (*changed || pairs.iter().any(|p| p.2)) {
            out.insert((global, callee));
        }
    }
    out
}

fn shape_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(&format!(
            r"^(?P<pad>[ \t]*)(?P<global>{IDENT})\s*=\s*(?P<z>[^;\n{{}}]+);[ \t]*\n(?P=pad)\*\s*(?P<dest>{IDENT})\s*=\s*(?P<x>{IDENT});[ \t]*\n(?P=pad){IDENT}\s*\+=\s*{LITERAL};[ \t]*\n(?P=pad)(?P<xacc>{IDENT})\s*\+=\s*(?P=x);[ \t]*\n(?P=pad)(?P<input>{IDENT})\s*=\s*(?P<callee>{IDENT})\((?P<args>[^;\n{{}}]+)\);[ \t]*\n(?P=pad)(?P<old>{IDENT})\s*=\s*\*[^;\n{{}}]+;[ \t]*\n(?P=pad){IDENT}\s*=\s*(?P<product>\(\(\((?P=input)\s*\*\s*(?P<scale>{LITERAL})\)\s*-\s*(?P=old)\))"
        ))
    })
}

// group numbers of `shape_re`
const G_PAD: usize = 1;
const G_GLOBAL: usize = 2;
const G_Z: usize = 3;
const G_X: usize = 5;
const G_XACC: usize = 6;
const G_INPUT: usize = 7;
const G_CALLEE: usize = 8;
const G_ARGS: usize = 9;
const G_OLD: usize = 10;
const G_PRODUCT: usize = 11;
const G_SCALE: usize = 12;

fn escape_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:goto|break|continue|return|case|default)\b|(?<![^\n])[ \t]*\w+\s*:"))
}

fn z_product_p() -> String {
    format!(r"{IDENT}\s*\*\s*\(\s*{IDENT}\([^;{{}}]+\)\s*\*\s*{LITERAL}\s*\)")
}

/// `_edits(part, m, floats)`; `Err` where Python raises, `Ok(None)` for Python's `None`.
fn edits_of(part: &View, m: &[Option<usize>], floats: &[(Text, (Text, usize))]) -> R<Option<Vec<Edit>>> {
    let clean = &part.clean;
    let g = |k: usize| group(clean, m, k).to_vec();
    let stem = g(G_X);
    let (m_start, m_end) = span(m, 0);
    let cut = re_m(&format!(r"^(?P<pad>[ \t]*)(?P<acc>{IDENT})\s*\+=\s*{}\s*;[ \t]*\n", s(&g(G_GLOBAL))));
    let after = &clean[m_end.min(clean.len())..part.end.min(clean.len()).max(m_end.min(clean.len()))];
    let limit = (m_end + 6000).min(part.end).min(clean.len());
    let Some(z) = cut.search(&clean[..limit], m_end) else { return Ok(None) };
    let (z_start, z_end) = span(&z, 0);
    if escape_re().search(&clean[m_end..z_start], 0).is_some() {
        return Ok(None);
    }
    let acc = group(clean, &z, 2).to_vec();
    let args = g(G_ARGS);
    let (xacc, input, old) = (g(G_XACC), g(G_INPUT), g(G_OLD));
    if re(&format!(r"\b{}\b", s(&acc))).search(&clean[m_end..z_start], 0).is_some()
        || re(&format!(r"\b(?:{}|{})\b", s(&xacc), s(&acc))).search(&args, 0).is_some()
    {
        return Ok(None);
    }
    let path = block_path(part, span(m, G_GLOBAL).0);
    if block_path(part, span(&z, 2).0) != path {
        return Ok(None);
    }
    let Some(first_x) = re(&format!(r"\b{}\b", s(&stem))).search(after, 0) else { return Ok(None) };
    let x_at = m_end + span(&first_x, 0).0;
    let tail = &clean[(m_end + span(&first_x, 0).1).min(clean.len())..];
    let next_x = re(r"\s*=(?!=)\s*[^;{}]+;").match_at(tail, 0);
    let preceding = &clean[m_end..x_at];
    let stem_word = re(&format!(r"\b{}\b", s(&stem)));
    let last = rstrip(preceding).last().copied();
    let Some(next_x) = next_x else { return Ok(None) };
    if block_path(part, x_at) != path
        || escape_re().search(preceding, 0).is_some()
        || !matches!(last, Some(';' | '{' | '}' | ':'))
        || stem_word.search(&tail[..span(&next_x, 0).1], 0).is_some()
    {
        return Ok(None);
    }
    let fields = [stem.clone(), xacc.clone(), acc.clone(), input.clone(), old.clone()];
    let mut uniq: Vec<&Text> = vec![];
    for f in &fields {
        if !uniq.contains(&f) {
            uniq.push(f);
        }
    }
    if uniq.len() != fields.len() {
        return Ok(None);
    }
    for key in &fields {
        match local(floats, key) {
            Some((_, at)) if in_scope(part, *at, m_start) && !escaped(part.body(), key) => {}
            _ => return Ok(None),
        }
    }
    let source = &part.source;
    let pad = g(G_PAD);
    if re(r"/[*/]|#").search(&source[m_start..m_end], 0).is_some() {
        return Ok(None);
    }
    let rfind = |lo: usize, hi: usize| -> isize { (lo..hi.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(-1, |i| i as isize) };
    let x_line = (rfind(m_start, span(m, G_XACC).0) + 1) as usize;
    let after_x = source[span(m, G_XACC).1..span(m, G_INPUT).0].iter().position(|&c| c == '\n').map(|p| p + span(m, G_XACC).1 + 1).ok_or(())?;
    let after_call = (rfind(span(m, G_INPUT).1, span(m, G_OLD).0) + 1) as usize;
    let (ps, xs, as_) = (s(&pad), s(&stem), s(&acc));
    let insertion = format!(
        "{ps}{} += {xs};\n{ps}{as_} += {FRESH};\n{ps}{xs} = {} * {};\n",
        s(&xacc),
        s(&input),
        s(&g(G_SCALE))
    );
    Ok(Some(vec![
        (part.opening + 1, part.opening + 1, chars(&format!("\n    f32 {FRESH};"))),
        (m_start, m_start, chars(&format!("{ps}{FRESH} = {};\n", s(&g(G_Z))))),
        (span(m, G_Z).0, span(m, G_Z).1, chars(FRESH)),
        (x_line, after_x, vec![]),
        (after_call, after_call, chars(&insertion)),
        (span(m, G_PRODUCT).0, span(m, G_PRODUCT).1, chars(&format!("(({xs} - {})", s(&old)))),
        (z_start, z_end, vec![]),
    ]))
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn macro_set(context: &[char]) -> BTreeSet<Text> {
    macros_of(context)
}

/// `variants(source, name, rows, *, header='')`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = witnesses(rows);
    let vis = if witness.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(&format!(r"\b{FRESH}\b|typedef[^;\n]*\bvolatile\b[^;\n]*\bf32\b")).search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let clean = &part.clean;
    let mut options: Vec<Text> = vec![];
    for m in finditer(shape_re(), clean, part.opening + 1, part.end) {
        let (global, callee) = (group(clean, &m, G_GLOBAL).to_vec(), group(clean, &m, G_CALLEE).to_vec());
        if !witness.contains(&(global.clone(), callee)) || full(&z_product_p(), group(clean, &m, G_Z)).is_none() {
            continue;
        }
        if re(&format!(r"\bextern\s+f32\s+{}\s*;", s(&global))).search(&context, 0).is_none() {
            continue;
        }
        let Some(edits) = edits_of(&part, &m, &floats).ok()? else { continue };
        let mut identifiers: BTreeSet<Text> = BTreeSet::new();
        for (a, b, text) in &edits {
            let mut joined = if a <= b { source[(*a).min(source.len())..(*b).min(source.len())].to_vec() } else { vec![] };
            joined.extend_from_slice(text);
            identifiers.extend(idents(&joined));
        }
        let (ms, me) = span(&m, 0);
        identifiers.extend(idents(&source[ms..me]));
        let macros = macro_set(&context);
        if macros.is_disjoint(&identifiers) {
            options.push(edit(source, &edits));
        }
    }
    Some(if options.len() == 1 { vec![(FAMILY.to_string(), options.remove(0))] } else { vec![] })
}

/// `_product_witnesses(rows)`: `(global, previous call, sample call, register)`.
fn product_witnesses(rows: &[Row]) -> BTreeSet<(Text, Text, Text, Text)> {
    let mul = format!(r"mul\.s ({SAVED_FLOAT}), ({SAVED_FLOAT}), \$f0");
    let accumulate = format!(r"add\.s ({FLOAT_REGISTER}), \1, ({SAVED_FLOAT})");
    let mut out = BTreeSet::new();
    for (at, r) in rows.iter().enumerate() {
        let (left, right) = (&r[1], &r[2]);
        let (Some(target), Some(current)) = (full(&mul, left), full(&mul, right)) else { continue };
        let (t1, t2) = (group(left, &target, 1), group(left, &target, 2));
        let (c1, c2) = (group(right, &current, 1), group(right, &current, 2));
        if t1 == t2 || c1 != c2 || t2 != c2 {
            continue;
        }
        let (expected, carried) = (t1.to_vec(), c1.to_vec());
        let mut previous: Option<Text> = None;
        for k in (at.saturating_sub(12)..at).rev() {
            if rows[k][1] == rows[k][2] {
                if let Some(m) = full(&call_p(), &rows[k][1]) {
                    previous = Some(group(&rows[k][1], &m, 1).to_vec());
                    break;
                }
            }
        }
        let Some(previous) = previous else { continue };
        for end in (at + 1)..(at + 14).min(rows.len()) {
            let (op, other) = (&rows[end][1], &rows[end][2]);
            let Some(store) = full(&publish_p(), op) else { continue };
            if group(op, &store, 1) != expected.as_slice() {
                continue;
            }
            let want = replace_first(op, &cat(&[&expected, &chars(",")]), &cat(&[&carried, &chars(",")]));
            if *other != want {
                continue;
            }
            let mut next_call: Option<(usize, Text)> = None;
            for i in (end + 1)..(end + 5).min(rows.len()) {
                if rows[i][1] == rows[i][2] {
                    if let Some(m) = full(&call_p(), &rows[i][1]) {
                        next_call = Some((i, group(&rows[i][1], &m, 1).to_vec()));
                        break;
                    }
                }
            }
            let Some((i, sample)) = next_call else { continue };
            let mut hit = false;
            for k in (i + 2).min(rows.len())..(i + 20).min(rows.len()) {
                let (later, alternate) = (&rows[k][1], &rows[k][2]);
                if let Some(acc) = full(&accumulate, later) {
                    if group(later, &acc, 2) == expected.as_slice() {
                        if let Some(cut) = later.windows(2).rposition(|w| w == [',', ' ']) {
                            let want = cat(&[&later[..cut], &chars(", "), &carried]);
                            if *alternate == want {
                                hit = true;
                                break;
                            }
                        }
                    }
                }
            }
            if hit {
                out.insert((group(op, &store, 2).to_vec(), previous.clone(), sample, expected.clone()));
            }
        }
    }
    out
}

fn replace_first(t: &[char], from: &[char], to: &[char]) -> Text {
    match (0..=t.len().saturating_sub(from.len())).find(|&i| t.len() >= from.len() && t[i..i + from.len()] == *from) {
        Some(i) => cat(&[&t[..i], to, &t[i + from.len()..]]),
        None => t.to_vec(),
    }
}

fn reuse_product_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(&format!(
            r"^[ \t]*(?P<product>{IDENT})\s*=\s*{IDENT}\s*\*\s*\(\s*(?P<factor>{IDENT})\([^;{{}}\n]+\)\s*\*\s*{LITERAL}\s*\)\s*;\s*(?P<global>{IDENT})\s*=\s*(?P<published>(?P=product))\s*;\s*\*\s*{IDENT}\s*=\s*{IDENT}\s*;\s*{IDENT}\s*\+=\s*{LITERAL}\s*;\s*{IDENT}\s*=\s*(?P<callee>{IDENT})\([^;{{}}\n]+\)\s*;\s*{IDENT}\s*\+=\s*{IDENT}\s*;\s*{IDENT}\s*\+=\s*(?P<added>(?P=product))\s*;"
        ))
    })
}

fn donor_re() -> Regex {
    re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\(\s*{IDENT}\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\)\s*\*\s*(\d+\.\d+[fF])\s*;"))
}

/// `product_variants(source, name, rows, *, header='')`; `None` keeps the Python.
pub fn product_variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let measured = product_witnesses(rows);
    let vis = if measured.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if aliased(&context) {
        return Some(vec![]);
    }
    let (_, donors, _) = sample_witnesses(rows)?;
    if donors.is_empty() {
        return Some(vec![]);
    }
    let ordinary = typed_locals(&part, r"(?:f32|float)");
    let Some((declarations, flow)) = prepare(&part, &ordinary)? else { return Some(vec![]) };
    let macros = macros_of(&context);
    let clean = &part.clean;
    let donor_pat = donor_re();
    let mut choices: Vec<(String, Text)> = vec![];
    for m in finditer(reuse_product_re(), clean, part.opening + 1, part.end) {
        let product = group(clean, &m, 1).to_vec();
        let before = rstrip(&clean[part.opening + 1..span(&m, 0).0]);
        let (ms, me) = span(&m, 0);
        let whole = &clean[ms..me];
        let whole_ids: BTreeSet<Text> = idents(whole).into_iter().collect();
        if !flow.names.contains(&product)
            || before.last().is_some_and(|c| !";{}:".contains(*c))
            || !macros.is_disjoint(&whole_ids)
            || re(&format!(r"\b{}\b", s(&product))).find_all(part.body()).len() != 4
        {
            continue;
        }
        let (factor, global, callee) = (group(clean, &m, 2).to_vec(), group(clean, &m, 3).to_vec(), group(clean, &m, 5).to_vec());
        for donor in finditer(&donor_pat, clean, part.opening + 1, part.end) {
            let holder = group(clean, &donor, 1).to_vec();
            let (ds, de) = span(&donor, 0);
            let donor_ids: BTreeSet<Text> = idents(&clean[ds..de]).into_iter().collect();
            let Some(held_type) = local(&ordinary, &holder).map(|d| d.0.clone()) else { continue };
            if holder == product
                || !flow.names.contains(&holder)
                || group(clean, &donor, 2) != callee.as_slice()
                || macros.contains(&held_type)
                || !macros.is_disjoint(&donor_ids)
                || re(&format!(r"\b{}\b", s(&holder))).search(whole, 0).is_some()
                || !flow.dead(&holder, span(&m, 1).0)
            {
                continue;
            }
            let Some((_, decl)) = declarations.iter().find(|(k, _)| *k == holder) else { continue };
            if !in_scope(&part, decl.start, span(&m, 1).0) {
                continue;
            }
            let mut matched = false;
            for (g, f, sample, reg) in &measured {
                if *g == global && *f == factor && *sample == callee {
                    let call = call_of(clean, &donor, 2)?;
                    let key = (call.0, call.1, call.2, bits(group(clean, &donor, 5))?, reg.clone());
                    if let Some(b) = key.3 {
                        if donors.contains(&(key.0.clone(), key.1, key.2, b, key.4.clone())) {
                            matched = true;
                            break;
                        }
                    }
                }
            }
            if !matched {
                continue;
            }
            let edits: Vec<Edit> = [1usize, 4, 6].iter().map(|&k| (span(&m, k).0, span(&m, k).1, holder.clone())).collect();
            let option = (PRODUCT.to_string(), edit(source, &edits));
            if !choices.contains(&option) {
                choices.push(option);
            }
            if choices.len() == 4 {
                return Some(choices);
            }
        }
    }
    Some(choices)
}

fn parse_rows(a: &str) -> Option<Vec<Row>> {
    super::balanced_sign_field_clamp::rows_of(a)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let which = match name {
        "oscillator_phase_hold.variants" => 0,
        "oscillator_phase_hold.product_variants" => 1,
        _ => return None,
    };
    if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let Some(rows) = parse_rows(a[2]) else { return Some("ni".into()) };
    let header = if a.len() == 4 { text(a[3]) } else { vec![] };
    let (src, nm) = (text(a[0]), text(a[1]));
    let r = if which == 0 { variants(&src, &nm, &rows, &header) } else { product_variants(&src, &nm, &rows, &header) };
    let _ = strip;
    let _ = integer;
    Some(r.map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)]))))
}
