//! scalar_storage_reuse.py: share proven-disjoint integer storage, preserving the replaced local's conversions.
//! Public: [`variants`]`(source, name, header, arch, locations)`; `contains`, `initialized`, `FAMILY`, `LIMIT`.
//! The Python's `locations` dict is its parts ([`Locations`]: `source_sha256`, and the mapping's `available`, `lines`
//! (ints) and optional `scalar_registers` pairs of str); `None` is `locations=None`. A flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::dominators;
use super::call_lifetime_repairs::block_path;
use super::equal_value_flow::macros_safe;
use super::integer_abi;
use super::integer_repair_support::{edit, refs, Decl, IDENT};
use super::local_flow::{analyze_checked, disjoint, Flow};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::repair_localisation::{self, sha256_hex, Mapping};
use super::wave21a_util::{dedup, encode, esc, joined, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILY: &str = "scalar_storage_reuse";
pub const LIMIT: usize = 12;

/// The parts of the `locations` evidence dict.
#[derive(Clone, Debug)]
pub struct Locations {
    pub sha: Option<String>,
    pub mapping: Mapping,
}

/// `contains(wide, narrow)`.
pub fn contains(wide: Option<(u32, bool)>, narrow: Option<(u32, bool)>) -> bool {
    let (Some((a, sa)), Some((b, sb))) = (wide, narrow) else { return false };
    if sa == sb { a >= b } else { sa && a > b }
}

/// `initialized(flow, decl, dom)`.
pub fn initialized(flow: &Flow, decl: &Decl, dom: &super::allocator_call_guards::Dominators) -> bool {
    let name = decl.name(&flow.part);
    let definitions: Vec<usize> = flow
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.defines.contains(name) && !(n.start <= decl.start && decl.start < n.end))
        .map(|(i, _)| i)
        .collect();
    if definitions.is_empty() {
        return false;
    }
    let empty = BTreeSet::new();
    flow.nodes.iter().enumerate().all(|(i, n)| {
        !n.uses.contains(name) || definitions.iter().any(|&j| j != i && dom.get(&i).unwrap_or(&empty).contains(&j))
    })
}

fn line_of(source: &[char], pos: usize) -> i64 {
    source[..pos.min(source.len())].iter().filter(|&&c| c == '\n').count() as i64 + 1
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    arch: Option<&[char]>,
    locations: Option<&Locations>,
) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let Some(arch) = arch else { return Ok(vec![]) };
    if !integer_abi::ARCHES.iter().any(|a| cs(a) == arch) {
        return Ok(vec![]);
    }
    let part = &flow.part;
    let context = joined(header, source);
    let names: Vec<Text> = flow.locals.iter().map(|d| d.name(part).to_vec()).collect();
    if !macros_safe(source, header, part.body(), &names) {
        return Ok(vec![]);
    }
    let macros: Vec<Text> = re_m(r"^\s*#\s*define(?:[^\n\\]|\\[^\n]|\\\n)*")
        .find_all(&context)
        .iter()
        .map(|m| slice(&context, m[0].unwrap(), m[1].unwrap()).to_vec())
        .collect();
    if re(r"\b(?:__LINE__|__COUNTER__|__FILE__|typeof|__typeof__|_Generic)\b").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let dom = dominators(&flow);
    let mut declarations: Vec<Decl> =
        flow.locals.iter().filter(|d| block_path(part, d.start) == vec![part.opening]).cloned().collect();
    let mut references: BTreeMap<Text, Vec<(usize, usize)>> = BTreeMap::new();
    for d in &declarations {
        references.insert(d.name(part).to_vec(), refs(part, d));
    }
    declarations.retain(|d| {
        let n = d.name(part);
        let w = re(&format!(r"\b{}\b", esc(n)));
        !references[n].is_empty() && initialized(&flow, d, &dom) && !macros.iter().any(|m| w.search(m, 0).is_some())
    });
    let (sha, mapping) = match locations {
        Some(l) => (l.sha.as_deref(), l.mapping.clone()),
        None => (None, Mapping { available: false, lines: vec![], registers: None }),
    };
    let relevant = repair_localisation::lines(source, sha, &mapping);
    let sha_ok = locations.is_some() && sha == Some(sha256_hex(source).as_str());
    let registers: Vec<(Text, Text)> =
        if sha_ok { mapping.registers.clone().unwrap_or_default() } else { vec![] };
    let register_of = |key: String| registers.iter().rev().find(|(k, _)| *k == cs(&key)).map(|(_, v)| v.clone());
    let target_register = |decl: &Decl| -> Option<Text> {
        let n = decl.name(part);
        let mut values: Vec<Text> = vec![];
        for node in flow.nodes.iter().filter(|x| x.defines.len() == 1 && x.defines.contains(n) && !(x.start <= decl.start && decl.start < x.end)) {
            if let Some(v) = register_of(line_of(source, node.start).to_string()) {
                if !values.contains(&v) {
                    values.push(v);
                }
            }
        }
        if values.len() == 1 { values.pop() } else { None }
    };
    let mut widths: BTreeMap<Text, Option<(u32, bool)>> = BTreeMap::new();
    for d in &declarations {
        let t = d.type_(part).to_vec();
        widths.entry(t.clone()).or_insert_with(|| integer_abi::scalar(&t, &context, Some(arch), &[]));
    }
    let mut use_lines: BTreeMap<Text, BTreeSet<i64>> = BTreeMap::new();
    let mut use_counts: BTreeMap<Text, usize> = BTreeMap::new();
    for d in &declarations {
        let n = d.name(part).to_vec();
        use_lines.insert(n.clone(), references[&n].iter().map(|r| line_of(source, r.0)).collect());
        use_counts.insert(n.clone(), flow.nodes.iter().filter(|x| x.uses.contains(&n)).count());
    }
    let have_registers = !registers.is_empty();
    let mut target_registers: BTreeMap<Text, Option<Text>> = BTreeMap::new();
    if have_registers {
        for d in &declarations {
            target_registers.insert(d.name(part).to_vec(), target_register(d));
        }
    }
    type Rank = (bool, bool, bool, i64, usize, usize);
    let mut choices: Vec<(Rank, Text)> = vec![];
    for donor in &declarations {
        let donor_name = donor.name(part).to_vec();
        let wide = widths[donor.type_(part)];
        let Some(w) = wide else { continue };
        if w.0 != 32 {
            continue;
        }
        for old in &declarations {
            let narrow = widths[old.type_(part)];
            if std::ptr::eq(donor, old) || !contains(wide, narrow) || (wide != narrow && !w.1) || !disjoint(&flow, donor, old) {
                continue;
            }
            let variable = old.name(part).to_vec();
            let uses = &references[&variable];
            let definitions =
                flow.nodes.iter().filter(|n| n.defines.contains(&variable) && !(n.start <= old.start && old.start < n.end)).count();
            if definitions != 1 {
                continue;
            }
            if flow.nodes.iter().any(|n| n.uses.contains(&variable) && rstrip(slice(&part.clean, n.start, n.end)).last() != Some(&';')) {
                continue;
            }
            let e = esc(&variable);
            let sized = re(&format!(r"\b(?:sizeof|_Alignof)\s*\(?\s*{e}\b"));
            if flow.nodes.iter().any(|n| sized.search(slice(&part.clean, n.start, n.end), 0).is_some()) {
                continue;
            }
            let writes = re(&format!(r"\b{e}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b{e}\b"));
            let assign = format!(r"\s*{e}\s*=(?!=)\s*([^;{{}}]+);\s*");
            let mut changes: Vec<(usize, usize, Text)> = vec![];
            let mut covered: Vec<usize> = vec![];
            let mut safe = true;
            for &(hs, he) in uses {
                let Some(node) = flow.at(hs) else {
                    safe = false;
                    break;
                };
                let text = slice(&part.clean, node.start, node.end);
                if writes.search(text, 0).is_none() {
                    continue;
                }
                let Some(m) = fullmatch(&assign, text) else {
                    safe = false;
                    break;
                };
                if node.uses.contains(&variable) {
                    safe = false;
                    break;
                }
                let (start, end) = (node.start + m[2].unwrap(), node.start + m[3].unwrap());
                let rhs = rstrip(slice(source, start, end)).to_vec();
                let replacement = if wide == narrow {
                    rhs
                } else {
                    let mut r = cs("(");
                    r.extend_from_slice(old.type_(part));
                    r.extend(cs(")("));
                    r.extend(rhs);
                    r.push(')');
                    r
                };
                changes.push((start, end, replacement));
                changes.push((hs, he, donor_name.clone()));
                for h in uses {
                    if node.start <= h.0 && h.0 < node.end {
                        covered.push(h.0);
                    }
                }
            }
            if !safe {
                continue;
            }
            for h in uses {
                if !covered.contains(&h.0) {
                    changes.push((h.0, h.1, donor_name.clone()));
                }
            }
            let candidate = edit(source, &dedup(changes));
            if candidate == source {
                continue;
            }
            let touched = &use_lines[&variable] | &use_lines[&donor_name];
            let register = if have_registers { target_registers.get(&donor_name).cloned().flatten() } else { None };
            let affinity = register.is_some() && register == if have_registers { target_registers.get(&variable).cloned().flatten() } else { None };
            let near = touched.intersection(&relevant).next().is_some();
            let rank: Rank = (!affinity, !near, wide == narrow, -(use_counts[&donor_name] as i64), donor.start, old.start);
            choices.push((rank, candidate));
        }
    }
    choices.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(&'static str, Text)> = dedup(choices.into_iter().map(|c| c.1).collect()).into_iter().map(|s| (FAMILY, s)).collect();
    out.truncate(LIMIT);
    Ok(out)
}

fn parse_locations(a: &[&str]) -> Option<Option<Locations>> {
    use super::fmt::{boolean, items, text};
    // sha, available, lines, registers (list of [key, value] pairs or none); sha `none` is `locations=None`.
    if a[0] == "none" {
        return Some(None);
    }
    if a[1] == "none" || a[2] == "none" || !a[2].starts_with('[') {
        return None;
    }
    let lines: Vec<i64> = items(a[2]).iter().map(|x| x.parse().unwrap()).collect();
    let registers = if a[3] == "none" {
        None
    } else {
        Some(items(a[3]).iter().map(|p| { let kv = items(p); (text(kv[0]), text(kv[1])) }).collect())
    };
    Some(Some(Locations { sha: Some(text(a[0]).iter().collect()), mapping: Mapping { available: boolean(a[1]), lines, registers } }))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scalar_storage_reuse.variants" => {
            // `locations=None` travels as one `none` (the Python call's five arguments); a Locations object as its
            // four parts (sha, available, lines, registers).
            if !(a.len() == 5 || a.len() == 8) || a[..3].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let locations = if a.len() == 5 {
                if a[4] != "none" {
                    return Some("ni".into());
                }
                None
            } else {
                let Some(locations) = parse_locations(&a[4..]) else { return Some("ni".into()) };
                locations
            };
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref(), locations.as_ref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fmt::wire;
    use super::*;

    const SRC: &str = "void f(void) {\n    int a;\n    a = 1;\n    g(a);\n}\n";

    #[test]
    fn five_argument_call_without_locations_is_answered() {
        // The Python call `variants(source, name, header, arch)` sends `locations=None` as one `none`.
        let (s, n, h, arch) = (wire(SRC), wire("f"), wire(""), wire("mips"));
        let five = dispatch("scalar_storage_reuse.variants", &[&s, &n, &h, &arch, "none"]).unwrap();
        let eight = dispatch("scalar_storage_reuse.variants", &[&s, &n, &h, &arch, "none", "none", "none", "none"]).unwrap();
        assert_ne!(five, "ni");
        assert_eq!(five, eight);
    }

    #[test]
    fn a_locations_object_in_the_five_argument_form_is_declined() {
        let (s, n, h, arch) = (wire(SRC), wire("f"), wire(""), wire("mips"));
        assert_eq!(dispatch("scalar_storage_reuse.variants", &[&s, &n, &h, &arch, "[1]"]).unwrap(), "ni");
    }
}
