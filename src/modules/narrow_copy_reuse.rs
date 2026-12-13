//! narrow_copy_reuse.py: a byte copy `v = (u8) x;` kept in a local, read where `x` is masked again.
//! `variants(source, name)` answers every case.
use super::q_util::*;
use super::{cs, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "narrow_copy_reuse";
const ID: &str = r"[A-Za-z_]\w*";
const BYTE: &str = r"(?:u8|unsigned\s+char)";

/// `_is_group(before)`: whether a `(` after `before` opens a parenthesised expression.
fn is_group(before: &[char]) -> bool {
    let e = before.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let before = &before[..e];
    if before.is_empty() {
        return true;
    }
    if before[before.len() - 1] == ']' {
        return false;
    }
    let word = rx(&[&cs(r"[A-Za-z_]\w*$")], 0);
    match word.search(before, 0) {
        None => true,
        Some(m) => before[m[0].unwrap()..m[1].unwrap()] == cs("return")[..],
    }
}

fn replace_lit(t: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !old.is_empty() && t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = super::csource::find(source, name) else { return vec![] };
    let text = &source[span.0..span.1];
    let first_re = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<v>{ID})[ \t]*=[ \t]*\([ \t]*{BYTE}[ \t]*\)[ \t]*(?P<x>{ID})[ \t]*;[ \t]*$"))], 0);
    let (vi, xi) = (gi(&first_re, "v"), gi(&first_re, "x"));
    let mut out: Vec<(Text, Text)> = vec![];
    for first in first_re.find_all(text) {
        let (v, x) = (grp(text, &first, vi).unwrap(), grp(text, &first, xi).unwrap());
        let (vs, xs): (String, String) = (v.iter().collect(), x.iter().collect());
        let byte_decl = rx(&[&cs(&format!(r"\b{BYTE}[ \t]+{vs}\s*;"))], 0);
        if byte_decl.search(text, 0).is_none() || v == x {
            continue;
        }
        let assigns = rx(&[&cs(&format!(r"\b{xs}\s*=[^=]"))], 0).find_all(text).len();
        let stripped = replace_lit(text, &cs(&format!("{xs} & 0xFF")), &[]);
        let addr = rx(&[&cs(&format!(r"(?&)\s*{xs}\b(?!\s*0)"))], 0);
        if assigns > 1 || addr.search(&stripped, 0).is_some() {
            continue;
        }
        let cast = r"\([ \t]*(?:u32|unsigned(?:[ \t]+int)?)[ \t]*\)[ \t]*";
        let again_re = rx(&[&cs(&format!(r"(?m)^[ \t]*{vs}[ \t]*=[ \t]*\(?[ \t]*(?:{cast})?{xs}[ \t]*\)?[ \t]*&[ \t]*0[xX][fF][fF][ \t]*;[ \t]*\n"))], 0);
        let again = again_re.find_all(text);
        let guard = rx(&[&cs(&format!(r"\bif\s*\(\s*(?P<not>!?)\s*{vs}\s*\)"))], 0);
        let ni = gi(&guard, "not");
        let guards = guard.find_all(text);
        let use_re = rx(&[&cs(&format!(r"(?<!\bif)(?<!\bif )\(\s*{xs}\s*&\s*0[xX][fF][fF]\s*\)"))], 0);
        let uses: Vec<_> = use_re.find_all(text).into_iter().filter(|h| is_group(&text[..h[0].unwrap()])).collect();
        let mut kinds: Vec<&str> = vec![];
        if !again.is_empty() { kinds.push("drop"); }
        if !guards.is_empty() { kinds.push("guard"); }
        if !uses.is_empty() { kinds.push("use"); }
        let n = kinds.len();
        for size in 1..=n {
            // itertools.combinations(kinds, size), in lexicographic index order
            let mut idx: Vec<usize> = (0..size).collect();
            loop {
                let chosen: Vec<&str> = idx.iter().map(|&i| kinds[i]).collect();
                let mut edits: Vec<(usize, usize, Text)> = vec![];
                if chosen.contains(&"drop") {
                    for h in &again {
                        if h[0].unwrap() > first[1].unwrap() {
                            edits.push((h[0].unwrap(), h[1].unwrap(), vec![]));
                        }
                    }
                }
                if chosen.contains(&"guard") {
                    for h in &guards {
                        let neg = grp(text, h, ni).unwrap();
                        edits.push((h[0].unwrap(), h[1].unwrap(), cat(&[&cs("if ("), neg, &cs("("), x, &cs(" & 0xFF))")])));
                    }
                }
                if chosen.contains(&"use") {
                    for h in &uses {
                        edits.push((h[0].unwrap(), h[1].unwrap(), v.to_vec()));
                    }
                }
                if !edits.is_empty() {
                    edits.sort();
                    edits.reverse();
                    let mut child = text.to_vec();
                    for (a, b, new) in edits {
                        let tail: &[char] = if b >= child.len() { &[] } else { &child[b..] };
                        let head = &child[..a.min(child.len())];
                        child = cat(&[head, &new, tail]);
                    }
                    out.push((cs(FAMILY), cat(&[&source[..span.0], &child, &source[span.1..]])));
                }
                // next combination
                let mut i = size;
                let mut advanced = false;
                while i > 0 {
                    i -= 1;
                    if idx[i] != i + n - size {
                        idx[i] += 1;
                        for j in i + 1..size {
                            idx[j] = idx[j - 1] + 1;
                        }
                        advanced = true;
                        break;
                    }
                }
                if !advanced {
                    break;
                }
            }
        }
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen.truncate(7);
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_copy_reuse.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
