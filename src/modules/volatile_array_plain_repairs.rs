//! volatile_array_plain_repairs.py: a global array declared `volatile` that the function only indexes, as the plain array.
use super::cs;
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, slice, slice_from};

const FAMILY: &str = "volatile_array_plain";
const FAMILY_ALL: &str = "volatile_array_plain_all";
const LIMIT: usize = 6;

/// `_only_indexed(body, glob)`.
fn only_indexed(body: &[char], glob: &[char]) -> bool {
    let g = escape(glob).iter().collect::<String>();
    for hit in finditer(&re(&format!(r"(?<![\w.]){g}\b")), body, 0, body.len()) {
        if lstrip(slice_from(body, hit[1].unwrap())).first() != Some(&'[') {
            return false;
        }
    }
    re(&format!(r"(?&)\s*{g}\b")).search(body, 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let declaration = re_m(&format!(
        r"^([ \t]*extern[ \t]+)(?:volatile[ \t]+(?P<type>[A-Za-z_][\w \t\*]*?)|(?P<type2>[A-Za-z_][\w \t\*]*?)[ \t]+volatile)[ \t]+({IDENT})[ \t]*\[([^\]]*)\][ \t]*;"
    ));
    let mut found: Vec<(usize, usize, Vec<char>)> = vec![];
    for decl in finditer(&declaration, clean, 0, part.opening) {
        let glob = group(clean, &decl, 4);
        let g = escape(glob).iter().collect::<String>();
        if re(&format!(r"(?<![\w.]){g}\b")).search(body, 0).is_none() || !only_indexed(body, glob) {
            continue;
        }
        let kind = if decl[4].is_some() { group(clean, &decl, 2) } else { group(clean, &decl, 3) };
        let mut text = group(clean, &decl, 1).to_vec();
        text.extend_from_slice(strip(kind));
        text.push(' ');
        text.extend_from_slice(glob);
        text.push('[');
        text.extend_from_slice(group(clean, &decl, 5));
        text.extend(cs("];"));
        found.push((decl[0].unwrap(), decl[1].unwrap(), text));
    }
    found.truncate(LIMIT);
    let mut out: Vec<(Vec<char>, Vec<char>)> =
        found.iter().map(|(a, b, t)| (cs(FAMILY), edit(source, &[(*a, *b, t.clone())]))).collect();
    if found.len() > 1 {
        let edits: Vec<_> = found.iter().map(|(a, b, t)| (*a, *b, t.clone())).collect();
        out.push((cs(FAMILY_ALL), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_array_plain_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
