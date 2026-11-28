//! case_split_repairs.py: stacked `case` labels given a copy of their body each.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, re};

type Text = Vec<char>;

const FAMILY: &str = "split_case_labels";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `text.split('\n')`.
fn split_nl(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| c == '\n').collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let case = re(r"^[ \t]*case\s+[^:\n]+:[ \t]*(?:/\*.*\*/)?[ \t]*$");
    let label = re(r"[A-Za-z_]\w*\s*:");
    let ret = re(r"return\b[^;]*;$");
    let lines = split_nl(&source[opening..end]);
    let clean_lines = split_nl(&clean[opening..end]);
    let mut offsets = vec![];
    let mut at = opening;
    for l in &lines {
        offsets.push(at);
        at += l.len() + 1;
    }
    let full = |r: &crate::pyre::Regex, t: &[char]| r.match_at(t, 0).is_some_and(|m| m[1] == Some(t.len()));
    let mut result: Vec<(String, Text)> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let mut j = i;
        while j < lines.len() && case.match_at(clean_lines[j], 0).is_some() {
            j += 1;
        }
        if j - i < 2 {
            i = j.max(i + 1);
            continue;
        }
        let (mut k, mut closed) = (j, None);
        while k < lines.len() {
            let text = strip(clean_lines[k]);
            let starts = |p: &str| text.starts_with(&chars(p));
            if text.is_empty() || text.contains(&'{') || text.contains(&'}') || starts("case ") || starts("default") || full(&label, text) {
                break;
            }
            if text == chars("break;").as_slice() || ret.match_at(text, 0).is_some() {
                closed = Some(k);
                break;
            }
            k += 1;
        }
        if let Some(c) = closed {
            if c + 1 > j {
                let mut rep: Text = vec![];
                let mut body: Text = vec![];
                for n in j..=c {
                    body.extend_from_slice(lines[n]);
                    body.push('\n');
                }
                for n in i..j {
                    rep.extend_from_slice(lines[n]);
                    rep.push('\n');
                    rep.extend_from_slice(&body);
                }
                let (start, stop) = (offsets[i], offsets[c] + lines[c].len() + 1);
                let mut t = source[..start.min(source.len())].to_vec();
                t.extend_from_slice(&rep);
                t.extend_from_slice(&source[stop.min(source.len())..]);
                result.push((FAMILY.to_string(), t));
                if result.len() >= 4 {
                    break;
                }
            }
        }
        i = j;
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_split_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&chars(f)), s(t)]))),
        _ => None,
    }
}
