//! load_sum_split.py: a field read plus an offset, `V = L + R;`, written as the load and then `V += R;`.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::{py_isspace, top_offsets};

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 8;

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}
fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{p})\Z"), 0).match_at(t, 0).is_some()
}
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
fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    let (a, b) = g(m, k);
    &t[a..b]
}
fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |i| i + 1);
    &t[a..b]
}
fn rstrip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |i| i + 1);
    &t[..b]
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn has(p: &str, f: u32, t: &[char]) -> bool {
    re(p, f).search(t, 0).is_some()
}

/// `_top_plus`: offset of the last `+` outside every bracket that is not part of `++` or `+=`, or -1.
fn top_plus(t: &[char]) -> isize {
    let mut found = -1;
    for at in top_offsets(t, &['+'], 2).unwrap() {
        let prev = at > 0 && t[at - 1] == '+';
        let next = t.get(at + 1).copied();
        if !prev && next != Some('+') && next != Some('=') {
            found = at as isize;
        }
    }
    found
}

type Site = (usize, usize, Text, Text, Text, Text);

fn sites(source: &[char], clean: &[char], opening: usize, closing: usize) -> Vec<Site> {
    let statement = re(&format!(r"^([ \t]*)({ID}) = ([^;{{}}\n]+);"), MULTILINE);
    let pair = re(
        &format!(r"^([ \t]*)({ID}) = ([^;{{}}\n]+);[ \t]*\n?[ \t]*({ID}) = (\2) \+ ({ID}|\d+|0[xX][0-9A-Fa-f]+);"),
        MULTILINE,
    );
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(", 0);
    let mut out: Vec<Site> = vec![];
    for m in finditer(&statement, clean, opening, closing) {
        let (var, rhs) = (gt(clean, &m, 2), gt(clean, &m, 3));
        let at = top_plus(rhs);
        if at <= 0 {
            continue;
        }
        let at = at as usize;
        let (left, right) = (strip(&rhs[..at]), strip(&rhs[at + 1..]));
        let v: String = var.iter().collect();
        if !(has(r"->|^\*", 0, left) && fullmatch(&format!(r"{ID}|\d+|0[xX][0-9A-Fa-f]+"), right)) {
            continue;
        }
        if has(&format!(r"\b{v}\b"), 0, left) || right == var || effect.search(left, 0).is_some() {
            continue;
        }
        if !has(
            &format!(r"^[ \t]*(?:(?:unsigned|signed|register)\s+)*{ID}(?:\s+|\s*\*+\s*){v}\s*;"),
            MULTILINE,
            &clean[opening..closing],
        ) {
            continue;
        }
        let s3 = g(&m, 3).0;
        out.push((g(&m, 2).0, m[1].unwrap(), gt(clean, &m, 1).to_vec(), var.to_vec(), rstrip(&source[s3..s3 + at]).to_vec(), right.to_vec()));
    }
    for m in finditer(&pair, clean, opening, closing) {
        let (first, load, var, right) = (gt(clean, &m, 2), gt(clean, &m, 3), gt(clean, &m, 4), gt(clean, &m, 6));
        let v: String = var.iter().collect();
        let f: String = first.iter().collect();
        if first == var || !has(r"->|^\s*\*", 0, load) || effect.search(load, 0).is_some() || has(&format!(r"\b{v}\b"), 0, load) {
            continue;
        }
        let after = &clean[m[1].unwrap()..closing];
        if let Some(a) = re(&format!(r"(?<![\w.>]){f}\b"), 0).search(after, 0) {
            if re(r"\s*=(?!=)", 0).match_at(&after[a[1].unwrap()..], 0).is_none() {
                continue;
            }
        }
        let (s3, e3) = g(&m, 3);
        out.push((g(&m, 2).0, m[1].unwrap(), gt(clean, &m, 1).to_vec(), var.to_vec(), strip(&source[s3..e3]).to_vec(), right.to_vec()));
    }
    out
}

/// `variants(source, name, arch='mips')`: `[(family, source)]`; `arch` is None for Python's `None`.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<(Text, Text)> {
    if arch != Some(&cs("mips")[..]) {
        return vec![];
    }
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(o) = clean[s0.min(clean.len())..s1.min(clean.len())].iter().position(|&c| c == '{') else { return vec![] };
    let opening = s0 + o;
    let Some(closing) = clean[..s1.min(clean.len())].iter().rposition(|&c| c == '}') else { return vec![] };
    if closing < opening || has(r"^\s*#", MULTILINE, &clean[s0..s1.min(clean.len())]) {
        return vec![];
    }
    let found = sites(source, &clean, opening, closing);
    if found.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Site]| -> Text {
        let mut sorted: Vec<&Site> = chosen.to_vec();
        sorted.sort_by(|a, b| (a.0, a.1, &a.2, &a.3, &a.4, &a.5).cmp(&(b.0, b.1, &b.2, &b.3, &b.4, &b.5)));
        let mut new = source.to_vec();
        for (start, end, pad, var, load, right) in sorted.into_iter().rev() {
            let rep = cat(&[var, &cs(" = "), load, &cs(";\n"), pad, var, &cs(" += "), right, &cs(";")]);
            new = cat(&[&new[..(*start).min(new.len())], &rep, &new[(*end).min(new.len())..]]);
        }
        new
    };
    let mut groups: Vec<Vec<&Site>> = found.iter().map(|s| vec![s]).collect();
    if found.len() > 1 {
        groups.push(found.iter().collect());
    }
    let (mut out, mut seen): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![]);
    for grp in &groups {
        let new = build(grp);
        if new != source && !seen.contains(&new) {
            seen.push(new.clone());
            out.push((cs("load_sum_split"), new));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_sum_split.variants" => {
            let arch = a.get(2).map(|x| if *x == "none" { None } else { Some(text(x)) });
            let arch = arch.unwrap_or(Some(cs("mips")));
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref()), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
