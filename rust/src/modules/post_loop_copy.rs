//! post_loop_copy.py: a local read right after a call-free loop, copied into a temporary of its own before the loop.
use super::csource::{blank, find, find_char, strip};
use super::integer_repair_support::{address_taken, edit, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "post_loop_copy";
const LIMIT: usize = 4;
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32)";
const KEYWORDS: &str = "if|while|for|switch|return|sizeof|do|else";

/// `_statement_after(clean, at, end)`: (start, end) of the statement that starts at or after `at`, `None` for a block or label.
fn statement_after(clean: &[char], at: usize, end: usize) -> Option<(usize, usize)> {
    let mut start = at;
    while start < end && matches!(clean[start], ' ' | '\t' | '\r' | '\n' | '}') {
        start += 1;
    }
    if start >= end || clean[start] == '{' {
        return None;
    }
    let stop = clean[start..end.min(clean.len())].iter().position(|&c| c == ';')? + start;
    if re(r"(?:if|for|while|do|switch|else|return|goto|break|continue|case|default)\b").match_at(&clean[start..stop], 0).is_some() {
        return None;
    }
    Some((start, stop + 1))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let o = find_char(&clean, '{', sp.0);
    if o < 0 || o as usize >= sp.1 {
        return vec![];
    }
    let opening = o as usize;
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => sp.1,
    };
    let body = &clean[opening..end];
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(body, 0).is_some() {
        return vec![];
    }
    let decl_re = re_m(&format!(r"^([ \t]*)({INTEGER})[ \t]+({IDENT})[ \t]*;[ \t]*\n"));
    let mut decls: Vec<(Text, Text, Text, usize)> = vec![];
    for d in finditer(&decl_re, &clean, opening, end) {
        let n = group(&clean, &d, 3);
        if !decls.iter().any(|x| x.2 == n) && !address_taken(body, n) {
            decls.push((group(&clean, &d, 1).to_vec(), group(&clean, &d, 2).to_vec(), n.to_vec(), span(&d, 0).1));
        }
    }
    let call = re(&format!(r"\b(?!(?:{KEYWORDS})\b){IDENT}\s*\("));
    let lead_re = re(r"^\s*(?:for|while)\s*\(");
    let mut result: Vec<(String, Text)> = vec![];
    for lp in loops_of(&clean, opening, end) {
        let text = &clean[lp.0..lp.1];
        let cut = lead_re.match_at(text, 0).map_or(0, |m| m[1].unwrap());
        if call.search(&text[cut..], 0).is_some() {
            continue;
        }
        let Some(after) = statement_after(&clean, lp.1, end) else { continue };
        let statement = &clean[after.0..after.1];
        for (indent, ty, var, dend) in &decls {
            let v = esc(var);
            let word = re(&format!(r"(?<![\w.>]){v}\b"));
            if word.search(statement, 0).is_none() || word.search(text, 0).is_some() {
                continue;
            }
            if re(&format!(r"(?<![\w.>]){v}\s*(?:=(?!=)|\+\+|--|[-+*/%&|^]=)")).search(statement, 0).is_some() {
                continue;
            }
            let mut copy = var.clone();
            copy.extend(cs("_copy"));
            if re(&format!(r"\b{}\b", esc(&copy))).search(source, 0).is_some() {
                continue;
            }
            let line = source[..lp.0].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
            let lead = &source[line..lp.0];
            if !strip(lead).is_empty() {
                continue;
            }
            let mut ins1 = lead.to_vec();
            ins1.extend_from_slice(&copy);
            ins1.extend(cs(" = "));
            ins1.extend_from_slice(var);
            ins1.extend(cs(";\n"));
            let mut ins2 = indent.clone();
            ins2.extend_from_slice(ty);
            ins2.push(' ');
            ins2.extend_from_slice(&copy);
            ins2.extend(cs(";\n"));
            let mut edits = vec![(line, line, ins1), (*dend, *dend, ins2)];
            for m in finditer(&word, statement, 0, statement.len()) {
                edits.push((after.0 + m[0].unwrap(), after.0 + m[1].unwrap(), copy.clone()));
            }
            let item = (FAMILY.to_string(), edit(source, &edits));
            if !result.contains(&item) {
                result.push(item);
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "post_loop_copy.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
