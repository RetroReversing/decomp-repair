//! scaled_offset_local.py: a record's byte offset (index times a stride) computed into a local on the line before.
//! Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, slice, slice_from, splice, Edit};
use super::wave3_m_util::{grp, rstrip as _rs};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "scaled_offset_local";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn member() -> String {
    format!(r"{IDENT}(?:\s*\.\s*{IDENT})*")
}
fn expr_p() -> String {
    format!(r"(?:{IDENT}\s*\([^()]*\)|[\w.]+(?:->\w+)*)")
}

/// `_python_statement_start(clean, at, opening)`.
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

type Site = (usize, usize, Text, Text, Text, Text, Text);

fn sites_in(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let (m, x, n) = (member(), expr_p(), NUM);
    let mut found: Vec<Site> = vec![];
    let get = |c: &[char], h: &Vec<Option<usize>>, off: usize| -> Site {
        (h[0].unwrap() + off, h[1].unwrap() + off, grp(c, h, 1).unwrap().to_vec(), grp(c, h, 2).unwrap().to_vec(),
         grp(c, h, 3).unwrap().to_vec(), grp(c, h, 4).unwrap().to_vec(), grp(c, h, 5).unwrap().to_vec())
    };
    let sum = re(&format!(r"\*\s*\(\s*(?P<type>[su](?:8|16|32)|f32)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<base>{m})\s*\+\s*\(?\s*(?P<expr>{x})\s*\*\s*(?P<scale>{n})\s*\)?\s*\+\s*(?P<offset>{n})\s*\)"));
    for h in finditer(&sum, clean, opening, end) {
        found.push(get(clean, &h, 0));
    }
    let region = slice(clean, opening, end);
    let p2 = re(&format!(r"\(\s*\(\s*(?P<type>s8|u8|char)\s*\*\s*\)\s*(?P<base>{m})\s*\)\s*\[\s*(?P<expr>{x})\s*\*\s*(?P<scale>{n})\s*\+\s*(?P<offset>{n})\s*\]"));
    for h in p2.find_all(region) {
        found.push(get(region, &h, opening));
    }
    let p3 = re(&format!(r"\(\s*(?P<type>s8|u8|char)\s*\*\s*\)\s*(?P<base>{m})\s*\[\s*(?P<expr>{x})\s*\*\s*(?P<scale>{n})\s*\+\s*(?P<offset>{n})\s*\]"));
    for h in p3.find_all(region) {
        found.push(get(region, &h, opening));
    }
    found.sort();
    found.dedup();
    found
}

/// `_above_base_locals(source, at)`.
fn above_base_locals(source: &[char], at: usize) -> usize {
    let mut head = &source[..at.min(source.len())];
    while let Some(&c) = head.last() {
        if c == ' ' || c == '\t' { head = &head[..head.len() - 1]; } else { break; }
    }
    let p = format!(r"(?:^[ \t]*{IDENT}\s*=\s*\(\s*[\w ]+\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)[^;\n]*;[ \t]*\n)+\Z");
    match super::pattern_repairs::re_m(&p).search(head, 0) {
        Some(h) => h[0].unwrap(),
        None => at,
    }
}

fn strip_ws(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let _ = _rs;
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let region = slice(&clean, opening, end);
    if region.contains(&'#') || re(r"\b(?:volatile|asm)\b").search(region, 0).is_some() {
        return vec![];
    }
    let kw = re(r"\b(?:for|while|do|return|goto|else|switch|case)\b");
    let call = re(&format!(r"\b(?!(?:if|while|for|switch|sizeof|return)\b)({IDENT})\s*\("));
    let mut sites: Vec<(usize, usize, Text, Text, Text, Text, Text, usize)> = vec![];
    for (start, stop, ty, base, expr, scale, offset) in sites_in(&clean, opening, end) {
        let at = statement_start(&clean, start, opening);
        if kw.search(slice(&clean, at, start), 0).is_some() {
            continue;
        }
        let esc: String = escape(&base).iter().collect();
        if re(&format!(r"{esc}\s*(?:=(?!=)|\+\+|--)")).search(slice(&clean, start, stop), 0).is_some() {
            continue;
        }
        let calls = call.find_all(slice(&clean, at, start)).len();
        if expr.contains(&'(') && calls > 1 {
            continue;
        }
        sites.push((start, stop, ty, strip_ws(&base), super::wave3_m_util::strip(&expr).to_vec(), scale, offset, at));
    }
    if sites.is_empty() {
        return vec![];
    }
    let made = |chosen: &[&(usize, usize, Text, Text, Text, Text, Text, usize)], above: bool| -> Option<Text> {
        let mut edits: Vec<Edit> = vec![];
        let mut declarations = String::new();
        for (number, (start, stop, ty, base, expr, scale, offset, at)) in chosen.iter().map(|x| &**x).enumerate() {
            let local = format!("off{}", number + 1);
            if re(&format!(r"\b{local}\b")).search(&clean, 0).is_some() {
                return None;
            }
            declarations.push_str(&format!("    s32 {local};\n"));
            let tail = slice_from(source, *at);
            let ws = re(r"\s*").match_at(tail, 0).unwrap()[1].unwrap();
            let lead = &tail[..ws];
            let indent: Text = match lead.iter().rposition(|&c| c == '\n') {
                Some(p) => lead[p + 1..].to_vec(),
                None => lead.to_vec(),
            };
            let (t, b, o): (String, String, String) = (ty.iter().collect(), base.iter().collect(), offset.iter().collect());
            edits.push((*start, *stop, cs(&format!("*({t} *)((char *){b} + {local} + {o})"))));
            let place = if above { above_base_locals(source, at + ws) } else { at + ws };
            let (e, sc): (String, String) = (expr.iter().collect(), scale.iter().collect());
            let line = cs(&format!("{local} = {e} * {sc};\n"));
            let ins: Text = if above && place < at + ws {
                let mut v = indent.clone();
                v.extend(line);
                v
            } else {
                let mut v = line;
                v.extend(indent.clone());
                v
            };
            edits.push((place, place, ins));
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
    let all: Vec<&_> = sites.iter().collect();
    let mut result: Vec<Option<Text>> = vec![];
    if sites.len() > 1 {
        result.push(made(&all, false));
    }
    let take = LIMIT.saturating_sub(result.len());
    for site in sites.iter().take(take) {
        result.push(made(&[site], false));
    }
    let mut groups: Vec<Vec<&_>> = vec![];
    if sites.len() > 1 {
        groups.push(all.clone());
    }
    for site in &sites {
        groups.push(vec![site]);
    }
    for chosen in groups {
        if let Some(text) = made(&chosen, true) {
            if !text.is_empty() && !result.iter().any(|r| r.as_ref() == Some(&text)) {
                result.push(Some(text));
            }
        }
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
        "scaled_offset_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
