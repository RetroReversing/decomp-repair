//! sign_bias_shift_divide.py: the compiler's own sign-bias form of a signed halving, written back as the signed division.
//! `variants` answers `None` ("keep the Python") where `int(text, 0)` raises (a leading-zero decimal shift width).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, span, Edit};
use super::wave3_m_util::{int0, lstrip, strip};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "sign_bias_shift_divide";
const LIMIT: usize = 8;

fn atom() -> String {
    format!(r"{IDENT}(?:\s*(?:\[[^\[\]()]*\]|\.\s*{IDENT}|->\s*{IDENT}))*")
}

fn named<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> Option<&'a [char]> {
    let k = r.names[n];
    m[2 * k].map(|a| &t[a..m[2 * k + 1].unwrap()])
}

fn ng<'a>(r: &Regex, t: &'a [char], m: &[Option<usize>], n: &str) -> &'a [char] {
    named(r, t, m, n).unwrap()
}

/// `re.sub(r'\s+', '', text)`.
fn squeeze(text: &[char]) -> Text {
    text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `' '.join(text.split())`.
fn collapse(text: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in text.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_same(a, b)`.
fn same(a: &[char], b: &[char]) -> bool {
    let strip_parens = |t: Text| -> Text {
        let s = t.iter().position(|&c| c != '(' && c != ')').unwrap_or(t.len());
        let e = t.iter().rposition(|&c| c != '(' && c != ')').map_or(s, |p| p + 1);
        t[s..e.max(s)].to_vec()
    };
    strip_parens(squeeze(a)) == strip_parens(squeeze(b))
}

/// `_binds_alike(clean, start, end)`.
fn binds_alike(clean: &[char], start: usize, end: usize) -> bool {
    let before = rstrip(&clean[..start]);
    let after = lstrip(&clean[end..]);
    if !before.is_empty() {
        let tail = &before[before.len().saturating_sub(8)..];
        let lower = re(r"(?:[(\[,;{}?:=^|]|&&|\|\||(?<!&)&|(?<![<>])[<>]|\breturn)$");
        if lower.search(tail, 0).is_none() {
            return false;
        }
    }
    after.is_empty() || (!"*/%+-.[(".contains(after[0]) && !(after.len() >= 2 && after[0] == '-' && after[1] == '>'))
}

fn quotient_text(k: u128) -> String {
    let divisor = 1u128 << k;
    if divisor > 0x10 { format!("{divisor:#x}") } else { divisor.to_string() }
}

fn st(t: &str) -> Text {
    t.chars().collect()
}

/// `_narrow_text(hit, h)`: `Err` where Python raises.
fn narrow_text(c: &[char], k_text: &[char], h: &[char]) -> Result<Option<Text>, ()> {
    let k = int0(k_text).map_err(|_| ())?;
    let Some(k) = k.filter(|k| (1..=30).contains(k)) else { return Ok(None) };
    let mut out = st(&format!("({}) ", c.iter().collect::<String>()));
    out.extend(collapse(h));
    out.extend(st(&format!(" / {}", quotient_text(k))));
    Ok(Some(out))
}

fn sites(part: &super::integer_repair_support::View) -> Result<Vec<Edit>, ()> {
    let clean = &part.clean;
    let a = atom();
    let sign = r"(?:0[xX]1[fF]|31)";
    let unsigned = r"\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)\s*";
    let bias = |n: &str| format!(r"\(\s*{unsigned}(?P<{n}>{a}|\(\s*{a}\s*\))\s*>>\s*{sign}\s*\)");
    let shape = re(&format!(
        r"(?P<cast>\(\s*s32\s*\)\s*)?\(\s*(?:(?P<x1>{a})\s*\+\s*{}|{}\s*\+\s*(?P<x2>{a}))\s*\)\s*>>\s*(?P<k>0[xX][0-9a-fA-F]+|\d+)",
        bias("b1"),
        bias("b2")
    ));
    let mut found = vec![];
    for hit in finditer(&shape, clean, part.opening + 1, part.end - 1) {
        let (x, b) = match named(&shape, clean, &hit, "x1") {
            Some(x1) if !x1.is_empty() => (x1, ng(&shape, clean, &hit, "b1")),
            _ => (ng(&shape, clean, &hit, "x2"), ng(&shape, clean, &hit, "b2")),
        };
        if !same(x, b) || re(r"\+\+|--|=").search(x, 0).is_some() {
            continue;
        }
        let k = int0(ng(&shape, clean, &hit, "k")).map_err(|_| ())?;
        let Some(k) = k.filter(|k| (1..=30).contains(k)) else { continue };
        let (hs, he) = span(&hit, 0);
        if !binds_alike(clean, hs, he) {
            continue;
        }
        let cast = if named(&shape, clean, &hit, "cast").is_some_and(|c| !c.is_empty()) { "(s32) " } else { "" };
        let mut text = st(cast);
        text.extend(collapse(x));
        text.extend(st(&format!(" / {}", quotient_text(k))));
        found.push((hs, he, text));
    }
    Ok(found)
}

fn bias_text(n: &str, a: &str) -> String {
    format!(
        r"\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)\s*\(\s*(?P<h{n}>{a})\s*<<\s*(?P<s{n}>0[xX]1[08]|16|24)\s*\)\s*>>\s*(?:0[xX]1[fF]|31)"
    )
}

fn sum_text(t: &str, a: &str) -> String {
    format!(
        r"\(\s*s32\s*\)\s*\(\s*\(\s*(?P<c>s16|s8)\s*\)\s*(?P<x>{a})\s*\+\s*(?P<t>{t})\s*\)\s*>>\s*(?P<k>0[xX][0-9a-fA-F]+|\d+)"
    )
}

fn shift_ok(c: &[char], sh: &[char]) -> bool {
    let sh: String = sh.iter().collect();
    match c.iter().collect::<String>().as_str() {
        "s16" => sh == "0x10" || sh == "16",
        "s8" => sh == "0x18" || sh == "24",
        _ => false,
    }
}

fn narrow_sites(part: &super::integer_repair_support::View) -> Result<Vec<Edit>, ()> {
    let clean = &part.clean;
    let a = atom();
    let statement = re(&format!(
        r"(?P<tv>{IDENT})\s*=\s*{}\s*;\s*(?P<lead>{IDENT}\s*=\s*(?:\(\s*(?:u16|s16|s32|u32|s8|u8)\s*\)\s*)?)\(?\s*{}\s*\)?\s*;",
        bias_text("", &a),
        sum_text(IDENT, &a)
    ));
    let inline = re(&sum_text(&format!(r"\(\s*{}\s*\)", bias_text("2", &a)), &a));
    let mut found = vec![];
    for hit in finditer(&statement, clean, part.opening + 1, part.end - 1) {
        let (h, x, c) = (ng(&statement, clean, &hit, "h"), ng(&statement, clean, &hit, "x"), ng(&statement, clean, &hit, "c"));
        if !same(h, x) || !shift_ok(c, ng(&statement, clean, &hit, "s")) {
            continue;
        }
        if squeeze(ng(&statement, clean, &hit, "t")) != squeeze(ng(&statement, clean, &hit, "tv")) {
            continue;
        }
        let Some(quotient) = narrow_text(c, ng(&statement, clean, &hit, "k"), x)? else { continue };
        let lead = rstrip(ng(&statement, clean, &hit, "lead"));
        let mut text = lead.to_vec();
        if lead.last() == Some(&')') {
            text.extend(st(" ("));
            text.extend(quotient);
            text.extend(st(");"));
        } else {
            text.push(' ');
            text.extend(quotient);
            text.push(';');
        }
        let (hs, he) = span(&hit, 0);
        found.push((hs, he, text));
    }
    for hit in finditer(&inline, clean, part.opening + 1, part.end - 1) {
        let (h, x, c) = (ng(&inline, clean, &hit, "h2"), ng(&inline, clean, &hit, "x"), ng(&inline, clean, &hit, "c"));
        if !(same(h, x) && shift_ok(c, ng(&inline, clean, &hit, "s2"))) {
            continue;
        }
        if let Some(quotient) = narrow_text(c, ng(&inline, clean, &hit, "k"), x)? {
            let (hs, he) = span(&hit, 0);
            found.push((hs, he, quotient));
        }
    }
    Ok(found)
}

/// `variants(source, name)`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() {
        return Some(vec![]);
    }
    let mut edits = sites(&part).ok()?;
    edits.extend(narrow_sites(&part).ok()?);
    edits.truncate(LIMIT);
    if edits.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = edits.iter().map(|one| edit(source, std::slice::from_ref(one))).collect();
    if edits.len() > 1 {
        out.push(edit(source, &edits));
    }
    let mut seen: Vec<Text> = vec![];
    for child in out {
        if !seen.contains(&child) {
            seen.push(child);
        }
    }
    Some(seen.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sign_bias_shift_divide.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        },
        _ => None,
    }
}
