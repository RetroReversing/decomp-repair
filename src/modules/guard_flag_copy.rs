//! guard_flag_copy.py: a flag tested by an early return, read into a byte local just before the test.
//! `None` (keep the Python): the function has no `{` inside its span (Python then slices from index -1).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const LIMIT: usize = 8;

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

fn pat(parts: &[&str]) -> Regex {
    rx(&parts.iter().map(|p| cs(p)).collect::<Vec<_>>().iter().map(|v| v.as_slice()).collect::<Vec<_>>(), 0)
}

/// `_boolean(body, flag)`: every write of the flag stores 0, 1 or a comparison.
fn boolean(body: &[char], flag: &str) -> bool {
    if pat(&[&format!(r"(?:\+\+|--|(?&))\s*{flag}\b|\b{flag}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)")]).search(body, 0).is_some() {
        return false;
    }
    let writes = pat(&[&format!(r"(?<![\w.>]){flag}\s*=(?!=)\s*([^;]*);")]).find_all(body);
    if writes.is_empty() {
        return false;
    }
    let comparison = pat(&[r"(?<![<>])(?:<=?|>=?)(?![<>])|[=!]=" ]);
    let bad = pat(&[r"[?&|+*]|(?<!-)-(?!>)"]);
    writes.iter().all(|w| {
        let value = grp(body, w, 1);
        let st: String = strip(value).iter().collect();
        st == "0" || st == "1" || (comparison.search(value, 0).is_some() && bad.search(value, 0).is_none())
    })
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let family = cs("guard_flag_copy");
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let opening = clean[span.0..span.1].iter().position(|&c| c == '{')? + span.0;
    let body = &clean[opening..span.1];
    let guard = rx(
        &[&cs(r"^([ \t]*)if \(([A-Za-z_]\w*)(?: != 0)?\)(?=[ \t\n]*\{?[ \t\n]*return\b[^;{}]*;)")],
        MULTILINE,
    );
    let limited = &clean[..span.1];
    // (match, flag, insertion point, indent)
    let mut guards: Vec<(Vec<Option<usize>>, Text, usize, Text)> = vec![];
    let mut pos = opening;
    while let Some(found) = guard.search_from(limited, pos, false) {
        pos = found[1].unwrap();
        let flag = grp(limited, &found, 2).to_vec();
        let f: String = flag.iter().collect();
        let declared = pat(&[&format!(r"(?m)^([ \t]+)(?:(?:unsigned|signed) )?[A-Za-z_]\w*[ \t]+{f}(?: = [01])?;\n")]).search(body, 0);
        if let Some(d) = declared {
            if boolean(body, &f) {
                let indent = grp(body, &d, 1).to_vec();
                guards.push((found, flag, opening + d[1].unwrap(), indent));
            }
        }
    }
    guards.truncate(LIMIT);
    let write = |chosen: &[&(Vec<Option<usize>>, Text, usize, Text)]| -> (Text, Text) {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut number = 0;
        for (found, flag, at, indent) in chosen {
            number += 1;
            let mut copy = join(&[flag, &cs(&format!("_test{number}"))]);
            while rx(&[&cs(r"\b"), &copy, &cs(r"\b")], 0).search(&clean, 0).is_some() {
                copy.push('_');
            }
            let fi = grp(&clean, found, 1);
            edits.push((*at, *at, join(&[indent, &cs("unsigned char "), &copy, &cs(";\n")])));
            edits.push((found[0].unwrap(), found[0].unwrap(), join(&[fi, &copy, &cs(" = "), flag, &cs(";\n")])));
            edits.push((found[4].unwrap(), found[5].unwrap(), copy));
        }
        edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        let mut text = source.to_vec();
        for (start, end, new) in edits {
            text = join(&[&text[..start], &new, &text[end..]]);
        }
        (family.clone(), text)
    };
    if guards.is_empty() {
        return Some(vec![]);
    }
    let all: Vec<&_> = guards.iter().collect();
    let mut result = vec![write(&all)];
    if guards.len() > 1 {
        for g in &guards {
            result.push(write(&[g]));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_flag_copy.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
