//! reloaded_global_repairs.py: a global pointer the game reloaded at each use, declared `volatile`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, slice, span};
use super::wave5_l_util::*;

/// `variants(source, name, asm)`: `[('reloaded_global', source with the declaration made volatile)]`, at most three.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&k| clean[k] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let outside = &clean[..sp.0];
    let decl = re_m(r"^[ \t]*extern\s+([\w ]+?\s*\*+)\s*([A-Za-z_]\w*)\s*;");
    let mut result = vec![];
    for m in decl.find_all(outside) {
        let g = group(outside, &m, 2);
        if group(outside, &m, 0).windows(8).any(|w| w.iter().collect::<String>() == "volatile") {
            continue;
        }
        let ge = esc(g);
        let loads = re(&format!(r"\blw\s+\$\w+\s*,\s*%lo\(\s*{ge}\s*\)")).find_all(asm).len();
        let mentions = re(&format!(r"\b{ge}\b")).find_all(slice(&clean, opening, end)).len();
        if loads < 2 || loads != mentions {
            continue;
        }
        let mut text = source[..span(&m, 1).1].to_vec();
        text.extend("volatile ".chars());
        text.extend_from_slice(&source[span(&m, 2).0..]);
        result.push(("reloaded_global".to_string(), text));
    }
    result.truncate(3);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reloaded_global_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        _ => None,
    }
}
