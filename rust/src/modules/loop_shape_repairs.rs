//! loop_shape_repairs.py: m2c's `do { counter = 0; } while (poll)` filler and its two-sided `f64`/`u32` conversion
//! expansion, climbed back to the loop and the casts. Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span};
use super::cs;

const DO_CONSTANT: &str = "do_constant_body";
const DOUBLE_UNSIGNED: &str = "double_unsigned_conversion";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn count(t: &[char], c: char) -> usize { t.iter().filter(|&&x| x == c).count() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[span_.0..span_.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span_.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let poll = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)do \{{[ \t]*\n(?P<body>(?:[ \t]*{IDENT}\s*=\s*-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?\s*;[ \t]*\n)+)[ \t]*\}} while \((?P<cond>.*)\);[ \t]*\n"
    ));
    let conversion = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)if \((?:(?P<sym>{IDENT}) <= (?P<x>{IDENT})|(?P<x2>{IDENT}) >= (?P<sym2>{IDENT}))\) \{{\s*\n\s*(?P<v>{IDENT}) = \(s32\) \((?P=x)?(?P=x2)? - (?:(?P=sym)|(?P=sym2))\) \| 0x80000000;\s*\n\s*\}} else \{{\s*\n\s*(?P=v) = \(s32\) (?:(?P=x)|(?P=x2));\s*\n\s*\}}[ \t]*\n"
    ));
    let back = re(&format!(
        r"(?m)^[ \t]*(?P<f>{IDENT}) = \(f64\) (?P<v>{IDENT});\s*\n\s*if \((?P=v) < 0\) \{{\s*\n\s*(?P=f) \+= {IDENT};\s*\n\s*\}}[ \t]*\n\s*return (?P=f);"
    ));
    let mut result: Vec<(String, Text)> = vec![];
    let g = |r: &super::super::pyre::Regex, n: &str| r.names[n];
    for hit in finditer(&poll, &clean, opening, end) {
        let (bs, be) = span(&hit, g(&poll, "body"));
        let body = &source[bs..be];
        let (cs_, ce) = span(&hit, g(&poll, "cond"));
        let cond = group(&clean, &hit, g(&poll, "cond"));
        if count(cond, '(') != count(cond, ')') { continue; }
        let indent = group(&clean, &hit, g(&poll, "indent"));
        let mut text: Text = source[..hit[0].unwrap()].to_vec();
        text.extend_from_slice(indent);
        text.extend(cs("while ("));
        text.extend_from_slice(&source[cs_..ce]);
        text.extend(cs(") {\n"));
        text.extend_from_slice(indent);
        text.extend(cs("}\n"));
        for line in super::csource::splitlines(body) {
            text.extend_from_slice(indent);
            text.extend_from_slice(super::csource::strip(line));
            text.push('\n');
        }
        text.extend_from_slice(slice_from(source, hit[1].unwrap()));
        result.push((DO_CONSTANT.to_string(), text));
    }
    for hit in finditer(&conversion, &clean, opening, end) {
        let x = match hit[2 * g(&conversion, "x")] {
            Some(_) => group(&clean, &hit, g(&conversion, "x")),
            None => group(&clean, &hit, g(&conversion, "x2")),
        };
        let v = group(&clean, &hit, g(&conversion, "v"));
        let indent = group(&clean, &hit, g(&conversion, "indent"));
        let hs = hit[0].unwrap();
        let he = hit[1].unwrap();
        if let Some(b) = back.match_at(&clean, he) {
            if group(&clean, &b, g(&back, "v")) == v {
                let mut t: Text = source[..hs].to_vec();
                t.extend_from_slice(indent);
                t.extend(cs("return (f64) (u32) "));
                t.extend_from_slice(x);
                t.push(';');
                t.extend_from_slice(slice_from(source, b[1].unwrap()));
                result.push((DOUBLE_UNSIGNED.to_string(), t));
            }
        }
        let mut t: Text = source[..hs].to_vec();
        t.extend_from_slice(indent);
        t.extend_from_slice(v);
        t.extend(cs(" = (u32) "));
        t.extend_from_slice(x);
        t.extend(cs(";\n"));
        t.extend_from_slice(slice_from(source, he));
        result.push((DOUBLE_UNSIGNED.to_string(), t));
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_shape_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
