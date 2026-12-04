//! clamp_overshoot_subtract.py: a length clipped to a far edge, written as taking the overshoot off it.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

/// `pattern.finditer(text, pos, endpos)`.
fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name)`: `[(family, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let term = r"[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*";
    let clamp = rx(
        &[
            &cs(r"(?<![\w.>])if \(([^;{}]*?)\)\s*\{?\s*(("),
            &cs(term),
            &cs(r") = ("),
            &cs(term),
            &cs(r") - ("),
            &cs(term),
            &cs(r");)"),
        ],
        0,
    );
    // groups: 1 test, 2 set, 3 l, 4 m, 5 p
    let strip_cast = rx(&[&cs(r"\((?:unsigned |signed )?(?:char|short|int|long|[su](?:8|16|32))\)")], 0);
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for f in finditer(&clamp, &clean, s0, s1) {
        let (test_raw, length, limit, start) = (grp(&clean, &f, 1), grp(&clean, &f, 3), grp(&clean, &f, 4), grp(&clean, &f, 5));
        let mut test: Text = vec![];
        let mut at = 0;
        for m in strip_cast.find_all(test_raw) {
            test.extend_from_slice(&test_raw[at..m[0].unwrap()]);
            at = m[1].unwrap();
        }
        test.extend_from_slice(&test_raw[at..]);
        if length == limit || length == start || limit == start {
            continue;
        }
        let want = squeeze(&test);
        let mut found = false;
        for total in [cat(&[start, &cs(" + "), length]), cat(&[length, &cs(" + "), start])] {
            for (op, flipped) in [(">", "<"), (">=", "<=")] {
                if want == cat(&[&total, &cs(" "), &cs(op), &cs(" "), limit])
                    || want == cat(&[limit, &cs(" "), &cs(flipped), &cs(" "), &total])
                {
                    found = true;
                }
            }
        }
        if found {
            sites.push((f[4].unwrap(), f[5].unwrap(), cat(&[length, &cs(" -= "), start, &cs(" + "), length, &cs(" - "), limit, &cs(";")])));
        }
    }
    sites.truncate(8);
    let write = |chosen: &[(usize, usize, Text)]| -> (Text, Text) {
        let mut text = source.to_vec();
        for (b, e, new) in chosen.iter().rev() {
            let (b, e) = ((*b).min(text.len()), (*e).min(text.len()));
            let mut t2 = text[..b].to_vec();
            t2.extend_from_slice(new);
            t2.extend_from_slice(&text[e..]);
            text = t2;
        }
        (cs("clamp_overshoot_subtract"), text)
    };
    if sites.is_empty() {
        return vec![];
    }
    let mut result = vec![write(&sites)];
    if sites.len() > 1 {
        for s in &sites {
            result.push(write(std::slice::from_ref(s)));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_overshoot_subtract.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
