//! narrow_step_test.py: a halfword or byte stepped and tested in one expression (`(s16)--p->timer == 0`) as the shift or as two
//! statements. Complete for every argument.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, rstrip, slice};
use super::wave3_m_util::{fullmatch, grp, join, rfind_ch};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "narrow_step_test";
const LIMIT: usize = 8;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let place = r"\*?\s*[A-Za-z_]\w*(?:\s*(?:->|\.)\s*\w+|\s*\[[^\[\]]*\])*";
    let condition = format!(r"\s*\(\s*(?P<kind>s16|u16|s8|u8)\s*\)\s*(?P<open>\(\s*)?(?P<step>\+\+|--)\s*(?P<place>{place})\s*(?(open)\))\s*(?P<test>(?:==|!=|<=?|>=?)\s*0)?\s*");
    let region = slice(&clean, span.0, span.1).to_vec();
    let mut out: Vec<(Text, Text)> = vec![];
    for guard in finditer(&re(r"\bif\s*\("), &region, 0, region.len()) {
        let at = span.0 + guard[0].unwrap();
        let paren = span.0 + guard[1].unwrap() - 1;
        let Some(end) = close(&clean, paren, '(', ')') else { continue };
        let inner = slice(source, paren + 1, end - 1);
        let Some(found) = fullmatch(&[&cs(&condition)], 0, inner) else { continue };
        let kind = grp(inner, &found, 1).unwrap();
        let step = grp(inner, &found, 3).unwrap();
        let pl = strip(grp(inner, &found, 4).unwrap());
        let test: Text = match grp(inner, &found, 5) {
            Some(t) if !t.is_empty() => t.to_vec(),
            _ => cs("!= 0"),
        };
        let shift = match kind.iter().collect::<String>().as_str() { "s16" | "u16" => 16, _ => 24 };
        let head: Text = {
            let mut t = test.clone();
            while matches!(t.last(), Some(' ') | Some('0')) { t.pop(); }
            t
        };
        if head == cs("==") || head == cs("!=") {
            let mid = join(&[&cs("("), step, pl, &cs(&format!(" << {shift}) ")), &test]);
            out.push((cs(FAMILY), join(&[&source[..paren + 1], &mid, &source[end - 1..]])));
        }
        let before = rstrip(&clean[..at]);
        if matches!(before.last(), Some('{') | Some('}') | Some(';')) {
            let line_start = rfind_ch(source, '\n', 0, at).map_or(0, |p| p + 1);
            let indent = &source[line_start..at];
            let gap: Text = if strip(indent).is_empty() { join(&[&cs("\n"), indent]) } else { cs(" ") };
            let text = join(&[
                &source[..at], pl, step, &cs(";"), &gap, &source[at..paren + 1], &cs("("), kind, &cs(")"), pl, &cs(" "), &test, &source[end - 1..],
            ]);
            out.push((cs(FAMILY), text));
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for x in out {
        if !unique.contains(&x) {
            unique.push(x);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_step_test.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
