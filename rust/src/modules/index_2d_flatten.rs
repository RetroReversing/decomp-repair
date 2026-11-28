//! index_2d_flatten.py: a header-less `extern T NAME[][N];` read as `NAME[row][col]`, offered as the flat `NAME[col + row * N]`
//! in both operand orders. Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};

const FAMILY: &str = "index_2d_flatten";
const I: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

/// `_uses(clean, name, source, start)`: `(from, to, row, col)` of every `name[row][col]` after `start`, `None` when a use is another shape.
fn uses(clean: &[char], name: &[char], source: &[char], start: usize) -> Option<Vec<(usize, usize, Text, Text)>> {
    let mut found = vec![];
    let word = re(&format!(r"\b{}\b", escape(name).iter().collect::<String>()));
    let tail = slice(clean, start, clean.len());
    for hit in word.find_all(tail) {
        let at = start + hit[0].unwrap();
        let first = start + hit[1].unwrap();
        let row_end = if clean.get(first) == Some(&'[') { close(clean, first, '[', ']') } else { None };
        let col_end = match row_end {
            Some(r) if r != 0 && clean.get(r) == Some(&'[') => close(clean, r, '[', ']'),
            _ => None,
        };
        let (Some(r), Some(c)) = (row_end, col_end) else { return None };
        if c == 0 { return None; }
        found.push((at, c, strip(slice(source, first + 1, r - 1)).to_vec(), strip(slice(source, r + 1, c - 1)).to_vec()));
    }
    Some(found)
}

fn term(text: &[char]) -> Text {
    if re(&format!(r"^(?:{I}|\d+|0[xX][0-9A-Fa-f]+)\Z")).search(text, 0).is_some() { return text.to_vec(); }
    let mut o = vec!['('];
    o.extend_from_slice(text);
    o.push(')');
    o
}

fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `variants(source, name)` (`name` is unused by the Python too).
pub fn variants(source: &[char]) -> Vec<(String, Text)> {
    let clean = blank(source);
    let decl_re = re_m(&format!(
        r"^([ \t]*extern\s+(?:(?:volatile|const|unsigned|signed|struct)\s+)*{I}[ \t]+\**({I}))\[\]\[(0[xX][0-9A-Fa-f]+|\d+)\];"));
    let mut result = vec![];
    for decl in finditer(&decl_re, &clean, 0, clean.len()) {
        let table = group(&clean, &decl, 2).to_vec();
        let width = group(&clean, &decl, 3).to_vec();
        let Some(found) = uses(&clean, &table, source, decl[1].unwrap()) else { continue };
        let probe = join(&[&table, &cs("[")]);
        let has = |t: &[char]| t.windows(probe.len()).any(|w| w == &probe[..]);
        if found.is_empty() || found.iter().any(|(_, _, r, c)| has(&join(&[r, c]))) { continue; }
        for column_first in [true, false] {
            let mut text = source.to_vec();
            for (at, to, row, col) in found.iter().rev() {
                let scaled = join(&[&term(row), &cs(" * "), &width]);
                let index = if column_first { join(&[col, &cs(" + "), &scaled]) } else { join(&[&scaled, &cs(" + "), &term(col)]) };
                let piece = join(&[&table, &cs("["), &index, &cs("]")]);
                text = join(&[&text[..*at], &piece, &text[*to..]]);
            }
            let (ds, de) = span(&decl, 0);
            let (hs, _) = span(&decl, 1);
            let (ns, _) = span(&decl, 2);
            let flat = slice(source, hs, ns + table.len());
            text = join(&[&text[..ds], flat, &cs("[];"), &text[de..]]);
            result.push((FAMILY.to_string(), text));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_2d_flatten.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
