//! volatile_step_index.py: volatile step cursors written back as the counter's multiples (`stepped_induction_index`),
//! after the `volatile` on them, a never-referenced pad array and identical-arm guards are dealt with.
//! `variants(source, name, header)` returns `[(family, new_source)]`. `None` (`ni`): `stepped_induction_index.variants`
//! answers `None` (Python raises on a step literal there).
use super::identical_arm_collapse_repairs;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::stepped_induction_index;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "volatile_step_index";
const COLLAPSES: usize = 6;

fn steps(clean: &[char], var: &[char]) -> usize {
    let v: String = var.iter().collect();
    re(&format!(r"\b{v}\s*(?:\+=\s*{NUMBER}|\+\+)\s*;")).find_all(clean).len()
}

/// `_plain(part)`: (edits, stepped variables).
fn plain(part: &View) -> (Vec<(usize, usize, Text)>, Vec<Text>) {
    let body = part.body();
    let decl_re = re_m(&format!(r"^([ \t]*)volatile\s+([A-Za-z_][\w ]*?)\s+({IDENT})(\s*\[[^\]\n]*\])?\s*;[ \t]*\n"));
    let (mut edits, mut stepped) = (vec![], vec![]);
    for decl in finditer(&decl_re, body, 0, body.len()) {
        let (ds, de) = span(&decl, 0);
        let var = group(body, &decl, 3).to_vec();
        let v: String = var.iter().collect();
        let mut others = body[..ds].to_vec();
        others.extend_from_slice(&body[de..]);
        if decl[8].is_some() {
            if re(&format!(r"\b{v}\b")).search(&others, 0).is_none() {
                edits.push((ds, de, vec![]));
            }
            continue;
        }
        let starts = re(&format!(r"\b{v}\s*=\s*0\s*;")).find_all(&others).len();
        if steps(&others, &var) == 0 || starts == 0 {
            continue;
        }
        let assigned = re(&format!(r"\b{v}\s*=(?!=)")).find_all(&others).len();
        if assigned != starts
            || re(&format!(r"(?&)\s*{v}\b")).search(&others, 0).is_some()
            || re(&format!(r"\b{v}\b\s*(?:[-*/|&^]=|<<=|>>=|--)")).search(&others, 0).is_some()
        {
            continue;
        }
        let mut text = group(body, &decl, 1).to_vec();
        text.extend_from_slice(group(body, &decl, 2));
        text.push(' ');
        text.extend_from_slice(&var);
        text.extend(";\n".chars());
        edits.push((ds, de, text));
        stepped.push(var);
    }
    (edits.into_iter().map(|(a, b, t)| (part.opening + 1 + a, part.opening + 1 + b, t)).collect(), stepped)
}

fn total(clean: &[char], stepped: &[Text]) -> usize {
    stepped.iter().map(|v| steps(clean, v)).sum()
}

fn collapsed(source: &[char], name: &[char], stepped: &[Text]) -> Text {
    let mut source = source.to_vec();
    for _ in 0..COLLAPSES {
        let part = view(&source, name);
        let before = part.as_ref().map_or(0, |p| total(&p.clean, stepped));
        let mut best: Option<(usize, Text)> = None;
        for (_, text) in identical_arm_collapse_repairs::variants(&source, name, true) {
            let count = view(&text, name).map_or(before, |a| total(&a.clean, stepped));
            if count < before && best.as_ref().map_or(true, |b| count < b.0) {
                best = Some((count, text));
            }
        }
        match best {
            Some((_, t)) => source = t,
            None => break,
        }
    }
    source
}

fn without_unused(source: &[char], name: &[char], stepped: &[Text]) -> Text {
    let part = view(source, name);
    let mut edits = vec![];
    if let Some(part) = &part {
        let body = part.body();
        for var in stepped {
            let v: String = var.iter().collect();
            let found = re_m(&format!(r"^[ \t]*[A-Za-z_][\w ]*?\s+{v}\s*;[ \t]*\n")).search(body, 0);
            if let Some(d) = found {
                if re(&format!(r"\b{v}\b")).find_all(body).len() == 1 {
                    edits.push((part.opening + 1 + d[0].unwrap(), part.opening + 1 + d[1].unwrap(), vec![]));
                }
            }
        }
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !part.clean.windows(8).any(|w| w.iter().copied().eq("volatile".chars())) {
        return Some(vec![]);
    }
    let (edits, stepped) = plain(&part);
    if stepped.is_empty() {
        return Some(vec![]);
    }
    let plain_text = edit(source, &edits);
    let mut texts = vec![collapsed(&plain_text, name, &stepped)];
    if !texts.contains(&plain_text) {
        texts.push(plain_text);
    }
    let mut out: Vec<(String, Text)> = vec![];
    for text in texts {
        let children = stepped_induction_index::variants(&text, name)?;
        if let Some((_, child)) = children.into_iter().next() {
            let steps_again = stepped.iter().any(|var| {
                let v: String = var.iter().collect();
                re(&format!(r"\b{v}\s*(?:\+=|\+\+)")).search(&child, 0).is_some()
            });
            if child != source && !steps_again {
                let r = (FAMILY.to_string(), without_unused(&child, name, &stepped));
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_step_index.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
