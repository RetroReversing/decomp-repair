//! paired_store_chain.py: two adjacent stores of one plain variable written as one chained assignment (`b = a = v;`).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `_target(text)`: a store target worth chaining: it dereferences or indexes something, and calls nothing.
fn target(call: &Regex, deref: &Regex, text: &[char]) -> bool {
    deref.search(text, 0).is_some() && call.search(text, 0).is_none() && !text.contains(&'=')
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let family = cs("paired_store_chain");
    let Some(span) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    let pair = rx(
        &[&cs(&format!(
            r"^([ \t]*)([^;{{}}\n=][^;{{}}\n]*?)\s=\s({IDENT});[ \t]*\n[ \t]*([^;{{}}\n=][^;{{}}\n]*?)\s=\s\3;[ \t]*\n"
        ))],
        MULTILINE,
    );
    let call = rx(&[&cs(&format!(r"\b(?!M2C_(?:FIELD|BITWISE)\b){IDENT}\s*\("))], 0);
    let deref = rx(&[&cs(r"[*\[]|->")], 0);
    let ident = rx(&[&cs(IDENT)], 0);
    let limited = &clean[..span.1];
    let mut pairs: Vec<Vec<Option<usize>>> = vec![];
    let mut position = span.0;
    while let Some(hit) = pair.search(limited, position) {
        let (first, value, second) = (grp(limited, &hit, 2), grp(limited, &hit, 3), grp(limited, &hit, 4));
        let p = hit[1].unwrap() as isize - 1 - second.len() as isize - value.len() as isize - 5;
        position = p.max(hit[0].unwrap() as isize + 1) as usize;
        let both = join(&[first, &cs(" "), second]);
        let named = ident.find_all(&both).iter().any(|m| &both[m[0].unwrap()..m[1].unwrap()] == value);
        if !csource::unbraced_body(limited, hit[0].unwrap()) && target(&call, &deref, first) && target(&call, &deref, second) && strip(first) != strip(second) && !named {
            pairs.push(hit);
        }
    }
    let mut chosen: Vec<&Vec<Option<usize>>> = vec![];
    let mut last = -1isize;
    for hit in &pairs {
        if hit[0].unwrap() as isize >= last {
            chosen.push(hit);
            last = hit[1].unwrap() as isize;
        }
    }
    if chosen.is_empty() {
        return vec![];
    }
    let write = |hits: &[&Vec<Option<usize>>]| -> Text {
        let (mut out, mut at) = (vec![], 0);
        for hit in hits {
            out.extend_from_slice(&source[at..hit[0].unwrap()]);
            out.extend(join(&[
                grp(&clean, hit, 1),
                strip(&source[hit[8].unwrap()..hit[9].unwrap()]),
                &cs(" = "),
                strip(&source[hit[4].unwrap()..hit[5].unwrap()]),
                &cs(" = "),
                &source[hit[6].unwrap()..hit[7].unwrap()],
                &cs(";\n"),
            ]));
            at = hit[1].unwrap();
        }
        out.extend_from_slice(&source[at..]);
        out
    };
    let mut texts: Vec<Text> = vec![write(&chosen)];
    if chosen.len() > 1 {
        for h in &chosen {
            texts.push(write(&[h]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in texts {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (family.clone(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "paired_store_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 *v) {\n    if (p)\n        v[0] = p;\n    v[1] = p;\n}\n";
        assert!(run_all(src).is_empty());
        assert_eq!(run_all(&src.replace("    if (p)\n", "")).len(), 1);
    }
}
