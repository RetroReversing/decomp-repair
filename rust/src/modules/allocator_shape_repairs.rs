//! allocator_shape_repairs.py: small allocator-facing C shapes (`constant_index_temporary`, `balanced_call_references`,
//! `balanced_pointer_calls`). Public: [`indices`], [`balanced_calls`], [`variants`]. Complete; a flow nested beyond
//! `local_flow::MAX_DEPTH` (reached through `allocator_call_guards.variants`) is handed back (`Err(Bail)`, `ni`).
use super::allocator_call_guards;
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, find_text, finditer, group, re, re_m, rstrip, slice};
use super::wave21a_util::{dedup, encode, esc, Bail, Text};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 3] = ["constant_index_temporary", "balanced_call_references", "balanced_pointer_calls"];

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

/// Python's `items[-n:]`.
fn tail<T>(items: &[T], n: usize) -> &[T] {
    &items[items.len().saturating_sub(n)..]
}

/// `indices(source, name)`.
pub fn indices(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let fresh = "__repair_constant_index";
    let body = part.body();
    if find_text(source, &cs(fresh), 0).is_some() || re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let pointers: BTreeSet<Text> = re(&format!(r"\b(?:[su]32|int|unsigned int)\s*\*\s*({IDENT})\b"))
        .find_all(body)
        .iter()
        .map(|m| group(body, m, 1).to_vec())
        .collect();
    let hits: Vec<Vec<Option<usize>>> = finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*\[\s*0\s*\]\s*=\s*({NUMBER})\s*;")), body, 0, body.len())
        .into_iter()
        .filter(|h| pointers.contains(group(body, h, 1)) && count(&body[..h[0].unwrap()], '(') == count(&body[..h[0].unwrap()], ')'))
        .collect();
    let zero = re(r"\[\s*0\s*\]");
    let index_text = |statement: &[char]| -> Text {
        match zero.search(statement, 0) {
            Some(m) => {
                let mut out = statement[..m[0].unwrap()].to_vec();
                out.extend(cs(&format!("[{fresh}]")));
                out.extend_from_slice(&statement[m[1].unwrap()..]);
                out
            }
            None => statement.to_vec(),
        }
    };
    let span = |h: &Vec<Option<usize>>| (part.opening + 1 + h[0].unwrap(), part.opening + 1 + h[1].unwrap());
    let mut result: Vec<Text> = vec![];
    for hit in tail(&hits, 4).iter().rev() {
        let (a, b) = span(hit);
        let indexed = index_text(slice(source, a, b));
        for local in [false, true] {
            let mut replacement = cs("{");
            if local {
                replacement.extend(cs(&format!("int {fresh};")));
            }
            replacement.extend(cs(&format!("{fresh}=0;")));
            replacement.extend_from_slice(&indexed);
            replacement.push('}');
            let mut edits = vec![(a, b, replacement)];
            if !local {
                edits.push((part.opening + 1, part.opening + 1, cs(&format!("\nint {fresh};"))));
            }
            result.push(edit(source, &edits));
        }
    }
    let n = hits.len();
    let pairs: [&[Vec<Option<usize>>]; 2] = [tail(&hits, 2), &hits[n.saturating_sub(4)..n.saturating_sub(2)]];
    for pair in pairs {
        if pair.len() != 2 {
            continue;
        }
        let mut edits = vec![(part.opening + 1, part.opening + 1, cs(&format!("\nint {fresh};")))];
        for hit in pair {
            let (a, b) = span(hit);
            let statement = index_text(slice(source, a, b));
            let mut r = cs(&format!("{{{fresh}=0;"));
            r.extend(statement);
            r.push('}');
            edits.push((a, b, r));
        }
        result.push(edit(source, &edits));
    }
    let mut out = dedup(result);
    out.truncate(10);
    out
}

/// `balanced_calls(source, name, header='')`.
pub fn balanced_calls(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let mut sh = source.to_vec();
    sh.push('\n');
    sh.extend_from_slice(header);
    let macros: BTreeSet<Text> = re_m(r"^\s*#\s*define\s+(\w+)").find_all(&sh).iter().map(|m| group(&sh, m, 1).to_vec()).collect();
    let Some(part) = view(source, name) else { return vec![] };
    let marker = "__repair_call_balance";
    let body = part.body();
    if find_text(source, &cs(marker), 0).is_some() || re(r"\b(?:asm|__asm__|goto|case|default)\b").search(body, 0).is_some() {
        return vec![];
    }
    let declarations = locals_for(&part);
    let decl = |n: &[char]| declarations.iter().rev().find(|d| d.name(&part) == n);
    let mut guards: Vec<(Text, usize)> = vec![];
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*=\s*{NUMBER}\s*;")), body, 0, body.len()) {
        let prefix = rstrip(&body[..hit[0].unwrap()]);
        let var = group(body, &hit, 1).to_vec();
        let Some(d) = decl(&var) else { continue };
        let ty = d.type_(&part);
        if ["int", "s32", "u32", "unsigned int"].iter().any(|t| cs(t) == ty)
            && count(prefix, '{') == count(prefix, '}')
            && prefix.last().map_or(true, |c| ";{}".contains(*c))
            && !guards.iter().any(|g| g.0 == var)
        {
            guards.push((var, hit[1].unwrap()));
        }
    }
    let mut calls: Vec<(Text, usize, usize)> = vec![];
    let excluded = ["if", "while", "for", "switch", "sizeof"];
    for hit in finditer(&re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\(")), body, 0, body.len()) {
        let callee = group(body, &hit, 1).to_vec();
        if excluded.iter().any(|e| cs(e) == callee) || macros.contains(&callee) || decl(&callee).is_some() {
            continue;
        }
        let prefix = &body[..hit[0].unwrap()];
        if count(prefix, '(') != count(prefix, ')') {
            continue;
        }
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close_paren(&part.clean, opening).filter(|&e| e != 0) else { continue };
        if let Some(s) = re(r"\s*;").match_at(slice(&part.clean, end, part.clean.len()), 0) {
            calls.push((callee, part.opening + 1 + hit[0].unwrap(), end + s[1].unwrap()));
        }
    }
    let freq = |c: &Text| calls.iter().filter(|x| x.0 == *c).count();
    let mut pools: Vec<Vec<Text>> = vec![];
    for (guard, initialized) in guards.iter().take(2) {
        let mut pool = vec![];
        let mut available: Vec<&(Text, usize, usize)> = calls.iter().filter(|c| c.1 >= part.opening + 1 + initialized).collect();
        available.sort_by_key(|c| std::cmp::Reverse(freq(&c.0)));
        available.truncate(6);
        let mut groups: Vec<Vec<&(Text, usize, usize)>> = available.iter().map(|c| vec![*c]).collect();
        for w in available.windows(2) {
            if w[0].0 == w[1].0 {
                groups.push(vec![w[0], w[1]]);
            }
        }
        for g in groups {
            let mut edits = vec![];
            for (_, a, b) in g {
                let statement = slice(source, *a, *b);
                let mut r = cs(&format!("/*{marker}*/if("));
                r.extend_from_slice(guard);
                r.extend(cs("){"));
                r.extend_from_slice(statement);
                r.extend(cs("}else{"));
                r.extend_from_slice(statement);
                r.push('}');
                edits.push((*a, *b, r));
            }
            pool.push(edit(source, &edits));
        }
        pool.truncate(8);
        pools.push(pool);
    }
    let longest = pools.iter().map(|p| p.len()).max().unwrap_or(0);
    let mut out = vec![];
    for k in 0..longest {
        for p in &pools {
            if let Some(item) = p.get(k) {
                out.push(item.clone());
            }
        }
    }
    out.truncate(16);
    let _ = esc;
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let mut out: Vec<(&'static str, Text)> = indices(source, name).into_iter().map(|s| (FAMILIES[0], s)).collect();
    out.extend(balanced_calls(source, name, header).into_iter().map(|s| (FAMILIES[1], s)));
    out.extend(allocator_call_guards::variants(source, name, header)?);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text};
    match name {
        "allocator_shape_repairs.indices" | "allocator_shape_repairs.balanced_calls" | "allocator_shape_repairs.variants" => {
            let calls = name.ends_with("balanced_calls") || name.ends_with("variants");
            let max = if calls { 3 } else { 2 };
            if a.len() < 2 || a.len() > max || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            let (src, n) = (text(a[0]), text(a[1]));
            Some(match name {
                "allocator_shape_repairs.indices" => list(&indices(&src, &n), |t| s(t)),
                "allocator_shape_repairs.balanced_calls" => list(&balanced_calls(&src, &n, &header), |t| s(t)),
                _ => match variants(&src, &n, &header) {
                    Ok(r) => encode(&r),
                    Err(_) => "ni".into(),
                },
            })
        }
        _ => None,
    }
}
