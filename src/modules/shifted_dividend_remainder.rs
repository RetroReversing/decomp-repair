//! shifted_dividend_remainder.py: m2c's remainder of a shifted dividend, read as a division of the unshifted value, back as
//! `(x >> k) % n`. `variants` answers `None` (dispatch `ni`) where Python raises or its integers outgrow 128 bits (a decimal
//! literal with a leading zero such as `010` makes `int(text, 0)` raise; a literal over 128 bits).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, re, slice};
use super::wave3_m_util::{fullmatch, int0, strip, sub};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::cell::Cell;

type Text = Vec<char>;

const FAMILY: &str = "shifted_dividend_remainder";
const LIMIT: usize = 8;
const SIGNED_CAST: &str = r"\(\s*(?:s32|int|signed\s+int)\s*\)\s*";

thread_local! {
    /// Set when Python would have raised (or outgrown 128 bits) somewhere in this call.
    static RAISED: Cell<bool> = const { Cell::new(false) };
}

fn rstrip(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}

fn operator_re(op: &str) -> crate::pyre::Regex {
    let pattern = match op {
        "-" => r"(?<!-)-(?![->=])",
        ">>" => r">>(?!=)",
        "*" => r"\*(?!=)",
        _ => r"/(?!=)",
    };
    re(&format!(r"[(\[{{)\]}}]|{pattern}"))
}

/// `_top(text, operator)`.
pub fn top(text: &[char], op: &str) -> Vec<usize> {
    let (mut depth, mut out) = (0i64, vec![]);
    let (tail, cast) = (re(r"[\w\])]$"), SIGNED_CAST);
    for hit in operator_re(op).find_all(text) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let token = &text[s..e];
        if token.len() == 1 && "([{".contains(token[0]) {
            depth += 1;
        } else if token.len() == 1 && ")]}".contains(token[0]) {
            depth -= 1;
        } else if depth == 0 {
            let before = rstrip(&text[..s]);
            if tail.search(before, 0).is_some() && fullmatch(&[&cs(cast)], 0, before).is_none() {
                out.push(s);
            }
        }
    }
    out
}

pub fn mixed(text: &[char]) -> bool {
    let brackets = re(r"\([^()]*\)|\[[^\[\]]*\]");
    let mut outer = text.to_vec();
    while !brackets.find_all(&outer).is_empty() {
        outer = sub(&brackets, &cs("_"), &outer, 0);
    }
    let mut dotted = vec![];
    let mut i = 0;
    while i < outer.len() {
        if outer[i] == '-' && outer.get(i + 1) == Some(&'>') {
            dotted.push('.');
            i += 2;
        } else {
            dotted.push(outer[i]);
            i += 1;
        }
    }
    re(r"\+|<<|&|\||\^|\?|,|==|<=|!=|&&").search(&dotted, 0).is_some()
}

pub fn unwrapped(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn operand(text: &[char]) -> Text {
    let mut text = unwrapped(text);
    let cast = re(SIGNED_CAST);
    loop {
        let Some(m) = cast.match_at(&text, 0) else { return text };
        text = unwrapped(&text[m[1].unwrap()..]);
    }
}

fn key(text: &[char]) -> Text {
    let stripped = sub(&re(SIGNED_CAST), &[], &operand(text), 0);
    sub(&re(r"\s+"), &[], &stripped, 0)
}

pub fn definition(body: &[char], name: &[char]) -> Option<Text> {
    fullmatch(&[&cs(IDENT)], 0, name)?;
    let n: String = escape(name).iter().collect();
    let writes = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b(?!\s*[.\[])"
    ))
    .find_all(body)
    .len();
    if writes != 1 {
        return None;
    }
    let hit = re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*([^;{{}}]+);")).search(body, 0)?;
    Some(body[hit[2].unwrap()..hit[3].unwrap()].to_vec())
}

fn binary(body: &[char], text: &[char], op: &str) -> Option<(Text, Text)> {
    let first = operand(text);
    let second = definition(body, &first);
    for candidate in [Some(first), second] {
        let Some(candidate) = candidate else { continue };
        let candidate = operand(&candidate);
        let places = top(&candidate, op);
        if let Some(&p) = places.last() {
            return Some((strip(&candidate[..p]).to_vec(), strip(&candidate[p + op.len()..]).to_vec()));
        }
    }
    None
}

/// `_number(text)`: `None` for a non-number; sets `RAISED` where Python raises or the value needs more than 128 bits.
pub fn number(text: &[char]) -> Option<u128> {
    let text = unwrapped(text);
    fullmatch(&[&cs(NUMBER)], 0, &text)?;
    let mut e = text.len();
    while e > 0 && "uUlL".contains(text[e - 1]) {
        e -= 1;
    }
    match int0(&text[..e]) {
        Ok(Some(v)) => Some(v),
        _ => {
            RAISED.with(|r| r.set(true));
            None
        }
    }
}

fn shl(value: u128, bits: u128) -> Option<u128> {
    let r = value.checked_mul(1u128.checked_shl(bits as u32)?);
    if r.is_none() {
        RAISED.with(|f| f.set(true));
    }
    r
}

fn field_cast() -> crate::pyre::Regex {
    re(r"\(\s*(u8|u16|u32)\s*\)\s*(?=M2C_FIELD\s*\([^;]*?,\s*\1\s*\*\s*,)")
}

fn same(body: &[char], left: &[char], right: &[char]) -> bool {
    let fc = field_cast();
    let mut keys: Vec<Vec<Text>> = [left, right].iter().map(|v| vec![key(&sub(&fc, &[], &operand(v), 0))]).collect();
    for (found, value) in keys.iter_mut().zip([left, right]) {
        if let Some(defined) = definition(body, &operand(value)) {
            let k = key(&sub(&fc, &[], &operand(&defined), 0));
            if !found.contains(&k) {
                found.push(k);
            }
        }
    }
    keys[0].iter().any(|k| keys[1].contains(k))
}

/// `_quotient`: (dividend, divisor) where divisor is `None` for a non-number.
fn quotient(body: &[char], text: &[char]) -> Option<(Text, Option<u128>)> {
    if let Some(division) = binary(body, text, "/") {
        let n = number(&division.1);
        return Some((division.0, n));
    }
    if let Some(shift) = binary(body, text, ">>") {
        let bits = number(&shift.1);
        let division = binary(body, &shift.0, "/");
        if let (Some(division), Some(bits)) = (division, bits) {
            if 0 < bits && bits < 16 {
                if let Some(divisor) = number(&division.1).filter(|&d| d != 0) {
                    return Some((division.0, shl(divisor, bits)));
                }
            }
        }
    }
    None
}

fn site(body: &[char], text: &[char]) -> Option<Text> {
    let places = top(text, "-");
    if places.len() != 1 || mixed(text) {
        return None;
    }
    let (left, right) = (strip(&text[..places[0]]).to_vec(), strip(&text[places[0] + 1..]).to_vec());
    let shift = binary(body, &left, ">>");
    let product = binary(body, &right, "*");
    let (Some(shift), Some(product)) = (shift, product) else { return None };
    if re(r"\b(?:u32|unsigned)\b").search(&left, 0).is_some() {
        return None;
    }
    let bits = number(&shift.1).filter(|&b| 0 < b && b < 16)?;
    for (q, factor) in [(&product.0, &product.1), (&product.1, &product.0)] {
        let Some(divisor) = number(factor) else { continue };
        if divisor < 3 || divisor & (divisor - 1) == 0 {
            continue;
        }
        let Some(division) = quotient(body, q) else { continue };
        let wanted = shl(divisor, bits);
        if wanted.is_none() || division.1 != wanted || !same(body, &shift.0, &division.0) {
            continue;
        }
        let mut kept = unwrapped(&left);
        if fullmatch(&[&cs(IDENT)], 0, &kept).is_none() {
            let mut k = vec!['('];
            k.extend(kept);
            k.push(')');
            kept = k;
        }
        kept.extend(cs(&format!(" % {divisor}")));
        return Some(kept);
    }
    None
}

pub fn spans(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for at in opening + 1..end {
        if clean[at] == '(' {
            if let Some(stop) = close(clean, at, '(', ')').filter(|&s| s != 0) {
                out.push((at + 1, stop - 1));
            }
        }
    }
    for hit in re(r"(?:(?<![=!<>+\-*/%&|^])=(?!=)|\breturn\b)\s*([^;{}=]+);").find_all(slice(clean, opening, end)) {
        out.push((opening + hit[2].unwrap(), opening + hit[3].unwrap()));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    RAISED.with(|r| r.set(false));
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body();
    if !body.contains(&'>') || !body.windows(2).any(|w| w == ['>', '>']) || !body.contains(&'/') {
        return Some(vec![]);
    }
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for (start, stop) in spans(&part.clean, part.opening, part.end) {
        let written = site(body, strip(slice(&part.clean, start, stop)));
        let Some(written) = written else { continue };
        if sites.iter().any(|(a, b, _)| start < *b && *a < stop) {
            continue;
        }
        sites.push((start, stop, written));
        if sites.len() == LIMIT {
            break;
        }
    }
    if RAISED.with(|r| r.get()) {
        return None;
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let mut out = vec![edit(source, &sites)];
    if sites.len() > 1 {
        for one in &sites {
            out.push(edit(source, std::slice::from_ref(one)));
        }
    }
    let mut dedup: Vec<Text> = vec![];
    for o in out {
        if !dedup.contains(&o) {
            dedup.push(o);
        }
    }
    Some(dedup.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_dividend_remainder.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

/// Whether the last `variants`/`number` call here saw Python raise (for sibling modules reusing `number`).
pub fn raised() -> bool {
    RAISED.with(|r| r.get())
}

/// Clear the raised flag (sibling modules call this at the start of their own `variants`).
pub fn reset_raised() {
    RAISED.with(|r| r.set(false));
}
