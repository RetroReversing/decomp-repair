//! float_negation_cast_order.py: `-p->y / 1.8f` as `-(f32) p->y / 1.8f`, and back.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, re, slice, splice, Edit};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "float_negation_cast_order";
const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let cast = if re(r"\bf32\b").search(clean, 0).is_some() { "f32" } else { "float" };
    let access = format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^][;]*\])*");
    let unary = r"(?:(?<=[=(,?:+*/])|(?<=\breturn))(\s*)";
    let float = r"(?:[0-9]+\.[0-9]*(?:[eE][-+]?[0-9]+)?[fF]?)";
    let plain = re(&format!(r"{unary}-({access})(?=\s*[*/]\s*{float})"));
    let inner = re(&format!(r"{unary}-\s*\(\s*(?:f32|float)\s*\)\s*({access})"));
    let outer = re(&format!(r"{unary}\(\s*(?:f32|float)\s*\)\s*-\s*({access})"));

    let mut edits: Vec<Vec<Edit>> = vec![];
    for (pat, wrap_cast) in [(&plain, true), (&inner, false), (&outer, true)] {
        let mut sites: Vec<Edit> = vec![];
        for hit in finditer(pat, clean, part.opening, part.end) {
            let start = hit[3].unwrap();
            let end = hit[1].unwrap();
            let value = slice(source, hit[4].unwrap(), hit[5].unwrap());
            let mut rep = Vec::new();
            rep.push('-');
            if wrap_cast {
                rep.push('(');
                rep.extend(cast.chars());
                rep.extend([')', ' ']);
            }
            rep.extend_from_slice(value);
            sites.push((start, end, rep));
        }
        if sites.len() > 1 {
            edits.push(sites.clone());
        }
        for site in sites {
            edits.push(vec![site]);
        }
    }

    let mut result = vec![];
    for mut sites in edits {
        sites.reverse();
        result.push((cs(FAMILY), splice(source.to_vec(), &sites)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_negation_cast_order.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
