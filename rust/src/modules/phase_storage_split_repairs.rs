//! phase_storage_split_repairs.py: a local union sharing one register between two phases, written as two plain locals.
//! Complete for every argument. Public: `split`, `variants`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_test_share_repairs;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "phase_storage_split";
const COMBINED: &str = "phase_storage_split_narrow_share";

fn t(x: &[char]) -> String { x.iter().collect() }

/// `_free_names(clean, local, members)`: `{member: its own local's name}`, numbered when taken.
fn free_names(clean: &[char], local: &[char], members: &[Text]) -> Vec<Text> {
    let mut taken: BTreeSet<Text> = re(IDENT).find_all(clean).iter().map(|m| group(clean, m, 0).to_vec()).collect();
    let mut names = vec![];
    for member in members {
        let (mut plain, mut number) = (cs(&format!("{}_{}", t(local), t(member))), 2);
        while taken.contains(&plain) {
            plain = cs(&format!("{}_{}_{}", t(local), t(member), number));
            number += 1;
        }
        taken.insert(plain.clone());
        names.push(plain);
    }
    names
}

/// `split(source, name)`.
pub fn split(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() { return None }
    let union_re = re_m(&format!(r"^([ \t]*)union\s*(?:{IDENT})?\s*{{([^{{}}]*)}}\s*({IDENT})\s*(?:=\s*{{([^{{}}]*)}}\s*)?;[ \t]*\n?"));
    let member_re = re(&format!(r"\s*((?:(?:unsigned|signed|const|volatile)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"));
    let clean = &part.clean;
    for u in finditer(&union_re, clean, part.opening, part.end) {
        let text = group(clean, &u, 2);
        let mut members: Vec<(Text, Text)> = vec![];
        let mut cursor = 0;
        let limit = rstrip(text).len();
        while cursor < limit {
            match member_re.match_at(text, cursor) {
                None => { members.clear(); break }
                Some(m) => {
                    members.push((strip(group(text, &m, 1)).to_vec(), group(text, &m, 2).to_vec()));
                    cursor = m[1].unwrap();
                }
            }
        }
        let local = group(clean, &u, 3);
        let names: Vec<Text> = members.iter().map(|(_, m)| m.clone()).collect();
        let uniq: BTreeSet<&Text> = names.iter().collect();
        if members.len() < 2 || uniq.len() != names.len() { continue }
        let body = &clean[part.opening..part.end];
        let le = t(&escape(local));
        let uses = re(&format!(r"(?<![\w.>]){le}\b")).find_all(body).len();
        let alts: Vec<String> = names.iter().map(|n| t(&escape(n))).collect();
        let used_re = re(&format!(r"(?<![\w.>]){le}\s*\.\s*(?:{})\b", alts.join("|")));
        let members_used = used_re.find_all(body);
        if uses != members_used.len() + 1 || members_used.is_empty() { continue }
        let first = if u[8].is_some() && !strip(group(clean, &u, 4)).is_empty() {
            let mut f = cs(" = ");
            f.extend_from_slice(strip(group(clean, &u, 4)));
            f
        } else { vec![] };
        let plain = free_names(clean, local, &names);
        let mut decl: Text = vec![];
        for (index, (kind, _)) in members.iter().enumerate() {
            decl.extend_from_slice(group(clean, &u, 1));
            decl.extend_from_slice(kind);
            decl.push(' ');
            decl.extend_from_slice(&plain[index]);
            if index == 0 { decl.extend_from_slice(&first) }
            decl.extend(cs(";\n"));
        }
        let mut edits: Vec<Edit> = vec![(u[0].unwrap(), u[1].unwrap(), decl)];
        let prefix = re(&format!(r"^{le}\s*\.\s*"));
        for h in &members_used {
            let hit = &body[h[0].unwrap()..h[1].unwrap()];
            let rest = match prefix.search(hit, 0) { Some(p) => &hit[p[1].unwrap()..], None => hit };
            let index = names.iter().position(|n| n.as_slice() == rest)?;
            edits.push((part.opening + h[0].unwrap(), part.opening + h[1].unwrap(), plain[index].clone()));
        }
        return Some(edit(source, &edits));
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(plain) = split(source, name) else { return vec![] };
    if plain.is_empty() { return vec![] }
    let mut result = vec![(cs(FAMILY), plain.clone())];
    for (_, text) in narrow_test_share_repairs::variants(&plain, name) { result.push((cs(COMBINED), text)) }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phase_storage_split_repairs.split" => Some(opt(split(&text(a[0]), &text(a[1])), |x| s(&x))),
        "phase_storage_split_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
