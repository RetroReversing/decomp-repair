//! masked_byte_pair_repairs.py: two byte-valued locals held as 16-bit values. Complete for every argument.
use super::csource::{grp, sub_with};
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, lstrip, re, re_m};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "masked_byte_pair";
const WIDE: &str = r"(?:u32|s32|int|unsigned\s+int)";
const MASK: &str = r"(?:0[xX][fF][fF]|255)";

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn helpers(source: &[char]) -> Vec<Text> {
    let re = re(&format!(
        r"(?P<helper>{IDENT})\s*\(\s*{WIDE}\s+(?P<arg>{IDENT})\s*\)\s*{{\s*return\s*(?:\(\s*(?:s32|u32|int)\s*\)\s*)?\(?\s*(?P=arg)\s*&\s*{MASK}\s*\)?\s*;\s*}}"
    ));
    let mut out: Vec<Text> = vec![];
    for m in finditer(&re, source, 0, source.len()) {
        let h = grp(source, &m, 1).unwrap().to_vec();
        if !out.contains(&h) {
            out.push(h);
        }
    }
    out.sort();
    out
}

fn gated(body: &[char]) -> Vec<String> {
    let decl = re_m(&format!(r"^(?P<indent>[ \t]*){WIDE}\s+(?P<name>{IDENT})\s*;"));
    let mut names = vec![];
    for hit in finditer(&decl, body, 0, body.len()) {
        let name = string(grp(body, &hit, 2).unwrap());
        if re(&format!(r"\(\s*{name}\s*&\s*{MASK}\s*\)")).search(body, 0).is_some()
            && re(&format!(r"\b{name}\s*=\s*[^;=]*>>[^;]*;")).search(body, 0).is_some()
        {
            names.push(name);
        }
    }
    names
}

fn narrow(body: &[char], names: &[String]) -> Text {
    let group = names.join("|");
    let g = |t: &[char], m: &[Option<usize>], k: usize| grp(t, m, k).unwrap().to_vec();
    let out = sub_with(&re_m(&format!(r"^([ \t]*){WIDE}(\s+(?:{group})\s*;)")), body, |t, m| {
        let mut r = g(t, m, 1);
        r.extend(cs("u16"));
        r.extend(g(t, m, 2));
        r
    });
    let out = sub_with(&re(&format!(r"\b({group})(\s*=\s*)([^;=]*>>[^;=]*?)\s*;")), &out, |t, m| {
        let whole = t[m[0].unwrap()..m[1].unwrap()].to_vec();
        let third = g(t, m, 3);
        if lstrip(&third).starts_with(&cs("(u16)")) {
            return whole;
        }
        let mut r = g(t, m, 1);
        r.extend(g(t, m, 2));
        r.extend(cs("(u16)("));
        r.extend(third);
        r.extend(cs(");"));
        r
    });
    let out = sub_with(&re(&format!(r"\b{WIDE}(\s+{IDENT}\s*=\s*(?:{group})\s*;)")), &out, |t, m| {
        let mut r = cs("u16");
        r.extend(g(t, m, 1));
        r
    });
    sub_with(&re(&format!(r"\b({group})\s*<\s*\(\s*({group})\s*&\s*{MASK}\s*\)")), &out, |t, m| {
        let mut r = cs("(u8)");
        r.extend(g(t, m, 1));
        r.extend(cs(" < (u8)"));
        r.extend(g(t, m, 2));
        r
    })
}

fn share_mask(body: &[char], names: &[String], helpers: &[Text]) -> Text {
    let mut body = body.to_vec();
    for helper in helpers {
        let h = string(helper);
        for name in names {
            if re(&format!(r"\b{h}\s*\(\s*{name}\s*\)")).search(&body, 0).is_some() {
                let repl = cs(&format!("({h}({name}) +"));
                body = sub_with(&re(&format!(r"\(\s*\(\s*{name}\s*&\s*{MASK}\s*\)\s*\+")), &body, |_, _| repl.clone());
            }
        }
    }
    body
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &source[part.opening..part.end];
    let names = gated(&part.clean[part.opening..part.end]);
    if names.len() < 2 {
        return vec![];
    }
    let narrowed = narrow(body, &names);
    let shared = share_mask(&narrowed, &names, &helpers(source));
    let mut result: Vec<(String, Text)> = vec![];
    for text in [shared, narrowed] {
        let mut candidate = source[..part.opening].to_vec();
        candidate.extend(text);
        candidate.extend_from_slice(&source[part.end..]);
        if candidate != source && result.iter().all(|(_, c)| *c != candidate) {
            result.push((FAMILY.to_string(), candidate));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_byte_pair_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
