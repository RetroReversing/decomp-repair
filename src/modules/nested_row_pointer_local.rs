//! nested_row_pointer_local.py: a row pointer read from a table of pointers, held in a local on the line before its row
//! is indexed. `variants(source, name, header='')` is the only public function.
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, slice, slice_from, span};
use super::wave3_m_util::{find_ch, lstrip, rfind_ch};
use super::{cs, escape};

const FAMILY: &str = "nested_row_pointer_local";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

/// `str.replace(old, new)` (old is non-empty here).
pub fn replace_all(t: &[char], old: &[char], new: &[char]) -> Vec<char> {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    let table_rx = re(&format!(
        r"\bextern\s+(?P<type>(?:const\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT})\s*\*\s*(?P<name>{IDENT})\s*\[[^\]\[;]*\]\s*;"
    ));
    let (g_type, g_name) = (table_rx.names["type"], table_rx.names["name"]);
    let ws = re(r"\s+");
    let call = re(&format!(r"\b(?!sizeof\b){IDENT}\s*\("));
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    let control = re(r"\b(?:if|for|while|switch|case|default|do|else|goto|return)\b");
    let mut tables: Vec<(Vec<char>, Vec<char>)> = vec![];
    let hdr = blank(header);
    for text in [&hdr[..], slice(&clean, 0, start)] {
        for hit in table_rx.find_all(text) {
            let ty = group(text, &hit, g_type);
            let mut norm = vec![];
            let mut last = 0;
            for m in ws.find_all(ty) {
                let (a, b) = span(&m, 0);
                norm.extend_from_slice(&ty[last..a]);
                norm.push(' ');
                last = b;
            }
            norm.extend_from_slice(&ty[last..]);
            let n = group(text, &hit, g_name).to_vec();
            match tables.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = norm,
                None => tables.push((n, norm)),
            }
        }
    }
    let mut result: Vec<Vec<char>> = vec![];
    for (table, element) in &tables {
        let tname: String = escape(table).iter().collect();
        let use_rx = re(&format!(r"(?<![\w.>&]){tname}\s*\["));
        let region = slice(&clean, opening, end);
        for hit in use_rx.find_all(region) {
            let at = opening + hit[0].unwrap();
            let bracket = opening + hit[1].unwrap() - 1;
            let Some(past) = close(&clean, bracket, '[', ']') else { continue };
            if !lstrip(slice(&clean, past, end)).starts_with(&['[']) {
                continue;
            }
            let stop = past - 1;
            let index = slice(&clean, bracket + 1, stop);
            if call.search(index, 0).is_some() || effect.search(index, 0).is_some() {
                continue;
            }
            let mut first = 0;
            for mark in [';', '{', '}'] {
                first = first.max(rfind_ch(&clean, mark, opening, at).map_or(0, |p| p + 1));
            }
            let Some(last) = find_ch(&clean, ';', stop, end) else { continue };
            let statement = slice(&clean, first, last);
            if control.search(statement, 0).is_some() || call.search(statement, 0).is_some() || statement.contains(&'{') || statement.contains(&':') {
                continue;
            }
            let mut local = table.clone();
            local.extend(cs("_row"));
            let lname: String = escape(&local).iter().collect();
            if re(&format!(r"\b{lname}\b")).search(&clean, 0).is_some() {
                continue;
            }
            first += slice_from(&clean, first).len() - lstrip(slice_from(&clean, first)).len();
            let read = slice(source, at, stop + 1);
            let line = replace_all(slice(source, first, last), read, &local);
            let mut body = slice(source, opening + 1, first).to_vec();
            body.extend_from_slice(&local);
            body.extend(cs(" = "));
            body.extend_from_slice(read);
            body.extend(cs("; "));
            body.extend_from_slice(&line);
            body.extend_from_slice(slice_from(source, last));
            let mut text = slice(source, 0, opening + 1).to_vec();
            text.push(' ');
            text.extend_from_slice(element);
            text.extend(cs(" *"));
            text.extend_from_slice(&local);
            text.push(';');
            text.extend_from_slice(&body);
            if !result.contains(&text) {
                result.push(text);
            }
        }
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_row_pointer_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
