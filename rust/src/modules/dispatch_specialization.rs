//! dispatch_specialization.py: specialize a genuine selector/call/store through independent inline mapping parameters.
//! Public: [`variants`]`(source, name, header, arch)`; `FAMILY`, `PREFIX`. A flow nested beyond `local_flow::MAX_DEPTH`, or a
//! literal beyond `i128`, is handed back (`Err(Bail)`, answered `ni`); everything else is answered.
use super::branch_call_support::prototype;
use super::csource::{blank, find};
use super::integer_abi;
use super::integer_repair_support::{edit, integer, locals_for, split_plain_declarations, view, Decl, IDENT, INTEGER, NUMBER};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, find_text, finditer, group, re, re_m, slice};
use super::pointer_pair_repairs::qualified_types;
use super::wave21a_util::{dedup, encode, esc, Bail, Text};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "effectful_dispatch_specialization";
pub const PREFIX: &str = "__repair_aggregate_call_";

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn t(s: &str) -> Text {
    cs(s)
}

fn strip_ws(x: &[char]) -> Text {
    x.iter().filter(|c| !crate::scan::py_isspace(**c)).copied().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    let context = blank(&hs);
    if find_text(&context, &t(PREFIX), 0).is_some()
        || re(r"\b(?:volatile|restrict|asm|__asm__|setjmp|longjmp)\b").search(source, 0).is_some()
        || re(r"\b(?:__LINE__|__FILE__|__COUNTER__)\b").search(&context, 0).is_some()
    {
        return Ok(vec![]);
    }
    let analyzed = split_plain_declarations(source, name, header);
    if analyzed != source {
        let choices = variants(&analyzed, name, header, arch)?;
        let mut restorations: Vec<(Text, Text)> = vec![];
        let pat = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})+)\s*;"));
        let body = part.body();
        for hit in pat.find_all(body) {
            let original = slice(source, part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap()).to_vec();
            let kind = group(body, &hit, 1).to_vec();
            let list = group(body, &hit, 2);
            let mut expanded: Text = vec![];
            let mut last = 0;
            for c in re(r",(\s*)").find_all(list) {
                expanded.extend_from_slice(&list[last..c[0].unwrap()]);
                expanded.push(';');
                expanded.extend_from_slice(group(list, &c, 1));
                expanded.extend_from_slice(&kind);
                expanded.push(' ');
                last = c[1].unwrap();
            }
            expanded.extend_from_slice(&list[last..]);
            let mut key = kind.clone();
            key.push(' ');
            key.extend(expanded);
            key.push(';');
            restorations.push((key, original));
        }
        let mut restored = vec![];
        for (family, mut candidate) in choices {
            for (expanded, original) in &restorations {
                if let Some(at) = find_text(&candidate, expanded, 0) {
                    let mut out = candidate[..at].to_vec();
                    out.extend_from_slice(original);
                    out.extend_from_slice(&candidate[at + expanded.len()..]);
                    candidate = out;
                }
            }
            restored.push((family, candidate));
        }
        return Ok(restored);
    }
    let declarations: Vec<Decl> = locals_for(&part);
    let decl_of = |n: &[char]| declarations.iter().rev().find(|d| d.name(&part) == n);
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let body_idents: BTreeSet<Text> = idents(part.body()).into_iter().collect();
    for macro_ in macros.intersection(&body_idents) {
        let defs: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+{}[ \t]+([^\n]+)", esc(macro_)))
            .find_all(&context)
            .iter()
            .map(|m| group(&context, m, 1).to_vec())
            .collect();
        if *macro_ != t("NULL") || defs.is_empty() || defs.iter().any(|d| {
            let s = strip_ws(d);
            s != t("0") && s != t("((void*)0)")
        }) {
            return Ok(vec![]);
        }
    }
    let clean = &part.clean;
    let function_start = find(source, name).unwrap().0;
    let mut result: Vec<(&'static str, Text)> = vec![];
    let switch_re = re(&format!(r"\bswitch\s*\(\s*({IDENT})\s*\)\s*\{{"));
    let arm = re(&format!(r"\s*(case\s+({NUMBER})|default)\s*:\s*({IDENT})\s*=\s*({NUMBER})\s*;\s*break\s*;"));
    let body = part.body();
    for switch in switch_re.find_all(body) {
        let start = part.opening + 1 + switch[0].unwrap();
        let opening = part.opening + switch[1].unwrap();
        let end = close(clean, opening, '{', '}').filter(|&e| e != 0);
        let index = group(body, &switch, 1).to_vec();
        let Some(end) = end else { continue };
        let Some(index_decl) = decl_of(&index) else { continue };
        let index_type = index_decl.type_(&part).to_vec();
        let Some(index_kind) = integer_abi::scalar(&index_type, &context, arch, &[]) else { continue };
        let inner = slice(clean, opening + 1, end - 1);
        let arms = arm.find_all(inner);
        if !(2..=4).contains(&arms.len()) {
            continue;
        }
        let joined_arms: Text = arms.iter().flat_map(|m| inner[m[0].unwrap()..m[1].unwrap()].iter().copied()).collect();
        if crate::modules::csource::strip(&joined_arms) != crate::modules::csource::strip(inner) {
            continue;
        }
        let mut selectors: Vec<Text> = vec![];
        for m in &arms {
            let s = group(inner, m, 3).to_vec();
            if !selectors.contains(&s) {
                selectors.push(s);
            }
        }
        if selectors.len() != 1 || arms.iter().filter(|m| m[4].is_none()).count() != 1 {
            continue;
        }
        let selector = selectors[0].clone();
        if selector == index {
            continue;
        }
        let Some(selector_decl) = decl_of(&selector) else { continue };
        let value_type = selector_decl.type_(&part).to_vec();
        let value_kind = integer_abi::scalar(&value_type, &context, arch, &[]);
        if value_kind != Some((32, true)) && value_kind != Some((32, false)) {
            continue;
        }
        let value_kind = value_kind.unwrap();
        let mut cases: Vec<(i128, i128)> = vec![];
        let mut fallback: Option<i128> = None;
        for m in &arms {
            let v = integer(group(inner, m, 4)).ok_or(Bail)?;
            if m[4].is_some() {
                cases.push((integer(group(inner, m, 2)).ok_or(Bail)?, v));
            } else if fallback.is_none() {
                fallback = Some(v);
            }
        }
        let fallback = fallback.unwrap();
        let limit = |kind: (u32, bool)| 1i128 << (kind.0 - kind.1 as u32);
        let keys: BTreeSet<i128> = cases.iter().map(|c| c.0).collect();
        if keys.len() != cases.len() || cases.iter().any(|c| c.0 >= limit(index_kind)) {
            continue;
        }
        if std::iter::once(fallback).chain(cases.iter().map(|c| c.1)).any(|v| v >= limit(value_kind)) {
            continue;
        }
        let sel = esc(&selector);
        let Some(call) = re(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*\(\s*{sel}\s*\)\s*;")).match_at(slice(clean, end, clean.len()), 0) else { continue };
        let tail = slice(clean, end, clean.len());
        let destination = group(tail, &call, 1).to_vec();
        let callee = group(tail, &call, 2).to_vec();
        let stop = end + call[1].unwrap();
        let formals: [&str; 7] = ["idx", "last", "other", "map0", "map1", "map2", "map3"];
        let extra: [&str; 5] = ["if", "else", "static", "__inline__", "void"];
        if formals.iter().chain(extra.iter()).any(|f| macros.contains(&t(f)))
            || formals.iter().any(|f| t(f) == destination || t(f) == callee)
        {
            continue;
        }
        let ce = esc(&callee);
        if re(&format!(r"\b{IDENT}\s+\**\s*{ce}\s*(?=[;=,\[])|\*\s*{ce}\b")).search(body, 0).is_some()
            || re(&format!(r"\b{ce}\b")).search(slice(clean, function_start, part.opening), 0).is_some()
        {
            continue;
        }
        let mut proto_context = header.to_vec();
        proto_context.push('\n');
        proto_context.extend_from_slice(&source[..part.opening]);
        let Some(signature) = prototype(&proto_context, &callee, arch) else { continue };
        if signature.1.len() != 1 || integer_abi::scalar(&signature.1[0], &context, arch, &[]) != Some(value_kind) {
            continue;
        }
        let de = esc(&destination);
        if signature.0 == t("void") || decl_of(&destination).is_some() || re(&format!(r"\b{IDENT}\s*\*?\s*{de}\b")).search(body, 0).is_some() {
            continue;
        }
        let upto = (header.len() + 1 + part.opening).min(context.len());
        let Some(declaration) = re(&format!(r"(?:^|[;}}])\s*(?:extern\s+)?((?:struct\s+)?{IDENT})\s*\**\s*{de}\s*;")).search(&context[..upto], 0) else { continue };
        let dtype = group(&context, &declaration, 1).to_vec();
        if qualified_types(&context).contains(&dtype) || macros.contains(&dtype) {
            continue;
        }
        if re(&format!(r"\b{de}\b")).search(slice(clean, function_start, part.opening), 0).is_some() {
            continue;
        }
        let mut seen = idents(slice(clean, start, stop));
        seen.push(index_type.clone());
        seen.push(value_type.clone());
        if seen.iter().any(|w| macros.contains(w)) {
            continue;
        }
        let Some(node) = flow.at(end + call[2].unwrap()) else { continue };
        if node.end != stop || node.successors.iter().any(|&n| flow.nodes[n].live.contains(&selector)) {
            continue;
        }
        let mut splits: Vec<i128> = vec![];
        let bounds = re(&format!(r"\b{}\s*(<|<=|!=)\s*({NUMBER})\b", esc(&index)));
        for m in bounds.find_all(body) {
            let op = group(body, &m, 1);
            let last = integer(group(body, &m, 2)).ok_or(Bail)? - (op != t("<=").as_slice()) as i128;
            if 0 <= last && last < limit(index_kind) && !keys.contains(&last) {
                splits.push(last);
            }
        }
        let splits = dedup(splits);
        let mut options: Vec<Option<i128>> = splits.into_iter().take(2).map(Some).collect();
        options.push(None);
        let st = |x: &[char]| -> String { x.iter().collect() };
        for split in options {
            let groups = dedup(cases.iter().map(|c| c.1).collect::<Vec<_>>());
            let mut params = vec![format!("{} idx", st(&index_type))];
            for i in 0..groups.len() {
                params.push(format!("{} map{i}", st(&value_type)));
            }
            let mut passed = vec![st(&index)];
            passed.extend(groups.iter().map(|g| g.to_string()));
            let mut branches: Vec<(i128, String)> =
                cases.iter().map(|(k, v)| (*k, format!("map{}", groups.iter().position(|g| g == v).unwrap()))).collect();
            if let Some(s) = split {
                params.push(format!("{} last", st(&value_type)));
                passed.push(fallback.to_string());
                branches.push((s, "last".into()));
            }
            params.push(format!("{} other", st(&value_type)));
            passed.push(fallback.to_string());
            let helper = format!("{PREFIX}{}_dispatch", st(name));
            let operation = |value: &str| format!("{} = {}({});", st(&destination), st(&callee), value);
            let mut definition = format!("static __inline__ void {helper}({}) {{\n", params.join(", "));
            for (pos, (key, value)) in branches.iter().enumerate() {
                definition += &format!("{} (idx == {key}) {{ {} }}\n", if pos == 0 { "    if" } else { "    else if" }, operation(value));
            }
            definition += &format!("    else {{ {} }}\n}}\n", operation("other"));
            let candidate = edit(
                source,
                &[(function_start, function_start, cs(&definition)), (start, stop, cs(&format!("{helper}({});", passed.join(", "))))],
            );
            result.push((FAMILY, candidate));
        }
        if !result.is_empty() {
            break;
        }
    }
    result.truncate(3);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "dispatch_specialization.variants" => {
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
