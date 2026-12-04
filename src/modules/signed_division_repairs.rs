//! signed_division_repairs.py: m2c's expansion of a signed division by a power of two, written back as `/` and `%`.
//! Complete for every argument except where the Python raises (`int('010', 0)`, a shift beyond 120, a literal beyond
//! 128 bits, an unclosed body after the addend edits): those answer `ni`.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{int0, sub};
use super::cs;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "signed_division";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";

fn g<'a>(t: &'a [char], c: &Caps, k: usize) -> &'a [char] { &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()] }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn txt(t: &[char]) -> String { t.iter().collect() }

/// `int(x, 0)`; `Err` when the Python raises or the value does not fit (the caller keeps the Python).
fn int(x: &[char]) -> R<u128> { int0(x)?.ok_or(()) }
/// `(1 << n) - 1` and the `0x{1<<n:X}` text, for a shift the Rust can hold.
fn power(n: u128) -> R<(u128, String)> {
    if n >= 120 { return Err(()); }
    Ok(((1u128 << n) - 1, format!("0x{:X}", 1u128 << n)))
}

fn shape() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*>>\s*({NUMBER})\s*;[ \t]*\n[ \t]*if\s*\(\s*\2\s*<\s*0\s*\)\s*\{{\s*\n[ \t]*\1\s*=\s*(?:\(\s*s32\s*\)\s*)?\(\s*\2\s*\+\s*({NUMBER})\s*\)\s*>>\s*\3\s*;\s*\n[ \t]*\}}[ \t]*\n"))
}
fn addend() -> crate::pyre::Regex {
    re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*(?:\+\s*({NUMBER}))?\s*;[ \t]*\n((?:[^\n;{{}}]*;[ \t]*\n){{0,8}}?)[ \t]*if\s*\(\s*\2\s*<\s*0\s*\)\s*\{{\s*\n[ \t]*\2\s*=\s*\3\s*\+\s*({NUMBER})\s*;\s*\n[ \t]*\}}[ \t]*\n[ \t]*({IDENT})\s*=\s*\2\s*>>\s*({NUMBER})\s*;[ \t]*\n"))
}
fn sign_fix() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*if\s*\(([^\n{{}}]*)\)\s*\{{\s*\n[ \t]*({IDENT})\s*\+=\s*({NUMBER})\s*;\s*\n[ \t]*\}}[ \t]*\n([^\n]*?)(?<![\w.>])\2\s*>>\s*({NUMBER})"))
}

fn opt<'a>(t: &'a [char], c: &Caps, k: usize) -> Option<&'a [char]> {
    match (c[2 * k], c[2 * k + 1]) { (Some(a), Some(b)) => Some(&t[a..b]), _ => None }
}

/// `_forms(source, clean, opening, end)`.
fn forms(source: &[char], clean: &[char], opening: usize, end: usize) -> R<Vec<(Text, Text)>> {
    let mut result = vec![];
    let mut text = source.to_vec();
    let mut hits = finditer(&addend(), clean, opening, end);
    hits.reverse();
    for hit in hits {
        let n = int(g(clean, &hit, 8))?;
        let a = match opt(clean, &hit, 4) { Some(a) if !a.is_empty() => int(a)?, _ => 0 };
        let (mask, hex) = power(n)?;
        let b = int(g(clean, &hit, 6))?;
        if b as i128 - a as i128 != mask as i128 { continue; }
        let v = g(clean, &hit, 2);
        let later = slice(clean, hit[1].unwrap(), end);
        let between = g(clean, &hit, 5);
        let vre = re(&format!(r"(?<![\w.>]){}\b", txt(v)));
        if vre.search(later, 0).is_some() || vre.search(between, 0).is_some() { continue; }
        let x = g(clean, &hit, 3);
        let value = match opt(clean, &hit, 4) {
            Some(_) => cat(&[x, &cs(" + "), slice(source, hit[8].unwrap(), hit[9].unwrap())]),
            None => x.to_vec(),
        };
        let replacement = cat(&[slice(source, hit[10].unwrap(), hit[11].unwrap()), g(clean, &hit, 1), g(clean, &hit, 7), &cs(" = ("), &value, &cs(&format!(") / {hex};\n"))]);
        text = cat(&[slice(&text, 0, hit[0].unwrap()), &replacement, slice_from(&text, hit[1].unwrap())]);
    }
    let clean2 = blank(&text);
    let end2 = close(&clean2, opening, '{', '}').ok_or(())?;
    let mut hits = finditer(&sign_fix(), &clean2, opening, end2);
    hits.reverse();
    for hit in hits {
        let n = int(g(&clean2, &hit, 5))?;
        let c = int(g(&clean2, &hit, 3))?;
        let (mask, hex) = power(n)?;
        if c != mask || re(r"<\s*0|&\s*0[xX]").search(g(&clean2, &hit, 1), 0).is_none() { continue; }
        let w = g(&clean2, &hit, 2);
        let shift = re(&format!(r"(?<![\w.>]){}\s*>>\s*{}", txt(w), txt(&super::escape(g(&clean2, &hit, 5)))));
        let line = slice(&text, hit[8].unwrap(), hit[1].unwrap()).to_vec();
        let repl = cs(&format!("{} / {hex}", txt(w)));
        let new_line = sub(&shift, &repl, &line, 0);
        text = cat(&[slice(&text, 0, hit[0].unwrap()), &new_line, slice_from(&text, hit[1].unwrap())]);
    }
    if text != source { result.push((cs(FAMILY), text)); }
    Ok(result)
}

/// `_written(part, q, t, power, n)`.
fn written(part: &[char], q: &[char], t: &[char], pw: &str, n: &[char]) -> Text {
    let (ts, qs) = (txt(t), txt(q));
    let first = re(&format!(r"\(\s*{ts}\s*-\s*\(\s*{qs}\s*<<\s*{}\s*\)\s*\)", txt(n)));
    let part = sub(&first, &cs(&format!("({ts} % {pw})")), part, 0);
    sub(&re(&format!(r"(?<![\w.>]){qs}\b")), &cs(&format!("({ts} / {pw})")), &part, 0)
}

fn run(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let mut result = vec![];
    for hit in finditer(&shape(), &clean, opening, end) {
        let n = int(g(&clean, &hit, 3))?;
        let c = int(g(&clean, &hit, 4))?;
        let (mask, hex) = power(n)?;
        if c != mask { continue; }
        let (q, t, nt) = (g(&clean, &hit, 1), g(&clean, &hit, 2), g(&clean, &hit, 3));
        let rest = slice(source, hit[1].unwrap(), end).to_vec();
        let again = re_m(&format!(r"^[ \t]*{}\s*=(?!=)[^;]*;", txt(q))).search(slice(&clean, hit[1].unwrap(), end), 0);
        let rest = match again {
            Some(ag) => {
                let (s0, e0) = (ag[0].unwrap(), ag[1].unwrap());
                let assign = slice(&rest, s0, e0);
                let cut = assign.iter().position(|&c| c == '=').unwrap() + 1;
                cat(&[&written(slice(&rest, 0, s0), q, t, &hex, nt), &assign[..cut], &written(&assign[cut..], q, t, &hex, nt), slice_from(&rest, e0)])
            }
            None => written(&rest, q, t, &hex, nt),
        };
        let mut text = cat(&[slice(source, 0, hit[0].unwrap()), &rest, slice_from(source, end)]);
        let declared = re_m(&format!(r"^[ \t]*[\w ]+?\s+{}\s*;[ \t]*\n", txt(q))).search(slice_from(&text, opening), 0);
        if let Some(d) = declared {
            let after = slice_from(&text, opening + d[1].unwrap());
            if re(&format!(r"(?<![\w.>]){}\b", txt(q))).search(after, 0).is_none() {
                text = cat(&[slice(&text, 0, opening + d[0].unwrap()), slice_from(&text, opening + d[1].unwrap())]);
            }
        }
        result.push((cs(FAMILY), text));
    }
    result.extend(forms(source, &clean, opening, end)?);
    result.truncate(3);
    Ok(result)
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> { run(source, name).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_division_repairs.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
