//! guarded_constant_ternary.py: `V = A; if (C) { V = B; }` written as `V = (C) ? B : A;`.
use super::q_util::*;
use super::{cs, rx};

const FAMILY: &str = "guarded_constant_ternary";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"\(?\s*-?\s*(?:0[xX][0-9a-fA-F]+[uUlL]*|\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\.\d+[fF]?|\d+[uUlLfF]*)\s*\)?";

fn condition_end(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for j in start..text.len() {
        if text[j] == '(' {
            depth += 1;
        } else if text[j] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(j + 1);
            }
        }
    }
    None
}

fn sites(source: &[char], name: &[char]) -> Vec<(usize, usize, Text)> {
    let Some(sp) = super::csource::find(source, name) else { return vec![] };
    let clean = super::csource::blank(source);
    let n: String = super::escape(name).iter().collect();
    let head = rx(&[&cs(&format!(r"\b{n}\s*\([^{{}};]*\)\s*\{{"))], 0);
    let Some(h) = head.search(&clean[sp.0..sp.1.min(clean.len())], 0) else { return vec![] };
    let span = (sp.0 + h[1].unwrap() - 1, sp.1);
    let hre = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=\s*(?P<a>{LITERAL})\s*;[ \t]*\n[ \t]*if\s*(?=\()"))], 0);
    let (ii, vi, ai) = (gi(&hre, "indent"), gi(&hre, "var"), gi(&hre, "a"));
    let mut out = vec![];
    for hit in finditer(&hre, &clean, span.0, span.1) {
        let var = grp(&clean, &hit, vi).unwrap();
        let Some(cend) = condition_end(&clean, hit[1].unwrap()) else { continue };
        let cond = strip(sl(source, hit[1].unwrap() + 1, cend - 1));
        let vs: String = var.iter().collect();
        if rx(&[&cs(r"\+\+|--|[^=!<>]=(?!=)")], 0).search(cond, 0).is_some() || rx(&[&cs(&format!(r"(?<![\w.>]){vs}\b"))], 0).search(cond, 0).is_some() {
            continue;
        }
        let body = rx(&[&cs(&format!(r"\s*(?:\{{\s*{vs}\s*=\s*(?P<b1>{LITERAL})\s*;\s*\}}|{vs}\s*=\s*(?P<b2>{LITERAL})\s*;)[ \t]*\n?"))], 0);
        let Some(m) = body.match_at(&clean, cend) else { continue };
        let (b1, b2) = (gi(&body, "b1"), gi(&body, "b2"));
        let mend = m[1].unwrap();
        if rx(&[&cs(r"\s*else\b")], 0).match_at(&clean[mend..], 0).is_some() {
            continue;
        }
        let b = strip(grp(&clean, &m, b1).or_else(|| grp(&clean, &m, b2)).unwrap());
        let t = cat(&[grp(&clean, &hit, ii).unwrap(), var, &cs(" = ("), cond, &cs(") ? "), b, &cs(" : "), strip(grp(&clean, &hit, ai).unwrap()), &cs(";\n")]);
        out.push((hit[0].unwrap(), mend, t));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let st = sites(source, name);
    let mut out = vec![];
    if st.len() > 1 {
        let mut all: Vec<&(usize, usize, Text)> = st.iter().collect();
        all.sort();
        all.reverse();
        let mut child = source.to_vec();
        for (a, b, t) in all {
            child = splice_py(&child, *a, *b, t);
        }
        out.push((cs(FAMILY), child));
    }
    for (a, b, t) in &st {
        out.push((cs(FAMILY), splice_py(source, *a, *b, t)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_constant_ternary.variants" => {
            if a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
