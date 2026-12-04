//! parameter_shape_repairs.py: parameters as the target uses them, masked once at entry, or floats in integer registers.
//! Complete for every argument (`asm` accepts `None`, read as empty).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, rfind_ch};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const MASK_HOIST: &str = "parameter_mask_hoist";
const FLOAT_PARAM: &str = "float_register_parameter";
const IDENT: &str = r"[A-Za-z_]\w*";

pub struct Signature {
    pub clean: Text,
    pub opening: usize,
    pub end: usize,
    pub start: usize,
    pub paren: usize,
}

pub fn signature(source: &[char], name: &[char]) -> Option<Signature> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0)?;
    let end = close(&clean, opening, '{', '}')?;
    if end == 0 {
        return None;
    }
    let paren = rfind_ch(&clean, ')', span.0, opening)?;
    let mut depth: i64 = 0;
    let mut start = None;
    let mut i = paren as isize;
    while i >= span.0 as isize {
        let c = clean[i as usize];
        depth += (c == ')') as i64 - (c == '(') as i64;
        if depth == 0 {
            start = Some(i as usize);
            break;
        }
        i -= 1;
    }
    Some(Signature { start: start?, clean, opening, end, paren })
}

/// `(begin, end, type text, name)` of each parameter.
pub fn params(clean: &[char], start: usize, paren: usize) -> Vec<(usize, usize, Text, Text)> {
    let pr = re(&format!(r"\s*(.*?[\s*])({IDENT})\s*"));
    let mut out = vec![];
    let mut at = start + 1;
    for part in slice(clean, start + 1, paren).split(|&c| c == ',') {
        if let Some(m) = fullmatch(&[&cs(&format!(r"\s*(.*?[\s*])({IDENT})\s*"))], 0, part) {
            out.push((at + m[2].unwrap(), at + m[3].unwrap(), grp(part, &m, 1).unwrap().to_vec(), grp(part, &m, 2).unwrap().to_vec()));
        }
        at += part.len() + 1;
    }
    let _ = pr;
    out
}

fn contains(t: &[char], sub: &str) -> bool {
    let s = cs(sub);
    t.windows(s.len()).any(|w| w == &s[..])
}

/// `mask_hoist(source, name)`.
pub fn mask_hoist(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sig) = signature(source, name) else { return vec![] };
    let (clean, opening, end) = (&sig.clean, sig.opening, sig.end);
    let body = slice(clean, opening, end);
    let mut result = vec![];
    for (_, _, kind, param) in params(clean, sig.start, sig.paren) {
        if kind.contains(&'*') || ["f32", "f64", "float", "double"].iter().any(|k| contains(&kind, k)) {
            continue;
        }
        let p: String = param.iter().collect();
        let uses = finditer(&re(&format!(r"(?<![\w.>]){p}\b")), body, 0, body.len());
        let masked = finditer(&re(&format!(r"\(\s*{p}\s*&\s*(0[xX][0-9a-fA-F]+|\d+)[uU]?\s*\)")), body, 0, body.len());
        let distinct: BTreeSet<String> = masked.iter().map(|m| grp(body, m, 1).unwrap().iter().collect::<String>().to_lowercase()).collect();
        if masked.is_empty() || uses.len() != masked.len() || distinct.len() != 1 {
            continue;
        }
        let decls = re(&format!(
            r"\{{\s*(?:(?:[\w ]+?[\s*]+{IDENT}(?:\[[^]]*\])?\s*(?:,\s*\**\s*{IDENT})*\s*;\s*)*)"
        ))
        .match_at(body, 0);
        let at = opening + decls.map_or(1, |d| d[1].unwrap());
        let indent = match re(r"\n([ \t]*)\S").search(body, 0) {
            Some(m) => grp(body, &m, 1).unwrap().to_vec(),
            None => cs("    "),
        };
        let mut text = source.to_vec();
        for m in masked.iter().rev() {
            let mut t = text[..opening + m[0].unwrap()].to_vec();
            t.extend_from_slice(&param);
            t.extend_from_slice(&text[opening + m[1].unwrap()..]);
            text = t;
        }
        let line_start = rfind_ch(&text, '\n', 0, at).map_or(0, |p| p + 1);
        let mut t = text[..line_start].to_vec();
        t.extend_from_slice(&indent);
        t.extend_from_slice(&param);
        t.extend(cs(" &= "));
        t.extend_from_slice(grp(body, &masked[0], 1).unwrap());
        t.extend(cs(";\n"));
        t.extend_from_slice(&text[line_start..]);
        result.push((MASK_HOIST.to_string(), t));
    }
    result
}

/// `float_parameters(source, name, asm)`.
pub fn float_parameters(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(sig) = signature(source, name) else { return vec![] };
    let split = re(r"\b(?:jal|jalr|b\w*|j)\s");
    let entry = match split.search(asm, 0) {
        Some(m) => &asm[..m[0].unwrap()],
        None => asm,
    };
    let moved: BTreeSet<String> = finditer(&re(r"\bmtc1\s+\$(a[0-3])\s*,"), entry, 0, entry.len())
        .iter()
        .map(|m| grp(entry, m, 1).unwrap().iter().collect())
        .collect();
    if moved.is_empty() {
        return vec![];
    }
    let ps = params(&sig.clean, sig.start, sig.paren);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (index, (begin, stop, kind, _)) in ps.iter().take(4).enumerate() {
        if moved.contains(&format!("a{index}")) && fullmatch(&[&cs(r"\s*(?:M2C_UNK|s32|u32|int|M2C_UNK32)\s*")], 0, kind).is_some() {
            edits.push((*begin, *stop, cs("f32 ")));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort();
    let mut text = source.to_vec();
    for (begin, stop, insert) in edits.iter().rev() {
        let mut t = text[..*begin].to_vec();
        t.extend_from_slice(insert);
        t.extend_from_slice(&text[*stop..]);
        text = t;
    }
    vec![(FLOAT_PARAM.to_string(), text)]
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let mut all = mask_hoist(source, name);
    all.extend(float_parameters(source, name, asm));
    all.truncate(4);
    let _ = re_m;
    all
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    let out = |v: Vec<(String, Text)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "parameter_shape_repairs.mask_hoist" => Some(out(mask_hoist(&text(a[0]), &text(a[1])))),
        "parameter_shape_repairs.float_parameters" => Some(out(float_parameters(&text(a[0]), &text(a[1]), &opt_text(a[2])))),
        "parameter_shape_repairs.variants" => {
            let asm = a.get(2).map_or(vec![], |x| opt_text(x));
            Some(out(variants(&text(a[0]), &text(a[1]), &asm)))
        }
        _ => None,
    }
}
