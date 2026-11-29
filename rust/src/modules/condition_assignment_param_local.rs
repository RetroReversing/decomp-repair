//! condition_assignment_param_local.py: `if (p < (v = E)) { v = (s32) p; }` split into the assignment and a local copy of
//! the parameter. `variants` answers `None` (ni) when Python raises (`_insert_declaration` finding no indented line).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, lstrip, slice};
use super::store_run_order::insert_declaration;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "condition_assignment_param_local";

/// `variants(source, name)`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = &part.clean;
    let head_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*(<=|>=|<|>)\s*\(\s*({IDENT})\s*=\s*"));
    let mut out: Vec<(String, Text)> = vec![];
    for head in finditer(&head_re, body, part.opening, part.end) {
        let (hs, he) = (head[0].unwrap(), head[1].unwrap());
        let first = (hs..body.len()).find(|&i| body[i] == '(').unwrap();
        let second = (first + 1..body.len()).find(|&i| body[i] == '(').unwrap();
        let Some(stop) = close_paren(body, second) else { continue };
        let expression: Text = lstrip(rstrip(slice(source, he, stop - 1))).to_vec();
        let (p, op, v) = (group(body, &head, 1).to_vec(), group(body, &head, 2).to_vec(), group(body, &head, 3).to_vec());
        let ps: String = p.iter().collect();
        let vs: String = v.iter().collect();
        let tail = re(&format!(r"\s*\)\s*\)\s*{{\s*{vs}\s*=\s*(?:\(\s*s32\s*\)\s*)?{ps}\s*;\s*}}"));
        let Some(arm) = tail.match_at(body, stop - 1) else { continue };
        if expression.is_empty() { continue; }
        let arm_end = arm[1].unwrap();
        let lead = re(r"([ \t]*)$").search(slice(source, 0, hs), 0).map(|m| slice(source, 0, hs)[m[2].unwrap()..m[3].unwrap()].to_vec()).unwrap();
        let local: Text = cs(&format!("{ps}c"));
        let words = re(IDENT).find_all(slice(body, part.opening, part.end));
        if words.iter().any(|m| body[part.opening..][m[0].unwrap()..m[1].unwrap()] == local[..]) { continue; }
        let l: String = lead.iter().collect();
        let lo: String = local.iter().collect();
        let ops: String = op.iter().collect();
        let exps: String = expression.iter().collect();
        for (use_, copy) in [(lo.clone(), format!("{lo} = (s32) {ps};\n{l}")), (ps.clone(), String::new())] {
            let new = format!("{vs} = {exps};\n{l}{copy}if ({use_} {ops} {vs}) {{\n{l}    {vs} = {use_};\n{l}}}");
            let child = edit(source, &[(hs, arm_end, cs(&new))]);
            if let Some(moved) = view(&child, name) {
                let result = if use_ == lo {
                    match insert_declaration(&child, &moved, &format!("s32 {lo};")) { Ok(t) => t, Err(_) => return None }
                } else { child };
                out.push((FAMILY.to_string(), result));
            }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out { if !seen.contains(&item) { seen.push(item); } }
    seen.truncate(4);
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_assignment_param_local.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
