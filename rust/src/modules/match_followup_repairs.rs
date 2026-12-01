//! match_followup_repairs.py: bounded same-width zero-test and declared pointer-call lifetime hypotheses. Complete for every argument.
use super::call_lifetime_repairs::block_path;
use super::csource::find;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close_paren, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, strip, sub};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const WORD: [&str; 5] = ["int", "unsigned int", "signed int", "s32", "u32"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return result };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return result;
    }
    let body = part.body();
    let locals: Vec<_> = locals_for(&part).into_iter().filter(|d| WORD.contains(&d.type_(&part).iter().collect::<String>().as_str())).collect();
    let zero = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*;\s*\2--\s*;\s*if\s*\(\s*\1\s*!=\s*0\s*\)"));
    for hit in zero.find_all(body).iter().take(3) {
        let (copy, origin) = (grp(body, hit, 1).unwrap(), grp(body, hit, 2).unwrap());
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !locals.iter().any(|d| d.name(&part) == copy) || !locals.iter().any(|d| d.name(&part) == origin) {
            continue;
        }
        for spare in &locals {
            let sname = spare.name(&part);
            if sname == copy || sname == origin || !refs(&part, spare).is_empty() || spare.end >= part.opening + 1 + hs {
                continue;
            }
            let path = block_path(&part, spare.start);
            let here = block_path(&part, part.opening + 1 + hs);
            if here.len() < path.len() || here[..path.len()] != path[..] {
                continue;
            }
            let replacement = sub(&re(&format!(r"\b{}\b", e(copy))), sname, &body[hs..he], 0);
            result.push(("word_zero_test_reuse".to_string(), edit(source, &[(part.opening + 1 + hs, part.opening + 1 + he, replacement)])));
            if result.len() >= 3 {
                break;
            }
        }
    }
    // No prototype inference: accept only an explicit no-argument pointer-return declaration.
    let mut context = part.clean[..part.opening].to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macro_names: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&both).iter().map(|m| grp(&both, m, 1).unwrap().to_vec()).collect();
    let prototypes = re(&format!(r"\b((?:const\s+)?(?:struct\s+)?{IDENT}\s*\*)\s*({IDENT})\s*\(\s*(?:void)?\s*\)\s*;")).find_all(&context);
    let norm = |t: &[char]| -> Vec<Vec<char>> { words(t).iter().map(|w| w.to_vec()).collect() };
    let keywords = ["if", "while", "for", "switch", "sizeof"];
    for proto in prototypes.iter().take(16) {
        let (ptype, callee) = (grp(&context, proto, 1).unwrap(), grp(&context, proto, 2).unwrap());
        if macro_names.contains(callee) {
            continue;
        }
        let mut kinds: Vec<Vec<Vec<char>>> = vec![];
        for p in &prototypes {
            if grp(&context, p, 2).unwrap() == callee {
                let k = norm(grp(&context, p, 1).unwrap());
                if !kinds.contains(&k) {
                    kinds.push(k);
                }
            }
        }
        if kinds.len() != 1 || find(source, callee).is_some() {
            continue;
        }
        let region = slice(&part.clean, part.opening, part.end);
        let Some(pointer) = re(&format!(r"{}\s*({IDENT})\s*;", e(ptype))).search(region, 0) else { continue };
        let variable = grp(region, &pointer, 1).unwrap();
        let pointer_start = part.opening + pointer[2].unwrap();
        if re(&format!(r"\b{}\b", e(variable))).find_all(body).len() != 1 {
            continue;
        }
        for call in re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(")).find_all(body) {
            let word = grp(body, &call, 1).unwrap();
            if keywords.iter().any(|k| cs(k) == word) || macro_names.contains(word) {
                continue;
            }
            let opening = part.opening + call[1].unwrap();
            let Some(end) = close_paren(&part.clean, opening) else { continue };
            let semi = re(r"\s*;");
            let Some(suffix) = semi.match_at(slice_from(&part.clean, end), 0) else { continue };
            let mut args: Vec<Text> = split_top_level(slice(&part.clean, opening + 1, end - 1));
            let callee_call = re(&format!(r"{}\s*\(\s*\)\Z", e(callee)));
            let nested: Vec<usize> = (0..args.len()).filter(|&i| fullmatch(&[&cs(&format!(r"{}\s*\(\s*\)", e(callee)))], 0, strip(&args[i])).is_some()).collect();
            let _ = callee_call;
            if nested.len() != 1 {
                continue;
            }
            let mut remaining: Text = vec![];
            let mut first = true;
            for (i, a) in args.iter().enumerate() {
                if i != nested[0] {
                    if !first {
                        remaining.push(',');
                    }
                    first = false;
                    remaining.extend_from_slice(a);
                }
            }
            if re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(")).search(&remaining, 0).is_some() {
                continue;
            }
            // Do not stage calls in loop headers or across labels/scopes.
            let prefix = &body[..call[0].unwrap()];
            if prefix.iter().filter(|&&c| c == '(').count() != prefix.iter().filter(|&&c| c == ')').count() {
                continue;
            }
            let start = part.opening + 1 + call[0].unwrap();
            let declaration = pointer_start;
            let path = block_path(&part, declaration);
            if declaration >= start {
                continue;
            }
            let there = block_path(&part, start);
            if there.len() < path.len() || there[..path.len()] != path[..] {
                continue;
            }
            args[nested[0]] = variable.to_vec();
            let stop = end + suffix[1].unwrap();
            let original = &source[start..stop];
            let opening_relative = opening - start;
            let mut rewritten: Text = original[..opening_relative + 1].to_vec();
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    rewritten.extend_from_slice(&cs(", "));
                }
                rewritten.extend_from_slice(a);
            }
            rewritten.extend_from_slice(&original[end - start - 1..]);
            let mut replacement: Text = vec!['\n'];
            replacement.extend_from_slice(variable);
            replacement.extend_from_slice(&cs(" = "));
            replacement.extend_from_slice(callee);
            replacement.extend_from_slice(&cs("();\n"));
            replacement.extend_from_slice(&rewritten);
            result.push(("pointer_call_staging".to_string(), edit(source, &[(start, stop, replacement)])));
            if result.iter().filter(|(f, _)| f == "pointer_call_staging").count() >= 3 {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "match_followup_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
