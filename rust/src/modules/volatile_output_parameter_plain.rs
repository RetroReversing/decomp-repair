//! volatile_output_parameter_plain.py: a `volatile` output record the function only writes, written as a plain pointer.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "volatile_output_parameter_plain";
const IDENT: &str = r"[A-Za-z_]\w*";

fn stored_only(body: &[char], name: &[char]) -> bool {
    let mentions = rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0).find_all(body);
    if mentions.is_empty() {
        return false;
    }
    let member = format!(r"(?:(?:->|\.)\s*{IDENT}|\[[^\]]*\])");
    let tail_re = rx(&[&cs(&format!(r"\s*{member}(?:\s*{member})*\s*=(?!=)"))], 0);
    let star = rx(&[&cs(r"\*\s*$")], 0);
    let eq = rx(&[&cs(r"\s*=(?!=)")], 0);
    for hit in mentions {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let tail = &body[e..];
        if tail_re.match_at(tail, 0).is_some() {
            continue;
        }
        if star.search(&body[..s], 0).is_some() && eq.match_at(tail, 0).is_some() {
            continue;
        }
        return false;
    }
    true
}

/// `variants(source, name)`: the signature without `volatile`, per output-only `volatile T *p` parameter.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(([^{};]*)\)\s*\{")], 0);
    let sub = &clean[span.0..span.1];
    let Some(h) = head.search(sub, 0) else { return vec![] };
    let signature = (span.0 + h[2].unwrap(), span.0 + h[3].unwrap());
    let body = &clean[span.0 + h[1].unwrap()..span.1];
    let param: Regex = rx(&[&cs(&format!(r"\bvolatile(\s+)((?:(?:struct|union|unsigned|signed)\s+)?{IDENT}(?:\s+{IDENT})?\s*)\*(\s*)({IDENT})\s*(?=[,)]|$)"))], 0);
    let t = &clean[..signature.1];
    let (mut out, mut p, mut adv) = (vec![], signature.0, false);
    while let Some(m) = param.search_from(t, p, adv) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        adv = e == s;
        p = e;
        if stored_only(body, &clean[m[8].unwrap()..m[9].unwrap()]) {
            let mut text = source[..s].to_vec();
            text.extend_from_slice(&source[m[3].unwrap()..]);
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_output_parameter_plain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
