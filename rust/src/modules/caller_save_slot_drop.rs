//! caller_save_slot_drop.py: m2c's caller-saved round trip through a stack local, dropped, and the copy that fed it folded.
use super::csource::{blank, find, sub_with};
use super::wave3_m_util::{finditer, grp, join};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "caller_save_slot_drop";
const COMBINED: &str = "caller_save_slot_drop_fold";
const ALL: &str = "caller_save_slot_drop_all";
const I: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:(?:unsigned|signed|register)\s+)*(?:s8|u8|s16|u16|s32|u32|int|short|char|long|unsigned|signed)";

type Text = Vec<char>;

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }

fn body_span(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    Some((opening, span.1))
}

/// Plain scalar locals declared alone on a line: the names in order of first appearance (the Python's dict keys).
fn scalars(text: &[char]) -> Vec<Text> {
    let r = re(&format!(r"(?m)^[ \t]*{SCALAR}\s+({I})\s*;[ \t]*\n"), 0);
    let mut out: Vec<Text> = vec![];
    for m in r.find_all(text) {
        let n = grp(text, &m, 1).unwrap().to_vec();
        if !out.contains(&n) { out.push(n); }
    }
    out
}

fn st(x: &[char]) -> String { x.iter().collect() }

fn word_in(text: &[char], w: &[char]) -> bool { re(&format!(r"\b{}\b", st(w)), 0).search(text, 0).is_some() }

fn sub_count(r: &Regex, text: &[char], count: usize) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for (k, m) in r.find_all(text).iter().enumerate() {
        if count > 0 && k == count { break; }
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

/// `_drop_slot(body, slot)`: None when the slot is read any other way.
fn drop_slot(body: &[char], slot: &[char]) -> Option<Text> {
    let sl = st(slot);
    let pairs = re(&format!(
        r"(?m)^[ \t]*{sl}\s*=\s*(?P<v>{I})\s*;[ \t]*\n(?P<between>(?:[ \t]*{I}\s*=\s*{I}\s*;[ \t]*\n)*?)[ \t]*(?P=v)\s*=\s*{sl}\s*;[ \t]*\n"), 0);
    let text = sub_with(&pairs, body, |t, m| super::csource::grp(t, m, 2).unwrap_or(&[]).to_vec());
    let text = sub_count(&re(&format!(r"(?m)^[ \t]*{sl}\s*=\s*{I}\s*;[ \t]*\n"), 0), &text, 0);
    let text = sub_count(&re(&format!(r"(?m)^[ \t]*{SCALAR}\s+{sl}\s*;[ \t]*\n"), 0), &text, 1);
    if text == body || word_in(&blank(&text), slot) { return None; }
    Some(text)
}

fn assigned_count(clean: &[char], v: &[char]) -> Vec<usize> {
    let v = st(v);
    let r = re(&format!(r"\b{v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{v}\b|\b{v}\s*\+\+|--\s*{v}\b|\b{v}\s*--"), 0);
    r.find_all(clean).iter().map(|m| m[0].unwrap()).collect()
}

/// `_fold_copies(body, decls, saved)`.
fn fold_copies(body: &[char], decls: &[Text], saved: &[Text]) -> Option<Text> {
    let clean = blank(body);
    for copy in decls {
        let cp = st(copy);
        let set_re = re(&format!(r"(?m)^[ \t]*{cp}\s*=\s*(?P<v>{I})\s*;[ \t]*\n"), 0);
        let sets = set_re.find_all(&clean);
        if sets.len() != 1 { continue; }
        let value = grp(&clean, &sets[0], 1).unwrap().to_vec();
        if !decls.contains(&value) || value == *copy { continue; }
        if !saved.contains(copy) && !saved.contains(&value) { continue; }
        if assigned_count(&clean, copy).len() != 1 { continue; }
        let value_sets = assigned_count(&clean, &value);
        if value_sets.len() != 1 || value_sets[0] > sets[0][0].unwrap() { continue; }
        let text = join(&[&body[..sets[0][0].unwrap()], &body[sets[0][1].unwrap()..]]);
        let text = sub_count(&re(&format!(r"(?m)^[ \t]*{SCALAR}\s+{cp}\s*;[ \t]*\n"), 0), &text, 1);
        let text = sub_with(&re(&format!(r"\b{cp}\b"), 0), &text, |_, _| value.clone());
        return Some(text);
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((opening, end)) = body_span(source, name) else { return vec![] };
    let body = &source[opening..end];
    let decls = scalars(body);
    let mut result: Vec<(Text, Text)> = vec![];
    let mut every = body.to_vec();
    let mut dropped_slots = 0;
    let cb = blank(body);
    for slot in &decls {
        let sl = st(slot);
        if re(&format!(r"\b{I}\s*=\s*{sl}\s*;"), 0).search(&cb, 0).is_none() { continue; }
        let saved: Vec<Text> = re(&format!(r"\b{sl}\s*=\s*({I})\s*;"), 0).find_all(&cb).iter().map(|m| grp(&cb, m, 1).unwrap().to_vec()).collect();
        let Some(dropped) = drop_slot(body, slot) else { continue };
        result.push((cs(FAMILY), join(&[&source[..opening], &dropped, &source[end..]])));
        if let Some(t) = drop_slot(&every, slot) { every = t; dropped_slots += 1; }
        if let Some(folded) = fold_copies(&dropped, &scalars(&dropped), &saved) {
            result.push((cs(COMBINED), join(&[&source[..opening], &folded, &source[end..]])));
        }
    }
    if dropped_slots > 1 { result.insert(0, (cs(ALL), join(&[&source[..opening], &every, &source[end..]]))); }
    result.truncate(5);
    let _ = (finditer, MULTILINE);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "caller_save_slot_drop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
