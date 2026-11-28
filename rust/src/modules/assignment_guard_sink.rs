//! assignment_guard_sink.py: an assignment sunk past the guard that follows it, to the end of its block.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use super::{cs, escape};


type Text = Vec<char>;
const LIMIT: usize = 6;

/// `re.search(r'[ \t]*$', tail)[0]`: the run of blanks at the end of `tail`, or the one before a final newline (`$`
/// also matches before it, and the leftmost start wins).
fn trailing_blanks(tail: &[char]) -> usize {
    let end = if tail.last() == Some(&'\n') { tail.len() - 1 } else { tail.len() };
    tail[..end].iter().rev().take_while(|&&c| c == ' ' || c == '\t').count()
}

/// `variants(source, name)`: `[(family, new_source)]` without duplicates, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let assign = re(&format!(r"(?P<var>{IDENT})\s*=(?!=)\s*(?P<rhs>[\w\s.+\-]+|\(\(void\s*\*\)\s*0\)|NULL)\s*;"));
    let (guard_re, body_re, else_re, close_re) = (re(r"\s*if\s*\("), re(r"\s*\{"), re(r"\s*else\b"), re(r"\s*\}"));
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let var = group(clean, &hit, 1);
        // `clean[:start].rstrip()[-1:] not in ';{}'`: the empty string is "in" every string
        if let Some(&c) = rstrip(slice(clean, 0, hs)).last() {
            if !(c == ';' || c == '{' || c == '}') {
                continue;
            }
        }
        if var == cs("return").as_slice() || var == cs("else").as_slice() {
            continue;
        }
        let Some(guard) = guard_re.match_at(clean, he) else { continue };
        let opening = guard[1].unwrap() - 1;
        let Some(condition) = close_paren(clean, opening) else { continue };
        let Some(body) = body_re.match_at(clean, condition) else { continue };
        let Some(stop) = close(clean, body[1].unwrap() - 1, '{', '}') else { continue };
        if else_re.match_at(slice(clean, stop, stop + 8), 0).is_some() || close_re.match_at(clean, stop).is_none() {
            continue;
        }
        let inside = slice(clean, opening, stop);
        let esc: String = escape(var).iter().collect();
        if re(&format!(r"\b{esc}\b")).search(inside, 0).is_some() || re(r"\bcontinue\b").search(inside, 0).is_none() {
            continue;
        }
        let tail = slice(clean, 0, hs);
        let indent_len = trailing_blanks(tail);
        let indent: Text = tail[tail.len() - indent_len - (tail.last() == Some(&'\n')) as usize..][..indent_len].to_vec();
        let line = slice(source, hs, he);
        let cut = he + (clean.get(he) == Some(&'\n')) as usize;
        let start = hs - indent_len;
        let mut insertion = vec!['\n'];
        insertion.extend_from_slice(&indent);
        insertion.extend_from_slice(line);
        let item = (cs("assignment_guard_sink"), edit(source, &[(start, cut, vec![]), (stop, stop, insertion)]));
        if !result.contains(&item) {
            result.push(item);
        }
    }

    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assignment_guard_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
