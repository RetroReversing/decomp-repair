//! normalized_phase_split.py: phase splits a hand-edited source hides from the analysis, and the chain of them as one child.
//! Public Python-named functions: `normalize(source, name)`, `variants(source, name, header='')`; `Err(TooDeep)` where Python's
//! flow analysis nests past `local_flow::MAX_DEPTH` (answered `ni`).
use super::integer_repair_support::{view, View, IDENT};
use super::local_flow::TooDeep;
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::phase_lifetime_repairs;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "normalized_phase_split";
pub const CHAIN_FAMILY: &str = "normalized_phase_chain";
pub const CHAIN_STEPS: usize = 6;
pub const LIMIT: usize = 6;

const KEYWORDS: &[&str] = &["return", "else", "goto", "case", "default", "typedef", "extern", "static", "if", "while", "for", "do", "switch", "break", "continue", "sizeof"];

/// `_apply(source, edits)`: edits applied last (by tuple order) first.
fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered: Vec<Edit> = edits.to_vec();
    ordered.sort();
    let mut text = source.to_vec();
    for (start, end, replacement) in ordered.into_iter().rev() {
        let mut out = slice(&text, 0, start).to_vec();
        out.extend(replacement);
        out.extend_from_slice(slice_from(&text, end));
        text = out;
    }
    text
}

/// `T *a, *b;` as one declaration per line, inside the function's own top-level declarations.
fn split_lists(source: &[char], part: &View) -> Vec<Edit> {
    let declarator = format!(r"\*{{0,3}}[ \t]*{IDENT}");
    let list = re_m(&format!(
        r"^([ \t]*)((?:(?:struct|union|unsigned|signed)[ \t]+)?{IDENT})[ \t]+({declarator}(?:[ \t]*,[ \t]*{declarator})+)[ \t]*;[ \t]*$"
    ));
    let one = re(&format!(r"(?:(\*{{0,3}})[ \t]*({IDENT}))\Z"));
    let mut edits = vec![];
    for hit in finditer(&list, source, part.opening + 1, part.end) {
        let ty = group(source, &hit, 2);
        let ty_text: String = ty.iter().collect();
        if KEYWORDS.contains(&ty_text.as_str()) || ty.first() == Some(&'#') {
            continue;
        }
        let before = super::pattern_repairs::rstrip(slice(source, part.opening + 1, hit[0].unwrap()));
        if let Some(&last) = before.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let mut lines: Vec<Text> = vec![];
        for piece in group(source, &hit, 3).split(|&c| c == ',') {
            let piece = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(piece));
            let m = one.match_at(piece, 0).expect("declarator");
            let mut line = group(source, &hit, 1).to_vec();
            line.extend_from_slice(ty);
            line.push(' ');
            line.extend_from_slice(group(piece, &m, 1));
            line.extend_from_slice(group(piece, &m, 2));
            line.push(';');
            lines.push(line);
        }
        edits.push((hit[0].unwrap(), hit[1].unwrap(), lines.join(&'\n')));
    }
    edits
}

fn paren_wrapped(body: &[char]) -> bool {
    re(r"(?:\((?:[^()]|\([^()]*\))*\))\Z").match_at(body, 0).is_some()
}

/// `_expand_macros(source, part, locals_)`: `(edits, removals)`.
fn expand_macros(source: &[char], part: &View, locals: &BTreeSet<Text>) -> (Vec<Edit>, Vec<Edit>) {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})[ \t]+([^\n]*?)[ \t]*$"));
    let ident = re(IDENT);
    let (mut edits, mut removals) = (vec![], vec![]);
    for hit in finditer(&define, source, 0, source.len()) {
        let (name, body) = (group(source, &hit, 1), group(source, &hit, 2));
        let mentions: BTreeSet<Text> = ident.find_all(body).iter().map(|m| group(body, m, 0).to_vec()).collect();
        if body.last() == Some(&'\\') || body.contains(&'#') || mentions.is_disjoint(locals) {
            continue;
        }
        let mut elsewhere = source[..hit[0].unwrap()].to_vec();
        elsewhere.extend_from_slice(&source[hit[1].unwrap()..]);
        let name_text: String = name.iter().collect();
        if re(&format!(r"\b{name_text}\s*\(")).search(&elsewhere, 0).is_some() {
            continue;
        }
        let use_re = re(&format!(r"(?<![\w.>]){name_text}\b"));
        let uses: Vec<Vec<Option<usize>>> =
            use_re.find_all(source).into_iter().filter(|u| part.opening < u[0].unwrap() && u[0].unwrap() < part.end).collect();
        if uses.is_empty() || use_re.find_all(&elsewhere).len() != uses.len() {
            continue;
        }
        let wrapped: Text = if paren_wrapped(body) {
            body.to_vec()
        } else {
            let mut w = vec!['('];
            w.extend_from_slice(body);
            w.push(')');
            w
        };
        for u in &uses {
            edits.push((u[0].unwrap(), u[1].unwrap(), wrapped.clone()));
        }
        let e = hit[1].unwrap();
        removals.push((hit[0].unwrap(), if source.get(e) == Some(&'\n') { e + 1 } else { e }, vec![]));
    }
    (edits, removals)
}

/// `normalize(source, name)`: one declarator per line and local-reading object macros expanded (unchanged if neither).
pub fn normalize(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let declared = split_lists(source, &part);
    let after = if declared.is_empty() { source.to_vec() } else { apply(source, &declared) };
    let Some(part) = view(&after, name) else { return source.to_vec() };
    let local_re = re_m(&format!(r"(?:^|[;{{}}])[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*({IDENT})[ \t]*;"));
    let region = slice(&after, part.opening, part.end);
    let locals: BTreeSet<Text> = local_re.find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
    let (mut edits, removals) = expand_macros(&after, &part, &locals);
    if edits.is_empty() {
        return after;
    }
    edits.extend(removals);
    apply(&after, &edits)
}

/// `_chain(text, name, header)`: the first proposed split, then the first of what that leaves, up to `CHAIN_STEPS`.
fn chain(text: &[char], name: &[char], header: &[char]) -> Result<Option<Text>, TooDeep> {
    let (mut text, mut steps) = (text.to_vec(), 0);
    for _ in 0..CHAIN_STEPS {
        let proposals: Vec<Text> = phase_lifetime_repairs::splits(&text, name, header)?.into_iter().filter(|t| *t != text).collect();
        let Some(first) = proposals.into_iter().next() else { break };
        text = first;
        steps += 1;
    }
    Ok(if steps >= 2 { Some(text) } else { None })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let normal = normalize(source, name);
    let mut out: Vec<(&'static str, Text)> = vec![];
    if normal != source {
        for t in phase_lifetime_repairs::splits(&normal, name, header)? {
            if t != source {
                out.push((FAMILY, t));
            }
        }
    }
    if let Some(c) = chain(&normal, name, header)? {
        out.push((CHAIN_FAMILY, c));
    }
    let mut unique: Vec<(&'static str, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if !(2..=3).contains(&a.len()) || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let header = a.get(2).map_or(vec![], |h| text(h));
    match name {
        "normalized_phase_split.variants" => Some(match variants(&text(a[0]), &text(a[1]), &header) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        "normalized_phase_split.normalize" if a.len() == 2 => Some(s(&normalize(&text(a[0]), &text(a[1])))),
        _ => Some("ni".into()),
    }
}
