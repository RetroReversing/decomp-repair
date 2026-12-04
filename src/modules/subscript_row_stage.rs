//! subscript_row_stage.py: a table subscript's row product staged in a local inside the subscript.
use super::csource::{blank, find};
use super::{cs, rx};

type Text = Vec<char>;

const FAMILY: &str = "subscript_row_stage";
const LIMIT: usize = 8;

fn span_of(c: &[Option<usize>], n: usize) -> (usize, usize) {
    (c[2 * n].unwrap(), c[2 * n + 1].unwrap())
}

fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    if lo >= hi {
        return -1;
    }
    (lo..hi).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn word_in(re: &crate::pyre::Regex, t: &[char]) -> bool {
    re.search(t, 0).is_some()
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening = match (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return vec![],
    };
    if word_in(&rx(&[&cs(r"\b(?:asm|__asm__)\b")], 0), &clean[span.0..span.1]) {
        return vec![];
    }
    let atom = r"[A-Za-z_]\w*(?:(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)|\[\s*\w+\s*\])*";
    let konst = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
    let sub = rx(&[&cs(&format!(r"\[\s*((?:{atom}\s*\*\s*{konst})|(?:{konst}\s*\*\s*{atom}))\s*\+\s*({atom})\s*\]"))], 0);
    // sites: (product start, product end, statement start)
    let limited = &clean[..span.1];
    let mut sites: Vec<(usize, usize, isize)> = vec![];
    let mut pos = opening;
    while let Some(m) = sub.search(limited, pos) {
        let (a, b) = span_of(&m, 1);
        let st = [';', '{', '}'].iter().map(|&c| rfind_in(&clean, c, opening, m[0].unwrap())).max().unwrap();
        sites.push((a, b, st));
        pos = m[1].unwrap();
    }
    sites.truncate(LIMIT);
    if sites.is_empty() {
        return vec![];
    }
    let src_s: Text = source.to_vec();
    let mut local = cs("row_term");
    let mut number = 2;
    loop {
        let l: String = local.iter().collect();
        if rx(&[&cs(&format!(r"\b{l}\b"))], 0).search(&src_s, 0).is_none() {
            break;
        }
        local = cs(&format!("row_term{number}"));
        number += 1;
    }
    let mut groups: Vec<Vec<(usize, usize, isize)>> = sites.iter().map(|s| vec![*s]).collect();
    let mut together: Vec<(usize, usize, isize)> = vec![];
    for site in sites.iter().rev() {
        match together.iter().position(|t| t.2 == site.2) {
            Some(i) => together[i] = *site,
            None => together.push(*site),
        }
    }
    together.reverse();
    if together.len() > 1 {
        groups.push(together);
    }
    let apply = |group: &[(usize, usize, isize)]| -> Text {
        let mut text = source.to_vec();
        for &(start, end, _) in group.iter().rev() {
            let mut n: Text = text[..start].to_vec();
            n.push('(');
            n.extend_from_slice(&local);
            n.extend(cs(" = "));
            n.extend_from_slice(&text[start..end]);
            n.push(')');
            n.extend_from_slice(&text[end..]);
            text = n;
        }
        let mut n: Text = text[..opening + 1].to_vec();
        n.extend(cs("\n    s32 "));
        n.extend_from_slice(&local);
        n.push(';');
        n.extend_from_slice(&text[opening + 1..]);
        n
    };
    groups.iter().map(|g| (cs(FAMILY), apply(g))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "subscript_row_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
