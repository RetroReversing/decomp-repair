//! block_accumulator_repairs.py: split independent scalar accumulators at existing lexical block boundaries.
//!
//! Public API (Python names kept): [`independent`], [`variants`], `FAMILIES`.
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`Err(TooDeep)`, answered `ni`).
use super::integer_lifetime_repairs::{depth, jump_crosses};
use super::integer_repair_support::{decl_regex, edit, refs, view, Decl};
use super::local_flow::{analyze_checked, Flow, TooDeep};
use super::pattern_repairs::{close, finditer, group, re, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

pub const FAMILY: &str = "block_accumulator_lifetime";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `independent(text, name, end)`: `text[end:]` starts `= expr;` with `expr` not naming `name`.
pub fn independent(text: &[char], name: &[char], end: usize) -> bool {
    let Some(m) = re(r"\s*=(?!=)([^;{}]*);").match_at(text, end) else { return false };
    re(&format!(r"\b{}\b", esc(name))).search(group(text, &m, 1), 0).is_none()
}

/// `variants(source, name)`: `(family, new_source)` pairs, at most six.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    let mut declarations: Vec<Decl> = vec![];
    for m in finditer(&decl_regex(), clean, part.opening + 1, part.end) {
        let decl = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) };
        if depth(clean, decl.start) != depth(clean, part.opening) + 1 {
            continue;
        }
        let n = esc(decl.name(&part));
        if re(&format!(r"(?&)\s*(?:\(\s*)*{n}\b")).search(body, 0).is_some() {
            continue;
        }
        declarations.push(decl);
    }
    let hits_of: Vec<Vec<(usize, usize)>> = declarations.iter().map(|d| refs(&part, d)).collect();
    let mut flow_cache: Option<Option<Flow>> = None;
    let mut result: Vec<(&'static str, Text)> = vec![];
    let region = slice(clean, part.opening + 1, part.end.saturating_sub(1));
    let control = re(r"\b(?:if|for|while|switch|goto|return)\b");
    let compound = re(r"\s*(?:\+=|-=|\*=|/=)");
    for m in re("{").find_all(region) {
        let opening = m[0].unwrap() + part.opening + 1;
        let end = match close(clean, opening, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        if jump_crosses(&part, opening, end) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut added: Vec<Text> = vec![];
        for (di, decl) in declarations.iter().enumerate() {
            let dname = decl.name(&part);
            let n = esc(dname);
            let inside = slice(clean, opening + 1, end.saturating_sub(1));
            if re(&format!(
                r"\b(?:[su](?:8|16|32)|int|char|short|long|float|double|volatile|const)\s+[^;{{}}]*\b{n}\s*[;=,]"
            ))
            .search(inside, 0)
            .is_some()
            {
                continue;
            }
            let hits = &hits_of[di];
            let inner: Vec<(usize, usize)> = hits.iter().copied().filter(|h| opening < h.0 && h.0 < end).collect();
            let later = hits.last().map(|h| h.0 >= end).unwrap_or(false);
            if inner.is_empty()
                || depth(clean, inner[0].0) != depth(clean, opening) + 1
                || control.search(slice(clean, opening + 1, inner[0].0), 0).is_some()
                || !independent(clean, dname, inner[0].1)
            {
                continue;
            }
            if !inner[1..].iter().any(|h| compound.match_at(clean, h.1).is_some()) {
                continue;
            }
            if later {
                if flow_cache.is_none() {
                    flow_cache = Some(analyze_checked(source, name, None, false)?);
                }
                let Some(flow) = flow_cache.as_ref().unwrap() else { continue };
                if !flow.names.contains(dname) {
                    continue;
                }
                let mut edges = vec![];
                for node in &flow.nodes {
                    if opening < node.start && node.start < end {
                        for &s in &node.successors {
                            let t = &flow.nodes[s];
                            if !(opening < t.start && t.start < end) {
                                edges.push(t);
                            }
                        }
                    }
                }
                if edges.is_empty() || edges.iter().any(|e| e.live.contains(dname)) {
                    continue;
                }
            }
            let mut fresh = cs("__block_");
            fresh.extend_from_slice(dname);
            if re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
                continue;
            }
            let mut line = decl.type_(&part).to_vec();
            line.push(' ');
            line.extend_from_slice(&fresh);
            line.push(';');
            added.push(line);
            edits.extend(inner.iter().map(|h| (h.0, h.1, fresh.clone())));
        }
        if !added.is_empty() {
            let mut text = cs("\n");
            text.extend(added.join(&'\n'));
            text.push('\n');
            edits.push((opening + 1, opening + 1, text));
            result.push((FAMILY, edit(source, &edits)));
        }
    }
    result.truncate(6);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "block_accumulator_repairs.variants" if a.len() == 2 => {
            let (source, n) = (text(a[0]), text(a[1]));
            Some(match variants(&source, &n) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(_) => "ni".into(),
            })
        }
        _ => Some("ni".into()),
    }
}
