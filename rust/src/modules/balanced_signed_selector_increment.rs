//! balanced_signed_selector_increment.py: pair a signed byte selector with an explicit saved byte increment.
//! Public Python-named function: `variants(source, name, rows, *, header='')`; `rows` are `(mark, left, right)` triples.
//! `None` (ni) where Python raises (`integer` of a literal past 128 bits) or the flow nesting is deeper than the Rust
//! flow reads (`local_flow::MAX_DEPTH`).
use super::integer_repair_support::{edit, integer, locals_for, refs, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, visible};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Row = (Text, Text, Text);

const FAMILY: &str = "balanced_signed_selector_increment";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn split_ws(t: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in t.chars() {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fm(pattern: &str, text: &str) -> Option<Vec<String>> {
    let t: Text = text.chars().collect();
    let m = re(&format!(r"(?:{pattern})\Z")).match_at(&t, 0)?;
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) { (Some(a), Some(b)) => st(&t[a..b]), _ => String::new() }).collect())
}

fn int(t: &str) -> R<i128> {
    integer(&t.chars().collect::<Vec<_>>()).ok_or(())
}

fn addr() -> String {
    format!(r"({NUMBER})(\(\$\w+\))")
}

type Witness = Vec<(i128, i128, i128, i128)>;

fn evidence(rows: &[Row]) -> R<Witness> {
    let target: Vec<(usize, String)> = rows.iter().enumerate().filter(|(_, r)| !r.1.is_empty()).map(|(i, r)| (i, st(&r.1))).collect();
    let right = |from: usize, to: usize| -> HashSet<String> { rows[from..to.min(rows.len())].iter().map(|r| st(&r.2)).collect() };
    let mut selectors: Vec<(usize, i128)> = vec![];
    let mut counters: Vec<(usize, i128, i128, i128)> = vec![];
    let signed_load = format!(r"lb \$v1, {}", addr());
    let byte_store = format!(r"sb \$v0, {}", addr());
    let predicate = format!(r"slti \$v1, \$v1, ({NUMBER})");
    if target.len() < 7 {
        return Ok(vec![]);
    }
    for j in 0..target.len() - 6 {
        let (index, op) = (target[j].0, &target[j].1);
        let following: Vec<&String> = target[j + 1..j + 7].iter().map(|t| &t.1).collect();
        let (branch, first, lower, second, upper) = (following[0], following[1], following[2], following[3], following[4]);
        let selector = fm(&signed_load, op);
        let destination: Vec<String> = split_ws(branch).into_iter().skip(2).take(1).collect();
        let lw = split_ws(lower);
        let up = split_ws(upper);
        if let Some(sel) = &selector {
            if branch.starts_with("bltz $v1, ") && first == "slti $v0, $v1, 2"
                && lw.iter().take(2).cloned().collect::<Vec<_>>() == ["bnez", "$v0,"] && lw.iter().skip(2).take(1).cloned().collect::<Vec<_>>() == destination
                && second == "slti $v0, $v1, 4"
                && up.iter().take(2).cloned().collect::<Vec<_>>() == ["beqz", "$v0,"] && up.iter().skip(2).take(1).cloned().collect::<Vec<_>>() == destination
            {
                let current = right(index.saturating_sub(1), target[j + 3].0 + 1);
                if current.contains(&format!("lb $v0, {}{}", sel[1], sel[2])) && current.contains("andi $v1, $v0, 0xffff") {
                    selectors.push((index, int(&sel[1])?));
                }
            }
        }
        let load = fm(&signed_load, op);
        let reset = fm(&byte_store, following[0]);
        let limit = fm(&predicate, following[2]);
        if let (Some(load), Some(reset), Some(limit)) = (&load, &reset, &limit) {
            if reset[2] == load[2] && following[1] == "move $v0, $v1" && following[3].starts_with("beqz $v1, ") && following[4] == "addiu $v0, $v0, 1"
                && *following[5] == format!("sb $v0, {}{}", load[1], load[2])
            {
                let current = right(index, target[j + 6].0 + 1);
                if current.contains(&format!("slti $v0, $v1, {}", limit[1])) && current.contains("addiu $v0, $v1, 1") && !current.contains("move $v0, $v1") {
                    counters.push((index, int(&load[1])?, int(&reset[1])?, int(&limit[1])?));
                }
            }
        }
    }
    let mut out: Witness = vec![];
    for (first, select) in &selectors {
        for (last, count, reset, limit) in &counters {
            if first < last && !out.contains(&(*select, *count, *reset, *limit)) {
                out.push((*select, *count, *reset, *limit));
            }
        }
    }
    Ok(out)
}

/// `_small_cases(part, match)`.
fn small_cases(clean: &[char], match_end: usize) -> R<bool> {
    let Some(limit) = close(clean, match_end - 1, '{', '}') else { return Ok(false) };
    let body = slice(clean, match_end, limit - 1);
    let cases: Vec<Text> = re(r"\bcase\s+([^:]+)\s*:").find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    if cases.len() != 4 {
        return Ok(false);
    }
    let number = re(&format!(r"(?:{NUMBER})\Z"));
    let labels: Vec<Text> = cases.iter().map(|c| super::csource::strip(c).to_vec()).collect();
    if !labels.iter().all(|l| number.match_at(l, 0).is_some()) {
        return Ok(false);
    }
    let mut values: Vec<i128> = vec![];
    for l in &labels {
        let v = integer(l).ok_or(())?;
        if !values.contains(&v) {
            values.push(v);
        }
    }
    values.sort();
    Ok(values == [0, 1, 2, 3])
}

fn run(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> R<Vec<(String, Text)>> {
    let witness = evidence(rows)?;
    if witness.is_empty() {
        return Ok(vec![]);
    }
    let Some((part, context)) = visible(source, name, header) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re(r"\btypedef\b[^;\n]*\b(?:volatile|_Atomic)\b[^;\n]*\b[su](?:8|16)\s*;").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let helper = re(&format!(
        r"\b(?:static\s+inline|inline\s+static)\s+s8\s+({IDENT})\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*int\s+({IDENT})\s*\)\s*\{{\s*return\s+\*\(\(s8\s*\*\)\s*\(\s*\2\s*\+\s*\3\s*\)\s*\);\s*\}}"
    ));
    let helpers: HashSet<Text> = helper.find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let macros: HashSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let locals_found: Vec<(Text, Decl)> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d)).filter(|(n, _)| !macros.contains(n)).collect();
    let find = |n: &[char]| locals_found.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let type_of = |n: &[char]| find(n).map(|d| st(d.type_(&part)));
    let copies: Vec<Text> = locals_found.iter().filter(|(_, d)| ["s16", "short", "signed short"].contains(&st(d.type_(&part)).as_str())).map(|(n, _)| n.clone()).collect();
    if helpers.is_empty() || copies.is_empty() {
        return Ok(vec![]);
    }
    let decls: Vec<Decl> = locals_found.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(vec![]),
        Err(_) => return Err(()),
    };
    let read = format!(
        r"({IDENT})\s*=\s*({IDENT})\(\s*\(char\s*\*\)\s*({IDENT})\s*,\s*({NUMBER})\s*\)\s*;\s*"
    );
    let mode_re = re_m(&format!(r"^[ \t]*{read}switch\s*\(\s*\1\s*\)\s*\{{"));
    let mut modes: Vec<Vec<Option<usize>>> = vec![];
    for m in finditer(&mode_re, clean, part.opening + 1, part.end) {
        let var = group(clean, &m, 1);
        if type_of(var).as_deref() == Some("unsigned short") && helpers.contains(group(clean, &m, 2)) && small_cases(clean, span(&m, 0).1)? && refs(&part, find(var).unwrap()).len() == 2 {
            modes.push(m);
        }
    }
    let field = r"\*\(\(\s*([su]8)\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*\3\s*\)".to_string() + &format!(r"\s*\+\s*({NUMBER})\s*\)\s*\)");
    let counter_re = re_m(&format!(
        r"^[ \t]*{read}\*\(\(\s*u8\s*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\)\s*\3\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)\s*=\s*{NUMBER}\s*;\s*^([ \t]*)if\s*\(\s*\1\s*<\s*({NUMBER})\s*\)\s*\{{\s*{field}\s*=\s*\(s8\)\s*\(\s*(\1)\s*\+\s*1\s*\)\s*;\s*\}}"
    ));
    // groups: 1 var, 2 fn, 3 base, 4 offset, 5 reset_offset, 6 pad, 7 limit, 8 type, 9 field_offset, 10 increment
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&counter_re, clean, part.opening + 1, part.end) {
        let count = group(clean, &m, 1).to_vec();
        let limit = integer(group(clean, &m, 7)).ok_or(())?;
        let offset = integer(group(clean, &m, 4)).ok_or(())?;
        if type_of(&count).as_deref() != Some("s8") || !helpers.contains(group(clean, &m, 2)) || refs(&part, find(&count).unwrap()).len() != 3 || group(clean, &m, 8) != ['s', '8'] {
            continue;
        }
        if integer(group(clean, &m, 9)).ok_or(())? != offset || !(0 < limit && limit < 127) {
            continue;
        }
        let start = span(&m, 6).1;
        let pad = group(clean, &m, 6).to_vec();
        for mode in &modes {
            if span(mode, 0).0 >= span(&m, 0).0 {
                continue;
            }
            let key = (integer(group(clean, mode, 4)).ok_or(())?, offset, integer(group(clean, &m, 5)).ok_or(())?, limit);
            if !witness.contains(&key) {
                continue;
            }
            let both: Text = [group(clean, &m, 0), group(clean, mode, 0)].concat();
            if re(IDENT).find_all(&both).iter().any(|w| macros.contains(&both[w[0].unwrap()..w[1].unwrap()])) {
                continue;
            }
            let mode_var = group(clean, mode, 1).to_vec();
            let decl = find(&mode_var).unwrap();
            if [&count, &mode_var].iter().any(|l| re(&format!(r"\b(?:volatile|_Atomic)\b[^;{{}}\n]*\b{}\b", st(l))).search(&context, 0).is_some()) {
                continue;
            }
            for carry in &copies {
                let cdecl = find(carry).unwrap();
                let words: HashSet<Text> = re(IDENT).find_all(group(clean, &m, 0)).iter().map(|w| group(clean, &m, 0)[w[0].unwrap()..w[1].unwrap()].to_vec()).collect();
                if !flow.names.contains(carry) || !in_scope(&part, cdecl.start, start) || !flow.dead(carry, start + 4) || words.contains(carry) {
                    continue;
                }
                let limit_text = st(group(clean, &m, 7));
                let (c, p) = (st(carry), st(&pad));
                let ct = st(&count);
                let test = format!("{c} = {ct};\n{p}{ct} = ({ct} < {limit_text});\n{p}if ({ct})");
                let brace = start + slice_from(clean, start).iter().position(|&x| x == '{').ok_or(())?;
                let edits = vec![
                    (decl.type_span.0, decl.type_span.1, "s8".chars().collect::<Text>()),
                    (start, brace, format!("{test}\n{p}").chars().collect()),
                    (span(&m, 10).0, span(&m, 10).1, carry.clone()),
                ];
                proposals.push((FAMILY.to_string(), edit(source, &edits)));
                if proposals.len() == 4 {
                    return Ok(proposals);
                }
            }
        }
    }
    Ok(proposals)
}

/// `variants(source, name, rows, *, header='')`; `None` where Python raises or the flow is too deep.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, rows, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "balanced_signed_selector_increment.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[2]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            Some(variants(&text(a[0]), &text(a[1]), &rows, &text(a[3])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
