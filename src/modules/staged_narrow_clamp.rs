//! staged_narrow_clamp.py: a lower clamp of a loaded byte or halfword, staged through the clamped local with 16-bit types.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::cs;

const FAMILY: &str = "staged_narrow_clamp";
const NARROW: &str = r"(?:u8|s8|s16|unsigned\s+char|signed\s+char|char|short|signed\s+short)";

/// `_narrow_load(load, text)`.
fn narrow_load(load: &[char], text: &[char]) -> bool {
    let mut load = strip(load);
    while load.first() == Some(&'(') && load.last() == Some(&')') && load.len() >= 2 {
        load = strip(&load[1..load.len() - 1]);
    }
    if re(&format!(r"\*\s*\(?\s*\(\s*{NARROW}\s*\*\s*\)")).match_at(load, 0).is_some() {
        return true;
    }
    let Some(member) = re(&format!(r"(?:->|\.)\s*({IDENT})$")).search(load, 0) else { return false };
    let m: String = group(load, &member, 1).iter().collect();
    re(&format!(r"(?<![\w]){NARROW}\s+{m}\s*[;\[]")).search(text, 0).is_some()
}

/// `_declaration(clean, part, name)`: the one plain integer declaration `TYPE name;` of a local, as the `(start, end)`
/// of the match inside `clean[part.opening:part.end]`.
fn declaration(clean: &[char], part: &View, name: &[char]) -> Option<(usize, usize)> {
    let n: String = name.iter().collect();
    let region = slice(clean, part.opening, part.end);
    let hits = finditer(&re(&format!(r"(?<![\w.>])(?P<type>{INTEGER})\s+{n}\s*;")), region, 0, region.len());
    if hits.len() == 1 { Some((hits[0][0].unwrap(), hits[0][1].unwrap())) } else { None }
}

fn text_of(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = re(&format!(
        r"(?<![\w.>])(?P<t>{IDENT})\s*=\s*(?P<load>[^;{{}}=]+?)\s*-\s*(?P<step>{NUMBER})\s*;\s*(?:(?P<v>{IDENT})\s*=\s*(?P=t)\s*;\s*)?if\s*\(\s*(?P<tested>{IDENT})\s*(?P<op><=?)\s*(?P<bound>{NUMBER})\s*\)\s*(?:\{{\s*(?P<braced>{IDENT})\s*=\s*(?P<low>{NUMBER})\s*;\s*\}}|(?P<bare>{IDENT})\s*=\s*(?P<low2>{NUMBER})\s*;)"
    ));
    let n = &head.names;
    let mut out = vec![];
    for hit in finditer(&head, clean, part.opening + 1, part.end) {
        let has = |k: &str| hit[2 * n[k]].is_some();
        let g = |k: &str| group(clean, &hit, n[k]).to_vec();
        let temp = g("t");
        let value = if has("v") { g("v") } else { temp.clone() };
        let tail = if has("braced") { Some(g("braced")) } else if has("bare") { Some(g("bare")) } else { None };
        if tail.as_ref() != Some(&value) {
            continue;
        }
        let tested = g("tested");
        if tested != temp && tested != value {
            continue;
        }
        let (ls, le) = span(&hit, n["load"]);
        let load = strip(slice(source, ls, le)).to_vec();
        let mut ctx = clean.clone();
        ctx.push('\n');
        ctx.extend_from_slice(header);
        if !narrow_load(&load, &ctx) {
            continue;
        }
        let low = if has("low") { g("low") } else { g("low2") };
        let Some(kept) = declaration(clean, &part, &value) else { continue };
        let other = if temp != value { declaration(clean, &part, &temp) } else { None };
        if temp != value && other.is_none() {
            continue;
        }
        let mut stage = temp.clone();
        if temp == value {
            stage = text_of("repair_prior");
            if re(r"\brepair_prior\b").search(clean, 0).is_some() {
                continue;
            }
        }
        let s = |v: &[char]| -> String { v.iter().collect() };
        for width in ["u16", "s16"] {
            let body = format!(
                "{v} = {l};\n    {st} = {v} - {step};\n    {v} = {st};\n    if ({v} {op} {bound}) {{ {v} = {low}; }}",
                v = s(&value), l = s(&load), st = s(&stage), step = s(&g("step")), op = s(&g("op")), bound = s(&g("bound")), low = s(&low)
            );
            let mut edits = vec![(hit[0].unwrap(), hit[1].unwrap(), text_of(&body))];
            let start = part.opening;
            let mut declared = format!("s16 {};", s(&value));
            if let Some(o) = other {
                edits.push((start + o.0, start + o.1, text_of(&format!("{width} {};", s(&temp)))));
            } else {
                declared += &format!(" {width} {};", s(&stage));
            }
            edits.push((start + kept.0, start + kept.1, text_of(&declared)));
            edits.sort();
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_narrow_clamp.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
