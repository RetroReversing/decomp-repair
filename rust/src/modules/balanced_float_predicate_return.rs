//! balanced_float_predicate_return.py: pair an earlier integer predicate stage with a later saved float return.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, a code constant beyond 2^100 and a function nested too deeply for the flow
//! analysis are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, refs, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "balanced_float_predicate_return";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

/// `_bits(target, index, register)`; outer `None` where Python raises (or the constant is beyond 2^100).
pub fn bits(target: &[(usize, &Text)], index: usize, register: &str) -> Option<Option<i128>> {
    if index < 4 || *target[index - 2].1 != cs(&format!("mtc1 $at, {register}")) || *target[index - 1].1 != cs("nop") { return Some(None); }
    let (hi, lo) = (target[index - 4].1, target[index - 3].1);
    let (Some(u), Some(l)) = (full(&format!(r"lui \$at, ({NUMBER})"), hi), full(&format!(r"ori \$at, \$at, ({NUMBER})"), lo)) else { return Some(None) };
    let (u, l) = (integer(group(hi, &u, 1))?, integer(group(lo, &l, 1))?);
    if !(0..1i128 << 100).contains(&u) { return None; }
    Some(Some((u << 16) | l))
}

/// `_earlier(rows, target)` as a list of (index, saved register, bits).
fn earlier(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, Text, i128)>> {
    let cmp_p = format!(r"c\.le\.s ({SAVED}), ({FPR})");
    let mut out = vec![];
    for i in 0..target.len() {
        let (start, op) = target[i];
        let Some(mt) = full(&cmp_p, op) else { continue };
        let (value, bound) = (group(op, &mt, 1).to_vec(), st(group(op, &mt, 2)));
        let b = match bits(target, i, &bound)? { Some(b) if b != 0 && b & 0x80000000 == 0 => b, _ => continue };
        let hi = (i + 13).min(target.len().saturating_sub(7));
        for j in i + 5..hi {
            let (index, op2) = target[j];
            let Some(rev) = full(&format!(r"c\.le\.s ({FPR}), {}", st(&escape(&value))), op2) else { continue };
            if group(op2, &rev, 1) != &bound.chars().collect::<Vec<_>>()[..] { continue; }
            if bits(target, j, &st(group(op2, &rev, 1)))? != Some(b | 0x80000000) { continue; }
            let following: Vec<&Text> = target[j + 1..j + 8].iter().map(|t| t.1).collect();
            let want_tail = ["xori $v1, $v1, 1", "move $v0, $zero", "xori $v0, $v0, 1", "or $v0, $v1, $v0"];
            if !(*following[0] == cs("addiu $v0, $zero, 1") && *following[1] == cs("nop") && following[2].starts_with(&cs("bc1t "))
                && following[3..].iter().zip(want_tail).all(|(a, w)| **a == cs(w))) { continue; }
            let other: Vec<&Text> = rows[index..=target[j + 7].0].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
            let agrees = rows[start][2] == *op && rows[index][2] == *op2;
            if agrees && other.len() > 4 && *other[1] == cs("nop") && *other[2] == cs("nop") && other[3].starts_with(&cs("bc1t ")) && *other[4] == cs("addiu $v0, $zero, 1") {
                out.push((index, value.clone(), b));
            }
        }
    }
    Some(out)
}

/// `_later(rows, target)` as a list of (index, saved register, call, offset).
fn later(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, Text, Text, i128)>> {
    let mut out = vec![];
    let call_p = format!(r"jal ({IDENT})");
    if target.len() < 7 { return Some(out); }
    for i in 2..target.len() - 4 {
        let (index, op) = target[i];
        let (Some(mv), Some(load)) = (full(&format!(r"mov\.s ({SAVED}), \$f0"), op), full(&format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))"), target[i - 1].1)) else { continue };
        if rows[index][0] == cs(" ") { continue; }
        let l = target[i - 1].1;
        let (register, saved) = (st(group(l, &load, 1)), st(group(op, &mv, 1)));
        if *target[i + 1].1 != cs(&format!("add.s {register}, {register}, {saved}")) { continue; }
        let end = target[(i + 8).min(target.len() - 1)].0;
        let following: Vec<&Text> = target[i + 2..(i + 9).min(target.len())].iter().map(|t| t.1).collect();
        let (w1, w2) = (cs(&format!("c.eq.s {saved}, $f0")), cs(&format!("swc1 {register}, {}{}", st(group(l, &load, 2)), st(group(l, &load, 3)))));
        if !(following.iter().any(|f| **f == w1) && following.iter().any(|f| **f == w2)) { continue; }
        let before = &target[i.saturating_sub(6)..i.saturating_sub(1).max(i.saturating_sub(6))];
        let call = before.iter().rev().find_map(|(_, o)| full(&call_p, o).map(|m| group(o, &m, 1).to_vec()));
        let neighbors: Vec<&Text> = rows[target[i - 1].0..=end].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let pat = format!(r"add\.s ({FPR}), \1, \$f0");
        if let Some(call) = call {
            if neighbors.iter().any(|o| full(&pat, o).is_some()) {
                out.push((index, group(op, &mv, 1).to_vec(), call, integer(group(l, &load, 2))?));
            }
        }
    }
    Some(out)
}

fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, Text, i128)>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let (e, l) = (earlier(rows, &target)?, later(rows, &target)?);
    let mut out = BTreeSet::new();
    for (begin, axis_register, b) in &e {
        for (end, return_register, call, offset) in &l {
            if begin < end && axis_register == return_register { out.insert((*b, call.clone(), *offset)); }
        }
    }
    Some(out)
}

fn can_reuse(flow: &Flow, declarations: &[(Text, Decl)], m: &Caps, old: &[char], new: &[char]) -> bool {
    let find = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    if !(flow.names.contains(old) && flow.names.contains(new) && old != new) { return false; }
    let (Some(nd), Some(od)) = (find(new), find(old)) else { return false };
    in_scope(&flow.part, nd.start, m[0].unwrap()) && flow.dead(new, span(m, 1).0)
        && refs(&flow.part, od).len() == 3
        && flow.nodes.iter().filter(|n| n.defines.contains(old) && n.start >= od.end).count() == 1
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = evidence(rows)?;
    let vis = if witness.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let floats = typed_locals(&part, r"(?:f32|float)");
    let ints = typed_locals(&part, r"(?:s32|int)");
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(&floats, &n).is_some_and(|o| m[0].unwrap() == o.1) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
            match declarations.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = d, None => declarations.push((n, d)) }
        }
    }
    let decls: Vec<Decl> = declarations.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let new_flag = fresh(source, header, "repair_first_inverted");
    let lit = r"\d+\.\d+[fF]";
    let predicates = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({lit})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*^([ \t]*)({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\(\(\s*\5\s*\^\s*1\)\s*\|\s*(\(\s*\1\s*\^\s*1\))\s*\)\s*[!=]=\s*0\s*\)"
    ));
    let early = finditer(&predicates, c, part.opening + 1, part.end);
    let ret = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*(\*[^;={{}}\n]+?)\s*=\s*\(f32\)\s*\(\(\3\)\s*\+\s*\1\);\s*if\s*\(\s*\1\s*==\s*0\.0[fF]\s*\)"
    ));
    let prefix = slice(c, 0, part.opening);
    let idents = |a: usize, b: usize| -> Vec<Text> { let w = slice(c, a, b); re(IDENT).find_all(w).iter().map(|id| group(w, id, 0).to_vec()).collect() };
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&ret, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let f = field(group(c, &m, 3), prefix)?;
        let m_ids = idents(ms, me);
        let Some(f) = f else { continue };
        if m_ids.iter().any(|i| macros.contains(i)) { continue; }
        let old = group(c, &m, 1);
        for guard in &early {
            let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
            let (axis, first, second) = (group(c, guard, 2), group(c, guard, 1), group(c, guard, 5));
            if ge >= ms || !can_reuse(&flow, &declarations, &m, old, axis) { continue; }
            let (Some(fi), Some(se)) = (local(&ints, first), local(&ints, second)) else { continue };
            if first == second { continue; }
            if !(in_scope(&part, fi.1, gs) && in_scope(&part, se.1, gs)) { continue; }
            if idents(gs, ge).iter().any(|i| macros.contains(i)) || m_ids.iter().any(|i| i == axis) { continue; }
            let limit = group(c, guard, 3);
            let digits = st(&limit[..limit.len() - 1]);
            if !digits.is_ascii() { return None; }
            let x: f64 = digits.parse().ok()?;
            if x.is_finite() && (x as f32).is_infinite() { continue; }
            let b = (x as f32).to_bits() as i128;
            if !witness.contains(&(b, group(c, &m, 2).to_vec(), f.1)) { continue; }
            if [axis, old, first, second].iter().any(|l| re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{}\b", st(l))).search(&context, 0).is_some()) { continue; }
            let position = fi.1;
            let line = source[..position].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
            let indent = &source[line..position];
            if indent.iter().any(|ch| !py_isspace(*ch)) { continue; }
            let (pad_at, inv) = (span(guard, 4), span(guard, 6));
            let ind = st(indent);
            let mut edits: Vec<Edit> = vec![
                (position, position, cs(&format!("{} {new_flag};\n{ind}", st(&fi.0)))),
                (pad_at.0, pad_at.0, cs(&format!("{}{new_flag} = {} ^ 1;\n", st(group(c, guard, 4)), st(first)))),
                (inv.0, inv.1, cs(&new_flag)),
            ];
            let od = declarations.iter().find(|(k, _)| k == old).map(|(_, d)| d)?;
            edits.extend(refs(&part, od).iter().map(|u| (u.0, u.1, axis.to_vec())));
            proposals.push((FAMILY.to_string(), edit(source, &edits)));
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "balanced_float_predicate_return.variants" => {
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
