//! clamp_saved_argument_lifetime.py: reuse a witnessed saved float for a sampled scale and its clamped argument.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, target, candidate]` triples. Complete; a row that is not
//! three strings, a literal beyond an `i128` and a function nested too deeply for the flow analysis are handed back (`None`, `ni`).
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, split_args, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, typed_locals, visible};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "clamp_saved_argument_lifetime";
const FPR: &str = r"\$f(?:[12]?[0-9]|3[01])";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const LITERAL: &str = r"\d+\.\d+[fF]";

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

/// `_float_argument(context, callee, count)`.
fn float_argument(context: &[char], callee: &[char], count: usize) -> bool {
    let protos = re(&format!(r"\b(?:int|s32|void|f32|float)\s+{}\s*\(([^();]+)\)\s*;", st(callee))).find_all(context);
    protos.iter().any(|p| {
        let params: Vec<&[char]> = group(context, p, 1).split(|&ch| ch == ',').collect();
        params.len() == count && full(&format!(r"\s*(?:f32|float)(?:\s+{IDENT})?\s*"), params[3]).is_some()
    })
}

/// `_arg_value(register, instruction)`: `None` outer where Python raises (beyond an `i128`).
pub fn arg_value(register: &str, instruction: &[char]) -> Option<Option<i128>> {
    if *instruction == cs(&format!("move {register}, $zero")) { return Some(Some(0)); }
    match full(&format!(r"addiu {}, \$zero, ({NUMBER})", st(&escape(&cs(register)))), instruction) {
        Some(m) => Some(Some(integer(group(instruction, &m, 1))?)),
        None => Some(None),
    }
}

type Donor = (Text, Text, i128, i128);

fn donors(rows: &[(&Text, &Text)]) -> Option<BTreeSet<Donor>> {
    let (move_p, call_p) = (format!(r"mov\.s ({SAVED}), \$f0"), format!(r"jal ({IDENT}(?:\+0x[0-9a-f]+)?)"));
    let mut result = BTreeSet::new();
    for j in 0..rows.len() {
        let (left, right) = rows[j];
        let Some(mv) = full(&move_p, left) else { continue };
        if left != right { continue; }
        let preceding: Vec<&Text> = rows[j.saturating_sub(6)..j].iter().map(|r| r.0).collect();
        for (index, op) in preceding.iter().enumerate() {
            let Some(call) = full(&call_p, op) else { continue };
            if index + 1 == preceding.len() { continue; }
            let mut second = None;
            for prior in preceding[..index].iter().rev() {
                if let Some(v) = arg_value("$a1", prior)? { second = Some(v); break; }
            }
            let third = arg_value("$a2", preceding[index + 1])?;
            if let (Some(s), Some(t)) = (second, third) {
                result.insert((group(left, &mv, 1).to_vec(), group(op, &call, 1).to_vec(), s, t));
            }
        }
    }
    Some(result)
}

type Witness = (Text, Text, i128, Text);

fn witnesses(rows: &[[Text; 3]]) -> Option<(BTreeSet<Witness>, BTreeSet<Donor>)> {
    let target: Vec<(&Text, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (&r[1], &r[2])).collect();
    let load_p = format!(r"lwc1 ({FPR}), ({NUMBER})(\(\$\w+\))");
    let (mul_p, call_p) = (format!(r"mul\.s ({SAVED}), \$f0, ({FPR})"), format!(r"jal ({IDENT}(?:\+0x[0-9a-f]+)?)"));
    let mut out = BTreeSet::new();
    for j in 7..target.len().saturating_sub(2) {
        let (left, right) = target[j];
        let (Some(multiply), Some(sample), Some(load)) = (full(&mul_p, left), full(&call_p, target[j - 6].0), full(&load_p, target[j + 1].0)) else { continue };
        if right == left { continue; }
        if full(&format!(r"mul\.s {FPR}, \$f0, {}", st(&escape(group(left, &multiply, 2)))), right).is_none() { continue; }
        let register = group(left, &multiply, 1);
        let lt = target[j + 1].0;
        let offset = integer(group(lt, &load, 2))?;
        for end in j + 6..(j + 34).min(target.len() - 2) {
            let (Some(first), Some(current)) = (full(&load_p, target[end].0), full(&load_p, target[end].1)) else { continue };
            let (fl, cl) = (target[end].0, target[end].1);
            if group(fl, &first, 1) != register || group(cl, &current, 1) == register { continue; }
            if (2..=3).any(|k| group(lt, &load, k) != group(fl, &first, k) || group(fl, &first, k) != group(cl, &current, k)) { continue; }
            let tail = cs(&format!(", {}{}", st(group(lt, &load, 2)), st(group(lt, &load, 3))));
            if !target[end - 2].0.starts_with(&cs("bc1tl ")) || !target[end - 1].0.ends_with(&tail) { continue; }
            let transfer = (cs(&format!("mfc1 $a3, {}", st(register))), cs(&format!("mfc1 $a3, {}", st(group(cl, &current, 1)))));
            let window = &target[end + 1..(end + 12).min(target.len())];
            for k in 0..window.len().saturating_sub(2) {
                let call = full(&call_p, window[k + 2].0);
                if *window[k].0 == transfer.0 && *window[k].1 == transfer.1 && *window[k + 1].0 == cs("nop") && *window[k + 1].1 == cs("nop")
                    && call.is_some() && window[k + 2].0 == window[k + 2].1
                {
                    out.insert((group(target[j - 6].0, &sample, 1).to_vec(), group(window[k + 2].0, &call.unwrap(), 1).to_vec(), offset, register.to_vec()));
                }
            }
        }
    }
    let d = donors(&target)?;
    Some((out, d))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let (witness, donor) = witnesses(rows)?;
    let vis = if !witness.is_empty() && !donor.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\bf32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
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
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let producers = finditer(
        &re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\(\s*{IDENT}\s*,\s*({NUMBER})\s*,\s*({NUMBER})\s*\)\s*;")),
        c, part.opening + 1, part.end,
    );
    let source_re = re_m(&format!(
        r"^[ \t]*(({IDENT}))\s*=\s*({IDENT})\(\s*{IDENT}\s*,\s*{NUMBER}\s*,\s*{NUMBER}\s*\)\s*\*\s*{LITERAL}\s*;\s*({IDENT})\s*=\s*(\*[^;={{}}\n]+?)\s*;\s*\2\s*=\s*\(\(\s*(\2)\s*-\s*\4\)\s*\*\s*{LITERAL}\)\s*\+\s*\4\s*;\s*\5\s*=\s*\2\s*;\s*if\s*\(\s*\2\s*<\s*\(-({LITERAL})\)\s*\)\s*\{{\s*\5\s*=\s*-\7\s*;\s*\}}\s*else\s*if\s*\(\s*\2\s*>\s*\7\s*\)\s*\{{\s*\5\s*=\s*\7\s*;\s*\}}\s*(\2)\s*=\s*\5\s*;\s*({IDENT})\(([^;{{}}\n]+)\)\s*;"
    ));
    let prefix = &c[..part.opening];
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&source_re, c, part.opening + 1, part.end) {
        let g = |k: usize| group(c, &m, k);
        let ms = m[0].unwrap();
        let before = super::pattern_repairs::rstrip(slice(c, part.opening + 1, ms));
        if before.last().is_some_and(|ch| !";{}:".contains(*ch)) { continue; }
        let result = g(2);
        let Some(fld) = field(g(5), prefix)? else { continue };
        let call_node = flow.at(span(&m, 9).0);
        let Some(call_node) = call_node else { continue };
        if result == &fld.0[..] || result == g(4) || !flow.names.contains(result)
            || call_node.successors.iter().any(|&i| flow.nodes[i].live.contains(result)) { continue; }
        let args = split_args(g(10));
        if args.len() != 6 || !float_argument(&context, g(9), args.len()) { continue; }
        let (start, stop) = args[3];
        let a = g(10);
        let fragment = &a[start..stop];
        let mut other = a[..start].to_vec();
        other.extend_from_slice(&a[stop..]);
        let me = m[1].unwrap();
        let idents: Vec<Text> = re(IDENT).find_all(slice(c, ms, me)).iter().map(|k| group(slice(c, ms, me), k, 0).to_vec()).collect();
        if strip(fragment) != result || re(&format!(r"\b{}\b", st(result))).search(&other, 0).is_some()
            || idents.iter().any(|i| macros.contains(i)) || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some() { continue; }
        let place = span(&m, 10).0 + start + fragment.len() - lstrip(fragment).len();
        let mut plan: Vec<(usize, usize)> = vec![(place, place + result.len())];
        plan.extend([1, 6, 8].map(|k| span(&m, k)));
        let registers: BTreeSet<&Text> = witness.iter()
            .filter(|(s, cl, o, _)| *o == fld.1 && callee_matches(s, g(3)) && callee_matches(cl, g(9))).map(|w| &w.3).collect();
        let mut order: Vec<&Caps> = producers.iter().collect();
        order.sort_by_key(|p| (p[0].unwrap() as isize - ms as isize).abs());
        for prior in order {
            let carry = group(c, prior, 1);
            if idents.iter().any(|i| i == carry) || !flow.names.contains(carry) { continue; }
            let Some(decl) = declarations.iter().find(|d| d.name(&part) == carry) else { continue };
            if !in_scope(&part, decl.start, ms) { continue; }
            if !([1, 8].iter().all(|&k| flow.dead(carry, span(&m, k).0))) { continue; }
            let mut found = false;
            for (reg, callee, second, third) in &donor {
                if registers.contains(reg) && callee_matches(callee, group(c, prior, 2)) {
                    let (s, t) = (integer(group(c, prior, 3))?, integer(group(c, prior, 4))?);
                    if (s, t) == (*second, *third) { found = true; break; }
                }
            }
            if !found { continue; }
            let edits: Vec<Edit> = plan.iter().map(|&(a, b)| (a, b, carry.to_vec())).collect();
            let changed = edit(source, &edits);
            if proposals.iter().all(|(_, p)| *p != changed) { proposals.push((FAMILY.to_string(), changed)); }
            if proposals.len() == 4 { return Some(proposals); }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "clamp_saved_argument_lifetime.variants" => {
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
