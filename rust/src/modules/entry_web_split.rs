//! entry_web_split.py: a local set and finished with before the function's first loop, and set afresh inside it, gets a local of its own.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "entry_web_split";

fn fresh(clean: &[char], name: &[char]) -> Option<Text> {
    for suffix in ["_entry", "_0", "_1", "_2"] {
        let mut c = name.to_vec();
        c.extend(cs(suffix));
        if re(&format!(r"\b{}\b", esc(&c))).search(clean, 0).is_none() {
            return Some(c);
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let limited = &clean[..part.end.min(clean.len())];
    let Some(lp) = re(r"\b(?:for|while)\s*\(|\bdo\s*\{").search(limited, body_start) else { return vec![] };
    let loop_start = lp[0].unwrap();
    let decl_re = re_m(&format!(
        r"^([ \t]*)((?:(?:unsigned|signed|const|volatile|struct)\s+)*{IDENT}[\s*]+?)({IDENT})\s*;[ \t]*$"));
    let assign = re(r"\s*=(?!=)");
    let mut out = vec![];
    for decl in finditer(&decl_re, clean, body_start, loop_start) {
        let local = group(clean, &decl, 3);
        let ty = group(clean, &decl, 2);
        let stripped = rstrip(lstrip(ty));
        if ["return", "goto", "break", "continue"].iter().any(|k| k.chars().eq(stripped.iter().cloned())) {
            continue;
        }
        let token = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
        let before = finditer(&token, clean, decl[1].unwrap(), loop_start);
        let inside = finditer(&token, clean, loop_start, part.end);
        if before.is_empty() || inside.is_empty() {
            continue;
        }
        if assign.match_at(&clean[before[0][1].unwrap()..], 0).is_none() {
            continue;
        }
        if assign.match_at(&clean[inside[0][1].unwrap()..], 0).is_none() {
            continue;
        }
        let Some(fresh) = fresh(clean, local) else { continue };
        let mut text: Text = cs("\n");
        text.extend_from_slice(group(clean, &decl, 1));
        text.extend_from_slice(ty);
        if !ty.ends_with(&['*']) {
            text.truncate(text.len() - (ty.len() - rstrip(ty).len()));
            text.push(' ');
        }
        text.extend_from_slice(&fresh);
        text.push(';');
        let mut edits = vec![(decl[1].unwrap(), decl[1].unwrap(), text)];
        for m in &before {
            edits.push((m[0].unwrap(), m[1].unwrap(), fresh.clone()));
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let _ = (slice, span);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_web_split.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
