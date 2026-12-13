//! param_mask_repairs.py: a narrow unsigned parameter written as a full word that is masked at each read
//! (`variants(source, name)`). Complete.
use super::integer_repair_support::{edit, view};
use super::local_inline_repairs;
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::wave21a_util::*;
use super::cs;

const FAMILY: &str = "parameter_mask";

fn mask_of(t: &[char]) -> &'static str {
    let s: String = t.iter().collect();
    match s.as_str() {
        "u16" | "unsigned short" => "0xFFFF",
        _ => "0xFF",
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(header) = re(r"\(([^()]*)\)\s*$").search(&clean[..part.opening], 0) else { return vec![] };
    let mut result: Vec<(&'static str, Text)> = vec![];
    let base = header[2].unwrap();
    let htext = group(&clean[..part.opening], &header, 1);
    let arg_re = re(r"(?<![\w])(u16|u8|unsigned short|unsigned char)\s+([A-Za-z_]\w*)\s*(?=,|$)");
    for arg in finditer(&arg_re, htext, 0, htext.len()) {
        let mask = mask_of(group(htext, &arg, 1));
        let local = esc(group(htext, &arg, 2));
        let body = &clean[part.opening + 1..part.end];
        let uses: Vec<usize> = finditer(&re(&format!(r"(?<![\w.>]){local}\b")), body, 0, body.len())
            .iter().map(|h| part.opening + 1 + h[0].unwrap()).collect();
        let bad = re(&format!(
            r"(?<![*\w]){local}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?&)\s*{local}\b|\+\+\s*{local}|{local}\s*\+\+|--\s*{local}|{local}\s*--"
        ));
        if uses.is_empty() || bad.search(body, 0).is_some() {
            continue;
        }
        let (t0, t1) = span(&arg, 1);
        let mut edits: Vec<Edit> = uses.iter().map(|&u| (u, u + local_len(&arg, htext), cs(&format!("({local} & {mask})")))).collect();
        edits.push((base + t0, base + t1, cs("s32")));
        result.push((FAMILY, edit(source, &edits)));
    }
    let mut extra = vec![];
    for (_, masked) in result.iter().take(2) {
        for (_, text) in local_inline_repairs::variants(masked, name, 4) {
            extra.push((FAMILY, text));
        }
    }
    result.extend(extra);
    result.truncate(6);
    result
}

fn local_len(arg: &[Option<usize>], htext: &[char]) -> usize {
    group(htext, arg, 2).len()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "param_mask_repairs.variants" => Some(encode(&variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
