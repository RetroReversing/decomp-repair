//! identity_lifetime_repairs.py: relocate an existing, proven zero identity; never invent padding reads or new identities.
//! Public: [`variants`]`(source, name, header, arch)`; `FAMILY`, `LIMIT`. Complete; a flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::{context, dominators};
use super::call_lifetime_repairs::block_path;
use super::integer_abi;
use super::integer_repair_support::{edit, locals_for, split_args, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::wave21a_util::{encode, esc, joined, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "existing_identity_lifetime";
pub const LIMIT: usize = 12;
const WORD: &str = r"(?:u32|unsigned\s+int)";
const SCALAR: &str = r"(?:[su]32|int|unsigned\s+int|signed\s+int)";

fn boundary(clean: &[char], from: usize, to: usize) -> bool {
    match rstrip(slice(clean, from, to)).last() {
        None => true,
        Some(c) => ";{}".contains(*c),
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(arch) = arch else { return Ok(vec![]) };
    if !integer_abi::ARCHES.iter().any(|a| cs(a) == arch) {
        return Ok(vec![]);
    }
    let both = joined(header, source);
    let expected: [(&str, (u32, bool)); 3] = [("u32", (32, false)), ("s32", (32, true)), ("s16", (16, true))];
    if expected.iter().any(|(alias, kind)| integer_abi::scalar(&cs(alias), &both, Some(arch), &[]) != Some(*kind)) {
        return Ok(vec![]);
    }
    let Some((part, _, macros)) = context(source, name, header) else { return Ok(vec![]) };
    let macro_named = |n: &[char]| macros.iter().any(|m| m.0 == n);
    let pattern = format!(
        r"\b(?P<zero>{IDENT})\s*=\s*\(\s*{WORD}\s*\)\s*(?P<a>{IDENT})\s*\^\s*\(\s*{WORD}\s*\)\s*(?P<context>{IDENT})\s*;\s*(?P=zero)\s*\^=\s*\(\s*{WORD}\s*\)\s*(?P=context)\s*;\s*(?P=zero)\s*\^=\s*\(\s*{WORD}\s*\)\s*(?P=a)\s*;\s*(?P=context)\s*=\s*\(\s*{WORD}\s*\)\s*(?P=context)\s*\+\s*\(\s*{WORD}\s*\)\s*\(\s*s16\s*\)\s*(?P<value>{IDENT})\s*\*\s*(?P=zero)\s*;"
    );
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    let dom = dominators(&flow);
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\b{}\s*\(([^{{}}]*)\)\s*$", esc(name))).search(head, 0) else { return Ok(vec![]) };
    if ["u32", "s32", "s16"].iter().any(|k| macro_named(&cs(k))) {
        return Ok(vec![]);
    }
    let signature = group(head, &sig, 1).to_vec();
    let mut parameters: BTreeSet<Text> = BTreeSet::new();
    for (a, b) in split_args(&signature) {
        let piece = &signature[a..b];
        if let Some(m) = fullmatch(&format!(r"\s*{SCALAR}\s+({IDENT})\s*"), piece) {
            parameters.insert(group(piece, &m, 1).to_vec());
        }
    }
    let mut declarations: Vec<(Text, usize, Text)> = vec![]; // name, end, type
    for d in locals_for(&part) {
        if fullmatch(SCALAR, d.type_(&part)).is_some() {
            let n = d.name(&part).to_vec();
            let entry = (n.clone(), d.end, d.type_(&part).to_vec());
            match declarations.iter_mut().find(|e| e.0 == n) {
                Some(e) => *e = entry,
                None => declarations.push(entry),
            }
        }
    }
    let declared = |n: &[char]| declarations.iter().find(|e| e.0 == n);
    let body = part.body();
    let hits = finditer(&re(&pattern), body, 0, body.len());
    let mut result: Vec<(&'static str, Text)> = vec![];
    let empty = BTreeSet::new();
    for hit in hits {
        let (start, end) = (part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap());
        let zero = group(body, &hit, 1).to_vec();
        let read: BTreeSet<Text> = [group(body, &hit, 2).to_vec(), group(body, &hit, 3).to_vec(), group(body, &hit, 4).to_vec()].into_iter().collect();
        let Some(zero_decl) = declared(&zero) else { continue };
        if read.contains(&zero) || (zero_decl.2 != cs("u32") && zero_decl.2 != cs("unsigned int")) {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&zero))).find_all(body).len() != 5 {
            continue;
        }
        let in_scope = read.iter().all(|r| declared(r).is_some() || parameters.contains(r));
        if !in_scope
            || read.iter().chain(std::iter::once(&zero)).any(|r| macro_named(r))
            || read.iter().any(|r| declared(r).is_some() && parameters.contains(r))
        {
            continue;
        }
        if read.iter().chain(std::iter::once(&zero)).any(|v| re(&format!(r"(?&)\s*\(*\s*{}\b", esc(v))).search(body, 0).is_some()) {
            continue;
        }
        if !boundary(clean, part.opening + 1, start) {
            continue;
        }
        let path = block_path(&part, start);
        let block = slice(source, start, end).to_vec();
        let mut anchors: Vec<usize> = vec![];
        for (index, node) in flow.nodes.iter().enumerate() {
            let text = super::csource::strip(slice(clean, node.start, node.end));
            let call = re(&format!(r"({IDENT})\s*\(")).match_at(text, 0);
            let Some(call) = call else { continue };
            let callee = group(text, &call, 1);
            if macro_named(callee)
                || ["if", "while", "for", "switch", "sizeof"].iter().any(|k| cs(k) == callee)
                || text.last() != Some(&';')
                || (start <= node.start && node.start < end)
                || block_path(&part, node.start) != path
            {
                continue;
            }
            if !boundary(clean, part.opening + 1, node.start) {
                continue;
            }
            for pos in [node.start, node.end] {
                let mut eligible = zero_decl.1 <= pos;
                for v in read.iter().filter(|r| !parameters.contains(*r)) {
                    let decl = declared(v).unwrap();
                    if decl.1 > pos {
                        eligible = false;
                        break;
                    }
                    let ve = esc(v);
                    let pat = format!(r"\s*{ve}\s*=(?!=)[^;]*;\s*");
                    let word = re(&format!(r"\b{ve}\b"));
                    let found = dom.get(&index).unwrap_or(&empty).iter().any(|&i| {
                        if i == index {
                            return false;
                        }
                        let t = slice(clean, flow.nodes[i].start, flow.nodes[i].end);
                        if fullmatch(&pat, t).is_none() {
                            return false;
                        }
                        let eq = t.iter().position(|&c| c == '=').unwrap();
                        word.search(&t[eq + 1..], 0).is_none()
                    });
                    if !found {
                        eligible = false;
                        break;
                    }
                }
                if eligible {
                    anchors.push(pos);
                }
            }
        }
        let unique: BTreeSet<usize> = anchors.into_iter().collect();
        for pos in unique.into_iter().rev().take(LIMIT) {
            let mut inserted = vec!['\n'];
            inserted.extend_from_slice(&block);
            inserted.push('\n');
            let candidate = edit(source, &[(start, end, vec![]), (pos, pos, inserted)]);
            let entry = (FAMILY, candidate);
            if entry.1 != source && !result.contains(&entry) {
                result.push(entry);
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "identity_lifetime_repairs.variants" => {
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
