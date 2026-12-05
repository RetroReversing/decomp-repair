//! masked_copy_inline.py: word locals that only hold a narrow variable masked to its own width, written as the variable.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::wave3_m_util::strip;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "masked_copy_inline";
const MASKS: [(&str, &str); 2] = [("u8", r"(?:0[xX][fF]{2}|255)[uU]?"), ("u16", r"(?:0[xX][fF]{4}|65535)[uU]?")];
const WORD: &str = r"(?:s32|u32|int|unsigned int|unsigned long|long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn mask_of(kind: &str) -> &'static str {
    MASKS.iter().find(|m| m.0 == kind).unwrap().1
}

fn whole_lines(clean: &[char], start: usize, end: usize) -> (usize, usize) {
    let a = (super::csource::rfind_char(clean, '\n', start) + 1) as usize;
    let b = match clean[end.min(clean.len())..].iter().position(|&c| c == '\n') {
        Some(p) => end + p + 1,
        None => clean.len(),
    };
    let mut both = clean[a..start].to_vec();
    both.extend_from_slice(&clean[end..b]);
    if strip(&both).is_empty() { (a, b) } else { (start, end) }
}

fn write_pat(v: &str) -> String {
    format!(r"(?<![\w.>]){v}\s*(?:=(?!=)|[-+*/%&|^]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{v}\b")
}

fn copy(part: &View, variable: &str, kind: &str, local: &str, written: Option<&str>) -> Option<Vec<Edit>> {
    let body = &part.clean[part.opening..part.end];
    let base = part.opening;
    let declared = re_m(&format!(r"^[ \t]*{WORD}[ \t]+{local}[ \t]*;")).search(body, 0);
    let unary = re(&format!(r"(?:[(,=!{{}};?:<>|^~+\-*/]|&&|\breturn)\s*&\s*(?:{local}|{variable})\b"));
    let Some(declared) = declared else { return None };
    if unary.search(body, 0).is_some() {
        return None;
    }
    let mask = mask_of(kind);
    let assigned = finditer(&re(&format!(r"(?<![\w.>]){local}\s*=\s*{variable}\s*&\s*{mask}\s*;")), body, 0, body.len());
    let writes = re(&write_pat(local)).find_all(body).len();
    if assigned.is_empty() || writes != assigned.len() {
        return None;
    }
    let mut events: Vec<(usize, usize, &str)> = assigned.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), "copy")).collect();
    for m in re(&write_pat(variable)).find_all(body) {
        events.push((m[0].unwrap(), m[1].unwrap(), "changed"));
    }
    let mut inside: Vec<(usize, usize)> = assigned.iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    inside.push((declared[0].unwrap(), declared[1].unwrap()));
    let reads: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){local}\b"))
        .find_all(body)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| !inside.iter().any(|&(a, b)| a <= s && s < b))
        .collect();
    if reads.is_empty() {
        return None;
    }
    for &(rs, _) in &reads {
        let last = events.iter().filter(|e| e.0 < rs).max()?;
        if last.2 == "changed" && body[last.1..rs].contains(&';') {
            return None;
        }
    }
    let mut edits: Vec<Edit> = inside
        .iter()
        .map(|&(a, b)| {
            let (x, y) = whole_lines(body, a, b);
            (base + x, base + y, vec![])
        })
        .collect();
    let w = cs(written.unwrap_or(variable));
    for &(a, b) in &reads {
        edits.push((base + a, base + b, w.clone()));
    }
    Some(edits)
}

/// `_word_parameters`: `(parameter, kind, "(parameter & mask)", locals)`.
fn word_parameters(part: &View, signature: &[char]) -> Vec<(String, &'static str, String, Vec<String>)> {
    let body = &part.clean[part.opening..part.end];
    let mut found = vec![];
    let sig = re(&format!(r"(?<![\w.>]){WORD}[ \t]+({IDENT})(?=\s*[,)])"));
    for m in sig.find_all(signature) {
        let variable = st(group(signature, &m, 1));
        if re(&write_pat(&variable)).search(body, 0).is_some() {
            continue;
        }
        for (kind, mask) in MASKS {
            let hits = finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{variable}\s*&\s*({mask})\s*;")), body, 0, body.len());
            if !hits.is_empty() {
                let mut locals: Vec<String> = vec![];
                for h in &hits {
                    let l = st(group(body, h, 1));
                    if !locals.contains(&l) {
                        locals.push(l);
                    }
                }
                found.push((variable.clone(), kind, format!("({variable} & {})", st(group(body, &hits[0], 2))), locals));
            }
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let start = (super::csource::rfind_str(&clean[..part.opening.min(clean.len())], &cs("\n}"), part.opening) + 1) as usize;
    let scope = &clean[start..part.end];
    let mut narrow: Vec<(String, String)> = vec![];
    let nre = re(&format!(r"(?<![\w.>])(u8|u16)[ \t]+({IDENT})[ \t]*(?=[;,)=])"));
    for m in nre.find_all(scope) {
        let (v, k) = (st(group(scope, &m, 2)), st(group(scope, &m, 1)));
        match narrow.iter().position(|n| n.0 == v) {
            Some(i) => narrow[i].1 = k,
            None => narrow.push((v, k)),
        }
    }
    let (mut out, mut every): (Vec<(String, Text)>, Vec<Edit>) = (vec![], vec![]);
    let body = &clean[part.opening..part.end];
    for (variable, kind) in &narrow {
        let mask = mask_of(kind);
        let hits = finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{variable}\s*&\s*{mask}\s*;")), body, 0, body.len());
        let mut locals: Vec<String> = vec![];
        for h in &hits {
            let l = st(group(body, h, 1));
            if !locals.contains(&l) {
                locals.push(l);
            }
        }
        let mut edits = vec![];
        for local in &locals {
            if local != variable {
                edits.extend(copy(&part, variable, kind, local, None).unwrap_or_default());
            }
        }
        if !edits.is_empty() {
            out.push((FAMILY.to_string(), edit(source, &edits)));
            every.extend(edits);
        }
    }
    for (variable, kind, written, copies) in word_parameters(&part, &scope[..part.opening - start]) {
        let mut edits = vec![];
        for local in &copies {
            edits.extend(copy(&part, &variable, kind, local, Some(&written)).unwrap_or_default());
        }
        if !edits.is_empty() {
            out.push((FAMILY.to_string(), edit(source, &edits)));
            every.extend(edits);
        }
    }
    if out.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &every)));
    }
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_copy_inline.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
