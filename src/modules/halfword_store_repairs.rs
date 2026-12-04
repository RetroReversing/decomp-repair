//! halfword_store_repairs.py: explicit narrowing at proven unsigned-halfword stores (`sites`, `local_record_sites`, `variants`).
//! `halfword_store_repairs` and `normalization_repairs` import each other: `variants` here calls `normalization_repairs::definition_before`,
//! and `normalization_repairs::variants` calls [`variants`] here. Complete for every argument; a `fields` overflow, a flow
//! nested beyond `local_flow::MAX_DEPTH` is answered as in Python where it returns `[]`, and anything the Python would raise is `ni`.
use super::integer_abi::{self, ARCHES};
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::local_flow;
use super::macro_address_repairs::{definitions, invocation};
use super::narrow_store_repairs::{declared, field_type};
use super::normalization_repairs::definition_before;
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, grp, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILY: &str = "halfword_store_normalization";
pub const LIMIT: usize = 8;
pub const HELPER: &str = "__repair_store_halfword";

/// One site: Python's dict `start`, `end`, `value`, `line`, `lhs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub start: usize,
    pub end: usize,
    pub value: Text,
    pub line: usize,
    pub lhs: Text,
}

fn arch_ok(arch: Option<&[char]>) -> bool {
    arch.map_or(false, |a| ARCHES.contains(&st(a).as_str()))
}

fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == n.as_slice())
}

fn defined_names(context: &[char]) -> Vec<Text> {
    let pat = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    pat.find_all(context).iter().map(|m| grp(context, m, 1).unwrap().to_vec()).collect()
}

fn address_taken(body: &[char], name: &[char]) -> bool {
    re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(name))).search(body, 0).is_some()
}

/// `sites(source, name, header='', arch=None)`.
pub fn sites(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<Site>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let context = joined(header, source);
    if !arch_ok(arch) || re(r"\b(?:volatile|asm|__asm__|restrict|_Atomic|__LINE__|__COUNTER__)\b").search(source, 0).is_some() {
        return Ok(vec![]);
    }
    if contains(&context, HELPER) || integer_abi::scalar(&cs("int"), &context, arch, &[]) != Some((32, true)) {
        return Ok(vec![]);
    }
    if integer_abi::scalar(&cs("short"), &context, arch, &[]) != Some((16, true)) {
        return Ok(vec![]);
    }
    let all_defined = defined_names(&context);
    for k in ["int", "short", "unsigned", "signed", "static", "inline"] {
        if all_defined.contains(&cs(k)) {
            return Ok(vec![]);
        }
    }
    let mut declarations: BTreeMap<Text, (Text, usize, usize)> = BTreeMap::new();
    for d in locals_for(&part) {
        declarations.insert(d.name(&part).to_vec(), (d.type_(&part).to_vec(), d.start, d.end));
    }
    let macros = definitions(source, header, Some(part.opening));
    let macro_names: BTreeSet<Text> = macros.iter().map(|(n, _)| n.clone()).collect();
    let opaque: BTreeSet<Text> = all_defined.into_iter().filter(|n| !macro_names.contains(n)).collect();
    let Some(flow) = local_flow::analyze(source, name, None, false) else { return Ok(vec![]) };
    let mut result = vec![];
    let stmt = cs(&format!(r"\s*(.+?)\s*=(?!=)\s*({IDENT})\s*;\s*"));
    for node in &flow.nodes {
        let text = slice(&part.clean, node.start, node.end);
        let Some(hit) = fullmatch(&[&stmt], DOTALL, text) else { continue };
        let value = grp(text, &hit, 2).unwrap();
        let Some((dtype, _, _)) = declarations.get(value) else { continue };
        // Preserve the parameter's int conversion for every admitted input.
        let kind = integer_abi::scalar(dtype, &context, arch, &[]);
        if !matches!(kind, Some((16, false)) | Some((16, true)) | Some((32, true))) {
            continue;
        }
        // Resolve the actual lexical declaration, not a same-named sibling or parameter.
        if declared(&part, value, node.start, header) != Some((dtype.clone(), vec![])) {
            continue;
        }
        if address_taken(part.body(), value) {
            continue;
        }
        let lhs = strip(grp(text, &hit, 1).unwrap()).to_vec();
        let mut both = lhs.clone();
        both.push(' ');
        both.extend_from_slice(value);
        if re(IDENT).find_all(&both).iter().any(|m| opaque.contains(&both[m[0].unwrap()..m[1].unwrap()])) {
            continue;
        }
        let mut typ = field_type(&part, &lhs, node.start, header, arch, true)?;
        let mac = invocation(&lhs, &macros);
        if let Some((mname, margs)) = &mac {
            let kind = &macros.iter().find(|(n, _)| n == mname).unwrap().1 .0;
            let args_ok = margs.iter().all(|a| {
                fullmatch(&[&cs(r"[\w\s()+\-*/&|^~<>]+")], 0, a).is_some()
                    && re(&format!(r"\+\+|--|\b{IDENT}\s*\(")).search(a, 0).is_none()
            });
            if kind.ends_with('*') && !kind.ends_with("**") && args_ok {
                typ = Some(cs(&kind[..kind.len() - 1]));
            }
        }
        // Direct cast/dereference stores; qualifiers and compound/effectful addresses decline.
        let direct = fullmatch(
            &[&cs(&format!(r"\(?\s*\*\s*\(\s*({IDENT}(?:\s+{IDENT})*)\s*\*\s*\)\s*([\w\s()+\-*/&|^~<>]+?)\s*\)?"))],
            0,
            &lhs,
        );
        if let Some(d) = direct {
            typ = Some(grp(&lhs, &d, 1).unwrap().to_vec());
        }
        if integer_abi::scalar(typ.as_deref().unwrap_or(&[]), &context, arch, &[]) != Some((16, false)) {
            continue;
        }
        if re(&format!(r"\+\+|--|\b{IDENT}\s*\(")).search(&lhs, 0).is_some() && mac.is_none() {
            continue;
        }
        let start = node.start + hit[4].unwrap();
        let end = node.start + hit[5].unwrap();
        let line = source[..start].iter().filter(|&&c| c == '\n').count() + 1;
        result.push(Site { start, end, value: value.to_vec(), line, lhs: lhs.iter().take(100).copied().collect() });
    }
    result.truncate(LIMIT);
    Ok(result)
}

fn split_commas(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect()
}

/// `local_record_sites(source, name, header='', arch=None)`: stores into the halfword members of a struct the function declares itself.
pub fn local_record_sites(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    let context = joined(header, source);
    if !arch_ok(arch) || re(r"\b(?:asm|__asm__|restrict|_Atomic|__LINE__|__COUNTER__)\b").search(source, 0).is_some() {
        return vec![];
    }
    if contains(&context, HELPER)
        || integer_abi::scalar(&cs("int"), &context, arch, &[]) != Some((32, true))
        || integer_abi::scalar(&cs("short"), &context, arch, &[]) != Some((16, true))
    {
        return vec![];
    }
    let region = slice(&part.clean, part.opening, part.end);
    let mut records: Vec<((Text, Text), Text)> = vec![];
    let rec_re = re_m(&format!(r"^[ \t]*struct\s*\{{([^{{}}]*)\}}\s*({IDENT})\s*;"));
    let member_re = re(&format!(r"((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"));
    for record in rec_re.find_all(region) {
        let rbody = grp(region, &record, 1).unwrap();
        let rname = grp(region, &record, 2).unwrap();
        for member in member_re.find_all(rbody) {
            for member_name in split_commas(grp(rbody, &member, 2).unwrap()) {
                let key = (rname.to_vec(), member_name);
                if !records.iter().any(|(k, _)| *k == key) {
                    records.push((key, grp(rbody, &member, 1).unwrap().to_vec()));
                }
            }
        }
    }
    if records.is_empty() || re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut declarations: BTreeMap<Text, Text> = BTreeMap::new();
    for d in locals_for(&part) {
        declarations.insert(d.name(&part).to_vec(), d.type_(&part).to_vec());
    }
    let plain_re = re_m(&format!(r"^[ \t]*((?:unsigned\s+|signed\s+)?{IDENT})[ \t]+({IDENT}(?:[ \t]*,[ \t]*{IDENT})+)[ \t]*;"));
    for plain in plain_re.find_all(region) {
        for each in split_commas(grp(region, &plain, 2).unwrap()) {
            declarations.entry(each).or_insert_with(|| grp(region, &plain, 1).unwrap().to_vec());
        }
    }
    let half = |t: &[char]| matches!(integer_abi::scalar(t, &context, arch, &[]), Some((16, true)) | Some((16, false)));
    let store_re = re_m(&format!(r"^[ \t]*({IDENT})\.({IDENT})[ \t]*=[ \t]*(?:\(\s*({IDENT})\s*\)\s*)?({IDENT})[ \t]*;"));
    let mut result = vec![];
    for hit in store_re.find_all(region) {
        let record = grp(region, &hit, 1).unwrap();
        let member = grp(region, &hit, 2).unwrap();
        let cast = grp(region, &hit, 3);
        let value = grp(region, &hit, 4).unwrap();
        let Some((_, kind)) = records.iter().find(|(k, _)| k.0 == record && k.1 == member) else { continue };
        if !half(kind) {
            continue;
        }
        if let Some(c) = cast {
            if !half(c) {
                continue;
            }
        }
        let Some(vtype) = declarations.get(value) else { continue };
        if !matches!(integer_abi::scalar(vtype, &context, arch, &[]), Some((16, false)) | Some((16, true)) | Some((32, true))) {
            continue;
        }
        if address_taken(part.body(), value) {
            continue;
        }
        let start = part.opening
            + if cast.is_some() {
                // `part.clean[part.opening:].rfind('(', 0, hit.start(3))`
                let from = hit[6].unwrap();
                part.clean[part.opening..].iter().take(from).rposition(|&c| c == '(').map_or(usize::MAX, |p| p)
            } else {
                hit[8].unwrap()
            };
        if cast.is_some() && start == usize::MAX {
            continue;
        }
        let end = part.opening + hit[9].unwrap();
        let line = source[..start].iter().filter(|&&c| c == '\n').count() + 1;
        let mut lhs = record.to_vec();
        lhs.push('.');
        lhs.extend_from_slice(member);
        result.push(Site { start, end, value: value.to_vec(), line, lhs });
    }
    result.truncate(LIMIT);
    result
}

fn rewrite(source: &[char], chosen: &[&Site], name: &[char], definition: &[char]) -> Result<Text, Bail> {
    let edits: Vec<_> = chosen
        .iter()
        .map(|p| {
            let mut r = cs(HELPER);
            r.push('(');
            r.extend_from_slice(&p.value);
            r.push(')');
            (p.start, p.end, r)
        })
        .collect();
    definition_before(&edit(source, &edits), name, definition).ok_or(Bail)
}

/// `variants(source, name, header='', arch=None)`: `(family, new_source)` pairs, deduplicated in order.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let points = sites(source, name, header, arch)?;
    let definition = cs(&format!("static inline short {HELPER}(int x){{x=(unsigned int)x<<16;x=(int)x>>16;return x;}}\n"));
    let mut result: Vec<(&'static str, Text)> = vec![];
    for p in &points {
        result.push((FAMILY, rewrite(source, &[p], name, &definition)?));
    }
    let members = local_record_sites(source, name, header, arch);
    // one step at a time shows no gain when each narrowing keeps a pseudo the compiler later folds: all of them together is the variant
    let mut groups: Vec<Vec<&Site>> = members.iter().map(|m| vec![m]).collect();
    if members.len() > 1 {
        groups.push(members.iter().collect());
    }
    for chosen in groups {
        result.push((FAMILY, rewrite(source, &chosen, name, &definition)?));
    }
    Ok(dedup(result))
}

fn site_row(s: &Site) -> String {
    use super::fmt::tuple;
    tuple(&[s.start.to_string(), s.end.to_string(), super::fmt::s(&s.value), s.line.to_string(), super::fmt::s(&s.lhs)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, text};
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let arch = |k: usize| a.get(k).and_then(|x| arch_of(x));
    if a.len() < 2 || a[0] == "none" || a[1] == "none" {
        return Some("ni".into());
    }
    Some(match name {
        "halfword_store_repairs.sites" => match sites(&text(a[0]), &text(a[1]), &header(2), arch(3).as_deref()) {
            Ok(r) => list(&r, site_row),
            Err(_) => "ni".into(),
        },
        "halfword_store_repairs.local_record_sites" => list(&local_record_sites(&text(a[0]), &text(a[1]), &header(2), arch(3).as_deref()), site_row),
        "halfword_store_repairs.variants" => match variants(&text(a[0]), &text(a[1]), &header(2), arch(3).as_deref()) {
            Ok(r) => encode(&r),
            Err(_) => "ni".into(),
        },
        _ => "ni".into(),
    })
}
