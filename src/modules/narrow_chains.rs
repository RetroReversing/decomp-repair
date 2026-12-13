//! narrow_chains.py: coupled byte-value lifetime hypotheses (a `u8` copy of a masked word, widened to `u16`).
//! Returns the candidate sources only (no family name).
use super::q_util::*;
use super::{cs, rx};
use crate::pyre::Regex;

const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"s32|u32|int|unsigned\s+int";

/// The single declaration `typ var;` of `variable` in `body`, as (start, end, text).
fn ordinary(body: &[char], variable: &[char], typ: &str) -> Option<(usize, usize, Text)> {
    let v: String = variable.iter().collect();
    let re = rx(&[&cs(&format!(r"(?:[;{{}}]|^)\s*(?:{typ})\s+{v}\s*;"))], 0);
    let d = re.find_all(body);
    if d.len() == 1 {
        let (a, b) = (d[0][0].unwrap(), d[0][1].unwrap());
        Some((a, b, body[a..b].to_vec()))
    } else {
        None
    }
}

fn writes(variable: &[char], text: &[char]) -> bool {
    let v: String = variable.iter().collect();
    rx(&[&cs(&format!(r"(?:\+\+|--)\s*\b{v}\b|\b{v}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))"))], 0).search(text, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(span) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let n: String = super::escape(name).iter().collect();
    let def = rx(&[&cs(&format!(r"\b{n}\s*\([^{{}};]*\)\s*{{"))], 0);
    let Some(d) = def.search(&clean[span.0..span.1.min(clean.len())], 0) else { return vec![] };
    let opening = span.0 + d[1].unwrap() - 1;
    let body = &clean[opening..span.1];
    if body.contains(&'#') {
        return vec![];
    }
    let assign: Regex = rx(&[&cs(&format!(r"\b(?P<narrow>{IDENT})\s*=\s*(?P<wide>{IDENT})\s*&\s*0x[Ff]{{2}}\s*;"))], 0);
    let (ni, wi) = (gi(&assign, "narrow"), gi(&assign, "wide"));
    let mut result: Vec<Text> = vec![];
    for a in assign.find_all(body) {
        let (narrow, wide) = (grp(body, &a, ni).unwrap().to_vec(), grp(body, &a, wi).unwrap().to_vec());
        let (as_, ae) = (a[0].unwrap(), a[1].unwrap());
        let Some(decl) = ordinary(body, &narrow, "u8") else { continue };
        if ordinary(body, &wide, WORD).is_none() {
            continue;
        }
        if decl.1 > as_ || writes(&narrow, &body[decl.1..as_]) {
            continue;
        }
        let later = &body[ae..];
        let (nw, ww): (String, String) = (narrow.iter().collect(), wide.iter().collect());
        let amp = rx(&[&cs(&format!(r"(?&)\s*\b(?:{nw}|{ww})\b"))], 0);
        if writes(&narrow, later) || writes(&wide, later) || amp.search(body, 0).is_some() {
            continue;
        }
        let mask = rx(&[&cs(&format!(r"\b{ww}\s*&\s*0x[Ff]{{2}}\b"))], 0);
        let masks = mask.find_all(later);
        if masks.len() != 1 {
            continue;
        }
        let use_start = masks[0][0].unwrap();
        let u8_at = find_sub(&decl.2, &cs("u8"), 0).unwrap();
        let edits: Vec<(usize, usize, Text)> = vec![
            (decl.0 + u8_at, decl.0 + u8_at + 2, cs("u16")),
            (as_, ae, cat(&[&narrow, &cs(" = (u8)(s8)"), &wide, &cs(";")])),
            (ae + use_start, ae + use_start + wide.len(), narrow.clone()),
        ];
        let copy = rx(&[&cs(&format!(
            r"\b(?P<copy>{IDENT})\s*=\s*{ww}\s*;\s*(?P=copy)\s*=\s*\(\s*u16\s*\)\s*(?P=copy)\s*&\s*0x[Ff]{{2}}\s*;"
        ))], 0);
        let ci = gi(&copy, "copy");
        let before = &body[..as_];
        let mut coupled = vec![];
        for m in copy.find_all(before) {
            let c = grp(before, &m, ci).unwrap();
            if c != &narrow[..] && c != &wide[..] && ordinary(body, c, WORD).is_some() {
                coupled.push((m[0].unwrap(), m[1].unwrap(), cat(&[c, &cs(" = "), &wide, &cs(" & 0xFF;")])));
            }
        }
        let mut bundles: Vec<Vec<(usize, usize, Text)>> = coupled
            .iter()
            .take(2)
            .map(|c| {
                let mut b = edits.clone();
                b.push(c.clone());
                b
            })
            .collect();
        bundles.push(edits.clone());
        for mut bundle in bundles {
            bundle.sort();
            bundle.reverse();
            let mut cand = source.to_vec();
            for (x, y, v) in bundle {
                cand = cat(&[&cand[..opening + x], &v, &cand[(opening + y).min(cand.len())..]]);
            }
            if !result.contains(&cand) {
                result.push(cand);
            }
        }
        if result.len() >= 4 {
            break;
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_chains.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
