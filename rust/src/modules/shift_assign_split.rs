//! shift_assign_split.py: a left shift written as its own statement (`X = E << K;` -> `X = E; X <<= K;`).
//! Texts are `&[char]` (Python code points), every index a code-point offset.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "shift_assign_split";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_closed(expr)`: whether `expr` is a single identifier or one parenthesized group spanning all of it.
pub fn closed(expr: &[char]) -> bool {
    let ident_full = rx(&[&cs(&format!(r"(?:{IDENT})\Z"))], 0);
    if ident_full.match_at(expr, 0).is_some() {
        return true;
    }
    if expr.first() != Some(&'(') || expr.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    for (at, &ch) in expr.iter().enumerate() {
        depth += match ch {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth == 0 {
            return at == expr.len() - 1;
        }
    }
    false
}

/// `variants(source, name)`: `[(family, new_source)]` splitting `X = E << K;` into `X = E; X <<= K;`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b")
        .search(part.body(), 0)
        .is_some()
    {
        return vec![];
    }
    let clean = &part.clean;
    let decl_re = re(&format!(r"(?<![\w*])(?:{INTEGER})\s+(?P<name>{IDENT})\s*(?=[;=])"));
    let body_region = slice(clean, part.opening, part.end);
    let locals: BTreeSet<Text> = decl_re
        .find_all(body_region)
        .into_iter()
        .map(|m| gn(body_region, &m, &decl_re, "name"))
        .collect();
    let statement = re(&format!(
        r"(?<=[;{{}}])\s*(?P<text>(?P<dest>{IDENT})\s*=(?!=)\s*(?P<expr>[^;{{}}=]+?)\s*<<\s*(?P<count>0[xX][0-9a-fA-F]+|\d+)\s*;)"
    ));
    let mut_re = re(r"\+\+|--");
    let all_hits = finditer(&statement, clean, part.opening, part.end);
    let sites: Vec<&Vec<Option<usize>>> = all_hits
        .iter()
        .filter(|hit| {
            let dest = gn(clean, hit, &statement, "dest");
            let expr = gn(clean, hit, &statement, "expr");
            locals.contains(&dest)
                && closed(strip(&expr))
                && mut_re.search(&expr, 0).is_none()
                && re(&format!(r"\b{}\b", esc(&dest)))
                    .search(&expr, 0)
                    .is_none()
        })
        .collect();
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Vec<Option<usize>>]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for hit in chosen {
            let (t_start, t_end) = gspan(hit, &statement, "text").unwrap();
            let (e_start, e_end) = gspan(hit, &statement, "expr").unwrap();
            let dest = st(&gn(clean, hit, &statement, "dest"));
            let count = st(&gn(clean, hit, &statement, "count"));
            let line = (rfind_char(source, '\n', t_start) + 1) as usize;
            let indent = slice(source, line, t_start);
            let between = if strip(indent).is_empty() {
                format!("\n{}", st(indent))
            } else {
                " ".to_string()
            };
            let value = st(strip(slice(source, e_start, e_end)));
            edits.push((
                t_start,
                t_end,
                cs(&format!("{dest} = {value};{between}{dest} <<= {count};")),
            ));
        }
        edit(source, &edits)
    };
    let mut chosen_list: Vec<Vec<&Vec<Option<usize>>>> = vec![];
    if sites.len() > 1 {
        chosen_list.push(sites.clone());
    }
    for &site in &sites {
        chosen_list.push(vec![site]);
    }
    let mut results: Vec<(Text, Text)> = vec![];
    for chosen in chosen_list {
        let item = (cs(FAMILY), build(&chosen));
        if !results.contains(&item) {
            results.push(item);
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_assign_split.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        "shift_assign_split._closed" => {
            if a.is_empty() || a[0] == "none" {
                return Some("ni".into());
            }
            Some(b(closed(&text(a[0]))))
        }
        _ => None,
    }
}
