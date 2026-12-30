//! result_debris_repairs.py: an earlier rewrite's `__repair_result_NAME` copy put back as NAME, and a constant initializer moved
//! into the guard that follows it. Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "result_debris";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn s_of(t: &[char]) -> String { t.iter().collect() }

fn undo(source: &[char]) -> Text {
    let names: BTreeSet<Text> = re(&format!(r"\b__repair_result_({IDENT})\b")).find_all(source).iter().map(|m| group(source, m, 1).to_vec()).collect();
    let mut text = source.to_vec();
    for name in names {
        let n = s_of(&name);
        if re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{n}\s*;")).search(&text, 0).is_none() { continue; }
        text = sub(&re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+__repair_result_{n}\s*;[ \t]*\n")), &text, &[]);
        text = sub(&re(&format!(r"\b__repair_result_{n}\b")), &text, &name);
    }
    text
}

fn guarded(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[..span_.1.min(clean.len())].iter().skip(span_.0).position(|&c| c == '{').map(|p| p + span_.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let pattern = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*;[ \t]*\n([ \t]*if\s*\()"));
    let region = slice(&clean, opening, end);
    let mut out = vec![];
    for m in finditer(&pattern, region, 0, region.len()) {
        let var = group(region, &m, 2).to_vec();
        let (m0, _) = span(&m, 0);
        let (if_s, if_e) = span(&m, 4);
        let cond_open = opening + if_s + region[if_s..if_e].iter().position(|&c| c == '(').unwrap();
        let Some(cond_close) = close_paren(&clean, cond_open).filter(|&c| c != 0) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice(&clean, cond_close, end), 0) else { continue };
        let v = s_of(&var);
        let word = re(&format!(r"\b{v}\b"));
        if word.search(slice(&clean, cond_open, cond_close), 0).is_some() { continue; }
        let block_open = cond_close + block[1].unwrap() - 1;
        let Some(block_close) = close(&clean, block_open, '{', '}').filter(|&c| c != 0) else { continue };
        // a global keeps its value where the test fails
        if re_m(&format!(r"^[ \t]*(?!(?:return|goto|static|extern)\b)[A-Za-z_][\w ]*?[\s*]+{v}\s*(?:=[^;]*)?;")).search(region, 0).is_none() { continue; }
        let rest = slice(&clean, block_close, end);
        if re(r"\s*else\b").match_at(rest, 0).is_some() || re(&format!(r"(?<![\w.>]){v}\b")).search(rest, 0).is_some() { continue; }
        let line = &source[(opening + m0).min(source.len())..(opening + if_s).min(source.len())];
        let after = &source[(block_open + 1).min(source.len())..];
        let lead = after.iter().take_while(|&&c| c == '\n').count();
        let inner: Text = after[lead..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut text = source[..opening + m0].to_vec();
        text.extend_from_slice(&source[opening + if_s..(block_open + 1).min(source.len())]);
        text.push('\n');
        text.extend(inner);
        text.extend_from_slice(super::csource::strip(line));
        text.extend_from_slice(after);
        out.push(text);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let undone = undo(source);
    let mut candidates = if undone != source { vec![undone.clone()] } else { vec![] };
    candidates.extend(guarded(&undone, name));
    for text in candidates {
        if text != source && !result.iter().any(|(_, t)| *t == text) { result.push((FAMILY.to_string(), text)); }
    }
    result.truncate(3);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_debris_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_global_set_before_a_guard_stays_there() {
        let src = "void f(s32 a) {\n    D = 1;\n    if (a) {\n        g();\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        assert!(!variants(&cs(&src.replace("    D = 1;", "    s32 D;\n\n    D = 1;")), &cs("f")).is_empty());
    }
}
