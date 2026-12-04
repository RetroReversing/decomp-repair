//! call_store_swap.py: a store written after a call that the target does before it. Complete.
use super::integer_repair_support::view;
use super::line_scan::{apply, lines};
use super::pattern_repairs::re;
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "call_store_swap";
const LIMIT: usize = 8;
const TYPES: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "void", "char", "short", "int", "long",
    "unsigned", "signed", "float", "double", "volatile", "const", "struct", "union", "M2C_FIELD"];

fn is_type(t: &[char]) -> bool {
    TYPES.iter().any(|k| t == &cs(k)[..])
}

fn calls(text: &[char]) -> Vec<Text> {
    re(r"([A-Za-z_]\w*)\s*\(").find_all(text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).filter(|n| !is_type(n)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let call = re(r"(?:([A-Za-z_]\w*)\s*\(.*\)\s*;)\Z");
    let store = re(r"(?:(?:\*\s*\(.*\)|[A-Za-z_]\w*(?:\s*\[[^\]]*\]|\s*->\s*\w+|\s*\.\s*\w+)+)\s*=(?!=)[^;]*;)\Z");
    let mut callee: Vec<(Text, Vec<usize>)> = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(m) = call.match_at(line.stripped(), 0) else { continue };
        let c = grp(line.stripped(), &m, 1).unwrap().to_vec();
        let skip = ["if", "while", "for", "switch", "return"].iter().any(|k| c == cs(k));
        if !is_type(&c) && !skip {
            match callee.iter_mut().find(|(k, _)| *k == c) {
                Some(e) => e.1.push(index),
                None => callee.push((c, vec![index])),
            }
        }
    }
    let mut found = vec![];
    for (_, sites) in &callee {
        if sites.len() < 2 {
            continue;
        }
        for &index in sites {
            if index + 1 >= body.len() {
                continue;
            }
            let (first, second) = (&body[index], &body[index + 1]);
            if first.indent() != second.indent() || store.match_at(second.stripped(), 0).is_none() || !calls(second.stripped()).is_empty() {
                continue;
            }
            found.push((index, first, second));
        }
    }
    found.sort_by_key(|f| f.0);
    let mut out: Vec<Text> = vec![];
    for (_, first, second) in found {
        let mut rep = second.source.clone();
        rep.push('\n');
        rep.extend_from_slice(&first.source);
        rep.push('\n');
        let child = apply(source, &[(first.start, second.end, rep)]);
        if child != source && !out.contains(&child) {
            out.push(child);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_store_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
