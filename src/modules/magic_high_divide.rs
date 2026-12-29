//! magic_high_divide.py: m2c's `MULT_HI`/`MULTU_HI` that it did not read as a division, back as `x / d`.
//! `variants` answers `None` (`ni`) where Python would raise (a literal `int(text, 0)` rejects) or outgrow 128 bits.
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice};
use super::shifted_dividend_remainder::{definition, number, raised, reset_raised, spans, unwrapped};
use super::cs;
use crate::pyre::Regex;
use std::collections::HashSet;

const FAMILY: &str = "magic_high_divide";
const LIMIT: usize = 8;
const CASTS: &str = r"\(\s*(?:[su]32|int|unsigned(?:\s+int)?|signed(?:\s+int)?)\s*\)\s*";

type Text = Vec<char>;

fn call_re() -> Regex {
    re(r"(MULTU?_HI)\s*\(")
}
fn is_ident(t: &[char]) -> bool {
    re(&format!(r"^{IDENT}\Z")).match_at(t, 0).is_some()
}
fn is_word(c: char) -> bool {
    crate::scan::py_isalnum(c) || c == '_'
}

fn bare(text: &[char]) -> Text {
    let mut text = unwrapped(text);
    let cast = re(CASTS);
    loop {
        let Some(m) = cast.match_at(&text, 0) else { return text };
        let end = m[1].unwrap();
        if end >= text.len() {
            return text;
        }
        let rest = text[end..].to_vec();
        if !(is_ident(&rest) || (rest[0] == '(' && close(&rest, 0, '(', ')') == Some(rest.len())) || call_re().match_at(&rest, 0).is_some()) {
            return text;
        }
        text = unwrapped(&rest);
    }
}

fn key(text: &[char]) -> Text {
    let stripped = sub(&re(CASTS), &bare(text), &[]);
    sub(&re(r"\s+"), &stripped, &[])
}

fn split(text: &[char], op: &str) -> Option<(Text, Text)> {
    let pattern = match op {
        "-" => r"(?<!-)-(?![->=])",
        "+" => r"(?<!\+)\+(?![+=])",
        _ => r">>(?!=)",
    };
    let tokens = re(&format!(r"[(\[{{)\]}}]|{pattern}"));
    let casts_full = re(&format!(r"^(?:{CASTS})\Z"));
    let mut depth = 0i32;
    let mut place: Option<(usize, usize)> = None;
    for hit in tokens.find_all(text) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let token = &text[s..e];
        if token.len() == 1 && "([{".contains(token[0]) {
            depth += 1;
        } else if token.len() == 1 && ")]}".contains(token[0]) {
            depth -= 1;
        } else if depth == 0 {
            let before = rstrip(&text[..s]);
            if before.last().is_some_and(|&c| is_word(c) || c == ']' || c == ')') && casts_full.match_at(before, 0).is_none() {
                place = Some((s, e));
            }
        }
    }
    let (s, e) = place?;
    Some((strip(&text[..s]).to_vec(), strip(&text[e..]).to_vec()))
}

struct High {
    kind: Text,
    x: Text,
    magic: u128,
    local: Option<Text>,
}

fn high(body: &[char], text: &[char]) -> Option<High> {
    let mut text = bare(text);
    let mut local = None;
    if is_ident(&text) {
        let d = definition(body, &text)?;
        local = Some(text);
        text = bare(&d);
    }
    let call = call_re().match_at(&text, 0)?;
    if close(&text, call[1].unwrap() - 1, '(', ')') != Some(text.len()) {
        return None;
    }
    let inner = &text[call[1].unwrap()..text.len() - 1];
    let comma = inner.iter().rposition(|&c| c == ',')?;
    if comma == 0 {
        return None;
    }
    let mut arg = strip(&inner[comma + 1..]);
    while arg.first() == Some(&'(') {
        arg = &arg[1..];
    }
    while arg.last() == Some(&')') {
        arg = &arg[..arg.len() - 1];
    }
    let magic = number(arg)?;
    Some(High { kind: group(&text, &call, 1).to_vec(), x: strip(&inner[..comma]).to_vec(), magic: magic & 0xFFFF_FFFF, local })
}

fn divisor(magic: u128, bits: u32) -> Option<u128> {
    if magic < 1 << 28 {
        return None;
    }
    let d = ((1u128 << bits) as f64 / magic as f64).round_ties_even() as u128;
    if d < 3 || d >= 1 << 31 || d & (d - 1) == 0 {
        return None;
    }
    let diff = (magic as i128 * d as i128 - (1i128 << bits)).unsigned_abs();
    if diff >= d {
        return None;
    }
    Some(d)
}

fn shift(text: &[char]) -> (Text, u128) {
    if let Some((l, r)) = split(&unwrapped(text), ">>") {
        if let Some(amount) = number(&r) {
            if amount < 32 {
                return (l, amount);
            }
        }
    }
    (text.to_vec(), 0)
}

type Site = (Text, u128, Option<Text>, bool);

fn is_kind(h: &High, k: &str) -> bool {
    h.kind.iter().collect::<String>() == k
}

fn signed(body: &[char], text: &[char]) -> Option<Site> {
    for op in ["-", "+"] {
        let Some((quotient, sign)) = split(text, op) else { continue };
        let Some(sign) = split(&unwrapped(&sign), ">>") else { continue };
        // A saved draft can have the sign's shift cut to 1 (`x >> 0x1` for `x >> 0x1F`); `q - (x >> 1)` is no
        // quotient of anything, so it reads the same.
        let amount = number(&sign.1);
        if !(amount == Some(31) || amount == Some(1) && op == "-") || (op == "+") != re(r"\(\s*(?:u32|unsigned)").match_at(&sign.0, 0).is_some() {
            continue;
        }
        let dividend = key(&sign.0);
        let (value, amount) = shift(&quotient);
        let value = bare(&value);
        if let Some((a, b)) = split(&value, "+") {
            for (hi, other) in [(&a, &b), (&b, &a)] {
                if let Some(f) = high(body, hi) {
                    if is_kind(&f, "MULT_HI") && f.magic >= 1 << 31 && key(&f.x) == key(other) && key(other) == dividend {
                        if let Some(d) = divisor(f.magic, 32 + amount as u32) {
                            return Some((f.x, d, f.local, false));
                        }
                    }
                }
            }
        }
        if let Some(f) = high(body, &value) {
            if is_kind(&f, "MULT_HI") && f.magic < 1 << 31 && key(&f.x) == dividend {
                if let Some(d) = divisor(f.magic, 32 + amount as u32) {
                    return Some((f.x, d, f.local, false));
                }
            }
        }
    }
    None
}

fn unsigned(body: &[char], text: &[char]) -> Option<Site> {
    let (value, amount) = shift(text);
    if let Some(f) = high(body, &value) {
        if is_kind(&f, "MULTU_HI") {
            if let Some(d) = divisor(f.magic, 32 + amount as u32) {
                return Some((f.x, d, f.local, true));
            }
        }
    }
    if let Some((a, b)) = split(&bare(&value), "+") {
        for (halved, hi) in [(&a, &b), (&b, &a)] {
            let f = high(body, hi);
            let half = split(&unwrapped(halved), ">>");
            let Some(f) = f else { continue };
            let Some(half) = half else { continue };
            if !is_kind(&f, "MULTU_HI") || number(&half.1) != Some(1) {
                continue;
            }
            if let Some(diff) = split(&bare(&half.0), "-") {
                if key(&diff.0) == key(&f.x) {
                    if let Some(d) = divisor((1u128 << 32) + f.magic, 33 + amount as u32) {
                        return Some((f.x, d, f.local, true));
                    }
                }
            }
        }
    }
    None
}

fn written(site: &Site) -> Text {
    let mut dividend = unwrapped(&site.0);
    if re(&format!(r"^{IDENT}(?:\(\))?\Z")).match_at(&dividend, 0).is_none() {
        let mut d = cs("(");
        d.extend(dividend);
        d.push(')');
        dividend = d;
    }
    let mut out = if site.3 { cs("(u32) ") } else { vec![] };
    out.extend(dividend);
    out.extend(cs(&format!(" / {}", site.1)));
    out
}

fn without_dead(mut source: Text, name: &[char], locals: &[Text]) -> Text {
    for local in locals {
        let Some(part) = view(&source, name) else { break };
        let l: String = local.iter().collect();
        let in_part = |h: &Vec<Option<usize>>| part.opening < h[0].unwrap() && h[0].unwrap() < part.end;
        let assigned: Vec<_> = finditer(&re_m(&format!(r"^[ \t]*{l}\s*=(?!=)[^;\n]*;[ \t]*\n")), &part.clean, 0, part.clean.len()).into_iter().filter(|h| in_part(h)).collect();
        let declared: Vec<_> =
            finditer(&re_m(&format!(r"^[ \t]*(?:[su]32|int|unsigned int)\s+{l}\s*;[ \t]*\n")), &part.clean, 0, part.clean.len()).into_iter().filter(|h| in_part(h)).collect();
        let uses = re(&format!(r"(?<![\w.>]){l}\b")).find_all(part.body()).len();
        if assigned.len() == 1 && declared.len() == 1 && uses == 2 {
            let edits: Vec<_> = assigned.iter().chain(declared.iter()).map(|h| (h[0].unwrap(), h[1].unwrap(), vec![])).collect();
            source = edit(&source, &edits);
        }
    }
    source
}

/// `variants(source, name)`: `None` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    reset_raised();
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if call_re().search(part.body(), 0).is_none() {
        return Some(vec![]);
    }
    let (clean, body) = (&part.clean, part.body());
    let mut sites: Vec<(usize, usize, Text, Option<Text>)> = vec![];
    for (start, stop) in spans(clean, part.opening, part.end) {
        let text = strip(slice(clean, start, stop));
        let has_shift = text.windows(2).any(|w| w == ['>', '>']);
        if !has_shift && call_re().search(text, 0).is_none() && re(r"[A-Za-z_]").search(text, 0).is_none() {
            continue;
        }
        let site = signed(body, text).or_else(|| unsigned(body, text));
        let Some(site) = site else { continue };
        if sites.iter().any(|&(a, b, _, _)| start < b && a < stop) {
            continue;
        }
        sites.push((start, stop, written(&site), site.2.clone()));
        if sites.len() == LIMIT {
            break;
        }
    }
    if raised() {
        return None;
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let child = |chosen: &[&(usize, usize, Text, Option<Text>)]| {
        let edits: Vec<_> = chosen.iter().map(|s| (s.0, s.1, s.2.clone())).collect();
        let out = edit(source, &edits);
        let mut locals: Vec<Text> = vec![];
        for s in chosen {
            if let Some(l) = &s.3 {
                if !locals.contains(l) {
                    locals.push(l.clone());
                }
            }
        }
        without_dead(out, name, &locals)
    };
    let all: Vec<_> = sites.iter().collect();
    let mut out = vec![child(&all)];
    if sites.len() > 1 {
        for one in &sites {
            out.push(child(&[one]));
        }
    }
    let mut seen = HashSet::new();
    let _ = lstrip;
    Some(out.into_iter().filter(|t| seen.insert(t.clone())).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "magic_high_divide.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("magic_high_divide.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_sign_shift_cut_to_one() {
        let src = cs("void f(void) {\n    s32 a;\n    s32 h;\n    a = G;\n    h = MULT_HI(a, 0x66666667);\n    g(a - (((h >> 1) - (a >> 0x1)) * 5));\n}\n");
        let res = variants(&src, &cs("f")).unwrap();
        assert!(res.iter().any(|(_, t)| t.iter().collect::<String>().contains("(a / 5) * 5")), "{:?}", res.first().map(|r| r.1.iter().collect::<String>()));
    }
}
