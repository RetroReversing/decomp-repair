//! identical_float_guard.py: try definitely initialized floats as identical-arm guards to alter their live ranges.
//! Public: [`variants`]`(source, name, header, arch)`; `FAMILY`, `NESTED`, `LIMIT`. Complete; a flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::dominators;
use super::integer_repair_support::{edit, view, Decl, IDENT};
use super::local_flow::Flow;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::wave21a_util::{collapse, encode, esc, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "initialized_identical_float_guard";
pub const NESTED: &str = "initialized_nested_float_guard";
pub const LIMIT: usize = 12;

fn f64_type(t: &[char]) -> bool {
    t == cs("f64").as_slice() || t == cs("double").as_slice()
}
fn f32_type(t: &[char]) -> bool {
    t == cs("f32").as_slice() || t == cs("float").as_slice()
}

/// `clean.rfind(name, 0, end)`.
fn rfind_before(clean: &[char], name: &[char], end: usize) -> Option<usize> {
    if name.len() > end {
        return None;
    }
    (0..=end - name.len()).rev().find(|&i| clean[i..i + name.len()] == *name)
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    if arch != Some(&cs("mips")[..]) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    if re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&hs, 0).is_some()
    {
        return Ok(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&hs)
        .iter()
        .map(|m| group(&hs, m, 1).to_vec())
        .collect();
    if ["f64", "double", "f32", "float"].iter().any(|k| macros.contains(&cs(k))) {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let sig_start = rfind_before(clean, name, part.opening).map(|p| p as isize).unwrap_or(-1);
    // Python slice `clean[sig_start:opening]`; -1 means the last character (never happens: the view found the name).
    let sig_from = if sig_start < 0 { clean.len().saturating_sub(1) } else { sig_start as usize };
    let signature = slice(clean, sig_from, part.opening);
    if re(r"\bvolatile\b").search(signature, 0).is_some() {
        return Ok(vec![]);
    }
    let floats: BTreeSet<Text> = re(&format!(r"\b(?:f32|float)\s+({IDENT})\s*(?=[,)])"))
        .find_all(signature)
        .iter()
        .map(|m| group(signature, m, 1).to_vec())
        .collect();
    let body = part.body();
    let decl_re = re(&format!(r"\b(f64|double|f32|float)\s+({IDENT})\s*;"));
    let region = slice(clean, part.opening + 1, part.end);
    let mut declarations: Vec<Decl> = vec![];
    for m in decl_re.find_all(region) {
        let start = part.opening + 1 + m[0].unwrap();
        let var = group(region, &m, 2).to_vec();
        let prefix = slice(clean, part.opening + 1, start);
        let e = esc(&var);
        let opens = prefix.iter().filter(|&&c| c == '{').count();
        let closes = prefix.iter().filter(|&&c| c == '}').count();
        if opens != closes
            || re(r"\bvolatile\s*$").search(prefix, 0).is_some()
            || macros.contains(&var)
            || re(&format!(r"(?&)\s*\(*\s*{e}\b")).search(body, 0).is_some()
            || re(&format!(r"\b{IDENT}\s+\**\s*{e}\s*(?=[;=,\[])")).find_all(body).len() != 1
            || re(&format!(r"\b{e}\b")).search(signature, 0).is_some()
        {
            continue;
        }
        let Some(d) = decl_re.match_at(clean, start) else { continue };
        declarations.push(Decl { start: d[0].unwrap(), end: d[1].unwrap(), type_span: span(&d, 1), name_span: span(&d, 2) });
    }
    if declarations.is_empty() {
        return Ok(vec![]);
    }
    let Some(flow) = Flow::build(part.clone(), &declarations)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let decl_names: BTreeSet<Text> = declarations.iter().map(|d| d.name(&part).to_vec()).collect();
    let mut result: Vec<(&'static str, Text)> = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*\)\s*\{{"));
    let arm_blockers = re(&format!(
        r"[{{}}:]|\b(?:goto|break|continue|return|case|static|typedef|struct|union)\b|\b(?:int|char|short|long|float|double|[su](?:8|16|32)|f32|f64)\s+\**\s*{IDENT}\b"
    ));
    for hit in guard_re.find_all(body) {
        let guard = group(body, &hit, 1).to_vec();
        let g = esc(&guard);
        if macros.contains(&guard) || (!floats.contains(&guard) && !decl_names.contains(&guard)) {
            continue;
        }
        if floats.contains(&guard) && re(&format!(r"\b(?:f32|float|f64|double|int)\s+\**\s*{g}\b")).search(body, 0).is_some() {
            continue;
        }
        let first = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(end) = close(clean, first, '{', '}') else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(slice(clean, end, clean.len()), 0) else { continue };
        let second = end + other[1].unwrap() - 1;
        let Some(stop) = close(clean, second, '{', '}') else { continue };
        let left = collapse(slice(clean, first + 1, end - 1));
        let right = collapse(slice(clean, second + 1, stop - 1));
        if left.is_empty() || left != right {
            continue;
        }
        let pos = part.opening + 1 + hit[2].unwrap();
        let Some(index) = flow.nodes.iter().position(|n| n.start <= pos && pos < n.end) else { continue };
        let Some(dominating) = dom.get(&index) else { continue };
        let mut initialized: Vec<&Decl> = vec![];
        for decl in &declarations {
            let variable = esc(decl.name(&part));
            let pattern = format!(r"\s*{variable}\s*=(?!=)[^;]+;\s*");
            let word = re(&format!(r"\b{variable}\b"));
            let found = dominating.iter().any(|&i| {
                if i == index {
                    return false;
                }
                let text = slice(clean, flow.nodes[i].start, flow.nodes[i].end);
                if fullmatch(&pattern, text).is_none() {
                    return false;
                }
                let eq = text.iter().position(|&c| c == '=').unwrap();
                word.search(&text[eq + 1..], 0).is_none()
            });
            if found {
                initialized.push(decl);
            }
        }
        if floats.contains(&guard) {
            for decl in &initialized {
                if f64_type(decl.type_(&part)) {
                    result.push((FAMILY, edit(source, &[(pos, pos + guard.len(), decl.name(&part).to_vec())])));
                }
            }
        } else if initialized.iter().any(|d| d.name(&part) == guard.as_slice()) && arm_blockers.search(&left, 0).is_none() {
            let arm = slice(source, first + 1, end - 1).to_vec();
            for decl in &initialized {
                if !f32_type(decl.type_(&part)) || decl.name(&part) == guard.as_slice() {
                    continue;
                }
                let mut nested = cs(" if (");
                nested.extend_from_slice(decl.name(&part));
                nested.extend(cs(") {"));
                nested.extend_from_slice(&arm);
                nested.extend(cs("} else {"));
                nested.extend_from_slice(&arm);
                nested.extend(cs("} "));
                result.push((NESTED, edit(source, &[(first + 1, end - 1, nested.clone())])));
                result.push((NESTED, edit(source, &[(second + 1, stop - 1, nested)])));
            }
        }
        if result.len() >= LIMIT {
            result.truncate(LIMIT);
            return Ok(result);
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "identical_float_guard.variants" => {
            if a.len() < 2 || a.len() > 4 || a[0] == "none" || a[1] == "none" || a.get(2) == Some(&"none") {
                return Some("ni".into());
            }
            let header = if a.len() >= 3 { text(a[2]) } else { vec![] };
            let arch = if a.len() == 4 && a[3] != "none" { Some(text(a[3])) } else { None };
            Some(match variants(&text(a[0]), &text(a[1]), &header, arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
