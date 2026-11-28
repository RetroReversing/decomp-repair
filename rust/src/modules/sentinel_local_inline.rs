//! sentinel_local_inline.py: a constant local that only feeds `==`/`!=` compares, written as its literal again
//! (negative literals parenthesised) with the local removed; one child per local, at most six.
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};

const FAMILY: &str = "sentinel_local_inline";
const LIMIT: usize = 6;
const INT: &str = r"(?:register\s+)?(?:u8|s8|u16|s16|u32|s32|int|short|long|unsigned(?:\s+(?:int|short|long))?|signed(?:\s+int)?)";
const LITERAL: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
type Text = Vec<char>;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl_rx = re_m(&format!(r"^[ \t]*{INT}\s+({IDENT})\s*(?:=\s*({LITERAL})\s*)?;[ \t]*\n"));
    let store_rx = re(&format!(r"\s*=\s*({LITERAL})\s*;[ \t]*\n?"));
    let eq_after = re(r"\s*[!=]=");
    let assign_before = re(r"[=!<>]\s*$");
    let eq_before = re(r"[!=]=\s*$");
    let mut out = vec![];
    for decl in finditer(&decl_rx, clean, 0, clean.len()) {
        let (ds, de) = span(&decl, 0);
        if !(part.opening < ds && ds < part.end) {
            continue;
        }
        let local = group(clean, &decl, 1);
        let mut value: Option<Text> = if decl[4].is_some() { Some(group(clean, &decl, 2).to_vec()) } else { None };
        let word = re(&format!(r"(?<![\w.>]){}\b", escape(local).iter().collect::<String>()));
        let uses = finditer(&word, clean, de, part.end);
        let mut removals = vec![(ds, de)];
        let mut reads = vec![];
        let mut broke = false;
        for hit in &uses {
            let (hs, he) = span(hit, 0);
            let after = slice(clean, he, part.end);
            let before = slice(clean, part.opening, hs);
            if value.is_none() {
                if let Some(store) = store_rx.match_at(after, 0) {
                    if assign_before.search(before, 0).is_none() {
                        value = Some(group(after, &store, 1).to_vec());
                        let line = (rfind_char(clean, '\n', hs) + 1) as usize;
                        if !strip(slice(clean, line, hs)).is_empty() {
                            broke = true;
                            break;
                        }
                        removals.push((line, he + store[1].unwrap()));
                        continue;
                    }
                }
            }
            if eq_after.match_at(after, 0).is_some() || eq_before.search(before, 0).is_some() {
                reads.push((hs, he));
                continue;
            }
            broke = true;
            break;
        }
        if broke {
            continue;
        }
        let Some(value) = value else { continue };
        if reads.is_empty() || removals.len() > 2 {
            continue;
        }
        let literal: Text = if value.first() == Some(&'-') {
            let mut l = cs("(");
            l.extend_from_slice(&value);
            l.push(')');
            l
        } else {
            value
        };
        let mut edits: Vec<(usize, usize, Text)> = removals.iter().map(|&(a, b)| (a, b, vec![])).collect();
        edits.extend(reads.iter().map(|&(a, b)| (a, b, literal.clone())));
        edits.sort();
        edits.reverse();
        let mut text = source.to_vec();
        for (start, end, new) in edits {
            let mut t = slice(&text, 0, start).to_vec();
            t.extend(new);
            t.extend_from_slice(super::pattern_repairs::slice_from(&text, end));
            text = t;
        }
        out.push((cs(FAMILY), text));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sentinel_local_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
