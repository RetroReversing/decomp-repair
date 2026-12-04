//! flag_pair_narrow.py: a flag and the temporary that masks it, both retyped `char` or `s8`. Complete for every argument.
use super::integer_repair_support::{address_taken, view, View, IDENT};
use super::line_scan::{apply, lines};
use super::pattern_repairs::slice;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

type Text = Vec<char>;

const FAMILY: &str = "flag_pair_narrow";
const TYPES: [&str; 2] = ["char", "s8"];
const WORD: &str = r"(?:long|int|s32|u32|unsigned\s+int|unsigned|signed\s+int)";

/// `_declaration(part, name)`: the type's span (offsets into `part.clean`) and text of `type name;` at a line start, or `None`.
fn declaration(part: &View, name: &[char]) -> Option<(usize, usize, Text)> {
    let region = slice(&part.clean, part.opening, part.end);
    let pattern = rx(&[&cs(r"^[ \t]*("), &cs(WORD), &cs(r"|char|s8|u8)\s+"), &escape(name), &cs(r"\s*;")], MULTILINE);
    let hit = pattern.search(region, 0)?;
    let (a, b) = (hit[2].unwrap(), hit[3].unwrap());
    Some((part.opening + a, part.opening + b, region[a..b].to_vec()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let pair_pattern = cs(&format!(r"({IDENT})\s*=\s*({IDENT})\s*&\s*[^;]+;"));
    let mut found = None;
    for index in 0..body.len().saturating_sub(1) {
        let line = body[index].stripped();
        let Some(pair) = fullmatch(&[&pair_pattern], 0, line) else { continue };
        let (t, f) = (grp(line, &pair, 1).unwrap(), grp(line, &pair, 2).unwrap());
        if t == f {
            continue;
        }
        let copy = fullmatch(&[&escape(f), &cs(r"\s*=\s*"), &escape(t), &cs(r"\s*;")], 0, body[index + 1].stripped());
        if copy.is_none() {
            continue;
        }
        let (Some(flag), Some(temp)) = (declaration(&part, f), declaration(&part, t)) else { continue };
        if address_taken(part.body(), f) || address_taken(part.body(), t) {
            continue;
        }
        let narrow = |d: &(usize, usize, Text)| ["char", "s8", "u8"].iter().any(|k| d.2 == cs(k));
        if narrow(&flag) && narrow(&temp) {
            continue;
        }
        found = Some((flag, temp));
        break;
    }
    let Some((flag, temp)) = found else { return vec![] };
    let mut out: Vec<Text> = vec![];
    for kind in TYPES {
        let mut edits = vec![(flag.0, flag.1, cs(kind)), (temp.0, temp.1, cs(kind))];
        edits.sort();
        let child = apply(source, &edits);
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_pair_narrow.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
