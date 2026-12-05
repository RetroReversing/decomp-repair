//! returned_flag_repairs.py: a result flag m2c carries to one `return v;`, returned where it is decided instead.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};

const FAMILY: &str = "returned_flag";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = sp.1.min(clean.len());
    let opening = clean[sp.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let region = slice(&clean, opening, end);
    let Some(final_m) = re(&format!(r"\n([ \t]*)return\s+({IDENT})\s*;\s*\}}\s*$")).search(region, 0) else { return vec![] };
    let var: String = group(region, &final_m, 2).iter().collect();
    let final_at = opening + final_m[0].unwrap() + 1;
    let body = region;
    let mentions = finditer(&re(&format!(r"(?<![\w.>]){var}\b")), body, 0, body.len());
    let stores = finditer(&re_m(&format!(r"^[ \t]*{var}\s*=\s*({NUMBER})\s*;[ \t]*\n")), body, 0, body.len());
    let declared = re_m(&format!(r"^[ \t]*[\w ]+?\s+{var}\s*;[ \t]*\n")).search(body, 0);
    let Some(declared) = declared else { return vec![] };
    if stores.is_empty() || mentions.len() != stores.len() + 2 {
        return vec![];
    }
    let var_word = re(&format!(r"\b{var}\b"));
    let mut edits: Vec<(usize, usize, S)> = vec![];
    let mut kept: Vec<&Vec<Option<usize>>> = vec![];
    for store in &stores {
        let at = opening + store[0].unwrap();
        let mut depth = 0;
        let mut scan = at;
        while scan > opening {
            scan -= 1;
            if clean[scan] == '}' {
                depth += 1;
            } else if clean[scan] == '{' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        let block = scan;
        let block_end = close(&clean, block, '{', '}');
        let block_end = match block_end {
            Some(b) if block != opening => b,
            _ => {
                kept.push(store);
                continue;
            }
        };
        let store_end = opening + store[1].unwrap();
        let rest = slice(&clean, store_end, block_end - 1);
        let tail = slice(&clean, block_end, final_at);
        let tail_has = tail.iter().any(|c| !matches!(c, '}' | ' ' | '\t' | '\n'));
        if var_word.search(rest, 0).is_some() || tail_has || re(r"\belse\b").search(tail, 0).is_some() {
            kept.push(store);
            continue;
        }
        let text0 = &body[store[0].unwrap()..store[1].unwrap()];
        let indent: S = text0.iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        edits.push((at, store_end, vec![]));
        let nl = rfind_char(&clean, '\n', block_end - 1);
        let brace_line = (nl + 1) as usize;
        let mut ins = indent;
        ins.extend(chars("return "));
        ins.extend_from_slice(group(body, store, 1));
        ins.extend(chars(";\n"));
        edits.push((brace_line, brace_line, ins));
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut values: Vec<&[char]> = vec![];
    for s in &kept {
        let v = group(body, s, 1);
        if !values.contains(&v) {
            values.push(v);
        }
    }
    if values.len() != 1 {
        return vec![];
    }
    let value = values[0].to_vec();
    for s in &kept {
        edits.push((opening + s[0].unwrap(), opening + s[1].unwrap(), vec![]));
    }
    let d = span(&declared, 0);
    edits.push((opening + d.0, opening + d.1, vec![]));
    let Some(ret) = re(&format!(r"return\s+{var}\s*;")).search(&clean, final_at) else { return vec![] };
    let mut rep = chars("return ");
    rep.extend(value);
    rep.push(';');
    edits.push((ret[0].unwrap(), ret[1].unwrap(), rep));
    edits.sort();
    edits.reverse();
    let mut text = source.to_vec();
    for (a, b, insert) in &edits {
        let mut out = text[..(*a).min(text.len())].to_vec();
        out.extend_from_slice(insert);
        out.extend_from_slice(slice_from(&text, *b));
        text = out;
    }
    if text != source { vec![(chars(FAMILY), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_flag_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
