//! counter_append_scope_repairs.py: an append to two parallel tables through a global counter, one scaled index and the counter read once.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::wave3_m_util::strip;
use super::wave5_l_util::{esc, Text};
use super::cs;

const LIMIT: usize = 4;
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const NAME: &str = "__repair_append_count";
const OFFSET: &str = "__repair_append_offset";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_first_member(clean, arr, field)`: the scalar type of `field` when it is the first member of the struct `arr` is an array of.
fn first_member(clean: &[char], arr: &[char], field: &[char]) -> Option<Text> {
    let decl = re(&format!(r"extern\s+(?P<t>{IDENT})\s+{}\s*\[\s*\]\s*;", esc(arr))).search(clean, 0)?;
    let t = group(clean, &decl, 1);
    let st = re(&format!(
        r"typedef\s+struct\s*(?:{IDENT})?\s*\{{\s*(?P<type>[A-Za-z_][\w ]*?)\s+{}\s*;[^}}]*\}}\s*{}\s*;",
        esc(field),
        esc(t)
    ))
    .search(clean, 0)?;
    let ty = group(clean, &st, 1);
    if ty.contains(&'*') {
        return None;
    }
    Some(ty.to_vec())
}

/// `variants(source, name, header='')`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let has = |t: &str| re(&esc(&cs(t))).search(clean, 0).is_some();
    if has(NAME) || has(OFFSET) {
        return vec![];
    }
    let shape = re(&format!(
        r"(?P<s1>(?P<arr1>{IDENT})\s*\[\s*(?P<g>{IDENT})\s*\]\s*\.\s*(?P<f>{IDENT})\s*=\s*(?P<v1>[^;]+);)(?P<gap1>\s*)(?P<s2>(?P<off>{IDENT})\s*=\s*(?P=g)\s*\*\s*(?P<n>{NUM})\s*;)(?P<gap2>\s*)(?P<s3>\*\s*\(\(\s*(?P<t2>[^()]+?)\s*\)\s*\(\s*(?P<arr2>{IDENT})\s*\+\s*(?P=off)\s*\)\s*\)\s*=\s*(?P<v2>[^;]+);)(?P<close>(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?)(?P<gap3>\s*)(?P<s4>(?P=g)\s*(?:\+=\s*1|\+\+)\s*;)"
    ));
    let mut out: Vec<Text> = vec![];
    for m in finditer(&shape, clean, part.opening, part.end) {
        let (arr1, g, f, v1) = (group(clean, &m, 2), group(clean, &m, 3), group(clean, &m, 4), group(clean, &m, 5));
        let (off, n, s3, v2, close) = (group(clean, &m, 8), group(clean, &m, 9), group(clean, &m, 11), group(clean, &m, 14), group(clean, &m, 15));
        let Some(scalar) = first_member(clean, arr1, f) else { continue };
        let mention = re(&format!(r"\b{}\b", esc(g)));
        if off == g || mention.search(&cat(&[v1, &cs(" "), v2]), 0).is_some() {
            continue;
        }
        let (ms, me) = span(&m, 0);
        if re(&format!(r"\b{}\b", esc(off))).search(&clean[me..part.end.min(clean.len())], 0).is_some() {
            continue;
        }
        let s1 = span(&m, 1).0;
        let line = clean[..s1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = clean[line..s1].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let first = cat(&[
            &cs(OFFSET), &cs(" = "), g, &cs(" * "), n, &cs("; *(("), &scalar, &cs(" *) ((char *) "), arr1, &cs(" + "), &cs(OFFSET),
            &cs(")) = "), strip(v1), &cs(";"),
        ]);
        let third = {
            let r = re(&format!(r"\+\s*{}\b", esc(off)));
            match r.search(s3, 0) {
                Some(h) => cat(&[&s3[..h[0].unwrap()], &cs("+ "), &cs(OFFSET), &s3[h[1].unwrap()..]]),
                None => s3.to_vec(),
            }
        };
        let second = cat(&[
            &cs("\n"), &indent, &cs(NAME), &cs(" = "), g, &cs(";\n"), &indent, &third, &cs("\n"), &indent, g, &cs(" = "), &cs(NAME), &cs(" + 1;"),
        ]);
        let body = cat(&[&first, &second, close]);
        out.push(edit(source, &[(part.opening + 1, part.opening + 1, cs(&format!("\n  s32 {NAME};\n  s32 {OFFSET};"))), (s1, me, body)]));
        let _ = ms;
    }
    out.into_iter().take(LIMIT).filter(|c| c.as_slice() != source).map(|c| (cs("counter_append_scope"), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_append_scope_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
