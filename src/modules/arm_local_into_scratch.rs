//! arm_local_into_scratch.py: a value just loaded for a test, kept in the function's own scratch local for the arm that
//! follows it. Complete.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "arm_local_into_scratch";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn mentions(name: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.])(?<!->){}\b", esc(name)))
}

/// `_kind(text)`: the normalised word type (`_WORD.get(' '.join(text.split()))`).
fn kind_of(text: &[char]) -> Option<&'static str> {
    let words: Vec<String> = text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.iter().collect()).collect();
    Some(match words.join(" ").as_str() {
        "s32" | "int" | "long" | "signed int" | "signed long" => "s32",
        "u32" | "unsigned int" | "unsigned long" | "u32 " => "u32",
        "s16" | "short" => "s16",
        "u16" | "unsigned short" => "u16",
        "s8" => "s8",
        "u8" => "u8",
        _ => return None,
    })
}

/// `variants(source, name)`: `[(FAMILY, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    if re(r"\b(?:for|while|do)\b|\bvolatile\b|\basm\b").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    let declaration = re_m(r"^(?P<indent>[ \t]*)(?P<type>(?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)(?P<name>[A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut types: Vec<(Text, &str)> = vec![];
    for m in finditer(&declaration, &clean, opening + 1, end) {
        let before = slice(&clean, opening + 1, m[0].unwrap());
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let ty: String = group(&clean, &m, 2).iter().collect();
        let Some(kind) = kind_of(&cs(&ty.replace("register", ""))) else { continue };
        let n = group(&clean, &m, 3).to_vec();
        if !types.iter().any(|t| t.0 == n) {
            types.push((n, kind));
        }
    }
    let goto_label = re_m(r"^[ \t]*(?!(?:case|default)\b)([A-Za-z_]\w*)[ \t]*:(?!:)");
    let test = re_m(r"^(?P<indent>[ \t]*)(?P<local>[A-Za-z_]\w*)[ \t]*=(?!=)[^;{}\n]*;[ \t]*\n[ \t]*if[ \t]*\((?P<cond>[^;{}\n]*)\)[ \t]*\{[ \t]*\n");
    let kind_for = |n: &[char]| types.iter().find(|t| t.0 == n).map(|t| t.1);
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&test, &clean, opening + 1, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let local = group(&clean, &hit, 2).to_vec();
        let Some(local_kind) = kind_for(&local) else { continue };
        if mentions(&local).search(group(&clean, &hit, 3), 0).is_none() {
            continue;
        }
        let Some(block_open) = clean[hs..he].iter().rposition(|&c| c == '{').map(|i| hs + i) else { continue };
        let block_end = match close(&clean, block_open, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let inner = slice(&clean, block_open + 1, block_end - 1);
        if goto_label.search(inner, 0).is_some() || mentions(&local).search(inner, 0).is_none() {
            continue;
        }
        for (scratch, kind) in &types {
            if *scratch == local || *kind != local_kind || mentions(scratch).search(inner, 0).is_none() {
                continue;
            }
            let sc = esc(scratch);
            let after = if block_end <= end { mentions(scratch).search_from(&clean[..end], block_end, false) } else { None };
            if after.is_some() || re(&format!(r"(?&)\s*{sc}\b")).search(slice(&clean, opening, end), 0).is_some() {
                continue;
            }
            // the arm assigning the tested local gives it a value the copy would keep
            let l = esc(&local);
            if re(&format!(r"(?<![\w.>]){l}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{l}\b")).search(inner, 0).is_some() {
                continue;
            }
            if re(&format!(r"(?<![\w.>]){sc}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(inner, 0).is_some() {
                continue;
            }
            let tail = slice_from(source, block_open + 1);
            let indent: Text = if tail.first() == Some(&'\n') {
                tail[1..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
            } else {
                let mut i = group(&clean, &hit, 1).to_vec();
                i.extend(cs("    "));
                i
            };
            let region = slice(source, block_open + 1, block_end - 1);
            let mut body: Text = vec![];
            let mut last = 0;
            for m in mentions(&local).find_all(region) {
                body.extend_from_slice(&region[last..m[0].unwrap()]);
                body.extend(scratch.iter());
                last = m[1].unwrap();
            }
            body.extend_from_slice(&region[last..]);
            let mut text = slice(source, 0, block_open + 1).to_vec();
            text.push('\n');
            text.extend(indent);
            text.extend(scratch.iter());
            text.extend(cs(" = "));
            text.extend(local.iter());
            text.push(';');
            text.extend(body);
            text.extend_from_slice(slice_from(source, block_end - 1));
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_local_into_scratch.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_the_arm_assigns_is_not_renamed() {
        let src = |arm: &str| format!("void f(s32 x) {{\n    s32 a;\n    s32 t;\n    t = g(x);\n    a = g(t);\n    if (t < a) {{\n        {arm}\n    }}\n    h(a);\n}}\n");
        let made = |arm: &str| variants(&cs(&src(arm)), &cs("f")).len();
        assert_eq!(made("a = t;"), 0);
        assert!(made("k(a, t);") > 0);
    }
}
