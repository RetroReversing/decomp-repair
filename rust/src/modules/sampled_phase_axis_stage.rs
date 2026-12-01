//! sampled_phase_axis_stage.py: reuse a guarded field local for a sampled phase and its in-place scale.
//! Public: [`variants`] and [`staged_variants`] (`source, name, rows, header`), `rows` being `[marker, left, right]` triples.
//! Complete; a row that is not three strings, a constant Python's `int` rejects, a constant beyond 2^100 and a flow nested
//! deeper than `local_flow::MAX_DEPTH` are handed back (`None`, `ni`).
use super::balanced_clamp_predicates::bits;
use super::clamp_return_local::field;
use super::clamp_saved_argument_lifetime::arg_value;
use super::csource::strip;
use super::float_clamp_scale_stage::witnesses as scale_witnesses;
use super::integer_repair_support::{edit, integer, refs, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Field = (Text, i128);

pub const FAMILY: &str = "sampled_phase_axis_stage";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const LIT: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { st(&escape(t)) }
fn load_p() -> String { format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))") }
fn negate_p() -> String { format!(r"neg\.s ({SAVED}), \$f0") }
fn mtc_p() -> String { format!(r"mtc1 \$at, ({FPR})") }

fn donor_re() -> String {
    format!(r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*{IDENT}\s*=\s*1\s*;\s*if\s*\(!\(\1\s*<=\s*({LIT})\)\)")
}
fn start_re() -> String {
    format!(r"^[ \t]*({IDENT})\s*=\s*-({IDENT})\(\s*({IDENT})\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\)\s*;")
}

/// `_missing_lifetimes(rows)`; `None` where Python raises.
fn missing_lifetimes(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, Text, i128, i128)>> {
    let targets: Vec<(usize, &Text, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1], &r[2])).collect();
    let (load_p, negate_p) = (load_p(), negate_p());
    let call_p = format!(r"jal ({IDENT})");
    let mut loaded: Vec<(usize, i128)> = vec![];
    let mut sampled: Vec<(usize, Text, i128, i128)> = vec![];
    for j in 0..targets.len() {
        let (index, line, current) = targets[j];
        if let (Some(load), Some(other)) = (full(&load_p, line), full(&load_p, current)) {
            let (l1, o1) = (group(line, &load, 1), group(current, &other, 1));
            if full(SAVED, l1).is_some() && l1 != o1 && group(line, &load, 2) == group(current, &other, 2) && group(line, &load, 3) == group(current, &other, 3) {
                let after = &targets[(j + 1).min(targets.len())..(j + 34).min(targets.len())];
                if let Some(first) = after.first() {
                    let (a, b) = (st(l1), st(o1));
                    if st(first.1).starts_with(&format!("c.le.s {a}, ")) && st(first.2).starts_with(&format!("c.le.s {b}, "))
                        && after.iter().any(|(_, left, right)| {
                            let l = st(left);
                            l.starts_with(&format!("swc1 {a}, ")) && st(right) == l.replacen(&a, &b, 1)
                        })
                    {
                        loaded.push((index, integer(group(line, &load, 2))?));
                    }
                }
            }
        }
        let Some(_) = full(&negate_p, line) else { continue };
        if line == current || full(&negate_p, current).is_none() { continue; }
        let lead = &targets[j.saturating_sub(10)..j];
        if lead.is_empty() { continue; }
        for n in 0..lead.len() - 1 {
            let Some(call) = full(&call_p, lead[n].1) else { continue };
            let third = arg_value("$a2", lead[n + 1].1)?;
            let mut second = None;
            for (_, op, _) in lead[..n].iter().rev() {
                if let Some(v) = arg_value("$a1", op)? { second = Some(v); break; }
            }
            if let (Some(second), Some(third)) = (second, third) {
                sampled.push((index, group(lead[n].1, &call, 1).to_vec(), second, third));
            }
        }
    }
    let mut out = BTreeSet::new();
    for (start, offset) in &loaded {
        for (end, callee, second, third) in &sampled {
            if start < end { out.insert((*offset, callee.clone(), *second, *third)); }
        }
    }
    Some(out)
}

/// `_safe_region(flow, old, start, stop, entry)`, `entry` being a node index.
fn safe_region(flow: &Flow, old: &[char], start: usize, stop: usize, entry: usize) -> bool {
    for node in &flow.nodes {
        let inside = start <= node.start && node.start < stop;
        for &index in &node.successors {
            let successor = &flow.nodes[index];
            let enters = start <= successor.start && successor.start < stop;
            if inside && !enters && successor.live.contains(old) { return false; }
            if enters && !inside && index != entry { return false; }
        }
    }
    true
}

fn at_index(flow: &Flow, pos: usize) -> Option<usize> {
    flow.nodes.iter().position(|n| n.start <= pos && pos < n.end)
}

struct Setup {
    part: super::integer_repair_support::View,
    context: Text,
    declarations: Vec<Decl>,
    flow: Flow,
    macros: BTreeSet<Text>,
}

/// The shared opening: the visible function, its f32 locals and their flow. `Ok(None)` is Python's `return []`.
fn setup(source: &[char], name: &[char], header: &[char], typedef_check: bool) -> Option<Option<Setup>> {
    let Some((part, context)) = visible(source, name, header) else { return Some(None) };
    if typedef_check {
        let t = re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;");
        if t.search(&context, 0).is_some() { return Some(None); }
    } else {
        let al = re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;");
        if al.find_all(&context).iter().any(|m| strip(group(&context, m, 1)) != cs("float").as_slice()) { return Some(None); }
    }
    let ordinary = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let mut declarations: Vec<Decl> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        if ordinary.iter().any(|(k, v)| k == group(c, &m, 2) && v.1 == m[0].unwrap()) {
            declarations.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) });
        }
    }
    let flow = match Flow::build(part.clone(), &declarations) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(None),
        Err(_) => return None,
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    Some(Some(Setup { part, context, declarations, flow, macros }))
}

fn decl_of<'a>(s: &'a Setup, name: &[char]) -> &'a Decl {
    s.declarations.iter().find(|d| d.name(&s.part) == name).unwrap()
}

fn has_macro(macros: &BTreeSet<Text>, body: &[char]) -> bool {
    re(IDENT).find_all(body).iter().any(|m| macros.contains(group(body, m, 0)))
}

fn comment_or_hash(t: &[char]) -> bool { re(r"/[*/]|#").search(t, 0).is_some() }

fn search_in(r: &crate::pyre::Regex, c: &[char], pos: usize, endpos: usize) -> Option<Caps> {
    r.search_from(&c[..endpos.min(c.len())], pos, false)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let phases = missing_lifetimes(rows)?;
    let scales = scale_witnesses(rows, false)?;
    if phases.is_empty() || scales.is_empty() { return Some(vec![]); }
    let Some(s) = setup(source, name, header, true)? else { return Some(vec![]) };
    let (part, flow) = (&s.part, &s.flow);
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let mut donors: Vec<(Caps, Field)> = vec![];
    for m in finditer(&re_m(&donor_re()), c, part.opening + 1, part.end) {
        if let Some(f) = field(group(c, &m, 2), prefix)? { donors.push((m, f)); }
    }
    let scale_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*(({IDENT})\s*=\s*({IDENT})\s*\*\s*({LIT});)\s*(\4\s*=\s*\(\(\s*(\4)\s*-\s*\1\)\s*\*\s*{LIT}\)\s*\+\s*\1;)"
    ));
    let mut proposals = vec![];
    for start in finditer(&re_m(&start_re()), c, part.opening + 1, part.end) {
        let (ss, se) = (start[0].unwrap(), start[1].unwrap());
        let old = group(c, &start, 1);
        if !flow.names.contains(old) { continue; }
        let Some(scale) = search_in(&scale_re, c, se, (se + 4096).min(part.end)) else { continue };
        if group(c, &scale, 5) != old || old == group(c, &scale, 1) || old == group(c, &scale, 4) { continue; }
        let Some(f) = field(group(c, &scale, 2), prefix)? else { continue };
        if f.0 == old { continue; }
        let Some(b) = bits(group(c, &scale, 6))? else { continue };
        if !scales.contains(&(f.1, b)) { continue; }
        let sce = scale[1].unwrap();
        let body = slice(c, ss, sce);
        if has_macro(&s.macros, body) || comment_or_hash(slice(source, ss, sce)) { continue; }
        let axis_at = span(&start, 1).0;
        let Some(entry) = at_index(flow, axis_at) else { continue };
        if !safe_region(flow, old, ss, sce, entry) { continue; }
        let fallback = re(&format!(r"\b{}\s*=\s*{}\(\s*{}\s*,\s*{NUMBER}\s*,\s*{NUMBER}\s*\)", st(old), st(group(c, &start, 2)), st(group(c, &start, 3))));
        if fallback.search(body, 0).is_none() { continue; }
        for (donor, earlier) in &donors {
            let carry = group(c, donor, 1);
            if donor[1].unwrap() >= ss || !flow.names.contains(carry) || re(&format!(r"\b{}\b", st(carry))).search(body, 0).is_some() { continue; }
            if !in_scope(part, decl_of(&s, carry).start, ss) || !flow.dead(carry, axis_at) { continue; }
            let key = (earlier.1, group(c, &start, 2).to_vec(), integer(group(c, &start, 4))?, integer(group(c, &start, 5))?);
            if !phases.contains(&key) { continue; }
            let mut edits: Vec<(usize, usize, Text)> = refs(part, decl_of(&s, old)).into_iter()
                .filter(|u| ss <= u.0 && u.0 < span(&scale, 3).0).map(|u| (u.0, u.1, carry.to_vec())).collect();
            let (p, u) = (span(&scale, 3), span(&scale, 8));
            edits.push((p.0, p.1, cs(&format!("{} *= {};", st(carry), st(group(c, &scale, 6))))));
            edits.push((u.0, u.1, carry.to_vec()));
            proposals.push((FAMILY.to_string(), edit(source, &edits)));
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    Some(proposals)
}

/// `_literal_at(code, at)`: `(register, constant)`; outer `None` where Python raises.
fn literal_at(code: &[&Text], at: usize) -> Option<Option<(Text, i128)>> {
    if at < 2 { return Some(None); }
    let Some(tr) = full(&mtc_p(), code[at]) else { return Some(None) };
    let low = full(&format!(r"ori \$at, \$at, ({NUMBER})"), code[at - 1]);
    let hi_at = at - if low.is_some() { 2 } else { 1 };
    let Some(high) = full(&format!(r"lui \$at, ({NUMBER})"), code[hi_at]) else { return Some(None) };
    let u = integer(group(code[hi_at], &high, 1))?;
    if !(0..1i128 << 100).contains(&u) { return None; }
    let l = match &low { Some(m) => integer(group(code[at - 1], m, 1))?, None => 0 };
    Some(Some((group(code[at], &tr, 1).to_vec(), (u << 16) | l)))
}

/// `_matched_guard_holders(rows, target)`, as ordered `(key, holders)`.
fn matched_guard_holders(rows: &[(&Text, &Text)], target: &[&Text]) -> Option<BTreeMap<(i128, i128), Vec<Option<Text>>>> {
    let mut result: BTreeMap<(i128, i128), Vec<Option<Text>>> = BTreeMap::new();
    let (load_p, ori_p) = (load_p(), format!(r"ori \$at, \$at, ({NUMBER})"));
    for i in 0..target.len().saturating_sub(5) {
        let line = target[i];
        let load = full(&load_p, line);
        let literal = literal_at(target, i + 3)?;
        let (Some(load), Some(literal)) = (load, literal) else { continue };
        let reg = group(line, &load, 1);
        if full(SAVED, reg).is_none() || full(&ori_p, target[i + 2]).is_none() { continue; }
        let Some(other) = full(&load_p, rows[i].1) else { continue };
        if group(rows[i].1, &other, 2) != group(line, &load, 2) || group(rows[i].1, &other, 3) != group(line, &load, 3) { continue; }
        let comparison = cs(&format!("c.le.s {}, {}", st(reg), st(&literal.0)));
        if *target[i + 4] != cs("nop") || *target[i + 5] != comparison { continue; }
        let matched = rows[i..i + 6].iter().all(|(a, b)| a == b);
        result.entry((integer(group(line, &load, 2))?, literal.1)).or_default().push(if matched { Some(reg.to_vec()) } else { None });
    }
    Some(result)
}

type Staged = (Text, i128, i128, i128, i128, Text);

/// `_staged_phase_witnesses(rows, target)`.
fn staged_phase_witnesses(rows: &[(&Text, &Text)], target: &[&Text]) -> Option<BTreeSet<Staged>> {
    let (neg, mtc, load_p) = (negate_p(), mtc_p(), load_p());
    let mut result = BTreeSet::new();
    let n = rows.len();
    for i in 7..n.saturating_sub(4) {
        let (left, right) = rows[i];
        let (Some(axis), Some(old_axis)) = (full(&neg, left), full(&neg, right)) else { continue };
        let (a1, o1) = (group(left, &axis, 1), group(right, &old_axis, 1));
        if a1 == o1 { continue; }
        let (Some(upper), Some(old_upper)) = (full(&mtc, rows[i - 1].0), full(&mtc, rows[i - 1].1)) else { continue };
        let (u1, ou1) = (group(rows[i - 1].0, &upper, 1), group(rows[i - 1].1, &old_upper, 1));
        if u1 != o1 || ou1 != a1 { continue; }
        if *rows[i + 1].0 != cs(&format!("c.le.s {}, {}", st(a1), st(u1))) || *rows[i + 1].1 != cs(&format!("c.le.s {}, {}", st(o1), st(ou1))) { continue; }
        let call = full(&format!(r"jal ({IDENT})"), target[i - 5]);
        let second = arg_value("$a1", target[i - 6])?;
        let third = arg_value("$a2", target[i - 4])?;
        let (Some(call), Some(second), Some(third)) = (call, second, third) else { continue };
        if rows[i - 6..i - 1].iter().any(|(a, b)| a != b) { continue; }
        let mul = format!(r"mul\.s {}, {}, ({FPR})", esc(a1), esc(a1));
        for j in i + 4..(i + 150).min(n.saturating_sub(2)) {
            let product = full(&mul, target[j]);
            let load = full(&load_p, target[j + 1]);
            let (Some(product), Some(load)) = (product, load) else { continue };
            if rows[j + 1].0 != rows[j + 1].1 { continue; }
            let scale = literal_at(target, j - 2)?;
            let subtract = full(&format!(r"sub\.s ({FPR}), {}, {}", esc(a1), esc(group(target[j + 1], &load, 1))), target[j + 2]);
            let (Some(scale), Some(subtract)) = (scale, subtract) else { continue };
            let (p1, s1) = (group(target[j], &product, 1), group(target[j + 2], &subtract, 1));
            if scale.0 == p1 && *target[j - 1] == cs("nop") && rows[j - 3..j].iter().all(|(a, b)| a == b)
                && *rows[j].1 == cs(&format!("mul.s {}, {}, {}", st(o1), st(o1), st(p1)))
                && *rows[j + 2].1 == cs(&format!("sub.s {}, {}, {}", st(s1), st(o1), st(group(target[j + 1], &load, 1))))
            {
                result.insert((group(target[i - 5], &call, 1).to_vec(), second, third, integer(group(target[j + 1], &load, 2))?, scale.1, a1.to_vec()));
            }
        }
    }
    Some(result)
}

/// `staged_variants(source, name, rows, *, header='')`.
pub fn staged_variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let aligned: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (&r[1], &r[2])).collect();
    let target: Vec<&Text> = aligned.iter().map(|r| r.0).collect();
    let demanded = staged_phase_witnesses(&aligned, &target)?;
    if demanded.is_empty() { return Some(vec![]); }
    let guarded = matched_guard_holders(&aligned, &target)?;
    let Some(s) = setup(source, name, header, false)? else { return Some(vec![]) };
    let (part, flow) = (&s.part, &s.flow);
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let mut donors: Vec<((i128, Option<i128>), Vec<Caps>)> = vec![];
    for m in finditer(&re_m(&donor_re()), c, part.opening + 1, part.end) {
        if let Some(f) = field(group(c, &m, 2), prefix)? {
            let key = (f.1, bits(group(c, &m, 3))?);
            match donors.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(m),
                None => donors.push((key, vec![m])),
            }
        }
    }
    let mut holders: Vec<((i128, Option<i128>), Caps, Text)> = vec![];
    for (key, matches) in &donors {
        let held: &[Option<Text>] = match key.1 { Some(b) => guarded.get(&(key.0, b)).map_or(&[], |v| v.as_slice()), None => &[] };
        if matches.len() != held.len() { continue; }
        for (m, r) in matches.iter().zip(held) {
            if let Some(r) = r { holders.push((*key, m.clone(), r.clone())); }
        }
    }
    let staged_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*({IDENT})\s*\*=\s*({LIT})\s*;\s*{IDENT}\s*=\s*\(\(\s*\3\s*-\s*\1\s*\)\s*\*\s*{LIT}\)\s*\+\s*\1;"
    ));
    let mut result: Vec<(String, Text)> = vec![];
    for start in finditer(&re_m(&start_re()), c, part.opening + 1, part.end) {
        let (ss, se) = (start[0].unwrap(), start[1].unwrap());
        let old = group(c, &start, 1);
        let scale = search_in(&staged_re, c, se, (se + 4096).min(part.end));
        let Some(scale) = scale else { continue };
        if !flow.names.contains(old) || group(c, &scale, 3) != old || group(c, &scale, 1) == old { continue; }
        let Some(f) = field(group(c, &scale, 2), prefix)? else { continue };
        let b = bits(group(c, &scale, 4))?;
        let (second, third) = (integer(group(c, &start, 4))?, integer(group(c, &start, 5))?);
        let sce = scale[1].unwrap();
        let body = slice(c, ss, sce);
        if has_macro(&s.macros, body) || comment_or_hash(slice(source, ss, sce)) { continue; }
        let axis_at = span(&start, 1).0;
        let Some(entry) = at_index(flow, axis_at) else { continue };
        if !safe_region(flow, old, ss, sce, entry) { continue; }
        let fallback = re(&format!(r"\b{}\s*=\s*{}\(\s*{}\s*,\s*{NUMBER}\s*,\s*{NUMBER}\s*\)", st(old), st(group(c, &start, 2)), st(group(c, &start, 3))));
        if fallback.search(body, 0).is_none() { continue; }
        for (_, donor, register) in &holders {
            let carry = group(c, donor, 1);
            let Some(b) = b else { continue };
            let key = (group(c, &start, 2).to_vec(), second, third, f.1, b, register.clone());
            if donor[1].unwrap() >= ss || !demanded.contains(&key) || !flow.names.contains(carry) || s.macros.contains(carry)
                || re(&format!(r"\b{}\b", st(carry))).search(body, 0).is_some() { continue; }
            let d = decl_of(&s, carry).start;
            if !(in_scope(part, d, ss) && in_scope(part, d, sce)) || !flow.dead(carry, axis_at) { continue; }
            let changes: Vec<(usize, usize, Text)> = refs(part, decl_of(&s, old)).into_iter()
                .filter(|u| ss <= u.0 && u.0 < sce).map(|u| (u.0, u.1, carry.to_vec())).collect();
            let candidate = (FAMILY.to_string(), edit(source, &changes));
            if !result.contains(&candidate) { result.push(candidate); }
            if result.len() == 3 { return Some(result); }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    let which = match name {
        "sampled_phase_axis_stage.variants" => 0,
        "sampled_phase_axis_stage.staged_variants" => 1,
        _ => return None,
    };
    if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
    let header = if a.len() == 4 { text(a[3]) } else { vec![] };
    let mut rows: Vec<[Text; 3]> = vec![];
    for item in items(a[2]) {
        if !item.starts_with('[') { return Some("ni".into()); }
        let parts = items(item);
        if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
        rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
    }
    let (s, n) = (text(a[0]), text(a[1]));
    let r = if which == 0 { variants(&s, &n, &rows, &header) } else { staged_variants(&s, &n, &rows, &header) };
    Some(match r {
        Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
        None => "ni".into(),
    })
}
