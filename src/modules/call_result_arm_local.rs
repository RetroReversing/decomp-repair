//! call_result_arm_local.py: a pointer a call returned, tested for NULL and used throughout the arm that follows,
//! copied into a local of its own.
use super::csource::{blank, find, sub};
use super::fmt::*;
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_result_arm_local";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let region = slice(&clean, opening, end);
    if region.contains(&'#') {
        return vec![];
    }
    let mut result = vec![];
    let if_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*(?:!=\s*(?:NULL|0)\s*)?\)\s*\{{"));
    for hit in if_re.find_all(region) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let var = group(region, &hit, 1);
        let ev = esc(var);
        let arm_open = opening + he - 1;
        let arm_close = close(&clean, arm_open, '{', '}');
        let declaration = re_m(&format!(r"^[ \t]*((?:const\s+)?[A-Za-z_][\w ]*?\s*\*+)[ \t]*{ev}\s*;")).search(region, 0);
        let (Some(arm_close), Some(declaration)) = (arm_close, declaration) else { continue };
        let before = slice(&clean, (opening + hs).saturating_sub(600).max(opening), opening + hs);
        let statements: Vec<&[char]> = before.split(|&c| c == ';').filter(|s| !strip(s).is_empty()).collect();
        let statements = &statements[statements.len().saturating_sub(4)..];
        let assigned = re(&format!(r"(?<![\w.>]){ev}\s*=\s*{IDENT}\s*\("));
        if !statements.iter().any(|s| assigned.search(s, 0).is_some()) {
            continue;
        }
        let body = slice(&clean, arm_open + 1, arm_close - 1);
        let uses = re(&format!(r"(?<![\w.>]){ev}\b(?!\s*=(?!=))")).find_all(body).len();
        if uses < 2
            || re(&format!(r"(?<![\w.>]){ev}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(body, 0).is_some()
            || re(&format!(r"(?&)\s*{ev}\b")).search(body, 0).is_some()
        {
            continue;
        }
        let mut local = var.to_vec();
        local.extend(cs("_arm"));
        if re(&format!(r"\b{}\b", esc(&local))).search(source, 0).is_some() {
            continue;
        }
        let text = slice(source, arm_open + 1, arm_close - 1);
        let text = sub(&re(&format!(r"(?<![\w.>]){ev}\b")), text, &local);
        let line_start = source[..arm_open.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let mut indent: Text = slice_from(source, line_start).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        indent.extend(cs("    "));
        let decl_end = opening + declaration[1].unwrap();
        let pointer_type = strip(group(region, &declaration, 1));
        let decl_indent: Text = slice_from(&clean, opening + declaration[0].unwrap()).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut edited: Text = slice(source, 0, decl_end).to_vec();
        edited.push('\n');
        edited.extend_from_slice(&decl_indent);
        edited.extend_from_slice(pointer_type);
        edited.extend_from_slice(&local);
        edited.push(';');
        edited.extend_from_slice(slice(source, decl_end, arm_open + 1));
        edited.push('\n');
        edited.extend_from_slice(&indent);
        edited.extend_from_slice(&local);
        edited.extend(cs(" = "));
        edited.extend_from_slice(var);
        edited.push(';');
        edited.extend_from_slice(&text);
        edited.extend_from_slice(slice_from(source, arm_close - 1));
        result.push((FAMILY.to_string(), edited));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "call_result_arm_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
