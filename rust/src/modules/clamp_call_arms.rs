//! clamp_call_arms.py: a value clamped into a local and passed on once, written as the call made in each arm.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

type Text = Vec<char>;

const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0x[0-9A-Fa-f]+|\d+)U?";

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn opposite(op: &str) -> &'static str {
    match op {
        ">=" => "<",
        "<" => ">=",
        ">" => "<=",
        "<=" => ">",
        "==" => "!=",
        _ => "==",
    }
}

pub fn rewrites(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let end = end.min(clean.len());
    let clamp = rx(
        &[&cs(&format!(
            r"^([ \t]*)({IDENT})[ \t]*=[ \t]*([^;{{}}=\n]+);[ \t]*\n[ \t]*if[ \t]*\([ \t]*\2[ \t]*(>=|<=|==|!=|>|<)[ \t]*({NUMBER})[ \t]*\)\s*(\{{\s*)?\2[ \t]*=[ \t]*({NUMBER});(?(6)\s*\}})[ \t]*\n[ \t]*({IDENT}[ \t]*\(([^;{{}}\n]*)\));"
        ))],
        MULTILINE,
    );
    let plain = rx(&[&cs(&format!(r"{IDENT}\s*\(|\+\+|--"))], 0);
    let ct = &clean[..end];
    let mut result: Vec<Text> = vec![];
    let (mut pos, mut adv) = (start, false);
    while let Some(hit) = clamp.search_from(ct, pos, adv) {
        adv = hit[0] == hit[1];
        pos = hit[1].unwrap();
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let local = g(ct, &hit, 2);
        let value = strip(&source[hit[6].unwrap()..hit[7].unwrap()]).to_vec();
        let read = rx(&[&cs(r"(?<![\w.>])"), local, &cs(r"\b")], 0);
        let args = g(ct, &hit, 9);
        if plain.search(&value, 0).is_some() || read.search(&value, 0).is_some() || read.find_all(args).len() != 1 {
            continue;
        }
        if rx(&[&cs(r"(?:^|,)[ \t]*"), local, &cs(r"[ \t]*(?:,|$)")], 0).search(args, 0).is_none() {
            continue;
        }
        if let Some(later) = read.search(ct, he) {
            let ls = later[0].unwrap();
            if rx(&[local, &cs(r"[ \t]*=(?!=)")], 0).match_at(&clean[ls..], 0).is_none() {
                continue;
            }
        }
        let indent = g(ct, &hit, 1).to_vec();
        let inner = cat(&[&indent, &cs("    ")]);
        let call = source[hit[16].unwrap()..hit[17].unwrap()].to_vec();
        let offset = hit[18].unwrap() - hit[16].unwrap();
        let at = read.search(args, 0).unwrap();
        let (lo, hi) = (offset + at[0].unwrap(), offset + at[1].unwrap());
        let made = |argument: &[char]| cat(&[&call[..lo], argument, &call[hi..], &cs(";")]);
        let simple = rx(&[&cs(r"[\w.>\[\]-]+")], 0).match_at(&value, 0).is_some_and(|m| m[1] == Some(value.len()));
        let tested: Text = if simple { value.clone() } else { cat(&[&cs("("), &value, &cs(")")]) };
        let op: String = g(ct, &hit, 4).iter().collect();
        let limit = g(ct, &hit, 5).to_vec();
        let other = g(ct, &hit, 7).to_vec();
        let opp = cs(opposite(&op));
        for (test, first, second) in [
            (cat(&[&tested, &cs(" "), &opp, &cs(" "), &limit]), value.clone(), other.clone()),
            (cat(&[&tested, &cs(" "), &cs(&op), &cs(" "), &limit]), other.clone(), value.clone()),
        ] {
            let split = cat(&[
                &indent, &cs("if ("), &test, &cs(") {\n"), &inner, &made(&first), &cs("\n"), &indent, &cs("} else {\n"),
                &inner, &made(&second), &cs("\n"), &indent, &cs("}"),
            ]);
            let text = cat(&[&source[..hs], &split, &source[he..]]);
            if !result.contains(&text) {
                result.push(text);
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    rewrites(source, name).into_iter().map(|t| (cs("clamp_call_arms"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_call_arms.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "clamp_call_arms.rewrites" => Some(list(&rewrites(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _e(x: &[char]) -> Text {
    escape(x)
}
