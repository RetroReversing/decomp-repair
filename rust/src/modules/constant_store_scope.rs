//! constant_store_scope.py: bounded constant-store lifetimes and single memory-store scopes.
//! Public: [`variants`]`(source, name, header)`. Complete; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, INTEGER, NUMBER};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::{encode, Bail};
use super::{cs, wave21a_util::Text};
use std::collections::BTreeSet;

pub const FAMILY: &str = "constant_store_scope";
pub const DIRECT_FAMILY: &str = "constant_memory_store_scope";
const LIMIT: usize = 4;

type Out = Vec<(&'static str, Text)>;

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn replace_const(context: &[char]) -> Text {
    super::csource::sub(&re(r"\bconst\b"), context, &cs("volatile"))
}

fn ends_in(t: &[char], set: &str) -> bool {
    matches!(rstrip(t).last(), Some(c) if set.contains(*c))
}

/// `direct_store_scopes(source, part, directives)`.
fn direct_store_scopes(source: &[char], part: &View, directives: &[Text]) -> Out {
    let mut result = vec![];
    let pattern = re(&format!(r"(?:\*\s*(?:\(\s*{INTEGER}\s*\*\s*\)\s*)?{IDENT})\s*=\s*[-+]?\s*{NUMBER}\s*;"));
    let body = part.body();
    for hit in finditer(&pattern, body, 0, body.len()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let stop = part.opening + 1 + hit[1].unwrap();
        let before = slice(&part.clean, part.opening + 1, start);
        if !(rstrip(before).is_empty() || ends_in(before, ";{}")) {
            continue;
        }
        if count(before, '(') != count(before, ')') || count(before, '[') != count(before, ']') {
            continue;
        }
        let braces: Vec<usize> = (part.opening..start)
            .filter(|&a| part.clean[a] == '{' && close(&part.clean, a, '{', '}').unwrap_or(0) >= stop)
            .collect();
        if let Some(&mx) = braces.iter().max() {
            if re(r"\bdo\s*$").search(&part.clean[..mx], 0).is_some() {
                continue;
            }
        }
        let tokens = idents(group(body, &hit, 0));
        if directives.iter().any(|line| idents(line).intersection(&tokens).next().is_some()) {
            continue;
        }
        let mut text = cs("do {");
        text.extend_from_slice(&source[start..stop]);
        text.extend(cs("}while(0);"));
        result.push((DIRECT_FAMILY, edit(source, &[(start, stop, text)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Out, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let flow = analyze_checked(source, name, None, false)?;
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"__LINE__").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let qualified = qualified_types(&replace_const(&context));
    let allowed: [Text; 5] = [cs("s32"), cs("u32"), cs("int"), cs("signed int"), cs("unsigned int")];
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for d in locals_for(&part) {
        let t = d.type_(&part).to_vec();
        if allowed.contains(&t) && !qualified.contains(&t) {
            let n = d.name(&part).to_vec();
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let directives: Vec<Text> =
        finditer(&re_m(r"^\s*#.*$"), &context, 0, context.len()).iter().map(|m| group(&context, m, 0).to_vec()).collect();
    if directives.iter().any(|l| rstrip(l).last() == Some(&'\\')) {
        return Ok(vec![]);
    }
    let direct = direct_store_scopes(source, &part, &directives);
    let Some(flow) = flow else { return Ok(direct) };
    let lookup = |n: &[char]| declarations.iter().find(|(k, _)| k == n).map(|(_, d)| d.clone());
    let mut result: Out = vec![];
    let body = part.body();
    let pattern = re(&format!(r"\b({IDENT})\s*=\s*([-+]?\s*{NUMBER})\s*;\s*({IDENT}\s*->\s*{IDENT})\s*=\s*\1\s*;"));
    for hit in finditer(&pattern, body, 0, body.len()) {
        let origin = group(body, &hit, 1).to_vec();
        let Some(origin_decl) = lookup(&origin) else { continue };
        if !flow.names.contains(&origin) {
            continue;
        }
        let (start, stop) = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap());
        let (Some(assignment), Some(store)) = (flow.at(start), flow.at(stop - 1)) else { continue };
        if std::ptr::eq(assignment, store) || !ends_in(slice(&part.clean, part.opening + 1, start), ";{}") {
            continue;
        }
        let store_index = flow.nodes.iter().position(|n| n == store).unwrap();
        if flow.nodes.iter().any(|n| !std::ptr::eq(n, assignment) && n.successors.contains(&store_index)) {
            continue;
        }
        if store.successors.iter().any(|&n| flow.nodes[n].live.contains(&origin)) {
            continue;
        }
        let mut candidates: Vec<(usize, Text)> = vec![];
        for (variable, decl) in &declarations {
            if !flow.names.contains(variable) || *variable == origin || decl.type_(&part) != origin_decl.type_(&part) || decl.end >= start {
                continue;
            }
            let scopes: Vec<usize> = (part.opening..decl.start)
                .filter(|&a| part.clean[a] == '{' && close(&part.clean, a, '{', '}').unwrap_or(0) > decl.end)
                .collect();
            let Some(&innermost) = scopes.iter().max() else { continue };
            if close(&part.clean, innermost, '{', '}').unwrap_or(0) <= stop {
                continue;
            }
            let previous: Vec<usize> = refs(&part, decl).iter().map(|r| r.0).filter(|&p| p < start).collect();
            if previous.is_empty() || !flow.dead(variable, start) {
                continue;
            }
            let mut tokens = idents(group(body, &hit, 3));
            tokens.insert(origin.clone());
            tokens.insert(variable.clone());
            tokens.insert(decl.type_(&part).to_vec());
            if directives.iter().any(|line| idents(line).intersection(&tokens).next().is_some()) {
                continue;
            }
            candidates.push((*previous.iter().max().unwrap(), variable.clone()));
        }
        candidates.sort();
        candidates.reverse();
        for (_, variable) in candidates.into_iter().take(2) {
            let mut r = cs("do {");
            r.extend_from_slice(&variable);
            r.push('=');
            r.extend_from_slice(group(body, &hit, 2));
            r.push(';');
            r.extend_from_slice(group(body, &hit, 3));
            r.push('=');
            r.extend_from_slice(&variable);
            r.extend(cs(";}while(0);"));
            result.push((FAMILY, edit(source, &[(start, stop, r)])));
            if result.len() >= LIMIT {
                result.extend(direct);
                return Ok(result);
            }
        }
    }
    result.extend(direct);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "constant_store_scope.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
