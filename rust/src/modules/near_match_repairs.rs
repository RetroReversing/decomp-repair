//! near_match_repairs.py: bounded hypotheses from verified repair examples.
//! `ni`: a function span with no `{` (Python's `clean.find` is -1 and the slices wrap).
use super::csource::{blank, find};
use super::m2cfix::split_top_level;
use super::mips::prepared_call_arguments;
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
fn splice3(source: &[char], a: usize, b: usize, mid: &[char]) -> Text {
    let mut o = source[..a].to_vec();
    o.extend_from_slice(mid);
    o.extend_from_slice(&source[b..]);
    o
}
fn open_brace(clean: &[char], sp: (usize, usize)) -> Option<usize> {
    (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')
}
fn joined(parts: &[Text]) -> Text {
    let mut o = vec![];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 { o.extend(cs(", ")); }
        o.extend(p);
    }
    o
}

/// `variants(source, name, assembly='')`.
pub fn variants(source: &[char], name: &[char], assembly: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = open_brace(&clean, sp)?;
    let body = slice(&clean, opening, sp.1);
    if re(r"\b(?:volatile|vu8|vu16|vu32)\b").search(&clean, 0).is_some() { return Some(vec![]); }
    let mut out: Vec<(Text, Text)> = vec![];
    let bad = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{ID}\s*\("));
    for a in finditer(&re(r"(?<![=!<>])=(?!=)([^;{}]+);"), body, 0, body.len()) {
        let mut rhs = strip(group(body, &a, 1)).to_vec();
        if bad.search(&rhs, 0).is_some() { continue; }
        while rhs.first() == Some(&'(') && close_paren(&rhs, 0) == Some(rhs.len()) { rhs = strip(&rhs[1..rhs.len() - 1]).to_vec(); }
        let mut depth = 0i64;
        for i in 0..rhs.len() {
            let c = rhs[i];
            if c == '(' || c == '[' { depth += 1; }
            else if c == ')' || c == ']' { depth -= 1; }
            else if c == '+' && depth == 0 && i > 0 && !"+eE".contains(rhs[i - 1]) && rhs.get(i + 1) != Some(&'+') {
                let (left, right) = (strip(&rhs[..i]), strip(&rhs[i + 1..]));
                if !left.is_empty() && !right.is_empty() {
                    let (s1, e1) = span(&a, 1);
                    let mut mid = cs(" (");
                    mid.extend(right);
                    mid.extend(cs(") + ("));
                    mid.extend(left);
                    mid.push(')');
                    out.push((cs("arithmetic_operand_order"), splice3(source, opening + s1, opening + e1, &mid)));
                }
                break;
            }
        }
        if out.len() >= 4 { break; }
    }
    let Some(signature) = re(&format!(r"\b{}\s*\(([^()]*)\)", g(&escape(name)))).search(slice(&clean, sp.0, opening), 0) else { return Some(out) };
    let sig_text = slice(&clean, sp.0, opening);
    let declarations: Vec<Text> = split_top_level(group(sig_text, &signature, 1)).iter().map(|p| strip(p).to_vec()).collect();
    let tail_id = re(&format!(r"({ID})\s*$"));
    let params: Vec<Option<(Text, usize)>> = declarations.iter().map(|p| tail_id.search(p, 0).map(|m| (group(p, &m, 1).to_vec(), m[2].unwrap()))).collect();
    if !params.iter().all(|p| p.as_ref().map_or(false, |x| x.1 > 0)) || declarations.iter().any(|p| g(strip(p)) == "void") { return Some(out); }
    for call in finditer(&re(&format!(r"\b({ID})\s*\(")), body, 0, body.len()) {
        let callee = group(body, &call, 1);
        if ["if", "while", "for", "switch", "sizeof"].contains(&g(callee).as_str()) { continue; }
        let prepared = prepared_call_arguments(assembly, callee);
        if prepared == 0 { continue; }
        let ce = g(&escape(callee));
        let Some(end) = close_paren(body, call[1].unwrap() - 1) else { continue };
        if finditer(&re(&format!(r"\b{ce}\s*\(")), body, 0, body.len()).len() != 1 { continue; }
        let args: Vec<Text> = split_top_level(slice(body, call[1].unwrap(), end - 1)).iter().map(|p| strip(p).to_vec()).filter(|p| !p.is_empty()).collect();
        let head = slice(&clean, 0, opening);
        let prototypes = finditer(&re(&format!(r"\b(?:extern\s+)?(?:void|s32|u32|int)\s+{ce}\s*\(([^;{{}}]*)\)\s*;")), head, 0, head.len());
        if prototypes.len() != 1 || args.len() >= 4 { continue; }
        let proto = &prototypes[0];
        let proto_args = group(head, proto, 1);
        let mut types: Vec<Text> = split_top_level(proto_args).iter().map(|p| strip(p).to_vec()).filter(|p| !p.is_empty()).collect();
        if types.len() == 1 && g(&types[0]) == "void" { types.clear(); }
        if types.len() != args.len() || g(proto_args).contains("...") { continue; }
        let limit = 2.min(params.len()).min(4 - args.len());
        for count in 1..=limit {
            if prepared < (args.len() + count) as i64 { continue; }
            let mut first: Vec<Text> = params[..count].iter().map(|p| p.as_ref().unwrap().0.clone()).collect();
            first.extend(args.iter().cloned());
            let mut second: Vec<Text> = declarations[..count].to_vec();
            second.extend(types.iter().cloned());
            let (ps, pe) = span(proto, 1);
            let text = splice3(&splice3(source, opening + call[1].unwrap(), opening + end - 1, &joined(&first)), ps, pe, &joined(&second));
            out.push((cs("call_forwarded_arguments"), text));
        }
        if out.iter().filter(|(f, _)| *f == cs("call_forwarded_arguments")).count() >= 4 { break; }
    }
    Some(out)
}

/// `square_rootf(source, name, header='')`.
pub fn square_rootf(source: &[char], name: &[char], header: &[char]) -> Option<Option<Text>> {
    let clean = blank(source);
    let Some(sp) = find(source, name) else { return Some(None) };
    let mut both = clean.clone();
    both.push('\n');
    both.extend(blank(header));
    if re_m(r"\bsqrtf\b|^\s*#\s*(?:define|undef)\s+sqrt\b").search(&both, 0).is_some() { return Some(None); }
    let before = slice(&clean, 0, sp.0);
    let Some(prototype) = re_m(r"^\s*(?:extern\s+)?(?:float|f32)\s+(sqrt)\s*\(\s*(?:float|f32)(?:\s+[A-Za-z_]\w*)?\s*\)\s*;").search(before, 0) else { return Some(None) };
    let opening = open_brace(&clean, sp)? as isize;
    let sq = re(r"\bsqrt\b");
    let tokens = finditer(&sq, &clean, 0, clean.len());
    if tokens.len() != 2 || tokens[0][0] != prototype[2] { return Some(None); }
    let call = &tokens[1];
    let (cs_, ce) = (call[0].unwrap(), call[1].unwrap());
    if !(opening < cs_ as isize && cs_ < sp.1) || clean[ce..].iter().find(|&&c| !py_isspace(c)) != Some(&'(') { return Some(None); }
    if sq.search(&blank(header), 0).is_some() { return Some(None); }
    let mut out = source.to_vec();
    for t in tokens.iter().rev() {
        let e = t[1].unwrap();
        out.insert(e, 'f');
    }
    Some(Some(out))
}

/// `bitwise_operand_order(source, name, header='')`.
pub fn bitwise_operand_order(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let sp = find(source, name);
    let clean = blank(source);
    let mut both = clean.clone();
    both.push('\n');
    both.extend_from_slice(header);
    let Some(sp) = sp else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&both, 0).is_some() { return Some(vec![]); }
    let opening = open_brace(&clean, sp)?;
    let body = slice(&clean, opening, sp.1);
    let unsigned: BTreeSet<Text> = re(&format!(r"\b(?:u32|unsigned(?:\s+int)?)\s+({ID})\s*[=;]")).find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({ID})\b")).find_all(&both).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let mut result: Vec<(Text, Text)> = vec![];
    for m in finditer(&re(&format!(r"(?<=[;{{}}])\s*({ID})\s*&=\s*({ID})\s*;")), body, 0, body.len()) {
        let (left, right) = (group(body, &m, 1).to_vec(), group(body, &m, 2).to_vec());
        if left == right || !unsigned.contains(&left) || !unsigned.contains(&right) || macros.contains(&left) || macros.contains(&right) { continue; }
        let (start, end) = (opening + m[2].unwrap(), opening + m[1].unwrap());
        for rhs in [format!("{} & {}", g(&right), g(&left)), format!("{} & {}", g(&left), g(&right))] {
            result.push((cs("bitwise_operand_order"), splice3(source, start, end, &cs(&format!("{} = {rhs};", g(&left))))));
        }
        if result.len() >= 4 { break; }
    }
    Some(result)
}

/// `float_update_order(source, name, header='')`.
pub fn float_update_order(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let sp = find(source, name);
    let clean = blank(source);
    let mut both = clean.clone();
    both.push('\n');
    both.extend_from_slice(header);
    let Some(sp) = sp else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&both, 0).is_some() { return Some(vec![]); }
    let opening = open_brace(&clean, sp)?;
    let field = format!(r"M2C_FIELD\(\s*{ID}\s*,\s*(?:f32|float)\s*\*\s*,\s*(?:0x[0-9a-fA-F]+|[0-9]+)\s*\)");
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({field})\s*=\s*([^;{{}}]+)\s*\+\s*\1\s*;"));
    let region = slice(&clean, opening, sp.1);
    let mut out = vec![];
    for hit in finditer(&pattern, region, 0, region.len()) {
        let rhs = strip(group(region, &hit, 2)).to_vec();
        if rhs.first() != Some(&'(') || close_paren(&rhs, 0) != Some(rhs.len()) { continue; }
        let (s1, e1) = span(&hit, 1);
        let (s2, e2) = span(&hit, 2);
        let (start, end) = (opening + s1, opening + hit[1].unwrap());
        let loc = g(&source[start..opening + e1]);
        let increment = g(strip(&source[opening + s2..opening + e2]));
        let mut temp = String::from("repair_float_increment");
        while re(&format!(r"\b{temp}\b")).search(&both, 0).is_some() { temp.push('_'); }
        out.push((cs("arithmetic_operand_order"), splice3(source, start, end, &cs(&format!("{loc} = {loc} + {increment};")))));
        out.push((cs("float_update_lifetime"), splice3(source, start, end, &cs(&format!("{{ float {temp} = {increment}; {loc} = {loc} + {temp}; }}")))));
        break;
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let pairs = |r: Option<Vec<(Text, Text)>>| match r {
        Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        None => "ni".into(),
    };
    match name {
        "near_match_repairs.variants" => Some(pairs(variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        "near_match_repairs.square_rootf" => Some(match square_rootf(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => opt(r, |t| s(&t)),
            None => "ni".into(),
        }),
        "near_match_repairs.bitwise_operand_order" => Some(pairs(bitwise_operand_order(&text(a[0]), &text(a[1]), &text(a[2])))),
        "near_match_repairs.float_update_order" => Some(pairs(float_update_order(&text(a[0]), &text(a[1]), &text(a[2])))),
        _ => None,
    }
}
