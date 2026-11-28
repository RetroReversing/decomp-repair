//! cursor_join_word_arms.py: a display-list command's second word that m2c moved to a join, written back into each arm
//! through that arm's pointer (`v = X;` becomes the store `T + N` = X through the pointer that took the command).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, slice, span, IDENT};

type Text = Vec<char>;

const FAMILY: &str = "cursor_join_word_arms";
const LIMIT: usize = 4;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `int(text, 0)` for `\d+` or `0x...` text: `None` when Python raises (`010`) or the value does not fit.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, header='')`: one child per joined value, at most 4. `None` (left to Python): an offset
/// literal Python's `int(x, 0)` rejects (`010`) or one beyond 128 bits.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let store_re = re(&format!(
        r"(\*\s*\(\s*[\w ]+\*+\s*\)\s*\(\s*\(\s*[\w ]+\*\s*\)\s*)\(?\s*\*\s*({IDENT})\s*\)?\s*(\+\s*(\d+|0x[0-9a-fA-F]+)\s*\))\s*=\s*({IDENT})\s*;"
    ));
    let taken_re = re(&format!(
        r"(?<![\w.>*])({IDENT})\s*=\s*\*\s*({IDENT})\s*;(?:\s*do\s*\{{)?\s*\*\s*\2\s*=\s*\1\s*\+\s*(\d+|0x[0-9a-fA-F]+)\s*;"
    ));
    let mut stores: Vec<(Text, Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&store_re, clean, part.opening + 1, part.end) {
        let value = group(clean, &hit, 5).to_vec();
        match stores.iter_mut().find(|(k, _)| *k == value) {
            Some((_, v)) => v.push(hit),
            None => stores.push((value, vec![hit])),
        }
    }
    let body = part.body();
    let mut children: Vec<(String, Text)> = vec![];
    for (value, joined) in &stores {
        let v: String = value.iter().collect();
        let upto = &clean[..part.end.min(clean.len())];
        let writes: Vec<_> = re(&format!(r"(?<![\w.>*]){v}\s*=(?!=)\s*([^;]+);"))
            .find_all(upto)
            .into_iter()
            .filter(|w| span(w, 0).0 > part.opening)
            .collect();
        let uses = re(&format!(r"(?<![\w.>]){v}\b")).find_all(body).len();
        let declared = re(&format!(r"\*\s*{v}\s*;|\b[su](?:8|16|32)\s+{v}\s*;")).find_all(body).len();
        if writes.len() < 2 || uses != writes.len() + joined.len() + declared {
            continue;
        }
        let mut changes: Vec<(usize, usize, Text)> = joined.iter().map(|h| (span(h, 0).0, span(h, 0).1, vec![])).collect();
        let mut broke = false;
        for write in &writes {
            let (w0, w1) = span(write, 0);
            let Some(store) = joined.iter().find(|h| span(h, 0).0 > w0) else {
                broke = true;
                break;
            };
            let floor = joined.iter().map(|h| span(h, 0).1).filter(|&e| e <= w0).max().unwrap_or(part.opening);
            let taken: Vec<_> = finditer(&taken_re, clean, floor, w0)
                .into_iter()
                .filter(|t| group(clean, t, 2) == group(clean, store, 2))
                .collect();
            let Some(last) = taken.last() else {
                broke = true;
                break;
            };
            let at = int0(group(clean, store, 4))?;
            let size = int0(group(clean, last, 3))?;
            if at >= size {
                broke = true;
                break;
            }
            let lhs = slice(source, span(store, 1).0, span(store, 1).1);
            let offset = slice(source, span(store, 3).0, span(store, 3).1);
            let right = slice(source, span(write, 1).0, span(write, 1).1);
            let local: String = group(clean, last, 1).iter().collect();
            let mut rep = lhs.to_vec();
            rep.extend(chars(&format!("{local} ")));
            rep.extend_from_slice(offset);
            rep.extend(chars(" = "));
            rep.extend_from_slice(right);
            rep.extend(chars(";"));
            changes.push((w0, w1, rep));
        }
        if !broke {
            children.push((FAMILY.to_string(), edit(source, &changes)));
        }
    }
    children.truncate(LIMIT);
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_join_word_arms.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| {
            list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))
        })),
        _ => None,
    }
}
