//! balanced_predicate_projection.py: balance an earlier float predicate with a carried, proven-zero projection accumulator.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, a code constant beyond 2^100, non-ASCII digits in a float literal and a
//! function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::balanced_projection_scale::earlier;
use super::clamp_return_local::field;
use super::compiler_phase_repairs::fresh;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{escaped, in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "balanced_predicate_projection";
pub const SUBTRACT: &str = "carried_zero_global_subtract";
pub const SECOND: &str = "carried_zero_second_projection";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const CARRY: &str = r"mtc1 (\$s[0-7]|\$fp), (\$f\d+)";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn cstr(t: &str) -> Text { t.chars().collect() }

/// Every group of a full match as text (group 0 first); `None` for a group that took no part.
fn groups(t: &[char], m: &Caps) -> Vec<Option<Text>> {
    (0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => Some(t[a..b].to_vec()), _ => None }).collect()
}
fn fm(p: &str, t: &[char]) -> Option<Vec<Text>> {
    let m = full(p, t)?;
    Some(groups(t, &m).into_iter().map(|g| g.unwrap_or_default()).collect())
}

fn float_bits(literal: &[char]) -> Option<Option<i128>> {
    let digits = st(&literal[..literal.len() - 1]);
    if !digits.is_ascii() { return None; }
    let x: f64 = digits.parse().ok()?;
    if x.is_finite() && (x as f32).is_infinite() { return Some(None); }
    Some(Some((x as f32).to_bits() as i128))
}

/// `_subtraction_evidence(rows)`.
fn subtraction_evidence(rows: &[[Text; 3]]) -> BTreeSet<Text> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let global_p = format!(r"lwc1 ({FPR}), %lo\(({IDENT})\)\(\$at\)");
    let mut out = BTreeSet::new();
    if target.len() < 5 { return out; }
    for i in 1..target.len() - 3 {
        let (position, op) = target[i];
        let (Some(carry), Some(candidate)) = (fm(CARRY, op), fm(CARRY, &rows[position][2])) else { continue };
        if carry[1] == candidate[1] || carry[2] != candidate[2] { continue; }
        let earlier_rows = &target[i.saturating_sub(4)..i];
        let mut load = None;
        for (row, line) in earlier_rows.iter().rev() {
            if **line == rows[*row][2] {
                if let Some(m) = fm(&global_p, line) { load = Some(m); break; }
            }
        }
        let Some(load) = load else { continue };
        let (gpr, register, scratch) = (st(&carry[1]), st(&carry[2]), st(&load[1]));
        if register == scratch { continue; }
        let want = [cs("nop"), cs(&format!("sub.s {register}, {register}, {scratch}")), cs(&format!("mfc1 {gpr}, {register}"))];
        if !(0..3).all(|k| *target[i + 1 + k].1 == want[k]) { continue; }
        let right = [cs("nop"), cs(&format!("sub.s {scratch}, {register}, {scratch}")), cs(&format!("mfc1 {gpr}, {scratch}"))];
        if (0..3).all(|k| rows[target[i + 1 + k].0][2] == right[k]) { out.insert(load[2].clone()); }
    }
    out
}

/// `_evidence(rows)`; `None` where Python raises.
fn evidence(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, i128, Text)>> {
    let target: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (i, &r[1])).collect();
    let by_row: BTreeMap<usize, usize> = target.iter().enumerate().map(|(n, (row, _))| (*row, n)).collect();
    let field_p = format!(r"lwc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let call_p = format!(r"jal ({IDENT})");
    let mut result = BTreeSet::new();
    for (compare, axis, bits) in earlier(rows, &target)? {
        let start = by_row[&compare];
        let axis_s = st(&axis);
        let mut load = None;
        for (row, op) in target[start.saturating_sub(24)..start].iter().rev() {
            if let Some(m) = fm(&field_p, op) {
                if m[1] == axis {
                    if let Some(other) = fm(&field_p, &rows[*row][2]) {
                        if other[2..] == m[2..] { load = Some(m); break; }
                    }
                }
            }
        }
        let Some(load) = load else { continue };
        for i in start + 8..(start + 30).min(target.len()) {
            let (index, op) = target[i];
            let Some(call) = fm(&call_p, op) else { continue };
            if rows[index][2] != *op { continue; }
            let following = &target[(i + 1).min(target.len())..(i + 10).min(target.len())];
            for (j, (row, line)) in following.iter().take(4).enumerate() {
                if **line != cs(&format!("mul.s $f0, {axis_s}, $f0")) { continue; }
                let candidate_product = full(&format!(r"mul\.s \$f0, ({FPR}), \$f0"), &rows[*row][2]);
                let tail = &following[j + 1..];
                if candidate_product.is_none() || tail.is_empty() { continue; }
                let Some(register) = fm(CARRY, tail[0].1) else { continue };
                let r0 = &rows[tail[0].0][2];
                if !r0.is_empty() && !r0.starts_with(&cs("mtc1 $zero, ")) { continue; }
                let (gpr, fp) = (st(&register[1]), st(&register[2]));
                let expected: BTreeSet<&Text> = tail.iter().map(|(_, op)| *op).collect();
                let (a, b) = (cs(&format!("add.s {fp}, {fp}, $f0")), cs(&format!("mfc1 {gpr}, {fp}")));
                let candidate: Vec<&Text> = tail.iter().map(|(p, _)| &rows[*p][2]).collect();
                let add_p = format!(r"add\.s \$f0, \$f0, {FPR}");
                if expected.contains(&a) && expected.contains(&b)
                    && candidate.iter().any(|l| full(&add_p, l).is_some())
                    && candidate.iter().any(|l| **l == cs(&format!("mfc1 {gpr}, $f0")))
                {
                    result.insert((bits, integer(&load[2])?, call[1].clone()));
                }
            }
        }
    }
    Some(result)
}

/// `_projection_transfers(rows)`: (row, callee, product register, carry register, immediate zero).
fn projection_transfers(rows: &[[Text; 3]]) -> Vec<(usize, Text, Text, Text, bool)> {
    let call_p = format!(r"jal ({IDENT})");
    let product_p = format!(r"mul\.s \$f0, ({FPR}), \$f0");
    let field_p = format!(r"lwc1 ({FPR}), ({NUMBER})\((\$\w+)\)");
    let zero_p = format!(r"mtc1 \$zero, ({FPR})");
    let mut out = vec![];
    for at in 0..rows.len() {
        let (op, other) = (&rows[at][1], &rows[at][2]);
        let Some(call) = fm(&call_p, op) else { continue };
        if op != other { continue; }
        for offset in at + 1..(at + 4).min(rows.len()) {
            let (left, right) = (&rows[offset][1], &rows[offset][2]);
            let Some(product) = fm(&product_p, left) else { continue };
            if left != right { continue; }
            let after = &rows[offset + 1..(offset + 6).min(rows.len())];
            let mut tail: Vec<&[Text; 3]> = after.iter().take(4).collect();
            if after.len() == 5 && after[3][1] == after[3][2] {
                if let Some(load) = fm(&field_p, &after[3][1]) {
                    if load[1] == cstr("$f12") { tail = vec![&after[0], &after[1], &after[2], &after[4]]; }
                }
            }
            if tail.len() != 4 { break; }
            let Some(carry) = fm(CARRY, &tail[0][1]) else { break };
            let (gpr, register) = (st(&carry[1]), st(&carry[2]));
            let expected = [carry[0].clone(), cs("nop"), cs(&format!("add.s {register}, {register}, $f0")), cs(&format!("mfc1 {gpr}, {register}"))];
            if !(0..4).all(|k| tail[k][1] == expected[k]) { break; }
            let actual: Vec<&Text> = tail.iter().map(|r| &r[2]).collect();
            if (0..4).all(|k| *actual[k] == expected[k]) {
                out.push((at, call[1].clone(), product[1].clone(), cstr(&gpr), false));
            } else if let Some(zero) = fm(&zero_p, actual[0]) {
                if *actual[1] == cs("nop") && *actual[2] == cs(&format!("add.s $f0, $f0, {}", st(&zero[1]))) && *actual[3] == cs(&format!("mfc1 {gpr}, $f0")) {
                    out.push((at, call[1].clone(), product[1].clone(), cstr(&gpr), true));
                }
            }
            break;
        }
    }
    out
}

/// `_adjacent_evidence(rows)`.
fn adjacent_evidence(rows: &[[Text; 3]]) -> BTreeSet<(Text, Text)> {
    let t = projection_transfers(rows);
    let mut out = BTreeSet::new();
    for w in t.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        if second.4 && !first.4 && first.1 != second.1 && first.2 == second.2 && first.3 != second.3 && second.0 - first.0 <= 12 {
            out.insert((first.1.clone(), second.1.clone()));
        }
    }
    out
}

pub struct Union {
    pub start: usize,
    pub bits: Text,
    pub number: Text,
    pub name: Text,
}

fn statement(flow: &Flow, index: usize) -> Text {
    let n = &flow.nodes[index];
    strip(slice(&flow.part.clean, n.start, n.end)).to_vec()
}

/// `_prior_references(flow, parents, index, name, ignore)`.
fn prior_references(flow: &Flow, parents: &[BTreeSet<usize>], index: usize, name: &[char], ignore: Option<&str>) -> Option<BTreeSet<usize>> {
    if flow.entry == Some(index) { return None; }
    let mut pending: Vec<usize> = parents[index].iter().copied().collect();
    let (mut seen, mut hits) = (BTreeSet::new(), BTreeSet::new());
    let reference = re(&format!(r"\b{}\b", st(name)));
    while let Some(node_index) = pending.pop() {
        if node_index == index { return None; }
        if !seen.insert(node_index) { continue; }
        let stmt = statement(flow, node_index);
        if reference.search(&stmt, 0).is_some() && !ignore.is_some_and(|p| full(p, &stmt).is_some()) {
            hits.insert(node_index);
        } else {
            if flow.entry == Some(node_index) || parents[node_index].is_empty() { return None; }
            pending.extend(parents[node_index].iter().copied());
        }
    }
    Some(hits)
}

/// `_known_zero(flow, parents, index, expression, unions, pointer_parameters)`.
pub fn known_zero(flow: &Flow, parents: &[BTreeSet<usize>], index: usize, expression: &[char], unions: &[(Text, Union)], pointer_parameters: &BTreeSet<Text>) -> bool {
    if full(r"0\.0[fF]", expression).is_some() { return true; }
    let Some(member) = fm(&format!(r"({IDENT})\s*\.\s*({IDENT})"), expression) else { return false };
    let Some((_, union)) = unions.iter().find(|(k, _)| *k == member[1]) else { return false };
    if union.number != member[2] || escaped(flow.part.body(), &union.name) || !in_scope(&flow.part, union.start, flow.nodes[index].start) { return false; }
    let (un, nu, bi) = (st(&union.name), st(&union.number), st(&union.bits));
    let read = format!(r"{IDENT}\s*=\s*{un}\s*\.\s*{nu}\s*;");
    let writes = match prior_references(flow, parents, index, &union.name, Some(&read)) { Some(w) if !w.is_empty() => w, _ => return false };
    let zero = format!(r"(?:0[uU]?|\((?:u32|unsigned\s+int)\)\s*({IDENT})\s*&\s*~\((?:u32|unsigned\s+int)\)\s*\1)");
    let assign = format!(r"{un}\s*\.\s*{bi}\s*=\s*{zero}\s*;");
    for write in writes {
        let stmt = statement(flow, write);
        let Some(m) = full(&assign, &stmt) else { return false };
        if let (Some(a), Some(b)) = (m[2], m[3]) {
            if !pointer_parameters.contains(&stmt[a..b]) { return false; }
        }
    }
    true
}

fn positive_zero(flow: &Flow, parents: &[BTreeSet<usize>], projection: usize, acc: &[char], unions: &[(Text, Union)], pointer_parameters: &BTreeSet<Text>) -> bool {
    let refs = match prior_references(flow, parents, projection, acc, None) { Some(r) if !r.is_empty() => r, _ => return false };
    for index in refs {
        let stmt = statement(flow, index);
        let Some(m) = full(&format!(r"{}\s*=\s*(.+?)\s*;", st(acc)), &stmt) else { return false };
        if !known_zero(flow, parents, index, group(&stmt, &m, 1), unions, pointer_parameters) { return false; }
    }
    true
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witness = evidence(rows)?;
    let subtract_globals = subtraction_evidence(rows);
    let adjacent = adjacent_evidence(rows);
    let vis = if !witness.is_empty() || !subtract_globals.is_empty() || !adjacent.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let body = part.body();
    if re(r"\b(?:setjmp|longjmp|asm|__asm__)\b").search(body, 0).is_some() { return Some(vec![]); }
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\b(?:f32|u32|s32)\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let c = &part.clean;
    let prefix = slice(c, 0, part.opening);
    let signature = re(&format!(r"\b{}\s*\(([^;{{}}]*)\)\s*$", st(&escape(name)))).search(prefix, 0);
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let mut pointer_parameters: BTreeSet<Text> = BTreeSet::new();
    if let Some(sig) = signature {
        for arg in group(prefix, &sig, 1).split(|&ch| ch == ',') {
            if let Some(p) = fm(&format!(r"\s*(?:void|char)\s*\*\s*({IDENT})\s*"), arg) {
                if !macros.contains(&p[1]) && re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}]*\b{}\b", st(&p[1]))).search(body, 0).is_none() {
                    pointer_parameters.insert(p[1].clone());
                }
            }
        }
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let ints = typed_locals(&part, r"(?:s32|int)");
    let mut decls: Vec<Decl> = vec![];
    for m in finditer(&re(&format!(r"\b(float|f32)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        if local(&floats, group(c, &m, 2)).is_some_and(|o| m[0].unwrap() == o.1) {
            decls.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) });
        }
    }
    let mut unions: Vec<(Text, Union)> = vec![];
    let union_re = re(&format!(
        r"\bunion\s*\{{\s*(?:u32|unsigned\s+int)\s+({IDENT})\s*;\s*(?:f32|float)\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    for m in finditer(&union_re, c, part.opening + 1, part.end) {
        let u = Union { start: m[0].unwrap(), bits: group(c, &m, 1).to_vec(), number: group(c, &m, 2).to_vec(), name: group(c, &m, 3).to_vec() };
        match unions.iter_mut().find(|(k, _)| *k == u.name) { Some(slot) => slot.1 = u, None => unions.push((u.name.clone(), u)) }
    }
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let mut parents: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flow.nodes.len()];
    for (index, node) in flow.nodes.iter().enumerate() {
        for child in &node.successors { parents[*child].insert(index); }
    }
    let mut indices: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, node) in flow.nodes.iter().enumerate() { indices.insert(node.start, i); }
    let folded = fresh(source, header, "repair_early_fold");
    let union_names = |extra: &[&[char]]| -> Vec<Text> {
        let mut v: Vec<Text> = extra.iter().map(|e| e.to_vec()).collect();
        v.extend(unions.iter().map(|(k, _)| k.clone()));
        v
    };
    let lit = r"\d+\.\d+[fF]";
    let predicates = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(({IDENT})\s*<=\s*({lit})\)\)\s*\{{\s*\1\s*=\s*(?:\(unsigned\s+int\)\s*)?0\s*;\s*\}}\s*^([ \t]*)({IDENT})\s*=\s*1\s*;\s*if\s*\(!\(\2\s*>=\s*\(-\3\)\)\)\s*\{{\s*\5\s*=\s*0\s*;\s*\}}\s*if\s*\(\(\(\s*\5\s*\^\s*1\)\s*\|\s*(\(\s*\1\s*\^\s*1\))\s*\)\s*[!=]=\s*0\s*\)"
    ));
    // groups: 1 acc 2 initial 3 axis 4 call
    let projection_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*(=\s*0\.0[fF]\s*\+)\s*\(\s*({IDENT})\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*\)\s*;"
    ));
    let load_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(\*[^;{{}}\n]+)\s*;[\s]*$"));
    let mut proposals: Vec<(String, Text)> = vec![];
    for guard in finditer(&predicates, c, part.opening + 1, part.end) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let (first, second, axis) = (group(c, &guard, 1), group(c, &guard, 5), group(c, &guard, 2));
        if first == second || !([first, second].iter().all(|f| local(&ints, f).is_some_and(|o| in_scope(&part, o.1, gs)) && !escaped(body, f))) { continue; }
        let lo = (part.opening + 1).max(gs.saturating_sub(160));
        let load = if lo > gs { None } else { finditer(&load_re, c, lo, gs).into_iter().next() };
        let fld = match load {
            Some(l) if group(c, &l, 1) == axis => field(group(c, &l, 2), prefix)?,
            _ => None,
        };
        let Some(fld) = fld else { continue };
        let Some(bits) = float_bits(group(c, &guard, 3))? else { continue };
        let inv = span(&guard, 6);
        let gate_text = slice(c, gs, inv.1);
        let gate = re(&format!(r"\(\s*{}\s*\^\s*1\s*\)\s*\|\s*{}$", st(second), st(&escape(group(c, &guard, 6))))).search(gate_text, 0);
        let fi = local(&ints, first).unwrap();
        let position = fi.1;
        let line = source[..position.min(source.len())].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
        let indent = &source[line.min(position)..position.max(line.min(position)).min(source.len())];
        let Some(gate) = gate else { continue };
        if indent.iter().any(|ch| !crate::scan::py_isspace(*ch)) { continue; }
        let following = finditer(&projection_re, c, ge, (ge + 380).min(part.end));
        for projection in following.iter().rev() {
            let acc = group(c, projection, 1);
            let ps = projection[0].unwrap();
            let acc_start = span(projection, 1).0;
            let node = flow.at(acc_start);
            let Some(node) = node else { continue };
            if group(c, projection, 3) != axis || axis == acc || !flow.names.contains(acc) { continue; }
            let Some(fl) = local(&floats, acc) else { continue };
            if !in_scope(&part, fl.1, acc_start) { continue; }
            if !witness.contains(&(bits, fld.1, group(c, projection, 4).to_vec())) { continue; }
            if !macros_safe(source, header, body, &union_names(&[first, second, axis, acc])) { continue; }
            if !positive_zero(&flow, &parents, indices[&node.start], acc, &unions, &pointer_parameters) { continue; }
            let _ = ps;
            let old_or = gs + gate[0].unwrap();
            let gt = slice(gate_text, gate[0].unwrap(), gate[1].unwrap());
            let old_second = rstrip(gt.split(|&ch| ch == '|').next().unwrap_or(&[]));
            let init = span(projection, 2);
            let pad = span(&guard, 4);
            let ind = st(indent);
            proposals.push((FAMILY.to_string(), edit(source, &[
                (position, position, cs(&format!("{} {folded};\n{ind}", st(&fi.0)))),
                (pad.0, pad.0, cs(&format!("{}{folded} = {} ^ 1;\n", st(group(c, &guard, 4)), st(first)))),
                (old_or, inv.1, cs(&format!("{folded} | {}", st(old_second)))),
                (init.0, init.1, cs("+=")),
            ])));
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    // second projections
    let matched = re_m(&format!(r"^[ \t]*({IDENT})\s*\+=\s*\(\s*({IDENT})\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*\)\s*;"));
    let prior = finditer(&matched, c, part.opening + 1, part.end);
    for projection in finditer(&projection_re, c, part.opening + 1, part.end) {
        let ps = projection[0].unwrap();
        let Some(before) = prior.iter().rev().find(|m| m[1].unwrap() <= ps) else { continue };
        let (bcall, pcall) = (group(c, before, 3).to_vec(), group(c, &projection, 4).to_vec());
        if !(adjacent.contains(&(bcall.clone(), pcall.clone()) ) && group(c, before, 2) == group(c, &projection, 3)
            && group(c, before, 1) != group(c, &projection, 1) && strip(slice(c, before[1].unwrap(), ps)).is_empty()) { continue; }
        let (acc, axis) = (group(c, &projection, 1), group(c, &projection, 3));
        let acc_start = span(&projection, 1).0;
        let node = flow.at(acc_start);
        let Some(node) = node else { continue };
        if !flow.names.contains(acc) || axis == acc || local(&floats, axis).is_none() { continue; }
        let Some(fl) = local(&floats, acc) else { continue };
        if !in_scope(&part, fl.1, acc_start) { continue; }
        let init = span(&projection, 2);
        if re(&format!(r"\b{}\b", st(acc))).search(slice(c, init.1, projection[1].unwrap()), 0).is_some() { continue; }
        if !macros_safe(source, header, body, &union_names(&[acc, axis, &bcall, &pcall])) { continue; }
        if !positive_zero(&flow, &parents, indices[&node.start], acc, &unions, &pointer_parameters) { continue; }
        proposals.push((SECOND.to_string(), edit(source, &[(init.0, init.1, cs("+="))])));
        if proposals.len() == 4 { return Some(proposals); }
    }
    // subtraction
    // groups: 1 acc 2 initial 3 zero 4 symbol
    let sub_re = re_m(&format!(r"^[ \t]*({IDENT})\s*(=\s*(0\.0[fF]|{IDENT}\s*\.\s*{IDENT})\s*-\s*)({IDENT})\s*;"));
    for sub in finditer(&sub_re, c, part.opening + 1, part.end) {
        let (acc, symbol) = (group(c, &sub, 1), group(c, &sub, 4));
        let acc_start = span(&sub, 1).0;
        let Some(node) = flow.at(acc_start) else { continue };
        if !subtract_globals.contains(symbol) || !flow.names.contains(acc) { continue; }
        let Some(fl) = local(&floats, acc) else { continue };
        if !in_scope(&part, fl.1, acc_start) || !macros_safe(source, header, body, &union_names(&[acc, symbol])) { continue; }
        if re(&format!(r"\bextern\s+(?:f32|float)\s+{}\s*;", st(symbol))).search(&context, 0).is_none() { continue; }
        let index = indices[&node.start];
        if positive_zero(&flow, &parents, index, acc, &unions, &pointer_parameters)
            && known_zero(&flow, &parents, index, group(c, &sub, 3), &unions, &pointer_parameters) {
            let init = span(&sub, 2);
            proposals.push((SUBTRACT.to_string(), edit(source, &[(init.0, init.1, cs("-= "))])));
            if proposals.len() == 4 { break; }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "balanced_predicate_projection.variants" => {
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
