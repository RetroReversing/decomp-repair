//! record_member_plain.py: one-member records that hold a field read or written through `((Record *) p)->value`, written
//! back as plain pointer casts. `None` (keep the Python): a pad size `int(s, 0)` raises on (leading zero) or beyond 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{grp, int0};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Site = (usize, usize, Text, Text);

const FAMILY: &str = "record_member_plain";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_records(clean, before)`: `[(name, (offset, type, member))]` in dict order.
fn records(clean: &[char], before: usize) -> Option<Vec<(Text, (u128, Text, Text))>> {
    let typedef = re(&format!(
        r"typedef\s+struct\s*(?:{ID})?\s*\{{\s*(?:(?:unsigned\s+char|char|u8|s8)\s+{ID}\s*\[\s*(?P<pad>0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*;\s*)?(?P<type>[A-Za-z_][\w \t]*?(?:\s*\*+)?)\s*(?P<member>{ID})\s*;\s*\}}\s*(?P<name>{ID})\s*;"
    ));
    let text = slice(clean, 0, before);
    let mut found: Vec<(Text, (u128, Text, Text))> = vec![];
    for m in typedef.find_all(text) {
        let offset = match grp(text, &m, 1) {
            Some(p) => int0(p).ok()??,
            None => 0,
        };
        let mut kind: Text = vec![];
        let mut in_space = false;
        for &c in grp(text, &m, 2).unwrap() {
            if py_isspace(c) {
                if !in_space {
                    kind.push(' ');
                }
                in_space = true;
            } else {
                kind.push(c);
                in_space = false;
            }
        }
        let kind = super::wave3_m_util::strip(&kind).to_vec();
        if ["struct", "union", "typedef"].iter().any(|k| kind == cs(k)) {
            continue;
        }
        let name = grp(text, &m, 4).unwrap().to_vec();
        let value = (offset, kind, grp(text, &m, 3).unwrap().to_vec());
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some((_, v)) => *v = value,
            None => found.push((name, value)),
        }
    }
    Some(found)
}

/// `_operand(clean, start)`.
fn operand(clean: &[char], start: usize) -> Option<(usize, usize)> {
    if start < clean.len() && clean[start] == '(' {
        return close_paren(clean, start).map(|end| (start, end));
    }
    if start > clean.len() {
        return None;
    }
    re(ID).match_at(clean, start).map(|m| (m[0].unwrap(), m[1].unwrap()))
}

fn sites(source: &[char], clean: &[char], opening: usize, closing: usize, records: &[(Text, (u128, Text, Text))]) -> Vec<Site> {
    let mut out: Vec<Site> = vec![];
    for (name, (offset, kind, member)) in records {
        let cast = re(&format!(r"\(\(\s*{}\s*\*\s*\)\s*", e(name)));
        let after_re = re(&format!(r"\s*\)?\s*->\s*{}\b", e(member)));
        for m in cast.find_all(slice(clean, opening, closing)) {
            let start = opening + m[1].unwrap();
            let Some(op) = operand(clean, start) else { continue };
            let Some(after) = after_re.match_at(clean, op.1) else { continue };
            let aend = after[1].unwrap();
            let text = slice(clean, op.1, aend);
            let first_part: &[char] = match text.windows(2).position(|w| w == ['-', '>']) {
                Some(p) => &text[..p],
                None => text,
            };
            if !first_part.contains(&')') {
                continue;
            }
            let base: String = slice(source, op.0, op.1).iter().collect();
            let kind_s: String = kind.iter().collect();
            out.push((opening + m[0].unwrap(), aend, name.clone(), cs(&format!("*(({kind_s} *) (((char *) {base}) + 0x{offset:X}))"))));
        }
    }
    out.sort();
    out
}

fn written(clean: &[char], end: usize) -> bool {
    let t = slice(clean, end, end + 6);
    re(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)").match_at(t, 0).is_some()
}

fn build(source: &[char], group: &[Site]) -> Text {
    let mut g: Vec<Site> = group.to_vec();
    g.sort();
    g.reverse();
    let edits: Vec<Edit> = g.into_iter().map(|(s, en, _, t)| (s, en, t)).collect();
    splice(source.to_vec(), &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let closing = (0..sp.1.min(clean.len())).rev().find(|&i| clean[i] == '}');
    let (Some(opening), Some(closing)) = (opening, closing) else { return Some(vec![]) };
    if closing < opening || re_m(r"^\s*#").search(slice(&clean, sp.0, sp.1), 0).is_some() {
        return Some(vec![]);
    }
    let recs = records(&clean, sp.0)?;
    if recs.is_empty() {
        return Some(vec![]);
    }
    let all = sites(source, &clean, opening, closing, &recs);
    if all.is_empty() {
        return Some(vec![]);
    }
    let mut groups: Vec<Vec<Site>> = vec![];
    for (record, _) in &recs {
        let same: Vec<Site> = all.iter().filter(|s| &s.2 == record).cloned().collect();
        if !same.is_empty() {
            groups.push(same);
        }
    }
    if groups.len() > 1 {
        groups.push(all.clone());
    }
    let mut singles = all.clone();
    singles.sort_by_key(|s| (!written(&clean, s.1), s.0));
    groups.extend(singles.into_iter().map(|s| vec![s]));
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for group in &groups {
        let new = build(source, group);
        if new != source && !seen.contains(&new) {
            seen.push(new.clone());
            out.push((FAMILY.to_string(), new));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_member_plain.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        },
        _ => None,
    }
}
