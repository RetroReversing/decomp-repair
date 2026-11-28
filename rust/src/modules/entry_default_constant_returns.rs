//! entry_default_constant_returns.py: a result set to a constant in a branch, with its default kept in a second,
//! never-read local: explicit returns. `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re_m, slice, span, splice, Edit};
use super::{cs, escape, rx};

const FAMILY: &str = "entry_default_constant_returns";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const DECL: (&str, &str) =
    (r"(?m)^[ \t]*(?:register\s+)?(?:[A-Za-z_]\w*[ \t]+)+\**[ \t]*", r"[ \t]*;[ \t]*\n");

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_line(body, name, _DECL)`.
fn decl_line(body: &[char], name: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(DECL.0), &escape(name), &cs(DECL.1)], 0).search(body, 0)
}

fn mentions(body: &[char], name: &[char]) -> usize {
    let r = rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0);
    finditer(&r, body, 0, body.len()).len()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let tail_re = re_m(&format!(r"^([ \t]*)return\s+({IDENT})\s*;[ \t]*\n?\s*\}}\s*$"));
    let Some(tail) = tail_re.search(body, 0) else { return vec![] };
    let var = group(body, &tail, 2).to_vec();
    let (tail_start, tail_end) = span(&tail, 0);
    let uses = mentions(body, &var);
    let assign_re = rx(&[&cs(r"(?m)^([ \t]*)"), &escape(&var), &cs(r"\s*=\s*("), &cs(NUMBER), &cs(r")\s*;[ \t]*\n")], 0);
    let assigns = finditer(&assign_re, body, 0, body.len());
    let declared = decl_line(body, &var);
    let Some(declared) = declared else { return vec![] };
    if assigns.is_empty() || uses != assigns.len() + 2 {
        return vec![];
    }
    let only_braces = re_m(r"(?:\s*\})+\s*");
    for m in &assigns {
        let rest = slice(body, span(m, 0).1, tail_start);
        match only_braces.match_at(rest, 0) {
            Some(r) if r[1] == Some(rest.len()) => {}
            _ => return vec![],
        }
    }
    let top = re_m(&format!(r"^[ \t]{{1,8}}({IDENT})\s*=\s*({NUMBER})\s*;[ \t]*\n"));
    let head = slice(body, 0, tail_start);
    let mut found = vec![];
    for m in finditer(&top, head, 0, head.len()) {
        let other = group(head, &m, 1);
        if other == var.as_slice() {
            continue;
        }
        let count = mentions(body, other);
        if let Some(decl) = decl_line(body, other) {
            if count == 2 && decl[0].unwrap() < span(&m, 0).0 {
                found.push((m, decl));
            }
        }
    }
    if found.len() != 1 {
        return vec![];
    }
    let (entry, entry_decl) = &found[0];
    let default = group(head, entry, 2);
    let fin = join(&[group(body, &tail, 1), &cs("return "), default, &cs(";\n}")]);
    let mut pieces: Vec<Edit> = vec![(opening + tail_start, opening + tail_end, fin)];
    for m in &assigns {
        let (a, b) = span(m, 0);
        pieces.push((opening + a, opening + b, join(&[group(body, m, 1), &cs("return "), group(body, m, 2), &cs(";\n")])));
    }
    let (es, ee) = span(entry, 0);
    pieces.push((opening + es, opening + ee, vec![]));
    pieces.push((opening + entry_decl[0].unwrap(), opening + entry_decl[1].unwrap(), vec![]));
    pieces.push((opening + declared[0].unwrap(), opening + declared[1].unwrap(), vec![]));
    pieces.sort();
    pieces.reverse();
    let out = splice(source.to_vec(), &pieces);
    if out != source { vec![(FAMILY.to_string(), out)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_default_constant_returns.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
