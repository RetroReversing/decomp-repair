//! balanced_projection_scale.py: stage a projection scale in its exhausted saved local and balance a predicate delay slot.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, a code constant beyond 2^100, non-ASCII digits in a float literal and a
//! function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_float_predicate_return::bits;
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "balanced_projection_scale";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }

/// `_float_bits(literal)`: outer `None` where Python's `float()` accepts non-ASCII digits (left to Python), inner `None` for OverflowError.
fn float_bits(literal: &[char]) -> Option<Option<i128>> {
    let digits = st(&literal[..literal.len() - 1]);
    if !digits.is_ascii() { return None; }
    let x: f64 = digits.parse().ok()?;
    if x.is_finite() && (x as f32).is_infinite() { return Some(None); }
    Some(Some((x as f32).to_bits() as i128))
}

/// `_earlier(rows, target, same_comparisons=False)` as a list of (index, saved register, bits).
pub fn earlier(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, Text, i128)>> {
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
            if bits(target, j, &st(group(op2, &rev, 1)))? != Some(b | 0x80000000) { continue; }
            let following: Vec<&Text> = target[j + 1..j + 8].iter().map(|t| t.1).collect();
            let want_tail = ["xori $v1, $v1, 1", "move $v0, $zero", "xori $v0, $v0, 1", "or $v0, $v1, $v0"];
            if !(*following[0] == cs("addiu $v0, $zero, 1") && *following[1] == cs("nop") && following[2].starts_with(&cs("bc1t "))
                && following[3..].iter().zip(want_tail).all(|(a, w)| **a == cs(w))) { continue; }
            let other: Vec<&Text> = rows[index..=target[j + 7].0].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
            let agrees = match full(&cmp_p, &rows[start][2]) {
                Some(c) => full(&format!(r"c\.le\.s {FPR}, {}", st(&escape(group(&rows[start][2], &c, 1)))), &rows[index][2]).is_some(),
                None => false,
            };
            if agrees && other.len() > 4 && *other[1] == cs("nop") && *other[2] == cs("nop") && other[3].starts_with(&cs("bc1t ")) && *other[4] == cs("addiu $v0, $zero, 1") {
                out.push((index, value.clone(), b));
            }
        }
    }
    Some(out)
}

/// `_late(rows, target)` as a list of (index, call, bits, offset).
fn late(rows: &[[Text; 3]], target: &[(usize, &Text)]) -> Option<Vec<(usize, Text, i128, i128)>> {
    let scale_p = format!(r"mul\.s ({SAVED}), ({SAVED}), ({FPR})");
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})\(\$\w+\)");
    let call_p = format!(r"jal ({IDENT})");
    let mut out = vec![];
    if target.len() < 11 { return Some(out); }
    for i in 8..target.len() - 2 {
        let (index, op) = target[i];
        let (Some(scale), Some(load), Some(call)) = (full(&scale_p, op), full(&load_p, target[i + 1].1), full(&call_p, target[i - 8].1)) else { continue };
        let (holder, value, bound) = (st(group(op, &scale, 1)), st(group(op, &scale, 2)), st(group(op, &scale, 3)));
        let product = format!("mul.s $f0, {holder}, $f0");
        if holder == value || *target[i - 5].1 != cs(&product) { continue; }
        let b = bits(target, i, &bound)?;
        let lreg = group(target[i + 1].1, &load, 1);
        let sub = full(&format!(r"sub\.s ({FPR}), {}, {}", st(&escape(&cs(&holder))), st(&escape(lreg))), target[i + 2].1);
        let (Some(b), Some(sub)) = (b, sub) else { continue };
        if b == 0 || b & 0x80000000 != 0 { continue; }
        let scratch = st(group(target[i + 2].1, &sub, 1));
        if rows[index][2] != cs(&format!("mul.s {scratch}, {value}, {bound}")) || rows[target[i + 1].0][2] != *target[i + 1].1 { continue; }
        let end = target[i + 2].0;
        let candidate: Vec<&Text> = rows[index..=end].iter().map(|r| &r[2]).filter(|r| !r.is_empty()).collect();
        let n = candidate.len();
        if n >= 2 && *candidate[n - 2] == cs(&product) && *candidate[n - 1] == cs(&format!("sub.s {scratch}, {scratch}, {}", st(lreg))) {
            out.push((index, group(target[i - 8].1, &call, 1).to_vec(), b, integer(group(target[i + 1].1, &load, 2))?));
        }
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let early = earlier(rows, &target)?;
    let late = late(rows, &target)?;
    let mut wits: BTreeSet<(i128, Text, i128, i128)> = BTreeSet::new();
    for (start, _, bound) in &early {
        for (finish, call, b, offset) in &late {
            if start < finish { wits.insert((*bound, call.clone(), *b, *offset)); }
        }
    }
    let vis = if wits.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let ints = typed_locals(&part, r"(?:s32|int)");
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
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
    let lit = r"\d+\.\d+[fF]";
    let predicates = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({lit})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*^([ \t]*)({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\(\(\s*\5\s*\^\s*1\)\s*\|\s*(\(\s*\1\s*\^\s*1\))\s*\)\s*[!=]=\s*0\s*\)"
    ));
    let guards = finditer(&predicates, c, part.opening + 1, part.end);
    let flag = fresh(source, header, "repair_guard_fold_bits");
    // groups: 1 holder 2 acc1 3 acc2 4 call 5 pad 6 old 7 load 8 result 9 formula 10 scale 11 value 12 factor 13 store
    let projection = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\*[^;{{}}\n]+;\s*({IDENT})\s*\+=\s*\(\s*\1\s*\*\s*{IDENT}\([^;{{}}\n]+\)\s*\);\s*({IDENT})\s*\+=\s*\(\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*\);\n([ \t]*)({IDENT})\s*=\s*(\*[^;{{}}\n]+);\s*({IDENT})\s*=\s*(\(\(\((({IDENT})\s*\*\s*(\d+\.\d+[fF]))\)\s*-\s*\6\)\s*\*\s*\d+\.\d+[fF]\)\s*\+\s*\6)\s*;\s*(\*[^;={{}}\n]+)\s*=\s*\9\s*;"
    ));
    let prefix = slice(c, 0, part.opening);
    let idents = |a: usize, b: usize| -> Vec<Text> { let w = slice(c, a, b); re(IDENT).find_all(w).iter().map(|id| group(w, id, 0).to_vec()).collect() };
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&projection, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let g = |k: usize| group(c, &m, k);
        let (holder, value, old, result) = (g(1), g(11), g(6), g(8));
        let six: BTreeSet<&[char]> = [holder, value, old, result, g(2), g(3)].into_iter().collect();
        if six.len() != 6 { continue; }
        let Some(fld) = field(g(7), prefix)? else { continue };
        if field(g(13), prefix)? != Some(fld.clone()) { continue; }
        let locals = [holder, value, old, result];
        if !locals.iter().all(|l| local(&floats, l).is_some_and(|o| in_scope(&part, o.1, ms))) { continue; }
        let m_ids = idents(ms, me);
        if m_ids.iter().any(|i| macros.contains(i)) || !flow.names.contains(holder) { continue; }
        if !flow.dead(holder, span(&m, 6).0) { continue; }
        let factor = float_bits(g(12))?;
        for guard in guards.iter().rev() {
            let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
            let (first, second) = (group(c, guard, 1), group(c, guard, 5));
            if ge >= ms || first == second { continue; }
            if ![first, second].iter().all(|l| local(&ints, l).is_some_and(|o| in_scope(&part, o.1, gs))) { continue; }
            if idents(gs, ge).iter().any(|i| macros.contains(i)) { continue; }
            let limit = float_bits(group(c, guard, 3))?;
            let (Some(limit), Some(factor)) = (limit, factor) else { continue };
            if !wits.contains(&(limit, g(4).to_vec(), factor, fld.1)) { continue; }
            if [holder, value, old, result, first, second].iter().any(|l| re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{}\b", st(l))).search(&context, 0).is_some()) { continue; }
            let fi = local(&ints, first).unwrap();
            let position = fi.1;
            let line = source[..position.min(source.len())].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
            let indent = &source[line..position];
            if indent.iter().any(|ch| !crate::scan::py_isspace(*ch)) { continue; }
            let scale = format!("({})", st(g(10)));
            let formula_s = st(g(9));
            let formula = formula_s.replacen(&scale, &st(holder), 1);
            let (fs, _) = span(&m, 13);
            let _ = fs;
            let (_, store_end) = span(&m, 13);
            let store_at = (store_end..me).find(|&p| c[p..].starts_with(g(9)))?;
            let pad_at = span(guard, 4);
            let inv = span(guard, 6);
            let (mp, _) = span(&m, 5);
            let (fa, fb) = span(&m, 9);
            let ind = st(indent);
            let edits: Vec<Edit> = vec![
                (position, position, cs(&format!("{} {flag};\n{ind}", st(&fi.0)))),
                (pad_at.0, pad_at.0, cs(&format!("{}{flag} = {} ^ 1;\n", st(group(c, guard, 4)), st(first)))),
                (inv.0, inv.1, cs(&flag)),
                (mp, mp, cs(&format!("{}{} = {};\n", st(g(5)), st(holder), st(g(10))))),
                (fa, fb, cs(&formula)),
                (store_at, store_at + g(9).len(), cs(&formula)),
            ];
            proposals.push((FAMILY.to_string(), edit(source, &edits)));
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "balanced_projection_scale.variants" => {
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
