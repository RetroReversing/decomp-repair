//! guarded_call_result_copy.py: a call's pointer result copied into a second local at the top of the non-null guard
//! that follows it (`T = f(...); if (T != NULL) {..}` gets `T_copy = T;` and the body reads `T_copy`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, span, IDENT};

type Text = Vec<char>;

const FAMILY: &str = "guarded_call_result_copy";
const LIMIT: usize = 4;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `text.rfind('\n', 0, end) + 1` (0 when there is none).
fn line_start(t: &[char], end: usize) -> usize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `re.match(r'[ \t]*', text)[0]`.
fn lead(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name)`: one child per call, at most 4.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[..sp.1.min(clean.len())].iter().skip(sp.0).position(|&c| c == '{').map(|p| p + sp.0) else {
        return vec![];
    };
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{IDENT}\s*\([^;{{}}]*\)\s*;"));
    let mut out: Vec<(String, Text)> = vec![];
    for call in super::pattern_repairs::finditer(&call_re, &clean, opening, sp.1) {
        let (c0, c1) = span(&call, 0);
        let var: String = group(&clean, &call, 1).iter().collect();
        let declared = re(&format!(r"(?m)^[ \t]*([A-Za-z_][\w \t]*?\*)[ \t]*{var}[ \t]*;")).search(&clean[opening..c0], 0);
        let Some(declared) = declared else { continue };
        let guard_re = re(&format!(r"\bif\s*\(\s*(?:{var}\s*!=\s*(?:NULL|0)|{var})\s*\)\s*\{{"));
        let gend = sp.1.min(c1 + 700);
        let Some(guard) = guard_re.search(&clean[..gend.min(clean.len())], c1) else { continue };
        let (g0, g1) = span(&guard, 0);
        if clean[c1..g0].iter().any(|&c| c == '{' || c == '}') {
            continue;
        }
        let open_at = g1 - 1;
        let Some(stop) = close(&clean, open_at, '{', '}') else { continue };
        if stop == 0 {
            continue;
        }
        let body = &clean[open_at + 1..stop - 1];
        let uses = re(&format!(r"(?<![\w.>]){var}\b")).find_all(body);
        if uses.len() < 2 {
            continue;
        }
        let written = re(&format!(
            r"(?<![\w.>]){var}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{var}\b|\+\+\s*{var}|{var}\s*\+\+"
        ));
        if written.search(body, 0).is_some() {
            continue;
        }
        let copy = format!("{var}_copy");
        if re(&format!(r"\b{copy}\b")).search(&clean, 0).is_some() {
            continue;
        }
        let mut text: Text = source.to_vec();
        for u in uses.iter().rev() {
            let (u0, u1) = span(u, 0);
            let mut t = text[..open_at + 1 + u0].to_vec();
            t.extend(chars(&copy));
            t.extend_from_slice(&text[open_at + 1 + u1..]);
            text = t;
        }
        let mut indent = lead(&source[line_start(source, g0)..]);
        indent.extend(chars("  "));
        let mut ins = chars("\n");
        ins.extend_from_slice(&indent);
        ins.extend(chars(&format!("{copy} = {var};")));
        let mut t = text[..open_at + 1].to_vec();
        t.extend(ins);
        t.extend_from_slice(&text[open_at + 1..]);
        text = t;
        let d0 = span(&declared, 0).0;
        let decl_line = line_start(source, opening + 1 + d0);
        let line_end = match source.iter().skip(opening + d0 + 1).position(|&c| c == '\n') {
            Some(p) => p + opening + d0 + 1 + 1,
            None => 0,
        };
        let mut decl_indent = lead(&source[decl_line..]);
        if decl_indent.is_empty() {
            decl_indent = indent.clone();
        }
        // `re.sub(r"\s+", " ", declared["type"].strip())`
        let kind = squeeze(group(&clean[opening..c0], &declared, 1));
        let mut t = text[..line_end.min(text.len())].to_vec();
        t.extend(decl_indent);
        t.extend(kind);
        t.extend(chars(&format!("{copy};\n")));
        t.extend_from_slice(&text[line_end.min(text.len())..]);
        out.push((FAMILY.to_string(), t));
    }
    out.truncate(LIMIT);
    out
}

/// `re.sub(r"\s+", " ", t.strip())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_call_result_copy.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
