//! guarded_compare_switch.py: a switch recovered from a compare tree whose leaves compute a scalar before an early-return guard.
//! Complete. `None` (keep the Python) where Python raises: `int(term, 0)` on a constant with a leading zero or beyond 128 bits.
use super::compare_tree_default_switch::{condition, leaf_for, own_break, statement_if, tree, walk, Cond, Node, Span};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, re, rstrip, slice, slice_from};
use super::wave3_m_util::{grp, int0};
use super::{cs, escape};

type Text = Vec<char>;
type Ni = ();

const FAMILY: &str = "guarded_compare_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:s8|u8|s16|u16|s32|u32|int|unsigned|signed|short|char)";

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn hex(v: i128) -> String { if v < 0 { format!("-0x{:x}", -v) } else { format!("0x{:x}", v) } }

#[derive(PartialEq, Clone, Copy)]
enum Arm { Return, Body(Span) }

fn rewrite(source: &[char], clean: &[char], at: usize, function: Span) -> Result<Option<Vec<Text>>, Ni> {
    let Some(parsed) = statement_if(clean, at) else { return Ok(None) };
    let Some(cond) = condition(slice(clean, parsed.cond.0, parsed.cond.1))? else { return Ok(None) };
    let (variable, stop) = (cond.var.clone(), parsed.end);
    let tr = tree(clean, at, stop, &variable)?;
    let mut nodes = vec![];
    walk(&tr, &mut nodes);
    let tests: Vec<&Cond> = nodes.iter().filter_map(|n| if let Node::If(c, _, _) = n { Some(c) } else { None }).collect();
    if tests.len() < 2 { return Ok(None); }
    let local_text = slice(clean, function.0, function.1);
    let prefix_re = re(&format!(r"\s*(?:{SCALAR}\s+({IDENT})\s*;\s*)?({IDENT})\s*=\s*({IDENT})\s*&\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*;\s*"));
    let guard_re = re(&format!(r"if\s*\(\s*({IDENT})\s*!=\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\{{\s*return\s*;\s*\}}"));
    let mut guarded: Vec<(Span, (i128, usize, usize))> = vec![];
    for node in &nodes {
        let Node::Leaf((start, end)) = node else { continue };
        let (start, end) = (*start, *end);
        let limited = slice(clean, 0, end);
        let Some(prefix) = prefix_re.match_at(limited, start) else { continue };
        let pend = prefix[1].unwrap();
        let Some(guard) = guard_re.match_at(limited, pend) else { continue };
        if grp(limited, &guard, 1).unwrap() != cs(&variable).as_slice() { continue; }
        let declared = grp(limited, &prefix, 1).map(|t| t.to_vec());
        let target = grp(limited, &prefix, 2).unwrap().to_vec();
        let operand = grp(limited, &prefix, 3).unwrap().to_vec();
        let mut ok = true;
        for name in [&target, &operand] {
            let decls: Vec<Text> = re(&format!(r"\b((?:(?:const|volatile|static|register)\s+)*{SCALAR})\s+{}\b", esc(name))).find_all(local_text).iter().map(|m| grp(local_text, m, 1).unwrap().to_vec()).collect();
            let bad = re(r"\b(?:volatile|static)\b");
            if decls.is_empty() || decls.iter().any(|d| bad.search(d, 0).is_some()) { ok = false; break; }
        }
        if !ok { continue; }
        if let Some(d) = &declared { if *d != target { continue; } }
        let value = int0(grp(limited, &guard, 2).unwrap())?.ok_or(())?;
        if value > i128::MAX as u128 { return Err(()); }
        let entry = ((start, end), (value as i128, pend, guard[1].unwrap()));
        match guarded.iter_mut().find(|(k, _)| *k == entry.0) { Some(slot) => slot.1 = entry.1, None => guarded.push(entry) }
    }
    if guarded.is_empty() { return Ok(None); }
    let arm = |value: i128| -> Arm {
        let leaf = leaf_for(&tr, value);
        match guarded.iter().find(|(k, _)| *k == leaf) {
            Some((_, g)) if value != g.0 => Arm::Return,
            _ => Arm::Body(leaf),
        }
    };
    let mut constants: Vec<i128> = tests.iter().map(|c| c.bound).chain(guarded.iter().map(|(_, g)| g.0)).collect();
    constants.sort(); constants.dedup();
    let mut probes: Vec<i128> = constants.iter().flat_map(|k| [k - 1, *k, k + 1]).collect();
    probes.push(constants[0] - 100000);
    probes.push(constants[constants.len() - 1] + 100000);
    probes.sort(); probes.dedup();
    let default = arm(probes[0]);
    if default != Arm::Return || arm(probes[probes.len() - 1]) != default { return Ok(None); }
    let mut cases: Vec<(Span, Vec<i128>)> = vec![];
    for &value in &probes[1..probes.len() - 1] {
        let result = arm(value);
        if result != default {
            let Arm::Body(leaf) = result else { continue };
            match cases.iter_mut().find(|(k, _)| *k == leaf) { Some(slot) => slot.1.push(value), None => cases.push((leaf, vec![value])) }
        }
    }
    for w in probes.windows(2) {
        if w[1] - w[0] > 1 && arm(w[0] + 1) != default { return Ok(None); }
    }
    if cases.is_empty() || cases.iter().map(|(_, v)| v.len()).sum::<usize>() > 24 || cases.iter().any(|(s, _)| own_break(clean, *s)) { return Ok(None); }
    let indent = st(&re(r"[ \t]*$").search(slice(source, 0, at), 0).map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default());
    cases.sort_by_key(|(s, _)| *s);
    let mut blocks: Vec<(Span, String)> = vec![];
    for (span, vals) in &cases {
        let mut lines = String::new();
        for v in vals { lines += &format!("{indent}case {}:\n", hex(*v)); }
        let mut body = st(slice(source, span.0, span.1));
        if let Some((_, g)) = guarded.iter().find(|(k, _)| k == span) {
            body = format!("{}{}", st(slice(source, span.0, g.1)), st(slice(source, g.2, span.1)));
        }
        lines += &format!("{indent}    {{\n{body}\n{indent}    }}\n{indent}    break;\n");
        blocks.push((*span, lines));
    }
    let order: Vec<Span> = cases.iter().map(|(s, _)| *s).collect();
    let minimum = |s: &Span| *cases.iter().find(|(k, _)| k == s).unwrap().1.iter().min().unwrap();
    let mut by_min = order.clone();
    by_min.sort_by_key(|s| minimum(s));
    let mut orders = vec![order.clone(), by_min];
    if order.len() <= 8 {
        for i in 0..order.len().saturating_sub(1) {
            let mut o: Vec<Span> = order[..i].to_vec();
            o.push(order[order.len() - 1]);
            o.extend_from_slice(&order[i..order.len() - 1]);
            orders.push(o);
        }
    }
    let mut out = vec![];
    for choice in orders {
        let mut text = slice(source, 0, at).to_vec();
        text.extend(cs(&format!("switch ({variable}) {{\n")));
        for s in &choice { text.extend(cs(&blocks.iter().find(|(k, _)| k == s).unwrap().1)); }
        text.extend(cs(&format!("{indent}default:\n{indent}    return;\n{indent}}}")));
        text.extend_from_slice(slice_from(source, stop));
        out.push(text);
    }
    Ok(Some(out))
}

fn variants_inner(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(function) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let mut out: Vec<(String, Text)> = vec![];
    for found in finditer(&re(r"if\s*\("), &clean, function.0, function.1) {
        let at = found[0].unwrap();
        if rstrip(slice(&clean, 0, at)).ends_with(&cs("else")) { continue; }
        if let Some(children) = rewrite(source, &clean, at, function)? {
            for child in children {
                let item = (FAMILY.to_string(), child);
                if !out.contains(&item) { out.push(item); }
            }
        }
    }
    let _ = strip;
    Ok(out)
}

/// `variants(source, name)`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> { variants_inner(source, name).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_compare_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
