//! conversion_scheduling_repairs.py: bounded conversion/CSE scheduling hypotheses (`conversion_tails`, `delayed_captures`, `shift_masks`,
//! `narrow_zero_tests`, `variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::branch_call_support as support;
use super::call_lifetime_repairs::block_path;
use super::csource::code_only;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, View, INTEGER};
use super::pattern_repairs::{re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, fullmatch, strip, sub};
use super::cs;
use std::collections::BTreeSet;

const FAMILIES: [&str; 4] = ["debug_conversion_tail", "delayed_narrow_capture", "shared_shift_mask", "narrow_zero_test_shift"];
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

type Out = Vec<(&'static str, Text)>;
type Arch<'a> = Option<&'a [char]>;

fn int32(t: Option<(u32, bool)>) -> bool {
    matches!(t, Some((32, _)))
}

/// `_part(source, name, header)`.
fn part_of(source: &[char], name: &[char], header: &[char]) -> Option<View> {
    let part = view(&code_only(source), name)?;
    if re(support::FORBIDDEN).search(part.body(), 0).is_some() {
        return None;
    }
    let context = joined(header, source);
    if re_m(r"\b__LINE__\b|^\s*#\s*(?:line\b|\d)").search(&context, 0).is_some() {
        return None;
    }
    Some(part)
}

fn define_of(var: &[char], context: &[char]) -> bool {
    re_m(&format!(r"^\s*#\s*define[^\n]*\b{}\b", st(var))).search(context, 0).is_some()
}

/// `conversion_tails(source, name, header, arch, asm, flags)`.
pub fn conversion_tails(source: &[char], name: &[char], header: &[char], arch: Arch, asm: &[char], flags: &[Text]) -> Out {
    let Some(part) = part_of(source, name, header) else { return vec![] };
    if arch != Some(cs("mips").as_slice()) || re(r"\bmfc1\b").search(asm, 0).is_none() {
        return vec![];
    }
    let debug: Vec<&Text> = flags.iter().filter(|f| fullmatch(&[&cs(r"-g[0-3]?")], 0, f).is_some()).collect();
    if debug.is_empty() || *debug[debug.len() - 1] == cs("-g0") {
        return vec![];
    }
    let context = joined(header, source);
    let mut result: Out = vec![];
    let clean = &part.clean;
    for decl in locals_for(&part) {
        if !int32(scalar(decl.type_(&part), &context, arch, &[])) {
            continue;
        }
        for (hs, he) in refs(&part, &decl) {
            let Some(m) = re(r"\s*=(?!=)\s*([^;{}]+);").match_at(&clean[he..], 0) else { continue };
            if !boundary(clean, hs) {
                continue;
            }
            let stop = he + m[1].unwrap();
            if re(r"\s*\}").match_at(&clean[stop..], 0).is_none() {
                continue;
            }
            let expr = &source[he + m[2].unwrap()..he + m[3].unwrap()];
            if re(r"\b(?:sizeof|__LINE__)\b").search(expr, 0).is_some() {
                continue;
            }
            let mut temp = cs("decomp_conversion");
            while word_re(&temp).search(&context, 0).is_some() {
                temp.push('_');
            }
            let mut r = cs("{ ");
            r.extend_from_slice(decl.type_(&part));
            r.push(' ');
            r.extend_from_slice(&temp);
            r.extend(cs(";\n "));
            r.extend_from_slice(&temp);
            r.extend(cs(" = "));
            r.extend_from_slice(expr);
            r.extend(cs(";\n "));
            r.extend_from_slice(decl.name(&part));
            r.extend(cs(" = "));
            r.extend_from_slice(&temp);
            r.extend(cs(";\n }"));
            result.push((FAMILIES[0], edit(source, &[(hs, stop, r)])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

/// `delayed_captures(source, name, header, arch)`.
pub fn delayed_captures(source: &[char], name: &[char], header: &[char], arch: Arch) -> Result<Out, Bail> {
    if part_of(source, name, header).is_none() {
        return Ok(vec![]);
    }
    let Some(facts) = support::facts(&code_only(source), name, header, arch)? else { return Ok(vec![]) };
    let (part, flow, scalars) = (facts.part, facts.flow, facts.scalars);
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let clean = &part.clean;
    let mut result: Out = vec![];
    let pattern = re_m(&format!(
        r"\b({INTEGER})\s+({IDENT})\s*=\s*\(\s*({INTEGER})\s*\)\s*({IDENT})\s*;"
    ));
    let ident_decl = format!(r"\b{INTEGER}\s+");
    let mut order: Vec<usize> = (0..flow.nodes.len()).collect();
    order.sort_by_key(|&i| flow.nodes[i].start);
    for decl in pattern.find_all(clean) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if !(part.opening < ds && ds < part.end) {
            continue;
        }
        let g = |k: usize| clean[decl[2 * k].unwrap()..decl[2 * k + 1].unwrap()].to_vec();
        let (dtype, dest, narrow, value) = (g(1), g(2), g(3), g(4));
        let width = scalar(&narrow, &context, arch, &[]);
        if define_of(&dest, &context) || define_of(&value, &context) {
            continue;
        }
        let Some(width) = width else { continue };
        if !(width.0 == 8 || width.0 == 16) || !scalars.iter().any(|(n, _)| *n == value) {
            continue;
        }
        if !int32(scalar(&dtype, &context, arch, &[])) {
            continue;
        }
        let de_s = st(&dest);
        if re(&format!(r"{ident_decl}{de_s}\s*(?=[;=,\[])")).find_all(part.body()).len() != 1 {
            continue;
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{de_s}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let between_end_marker = de;
        for &ni in &order {
            let node = &flow.nodes[ni];
            if node.start < between_end_marker {
                continue;
            }
            let between = &clean[de..node.start];
            let stripped = sub(&re(&format!(r"\b{IDENT}(?:\s+{IDENT})*\s*\*?\s*{IDENT}\s*;")), &[], between, 0);
            if !strip(&stripped).is_empty() {
                break;
            }
            let Some(call) = support::call(&part, node) else {
                if fullmatch(&[&cs(&format!(r"\s*{IDENT}(?:\s+{IDENT})*\s*\*?\s*{IDENT}\s*;\s*"))], 0, &clean[node.start..node.end]).is_some() {
                    continue;
                }
                break;
            };
            let (assigned, callee, args) = call;
            let Some(proto) = support::prototype(&context, &callee, arch) else { break };
            if proto.1.len() != args.len() {
                break;
            }
            let positions: Vec<usize> = args.iter().enumerate().filter(|(_, a)| **a == dest).map(|(i, _)| i).collect();
            if positions.len() != 1 {
                break;
            }
            let i = positions[0];
            if scalar(&proto.1[i], &context, arch, &[]) != Some(width) {
                break;
            }
            if re(&format!(r"\b(?:{}|{de_s})\b", st(&value))).search(between, 0).is_some() {
                break;
            }
            if assigned.as_ref().map_or(false, |c| *c == value || *c == dest) || block_path(&part, ds) != block_path(&part, node.start) {
                break;
            }
            if args.iter().enumerate().any(|(j, a)| j != i && re(&format!(r"\b{de_s}\b")).search(a, 0).is_some()) {
                break;
            }
            let escape = re(&format!(r"\+\+|--|=(?!=)|(?<!&)&(?!&)|\b{IDENT}\s*\("));
            if args.iter().enumerate().any(|(j, a)| j != i && escape.search(a, 0).is_some()) {
                break;
            }
            let mut updated = args.clone();
            updated[i] = value.clone();
            let mut r: Text = vec![];
            if let Some(c) = &assigned {
                r.extend_from_slice(c);
                r.extend(cs(" = "));
            }
            r.extend_from_slice(&callee);
            r.push('(');
            for (k, u) in updated.iter().enumerate() {
                if k > 0 {
                    r.extend(cs(", "));
                }
                r.extend_from_slice(u);
            }
            r.extend(cs(");\n"));
            r.extend_from_slice(&dest);
            r.extend(cs(" = ("));
            r.extend_from_slice(&narrow);
            r.push(')');
            r.extend_from_slice(&value);
            r.push(';');
            let mut first = dtype.clone();
            first.push(' ');
            first.extend_from_slice(&dest);
            first.push(';');
            let edits: Vec<Edit> = vec![(ds, de, first), (node.start, node.end, r)];
            result.push((FAMILIES[1], edit(source, &edits)));
            break;
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

/// `shift_masks(source, name, header, arch)`.
pub fn shift_masks(source: &[char], name: &[char], header: &[char], arch: Arch) -> Out {
    let Some(part) = part_of(source, name, header) else { return vec![] };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let mut result: Out = vec![];
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT})\s*=\s*([^;{{}}]+);"));
    let scale_p = cs(r"(.+)\s*\*\s*(2|4|8|16)\s*");
    let shift_p = cs(r"(.+)\s*<<\s*([1-4])\s*");
    for decl in pattern.find_all(clean) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if !(part.opening < ds && ds < part.end) {
            continue;
        }
        let g = |k: usize| clean[decl[2 * k].unwrap()..decl[2 * k + 1].unwrap()].to_vec();
        if !int32(scalar(&g(1), &context, arch, &[])) {
            continue;
        }
        let expr = strip(&g(3)).to_vec();
        let scale = fullmatch(&[&scale_p], 0, &expr);
        let shift = fullmatch(&[&shift_p], 0, &expr);
        let chosen = scale.as_ref().or(shift.as_ref());
        let Some(chosen) = chosen else { continue };
        if !support::pure(&expr[chosen[2].unwrap()..chosen[3].unwrap()]) {
            continue;
        }
        let amount = &expr[chosen[4].unwrap()..chosen[5].unwrap()];
        let bits: u32 = if scale.is_some() {
            let v = integer(amount).unwrap();
            (128 - (v as u128).leading_zeros()) - 1
        } else {
            st(amount).parse().unwrap()
        };
        let variable = g(2);
        let path = block_path(&part, ds);
        if define_of(&variable, &context) {
            continue;
        }
        let ve = st(&variable);
        if re(&format!(r"\b{INTEGER}\s+{ve}\s*(?=[;=,\[])")).find_all(part.body()).len() != 1 {
            continue;
        }
        let tail = &clean[de..part.end - 1];
        let uses = re(&format!(r"\b{ve}\b")).find_all(tail);
        if uses.len() < 2 {
            continue;
        }
        if re(&format!(
            r"(?<!&)&(?!&)\s*\(*\s*{ve}\b|\b{ve}\s*(?:\+\+|--|[+*/%&|^\-]?=(?!=))|(?:\+\+|--)\s*\b{ve}\b"
        ))
        .search(tail, 0)
        .is_some()
        {
            continue;
        }
        for u in uses {
            let (start, stop) = (de + u[0].unwrap(), de + u[1].unwrap());
            let here = block_path(&part, start);
            if here[..path.len().min(here.len())] != path[..] {
                continue;
            }
            if re(r"\s*<<\s*\d+").match_at(&clean[stop..], 0).is_none() {
                continue;
            }
            let mask: u32 = 0xFFFF_FFFFu32 ^ ((1u32 << bits) - 1);
            let mut r = cs("(");
            r.extend_from_slice(&variable);
            r.extend(cs(&format!(" & 0x{mask:08X}U)")));
            result.push((FAMILIES[2], edit(source, &[(start, stop, r)])));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

/// `narrow_zero_tests(source, name, header, arch, asm)`.
pub fn narrow_zero_tests(source: &[char], name: &[char], header: &[char], arch: Arch, asm: &[char]) -> Out {
    if arch != Some(cs("mips").as_slice()) || asm.is_empty() {
        return vec![];
    }
    let mut widths: BTreeSet<u32> = BTreeSet::new();
    for (width, shift) in [(8u32, 24u32), (16, 16)] {
        let p = format!(
            r"\bsll\s+(\$\w+),[^\n]+,\s*(?:{shift}|0x{shift:x})\s*\n[^\n]*?\bsra\s+\$\w+,\s*\1,\s*(?:{shift}|0x{shift:x})\b"
        );
        if re(&p).search(asm, 0).is_some() {
            widths.insert(width);
        }
    }
    if widths.is_empty() {
        return vec![];
    }
    let Some(part) = part_of(source, name, header) else { return vec![] };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let clean = &part.clean;
    let pattern = re(&format!(
        r"\bif\s*\(\s*(\(\s*\(\s*({INTEGER})\s*\)\s*({IDENT})\s*\))\s*(==|!=)\s*0\s*\)"
    ));
    let mut locals: Vec<(Text, super::integer_repair_support::Decl)> = vec![];
    for decl in locals_for(&part) {
        if scalar(decl.type_(&part), &context, arch, &[]).is_some() {
            let n = decl.name(&part).to_vec();
            match locals.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = decl,
                None => locals.push((n, decl)),
            }
        }
    }
    type Test = (usize, usize, Text);
    let mut groups: Vec<((Text, u32), Vec<Test>)> = vec![];
    for t in finditer(&pattern, clean, part.opening + 1, part.end - 1) {
        let g = |k: usize| clean[t[2 * k].unwrap()..t[2 * k + 1].unwrap()].to_vec();
        let Some(narrow) = scalar(&g(2), &context, arch, &[]) else { continue };
        if !narrow.1 || !widths.contains(&narrow.0) {
            continue;
        }
        let value = g(3);
        let Some((_, decl)) = locals.iter().find(|(k, _)| *k == value) else { continue };
        if decl.end > t[0].unwrap() {
            continue;
        }
        let scope = block_path(&part, decl.start);
        let here = block_path(&part, t[0].unwrap());
        if here[..scope.len().min(here.len())] != scope[..] {
            continue;
        }
        if define_of(&value, &context) {
            continue;
        }
        let test = (t[2].unwrap(), t[3].unwrap(), g(4));
        match groups.iter_mut().find(|(k, _)| k.0 == value && k.1 == narrow.0) {
            Some(e) => e.1.push(test),
            None => groups.push(((value, narrow.0), vec![test])),
        }
    }
    let mut result: Out = vec![];
    for ((value, width), tests) in &groups {
        let ops: BTreeSet<&Text> = tests.iter().map(|t| &t.2).collect();
        if ops != BTreeSet::from([&cs("=="), &cs("!=")]) {
            continue;
        }
        let mut r = cs("((unsigned int)");
        r.extend_from_slice(value);
        r.extend(cs(&format!(" << {})", 32 - width)));
        let changes: Vec<Edit> = tests.iter().map(|t| (t.0, t.1, r.clone())).collect();
        result.push((FAMILIES[3], edit(source, &changes)));
        if result.len() == LIMIT {
            break;
        }
    }
    result
}

/// `variants(source, name, header='', arch='', asm='', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Arch, asm: &[char], flags: &[Text]) -> Result<Out, Bail> {
    let mut out = conversion_tails(source, name, header, arch, asm, flags);
    out.extend(delayed_captures(source, name, header, arch)?);
    out.extend(shift_masks(source, name, header, arch));
    out.extend(narrow_zero_tests(source, name, header, arch, asm));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "conversion_scheduling_repairs.variants" => {
            // every optional argument is a plain string (`arch` and `asm` may be `None`), the flags a list of strings
            let header = match a.get(2) {
                None => vec![],
                Some(&"none") => return Some("ni".to_string()),
                Some(h) => text(h),
            };
            let arch: Option<Text> = match a.get(3) {
                None => Some(vec![]),
                Some(&"none") => None,
                Some(x) => Some(text(x)),
            };
            let asm: Text = match a.get(4) {
                None | Some(&"none") => vec![],
                Some(x) => text(x),
            };
            let flags: Vec<Text> = match a.get(5) {
                None => vec![],
                Some(f) if f.starts_with('[') => items(f).into_iter().map(text).collect(),
                _ => return Some("ni".to_string()),
            };
            Some(match variants(&text(a[0]), &text(a[1]), &header, arch.as_deref(), &asm, &flags) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
