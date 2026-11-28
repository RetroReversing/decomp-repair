//! field_array_base_local.py: a field array's address held in a pointer local on the line before, and indexed.
//! Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from, splice, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "field_array_base_local";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const SIZES: [(&str, usize); 7] = [("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("f32", 4), ("int", 4)];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn member() -> String {
    format!(r"{IDENT}(?:\s*\.\s*{IDENT})*")
}

/// `_statement_start(clean, at, opening)`.
fn statement_start(clean: &[char], at: usize, opening: usize) -> usize {
    let (mut depth, mut start) = (0i64, opening + 1);
    for i in opening + 1..at {
        let ch = clean[i];
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        if depth == 0 && ";{}".contains(ch) {
            start = i + 1;
        }
    }
    start
}

/// `_parts(inner, size)`: `(base, index, offset)` of `(char *)BASE + IDX * size + K` in any order of its terms.
fn parts(inner: &[char], size: usize) -> Option<(Text, Text, Text)> {
    // re.split(r'\+(?![^()]*\))', inner), each piece stripped
    let sep = re(r"\+(?![^()]*\))");
    let (mut terms, mut last): (Vec<Text>, usize) = (vec![], 0);
    for m in sep.find_all(inner) {
        terms.push(super::wave3_m_util::strip(&inner[last..m[0].unwrap()]).to_vec());
        last = m[1].unwrap();
    }
    terms.push(super::wave3_m_util::strip(&inner[last..]).to_vec());
    if terms.len() != 3 {
        return None;
    }
    let base_p = cs(&format!(r"\(\s*char\s*\*\s*\)\s*(?P<b>{})", member()));
    let num_p = cs(NUM);
    let idx_p = cs(&format!(r"\(?\s*(?P<i>[\w.]+)\s*\*\s*{size}\s*\)?|\(?\s*{size}\s*\*\s*(?P<j>[\w.]+)\s*\)?"));
    let (mut base, mut offset, mut index): (Option<Text>, Option<Text>, Option<Text>) = (None, None, None);
    for term in &terms {
        if let Some(h) = fullmatch(&[&base_p], 0, term) {
            if base.is_none() {
                base = Some(grp(term, &h, 1).unwrap().to_vec());
                continue;
            }
        }
        if fullmatch(&[&num_p], 0, term).is_some() && offset.is_none() {
            offset = Some(term.clone());
            continue;
        }
        if let Some(h) = fullmatch(&[&idx_p], 0, term) {
            if index.is_none() {
                index = Some(grp(term, &h, 1).or_else(|| grp(term, &h, 2)).unwrap().to_vec());
                continue;
            }
        }
        return None;
    }
    let (base, index, offset) = (base?, index?, offset?);
    Some((base.into_iter().filter(|&c| !py_isspace(c)).collect(), index, offset))
}

type Site = (usize, usize, Text, (Text, Text, Text), usize);

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let region = slice(&clean, opening, end);
    if region.contains(&'#') || re(r"\b(?:volatile|asm)\b").search(region, 0).is_some() {
        return vec![];
    }
    let types: Vec<&str> = SIZES.iter().map(|(k, _)| *k).collect();
    let head = re(&format!(r"\*\s*\(\s*(?P<type>{})\s*\*\s*\)\s*\(", types.join("|")));
    let kw = re(r"\b(?:for|while|do|return|goto|else|switch|case)\b");
    let mut sites: Vec<Site> = vec![];
    for hit in finditer(&head, &clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(stop) = close_paren(&clean, he - 1) else { continue };
        let ty = grp(&clean, &hit, 1).unwrap().to_vec();
        let size = SIZES.iter().find(|(k, _)| cs(k) == ty).unwrap().1;
        let Some(p) = parts(slice(&clean, he, stop - 1), size) else { continue };
        if re(&format!(r"{}\s*(?:=(?!=)|\+\+|--)", e(&p.0))).search(slice(&clean, hs, stop), 0).is_some() {
            continue;
        }
        let at = statement_start(&clean, hs, opening);
        if kw.search(slice(&clean, at, hs), 0).is_some() {
            continue;
        }
        sites.push((hs, stop, ty, p, at));
    }
    if sites.is_empty() {
        return vec![];
    }
    let made = |chosen: &[Site]| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let mut declarations = String::new();
        for (number, (start, stop, ty, (base, index, offset), at)) in chosen.iter().enumerate() {
            let pointer = format!("field{}", number + 1);
            if re(&format!(r"\b{pointer}\b")).search(&clean, 0).is_some() {
                return None;
            }
            let ty_s: String = ty.iter().collect();
            declarations.push_str(&format!("    {ty_s} *{pointer};\n"));
            let tail = slice_from(source, *at);
            let ws = re(r"\s*").match_at(tail, 0).unwrap()[1].unwrap();
            let lead = &tail[..ws];
            let indent: Text = match lead.iter().rposition(|&c| c == '\n') {
                Some(p) => lead[p + 1..].to_vec(),
                None => lead.to_vec(),
            };
            let (b, i, o): (String, String, String) = (base.iter().collect(), index.iter().collect(), offset.iter().collect());
            edits.push((*start, *stop, cs(&format!("{pointer}[{i}]"))));
            let mut ins = cs(&format!("{pointer} = ({ty_s} *)((char *){b} + {o});\n"));
            ins.extend(indent);
            edits.push((at + ws, at + ws, ins));
        }
        edits.sort();
        edits.reverse();
        let text = splice(source.to_vec(), &edits);
        let head = (sp.0..text.len()).find(|&i| text[i] == '{')? + 1;
        let mut out = slice(&text, 0, head).to_vec();
        out.push('\n');
        out.extend(cs(declarations.trim_end_matches('\n')));
        out.extend_from_slice(slice_from(&text, head));
        Some(out)
    };
    let mut result: Vec<Option<Text>> = vec![];
    if sites.len() > 1 {
        result.push(made(&sites));
    }
    let take = LIMIT.saturating_sub(result.len());
    for site in sites.iter().take(take) {
        result.push(made(std::slice::from_ref(site)));
    }
    result
        .into_iter()
        .flatten()
        .filter(|t| !t.is_empty() && t != source)
        .map(|t| (FAMILY.to_string(), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_array_base_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
