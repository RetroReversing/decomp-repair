//! no_input_call_join.py: balance a proven no-input call with a witnessed scan flag copy.
//! Complete for every argument except where `Flow` nests beyond the Rust port's depth limit, or where Python's `signature`
//! would return `None` and be subscripted (a TypeError): both answer `ni`.
use super::callee_contracts::signature;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, Decl, View, IDENT};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::strip;
use super::cs;
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "verified_no_input_call_scan_join";
const RETURN: &str = r"(s32|u32|void\s*\*)";

fn st(t: &[char]) -> String { t.iter().collect() }
fn fm(p: &str) -> Regex { re(&format!(r"(?:{p})\Z")) }
fn txt(t: &[char], c: &Caps, k: usize) -> Text { group(t, c, k).to_vec() }
fn idents(t: &[char]) -> BTreeSet<Text> { re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() }
fn macros_of(context: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}
fn count(pattern: &str, t: &[char]) -> usize { re(pattern).find_all(t).len() }

/// `witnesses(rows)`: the callees of the one excess argument move and matching later scan flag lifetime
/// (empty unless one or two). `rows` are `(mark, target, candidate)`.
pub fn witnesses(rows: &[(Text, Text, Text)]) -> BTreeSet<Text> {
    let mut wanted: BTreeSet<Text> = BTreeSet::new();
    let (assign, call_re, arg) = (fm(r"addiu (\$s[0-7]), \$zero, 1"), fm(&format!(r"jal ({IDENT})")), fm(r"move \$a0, \$s[0-7]"));
    if rows.len() < 5 { return wanted }
    for index in 2..rows.len() - 2 {
        let (Some(call), Some(flag)) = (call_re.match_at(&rows[index].1, 0), assign.match_at(&rows[index + 1].1, 0)) else { continue };
        let before = &rows[index - 1];
        if rows[index].1 != rows[index].2 || !before.1.is_empty() || before.2 != rows[index + 1].1
            || arg.match_at(&rows[index + 1].2, 0).is_none() || rows[index - 2].1 != rows[index + 1].2 { continue }
        let flag_name = st(&txt(&rows[index + 1].1, &flag, 1));
        let first_rows = &rows[(index + 2).min(rows.len())..(index + 130).min(rows.len())];
        let second_rows = &rows[(index + 3).min(rows.len())..(index + 131).min(rows.len())];
        for (first, second) in first_rows.iter().zip(second_rows) {
            if first.1 != cs(&format!("move $v0, {flag_name}")) || !first.2.is_empty() { continue }
            let beqz = cs("beqz $v0, ");
            if second.1.starts_with(&beqz) {
                // `replace('$v0', flag, 1)`
                let pos = second.1.windows(3).position(|w| w == ['$', 'v', '0']);
                let replaced: Text = match pos {
                    Some(p) => { let mut v = second.1[..p].to_vec(); v.extend(cs(&flag_name)); v.extend_from_slice(&second.1[p + 3..]); v }
                    None => second.1.clone(),
                };
                if second.2 == replaced {
                    wanted.insert(txt(&rows[index].1, &call, 1));
                    break;
                }
            }
        }
    }
    if !wanted.is_empty() && wanted.len() <= 2 { wanted } else { BTreeSet::new() }
}

/// `_confirmed_result(source, callee)`.
fn confirmed_result(source: &[char], callee: &[char]) -> Option<Text> {
    let clean = blank(source);
    let c = st(callee);
    if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{c}\b")).search(&clean, 0).is_some() { return None }
    let (a, b) = find(&clean, callee)?;
    let region = slice(&clean, a, b);
    let m = fm(&format!(r"\s*{RETURN}\s*{c}\s*\(\s*void\s*\)\s*\{{\s*return\s+{IDENT}\s*;\s*\}}\s*")).match_at(region, 0)?;
    Some(txt(region, &m, 1))
}

/// `variants(source, name, rows, header, matched_callees)`; `None` where the Python raises or the flow is too deep to follow.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char], matched: &[(Text, Text)]) -> Option<Vec<(String, Text)>> {
    let keys: BTreeSet<Text> = matched.iter().map(|(k, _)| k.clone()).collect();
    let qualified: BTreeSet<Text> = witnesses(rows).intersection(&keys).cloned().collect();
    if qualified.is_empty() { return Some(vec![]) }
    let Some((part, context)) = visible(source, name, header) else { return Some(vec![]) };
    let ordinary = typed_locals(&part, "s32|int|u32|s8|u8|s16|u16");
    let macros = macros_of(&context);
    // `_pointer_locals(part)` as a dict: name -> Decl (a later duplicate replaces the value, keeping the first position)
    let mut pointers: Vec<(Text, Decl)> = vec![];
    let fptr = re_m(&format!(r"^[ \t]*void\s*\*\s*({IDENT})\s*;"));
    for d in finditer(&fptr, &part.clean, part.opening + 1, part.end) {
        let name = txt(&part.clean, &d, 1);
        let before = rstrip(slice(&part.clean, part.opening + 1, d[0].unwrap()));
        let bindings = count(&format!(r"\b(?:void|s[0-9]+|u[0-9]+|f[0-9]+|char|int|long|short|float|double)\s*\**\s*{}\s*(?=[;,=\[])", st(&name)), part.body());
        if matches!(before.last(), Some(c) if !";{}".contains(*c)) || bindings != 1 { continue }
        let decl = Decl { start: d[0].unwrap(), end: d[1].unwrap(), type_span: (d[0].unwrap(), d[0].unwrap()), name_span: span(&d, 1) };
        match pointers.iter_mut().find(|(k, _)| *k == name) { Some(e) => e.1 = decl, None => pointers.push((name, decl)) }
    }
    let decls: Vec<Decl> = pointers.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) { Ok(Some(f)) => f, Ok(None) => return Some(vec![]), Err(_) => return None };
    let ptr_decl = |n: &[char]| pointers.iter().find(|(k, _)| k == n).map(|(_, d)| d.start);
    let null_case = re_m(&format!(
        r"^[ \t]*if\s*\(\s*({IDENT})\s*==\s*NULL\s*\)\s*\{{\s*({IDENT})\s*=\s*1\s*;\s*({IDENT})\s*=\s*(({IDENT})\(\s*({IDENT})\s*\))\s*;\s*goto\s+({IDENT})\s*;\s*\}}"
    ));
    let join_re = re_m(&format!(r"^([ \t]*{IDENT}):[ \t]*\n([ \t]*)if\s*\(\s*({IDENT})\s*!=\s*0\s*\)"));
    let mut proposals: Vec<(String, Text)> = vec![];
    let clean = &part.clean;
    for arm in finditer(&null_case, clean, part.opening + 1, part.end) {
        let g = |k: usize| txt(clean, &arm, k);
        let (ptr, flag, iterator, callee, argument, label) = (g(1), g(2), g(3), g(5), g(6), g(7));
        if !qualified.contains(&callee) || ptr == iterator || !flow.names.contains(&ptr) || ptr_decl(&iterator).is_none()
            || local(&ordinary, &flag).is_none() || local(&ordinary, &argument).is_none() || flag == argument
            || re(&format!(r"\b{}\b", st(&callee))).search(header, 0).is_some() { continue }
        let mut seen = idents(&g(0));
        seen.remove(&cs("NULL"));
        if seen.intersection(&macros).next().is_some() { continue }
        let callee_source = &matched.iter().find(|(k, _)| *k == callee).unwrap().1;
        let Some(actual) = confirmed_result(callee_source, &callee) else { continue };
        let cs_ = st(&callee);
        let decls: Vec<Caps> = finditer(&re_m(&format!(r"^[ \t]*{RETURN}\s*{cs_}\s*\(\s*([^()]*)\s*\)\s*;")), clean, 0, part.opening);
        if decls.len() != 1 || count(&format!(r"\b{cs_}\b"), clean) != 2 { continue }
        let declaration = &decls[0];
        let declared = signature(&txt(clean, declaration, 1), &txt(clean, declaration, 2), false);
        let allowed = ["s8", "s16", "s32", "u8", "u16", "u32"].iter().any(|t| declared == Some(("void*".to_string(), vec![t.to_string()])));
        if !allowed { continue }
        let joins: Vec<Caps> = finditer(&join_re, clean, arm[1].unwrap(), part.end).into_iter()
            .filter(|m| strip(group(clean, m, 1)) == label.as_slice() && txt(clean, m, 3) == flag).collect();
        if joins.len() != 1 { continue }
        let join = &joins[0];
        let f = st(&flag);
        let writes = count(&format!(r"\b{f}\s*=\s*[01]\s*;"), part.body());
        if count(&format!(r"\b{f}\b"), part.body()) != writes + 2 { continue }
        let (join_start, test_start) = (join[0].unwrap(), join[6].unwrap());
        let (flag_info, arg_info) = (local(&ordinary, &flag).unwrap(), local(&ordinary, &argument).unwrap());
        let arm_start = arm[0].unwrap();
        let mut forbidden = BTreeSet::new();
        forbidden.extend([flag_info.0.clone(), arg_info.0.clone(), actual.clone()]);
        if !flow.dead(&ptr, test_start) || !in_scope(&part, ptr_decl(&ptr)?, join_start)
            || !in_scope(&part, ptr_decl(&iterator).unwrap(), arm_start)
            || !in_scope(&part, flag_info.1, arm_start) || !in_scope(&part, arg_info.1, arm_start)
            || !in_scope(&part, flag_info.1, join_start)
            || macros.intersection(&forbidden).next().is_some() { continue }
        let pad = txt(clean, join, 2);
        let mut replacement = txt(clean, join, 1);
        replacement.extend(cs(":\n"));
        replacement.extend(&pad);
        replacement.extend(cs(&format!("{} = (void *) {};\n", st(&ptr), f)));
        replacement.extend(&pad);
        replacement.extend(cs(&format!("if ({} != 0)", st(&ptr))));
        let void_result = signature(&actual, &cs("void"), true)?;
        let cast = if void_result.0 != "void*" { "(void *) " } else { "" };
        let (is, ie) = span(&arm, 4);
        let mut head = actual.clone();
        head.extend(cs(&format!(" {cs_}(void);")));
        proposals.push((FAMILY.to_string(), edit(source, &[
            (declaration[2].unwrap(), declaration[1].unwrap(), head),
            (is, ie, cs(&format!("{cast}{cs_}()"))),
            (join_start, join[1].unwrap(), replacement),
        ])));
    }
    proposals.truncate(2);
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let rows = |x: &str| -> Vec<(Text, Text, Text)> { items(x).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect() };
    match name {
        "no_input_call_join.witnesses" => Some(list(&witnesses(&rows(a[0])).into_iter().collect::<Vec<_>>(), |w| s(w))),
        "no_input_call_join.variants" => {
            let matched: Vec<(Text, Text)> = items(a[4]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1])) }).collect();
            let Some(v) = variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3]), &matched) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
