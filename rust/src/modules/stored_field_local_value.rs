//! stored_field_local_value.py: a later read of a field just stored from a local written as the local.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

/// `pattern.finditer(text, pos)`: matches from `pos`, lookbehind seeing the text before it.
fn finditer(re: &Regex, t: &[char], pos: usize) -> Vec<Vec<Option<usize>>> {
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

fn rfind_sub(t: &[char], pat: &[char]) -> Option<usize> {
    if pat.len() > t.len() {
        return None;
    }
    (0..=t.len() - pat.len()).rev().find(|&i| &t[i..i + pat.len()] == pat)
}

/// `variants(source, name)`: `[(family, source)]`, at most 16.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, _)) = find(source, name) else { return vec![] };
    // a missing `{` is -1 in Python, which `finditer` reads as 0
    let brace = source[s0..].iter().position(|&c| c == '{').map_or(0, |i| s0 + i);
    let clean = blank(source);
    let field = r"[A-Za-z_]\w*->[A-Za-z_]\w*";
    let chained = rx(&[&cs(r"(?<![\w.>])("), &cs(field), &cs(r")[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*=(?!=)[^;]*;")], 0);
    let plain = rx(&[&cs(r"(?<![\w.>])("), &cs(field), &cs(r")[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*;")], 0);
    let mut stores = finditer(&chained, &clean, brace);
    stores.extend(finditer(&plain, &clean, brace));
    let mut out = vec![];
    for st in stores {
        let (field, local) = (grp(&clean, &st, 1), grp(&clean, &st, 2));
        let send = st[1].unwrap();
        let read = rx(&[&cs(r"=[ \t]*("), &escape(field), &cs(r")(?=[ \t]*;)")], 0);
        let written = rx(
            &[
                &cs(r"(?<![\w.>])"),
                &escape(local),
                &cs(r"[ \t]*(?:\+\+|--|(?:[-+*/&|^]|<<|>>)?=(?!=))|"),
                &escape(field),
                &cs(r"[ \t]*(?:[-+*/&|^]|<<|>>)?=(?!=)"),
            ],
            0,
        );
        for us in finditer(&read, &clean, send) {
            let (rs, re_) = (us[2].unwrap(), us[3].unwrap());
            let mut between: &[char] = &clean[send..us[0].unwrap()];
            if let Some(arm) = rfind_sub(between, &cs("else")) {
                if !between[arm..].contains(&'}') {
                    between = match between.iter().position(|&c| c == '{') {
                        Some(i) => &between[..i],
                        None => between,
                    };
                }
            }
            if written.search(between, 0).is_some() {
                continue;
            }
            let mut child: Text = source[..rs].to_vec();
            child.extend_from_slice(local);
            child.extend_from_slice(&source[re_..]);
            out.push((cs("stored_field_local_value"), child));
            if out.len() >= 16 {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_local_value.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
