//! callee_name_repairs.py: one mismatched external callee may be a copied overlay name; judge every hypothesis.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, splitlines};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "target_callee_name";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn count(count_of: &[Text], x: &[char]) -> usize { count_of.iter().filter(|c| c[..] == *x).count() }

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bjalr\b").search(asm, 0).is_some() { return vec![]; }
    let targets: Vec<Text> = re_m(&format!(r"\bjal\s+({IDENT})\s*(?:$|[#/])"))
        .find_all(asm).iter().map(|m| group(asm, m, 1).to_vec()).collect();
    let body = part.body().to_vec();
    let skip: [&str; 6] = ["if", "for", "while", "switch", "sizeof", ""];
    let calls: Vec<Text> = re(&format!(r"(?<![\w.>])\b({IDENT})\s*\("))
        .find_all(&body).iter().map(|m| group(&body, m, 1).to_vec())
        .filter(|c| !skip[..5].iter().any(|s| cs(s) == *c)).collect();
    let tset: BTreeSet<Text> = targets.iter().cloned().collect();
    let cset: BTreeSet<Text> = calls.iter().cloned().collect();
    let name_t = name.to_vec();
    let missing: Vec<&Text> = tset.iter().filter(|x| !cset.contains(*x) && **x != name_t).collect();
    let extra: Vec<&Text> = cset.iter().filter(|x| !tset.contains(*x) && **x != name_t).collect();
    if missing.len() != 1 || extra.len() != 1 { return vec![]; }
    let (old, new) = (extra[0].clone(), missing[0].clone());
    if fullmatch(&[&cs(r"func_[0-9a-fA-F]+(?:_\w+)?")], 0, &old).is_none() { return vec![]; }
    if count(&calls, &old) != count(&targets, &new) { return vec![]; }
    // A local definition/helper or function-pointer use cannot establish a direct callee.
    let prefix = slice(&part.clean, 0, part.opening);
    let (eo, en) = (esc(&old), esc(&new));
    let declaration = re_m(&format!(r"(?:^|[;}}])\s*((?:extern\s+)?(?:{IDENT}\s+)+\**\s*){eo}\s*\(([^;{{}}]*)\)\s*;"));
    let matches = finditer(&declaration, prefix, 0, prefix.len());
    if re(&format!(r"\b{eo}\b")).find_all(prefix).len() != 1 { return vec![]; }
    if matches.len() != 1 || re(r"\b(?:static|inline|typedef)\b").search(group(prefix, &matches[0], 1), 0).is_some() { return vec![]; }
    if re(&format!(r"\b{eo}\s*\([^;{{}}]*\)\s*{{")).search(prefix, 0).is_some() { return vec![]; }
    let refs = re(&format!(r"\b{eo}\b")).find_all(&body);
    if refs.len() != count(&calls, &old) { return vec![]; }
    // Do not rename tokens captured by a macro, or a local binding named like either callee.
    let mut combined = blank(header);
    combined.push('\n');
    combined.extend_from_slice(&part.clean);
    let both = re(&format!(r"\b(?:{eo}|{en})\b"));
    let hash = re(r"\s*#");
    if splitlines(&combined).iter().any(|l| both.search(l, 0).is_some() && hash.match_at(l, 0).is_some()) { return vec![]; }
    if re(r"\\\n").search(&combined, 0).is_some() { return vec![]; }
    if re(&format!(r"\b{IDENT}\s+\**\s*(?:{eo}|{en})\b")).search(&body, 0).is_some() { return vec![]; }
    // A preexisting target declaration could have another ABI; leave that case for review.
    if re(&format!(r"\b{en}\b")).search(&combined, 0).is_some() { return vec![]; }
    let edits: Vec<_> = re(&format!(r"\b{eo}\b")).find_all(&part.clean).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), new.clone())).collect();
    vec![(FAMILY.to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_name_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
