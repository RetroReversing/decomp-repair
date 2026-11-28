//! loop_goto_form.py: a `do { ... } while (c);` loop written as a label and a backward `goto`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, re_m};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "loop_goto_form";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 || clean[opening..end].contains(&'#') {
        return vec![];
    }
    let unsafe_re = re(r"\b(?:break|continue|return|switch|case|default|goto|volatile|asm|__asm__)\b");
    let call = re(&format!(r"(?<![\w)])(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\("));
    let float = re(r"(?<![\w.])\d+\.\d*f\b|(?<![\w.])\.\d+f\b");
    let decl = re_m(&format!(r"^\s*(?:unsigned\s+\w+|signed\s+\w+|[su](?:8|16|32)|f32|f64|int|short|char|float|double|void\s*\*+|\w+\s*\*+)\s+{IDENT}\s*(?:=[^;]*)?;"));
    let tail_re = re(r"\s*while\s*\(([^;{}]*)\)\s*;");
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in re_m(r"^([ \t]*)do[ \t]*\n?[ \t]*\{").find_all(&clean[opening..end]) {
        let body_open = opening + hit[1].unwrap() - 1;
        let Some(body_close) = close(&clean, body_open, '{', '}') else { continue };
        let Some(tail) = tail_re.match_at(&clean[body_close..end], 0) else { continue };
        let body = &clean[body_open + 1..body_close];
        if unsafe_re.search(body, 0).is_some() || call.search(body, 0).is_none() || float.search(body, 0).is_none() || decl.search(body, 0).is_some() {
            continue;
        }
        let mut label = "loop_top".to_string();
        let used = |l: &str| re(&format!(r"\b{l}\b")).search(source, 0).is_some();
        if used(&label) {
            label = format!("loop_top_{}", result.len() + 1);
            if used(&label) {
                continue;
            }
        }
        let start = opening + hit[0].unwrap();
        let indent = &clean[opening + hit[2].unwrap()..opening + hit[3].unwrap()];
        let mut text: Text = indent.to_vec();
        text.extend(cs(&format!("{label}:\n")));
        text.extend_from_slice(indent);
        text.extend_from_slice(&source[body_open..body_close]);
        text.extend(cs("\n"));
        text.extend_from_slice(indent);
        text.extend(cs("if ("));
        text.extend_from_slice(&source[body_close + tail[2].unwrap()..body_close + tail[3].unwrap()]);
        text.extend(cs(&format!(") goto {label};")));
        let mut new = source[..start].to_vec();
        new.extend(text);
        new.extend_from_slice(&source[body_close + tail[1].unwrap()..]);
        result.push((cs(FAMILY), new));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "loop_goto_form.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
