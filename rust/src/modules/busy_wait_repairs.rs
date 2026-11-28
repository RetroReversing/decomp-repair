//! busy_wait_repairs.py: a global that an empty loop waits on, declared volatile as the game's own declaration was.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, find_text, group, re, rstrip, slice, span};
use super::wave7_i_util::*;
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "busy_wait_volatile";
const IDENT: &str = r"[A-Za-z_]\w*";

/// `_closes_do(clean, at)`: whether the code just before `at` is the `}` of a `do { ... }` block.
pub fn closes_do(clean: &[char], at: usize) -> bool {
    let before = rstrip(slice(clean, 0, at));
    if before.last() != Some(&'}') {
        return false;
    }
    let mut depth = 0i64;
    for i in (0..before.len()).rev() {
        depth += (before[i] == '}') as i64 - (before[i] == '{') as i64;
        if depth == 0 {
            return re(r"\bdo\s*$").search(&clean[..i], 0).is_some();
        }
    }
    false
}

/// `_conditions(clean, opening, end)`: the conditions of the empty loops, in the Python generator's order.
pub fn conditions(clean: &[char], opening: usize, end: usize) -> Vec<Text> {
    let mut out = vec![];
    for hit in finditer(&re(r"\bdo\s*\{\s*\}\s*while\s*\("), clean, opening, end) {
        let paren = hit[1].unwrap() - 1;
        if let Some(closing) = close_paren(clean, paren).filter(|&c| c != 0) {
            out.push(slice(clean, paren + 1, closing - 1).to_vec());
        }
    }
    let scope = slice(clean, opening, end);
    let tail = re(r"\s*(?:;|\{\s*\})");
    for hit in re(r"\bwhile\s*\(").find_all(scope) {
        let start = opening + span(&hit, 0).0;
        if closes_do(clean, start) {
            continue;
        }
        let paren = opening + span(&hit, 0).1 - 1;
        if let Some(closing) = close_paren(clean, paren).filter(|&c| c != 0) {
            if tail.match_at(slice(clean, closing, end), 0).is_some() {
                out.push(slice(clean, paren + 1, closing - 1).to_vec());
            }
        }
    }
    out
}

/// Python `text.replace(old, new, 1)`.
fn replace_first(text: &[char], old: &[char], new: &[char]) -> Text {
    match find_text(text, old, 0) {
        None => text.to_vec(),
        Some(i) => {
            let mut out = text[..i].to_vec();
            out.extend_from_slice(new);
            out.extend_from_slice(&text[i + old.len()..]);
            out
        }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let mut outside = clean[..sp.0.min(clean.len())].to_vec();
    outside.extend_from_slice(&clean[sp.1.min(clean.len())..]);
    let decl_re = re(&format!(
        r"(?m)^[ \t]*extern\s+((?:(?:unsigned|signed|const)\s+)*{IDENT})\s+({IDENT})\s*;"
    ));
    // name -> text of the last match with that name (dict semantics)
    let mut declared: Vec<(Text, Text)> = vec![];
    for m in decl_re.find_all(&outside) {
        let n = group(&outside, &m, 2).to_vec();
        let whole = group(&outside, &m, 0).to_vec();
        if let Some(e) = declared.iter_mut().find(|e| e.0 == n) {
            e.1 = whole;
        } else {
            declared.push((n, whole));
        }
    }
    let sym = re(&format!(r"(?<![\w.>])({IDENT})\b"));
    let mut waited: Vec<Text> = vec![];
    for condition in conditions(&clean, opening, end) {
        for m in sym.find_all(&condition) {
            let symbol = group(&condition, &m, 1).to_vec();
            if let Some((_, whole)) = declared.iter().find(|e| e.0 == symbol) {
                if !waited.contains(&symbol) && !has(whole, "volatile") {
                    waited.push(symbol);
                }
            }
        }
    }
    if waited.is_empty() {
        return vec![];
    }
    let make = |symbols: &[Text]| -> Text {
        let mut text = source.to_vec();
        for symbol in symbols {
            let whole = &declared.iter().find(|e| &e.0 == symbol).unwrap().1;
            let line = strip(whole).to_vec();
            let new = replace_first(&line, &cs("extern "), &cs("extern volatile "));
            text = replace_first(&text, &line, &new);
        }
        text
    };
    let mut result: Vec<(String, Text)> = vec![];
    let mut choices: Vec<Vec<Text>> = vec![];
    if waited.len() > 1 {
        choices.push(waited.clone());
    }
    choices.extend(waited.iter().map(|s| vec![s.clone()]));
    for choice in choices {
        let text = make(&choice);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "busy_wait_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
