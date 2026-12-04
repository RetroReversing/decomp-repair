//! guard_load_split.py: a guard written the way the original split it (the load before its last test, the loop bound
//! copied after the guard). Complete for every argument. Public: `variants`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY_LOAD: &str = "guard_load_first";
const FAMILY_BOUND: &str = "guard_bound_copy";
const FAMILY_BOTH: &str = "guard_load_split";
const LIMIT: usize = 6;

fn t(x: &[char]) -> String { x.iter().collect() }
fn word(x: &[char]) -> String { format!(r"\b{}\b", t(&escape(x))) }

fn unwrap(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn conjuncts(condition: &[char]) -> Vec<Text> {
    let text = unwrap(condition);
    let (mut depth, mut cut) = (0i64, None);
    for (pos, &c) in text.iter().enumerate() {
        if c == '(' { depth += 1 } else if c == ')' { depth -= 1 } else if depth == 0 && text[pos..].starts_with(&['&', '&']) && (pos == 0 || text[pos - 1] != '&') { cut = Some(pos) }
    }
    match cut {
        None => vec![text],
        Some(c) => {
            let mut out = conjuncts(&text[..c]);
            out.push(strip(&text[c + 2..]).to_vec());
            out
        }
    }
}

/// `_bodies(part)`: `(if start, cond start, cond end, brace, end of body)` of each `if` without an `else`.
fn bodies(part: &View) -> Vec<(usize, usize, usize, usize, usize)> {
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening, part.end) {
        let paren = hit[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        if stop == 0 { continue }
        let Some(brace) = clean[stop.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + stop) else { continue };
        if !strip(&clean[stop..brace]).is_empty() { continue }
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        if end == 0 || re(r"\s*else\b").match_at(&clean[end.min(clean.len())..(end + 20).min(clean.len())], 0).is_some() { continue }
        out.push((hit[0].unwrap(), paren + 1, stop - 1, brace, end));
    }
    out
}

fn plain_load(text: &[char]) -> bool {
    let flat = {
        let r = re(r"\b(?:M2C_)?FIELD\s*\(");
        let mut out: Text = vec![];
        let mut at = 0;
        for m in r.find_all(text) { out.extend_from_slice(&text[at..m[0].unwrap()]); out.push('('); at = m[1].unwrap() }
        out.extend_from_slice(&text[at..]);
        out
    };
    (text.contains(&'*') || super::pattern_repairs::contains(text, "FIELD"))
        && re(r"\+\+|--|(?<![=!<>])=(?!=)|\b[A-Za-z_]\w*\s*\(").search(&flat, 0).is_none()
}

fn load_first(source: &[char], part: &View) -> Vec<Edit> {
    let clean = &part.clean;
    let load = re(r"\s*([A-Za-z_]\w*)\s*=\s*([^;{}]+);");
    for (_start, cond_start, cond_stop, brace, end) in bodies(part) {
        let operands = conjuncts(&source[cond_start..cond_stop]);
        let first = load.match_at(clean, brace + 1);
        let Some(first) = first else { continue };
        if operands.len() < 2 || !plain_load(group(clean, &first, 2)) { continue }
        let last = operands.last().unwrap();
        if re(r"[<>]|==|!=|^\s*!").search(last, 0).is_none() || re(&word(group(clean, &first, 1))).search(last, 0).is_some() { continue }
        let prefix: Text = if operands.len() > 2 {
            let parts: Vec<Text> = operands[..operands.len() - 1].iter().map(|op| { let mut x = vec!['(']; x.extend_from_slice(op); x.push(')'); x }).collect();
            parts.join(&cs(" && ")[..])
        } else { operands[0].clone() };
        let statement = strip(&source[brace + 1..first[1].unwrap()]).to_vec();
        let rest = &source[first[1].unwrap()..end - 1];
        let mut text = prefix;
        text.extend(cs(")\n    {\n      "));
        text.extend(statement);
        text.extend(cs("\n      if ("));
        text.extend_from_slice(last);
        text.extend(cs(")\n      {"));
        text.extend_from_slice(rest);
        text.extend(cs("      }\n    }"));
        return vec![(cond_start, end, text)];
    }
    vec![]
}

fn bound_copy(source: &[char], part: &View, scalars: &BTreeSet<Text>) -> Vec<Edit> {
    let mut edits: Vec<Edit> = vec![];
    let bound = re_m(r"^([ \t]*)((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    for hit in finditer(&bound, &part.clean, part.opening, part.end) {
        let (indent, typ, var, glob) = (group(&part.clean, &hit, 1), group(&part.clean, &hit, 2), group(&part.clean, &hit, 3), group(&part.clean, &hit, 4));
        if !scalars.contains(glob) || var == glob { continue }
        let hend = hit[1].unwrap();
        for (start, cond_start, cond_stop, brace, end) in bodies(part) {
            if start < hend || start - hend > 160 { continue }
            let condition = &source[cond_start..cond_stop];
            let w = re(&word(var));
            if w.search(condition, 0).is_none() || w.search(&source[brace..end], 0).is_none() { break }
            let mut text: Text = vec![];
            let mut at = 0;
            for m in w.find_all(condition) { text.extend_from_slice(&condition[at..m[0].unwrap()]); text.extend_from_slice(glob); at = m[1].unwrap() }
            text.extend_from_slice(&condition[at..]);
            let mut decl = indent.to_vec();
            decl.extend_from_slice(typ);
            decl.push(' ');
            decl.extend_from_slice(var);
            decl.extend(cs(";\n"));
            let mut set = cs("\n");
            set.extend_from_slice(indent);
            set.extend(cs("  "));
            set.extend_from_slice(var);
            set.extend(cs(" = "));
            set.extend_from_slice(glob);
            set.push(';');
            edits.push((hit[0].unwrap(), hend, decl));
            edits.push((cond_start, cond_stop, text));
            edits.push((brace + 1, brace + 1, set));
            return edits;
        }
    }
    edits
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let ext = re_m(r"^[ \t]*extern[ \t]+(?:volatile[ \t]+)?[A-Za-z_][\w \t]*?[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let head = &part.clean[..part.opening];
    let scalars: BTreeSet<Text> = ext.find_all(head).iter().map(|m| group(head, m, 1).to_vec()).collect();
    let load = load_first(source, &part);
    let bound = bound_copy(source, &part, &scalars);
    let both: Vec<Edit> = if !load.is_empty() && !bound.is_empty() { load.iter().chain(bound.iter()).cloned().collect() } else { vec![] };
    let mut result = vec![];
    for (family, edits) in [(FAMILY_LOAD, load), (FAMILY_BOUND, bound), (FAMILY_BOTH, both)] {
        if !edits.is_empty() {
            let changed = edit(source, &edits);
            if changed != source { result.push((cs(family), changed)) }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_load_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
