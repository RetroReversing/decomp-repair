//! wide_constant_shift_split.py: `e * (K << n)` as `(e * K) << n`. The helpers it takes from product_split_sum
//! (`_prev_char`, `_operand_before`, `_operand_after`, `_binds_alone`, `_pure`, the group scans) are private copies here:
//! product_split_sum is ported in another batch.
//! Domain: a literal is read as `int(text, 0)`; a literal over 128 bits, a non-ASCII digit, or a decimal with a leading
//! zero (Python raises) makes `variants` answer `None` (keep the Python).
use super::csource::{blank, find_char, sub_with};
use super::wave3_m_util::{grp, join, span};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::BTreeSet;
use std::sync::OnceLock;

const FAMILY: &str = "wide_constant_shift_split";
const LIMIT: usize = 12;
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPES: &str = r"(?:[us](?:8|16|32|64)|int|short|char|long|unsigned|signed|f32|f64|float|double)";
const MAX_OPERAND: usize = 120;

type Text = Vec<char>;

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }

macro_rules! cached {
    ($name:ident, $pat:expr, $flags:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| re($pat, $flags))
        }
    };
}

cached!(float_decl, r"\b(?:f32|f64|float|double)\s+\**\s*([A-Za-z_]\w*)", 0);
cached!(volatile_decl, r"\bvolatile\b[^;{}]*?\b([A-Za-z_]\w*)\s*(?:[;,=\[)]|$)", 0);
cached!(impure, r"\+\+|--|[A-Za-z_]\w*\s*\(|[=<>!?,]|&&|\|\||\bsizeof\b|\bvolatile\b|\d\.\d|\d[fF]\b", 0);
cached!(chain, r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*", 0);
cached!(literal, &format!(r"\s*(-\s*)?({NUM})(?![\w.])"), 0);
cached!(after_literal_bad, r"\s*(?:[.(\[\w]|\*=)", 0);
cached!(float_token, r"\b(?:f32|f64|float|double)\b|\d\.\d|\d[fF]\b", 0);
cached!(star, r"(?<![*=/<>&|^+\-%!])\*(?![*=])", 0);
cached!(cast_before, &format!(r"\(\s*{TYPES}(?:\s+{TYPES})*(?:\s*\*+)?\s*\)\s*$"), 0);
cached!(cast_after, &format!(r"\(\s*{TYPES}(?:\s+{TYPES})*(?:\s*\*+)?\s*\)\s*"), 0);
cached!(ident_end, r"[A-Za-z_]\w*\s*$", 0);
cached!(word_end, r"([A-Za-z_]\w*)\s*$", 0);
cached!(words, r"[A-Za-z_]\w*", 0);
cached!(attached_cast, r"\([su](?:8|16|32|64)\)|\(int\)", 0);
cached!(shift_ops, r"<<|>>", 0);
cached!(num_before, &format!(r"(?<![\w.])(-\s*)?({NUM})$"), 0);
cached!(group_after, r"\s*[.(\[]", 0);
cached!(one_char, r"\s*(.)", 0);

fn group_start(t: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in (0..=close).rev() {
        if t[i] == ')' { depth += 1; } else if t[i] == '(' { depth -= 1; if depth == 0 { return Some(i); } }
    }
    None
}
fn group_end(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for i in open..t.len() {
        if t[i] == '(' { depth += 1; } else if t[i] == ')' { depth -= 1; if depth == 0 { return Some(i + 1); } }
    }
    None
}

/// `_prev_char`: (char or None for '', index or -1).
fn prev_char(t: &[char], index: usize) -> (Option<char>, isize) {
    let mut i = index as isize - 1;
    while i >= 0 && py_isspace(t[i as usize]) { i -= 1; }
    if i >= 0 { (Some(t[i as usize]), i) } else { (None, -1) }
}

fn is_alnum(c: Option<char>) -> bool { c.is_some_and(py_isalnum) }

fn binds_alone(t: &[char], start: usize) -> bool {
    let (ch, i) = prev_char(t, start);
    if matches!(ch, Some('-') | Some('+')) && i > 0 && Some(t[i as usize - 1]) == ch { return false; }
    if ch == Some('&') { return false; }
    if ch == Some(')') || is_alnum(ch) || ch == Some('_') {
        return match word_end().search(&t[..i as usize + 1], 0) {
            Some(w) => grp(t, &w, 1).unwrap() == cs("return").as_slice() && ch != Some(')'),
            None => false,
        };
    }
    match ch { None => true, Some(c) => "(,=+-<>?:[{;}|^!~".contains(c) }
}

fn operand_before(t: &[char], star: usize) -> Option<(usize, usize)> {
    let (ch, i) = prev_char(t, star);
    if ch == Some(')') {
        let open = group_start(t, i as usize)?;
        let head = &t[..open];
        if ident_end().search(head, 0).is_some() { return None; }
        let start = cast_before().search(head, 0).map_or(open, |c| c[0].unwrap());
        return if binds_alone(t, start) { Some((start, i as usize + 1)) } else { None };
    }
    if ch == Some(']') || is_alnum(ch) || ch == Some('_') {
        let cut = &t[..i as usize + 1];
        for m in chain().find_all(cut) {
            let (ms, me) = span(&m, 0);
            if me == i as usize + 1 {
                let pc = if ms == 0 { None } else { Some(t[ms - 1]) };
                if ms == 0 || !(py_isalnum(pc.unwrap()) || "_.>".contains(pc.unwrap())) {
                    return if binds_alone(t, ms) { Some((ms, i as usize + 1)) } else { None };
                }
            }
        }
    }
    None
}

fn operand_after(t: &[char], index: usize) -> Option<(usize, usize)> {
    let mut i = index;
    while i < t.len() && py_isspace(t[i]) { i += 1; }
    let cast = cast_after().match_at(t, i);
    let j = cast.as_ref().map_or(i, |c| c[1].unwrap());
    if j < t.len() && t[j] == '(' {
        let end = group_end(t, j)?;
        return if end != 0 { Some((i, end)) } else { None };
    }
    if cast.is_some() { return None; }
    chain().match_at(t, i).map(|m| span(&m, 0))
}

fn pure(operand: &[char], floats: &BTreeSet<Text>, volatiles: &BTreeSet<Text>) -> bool {
    let plain = sub_with(attached_cast(), operand, |_, _| vec![]);
    let plain = replace_arrow(&plain);
    if operand.len() > MAX_OPERAND { return false; }
    let spaced = sub_with(shift_ops(), &plain, |_, _| vec![' ']);
    if impure().search(&spaced, 0).is_some() { return false; }
    !words().find_all(operand).iter().any(|m| {
        let w = grp(operand, m, 0).unwrap().to_vec();
        floats.contains(&w) || volatiles.contains(&w)
    })
}

fn replace_arrow(t: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i] == '-' && i + 1 < t.len() && t[i + 1] == '>' { out.push('.'); i += 2; } else { out.push(t[i]); i += 1; }
    }
    out
}

/// `_mask(source)`: comments and preprocessor lines blanked (newlines kept).
fn mask(source: &[char]) -> Text {
    let blanker = |t: &[char], m: &[Option<usize>]| -> Text {
        t[m[0].unwrap()..m[1].unwrap()].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect()
    };
    let text = sub_with(&re(r"/\*.*?\*/|//[^\n]*", DOTALL), source, blanker);
    sub_with(&re(r"^[ \t]*#(?:[^\n\\]|\\\n)*", MULTILINE), &text, blanker)
}

/// `_shifts(value)`.
fn shifts(value: u128) -> Vec<u32> {
    if value <= 0xFFFF_FFFF { return vec![]; }
    let zeros = value.trailing_zeros();
    let need = 128 - value.leading_zeros() as i64 - 32;
    let mut options = vec![zeros];
    if 1 <= need && need < zeros as i64 { options.push(need as u32); }
    options.into_iter().filter(|&n| (1..=31).contains(&n) && (value >> n) <= 0xFFFF_FFFF).collect()
}

fn spell(literal_text: &[char], negative: bool, value: u128, shift: u32) -> Text {
    let reduced = value >> shift;
    let hexed = literal_text.len() >= 2 && literal_text[0] == '0' && (literal_text[1] == 'x' || literal_text[1] == 'X');
    let digits = if hexed { format!("0x{reduced:x}") } else { reduced.to_string() };
    cs(&format!("{}{digits}", if negative { "-" } else { "" }))
}

#[derive(Clone, Debug)]
struct Site { a: usize, b: usize, operand: Text, lit: Text, negative: bool, value: u128, shifts: Vec<u32> }

/// `int(text, 0)` of a NUM match: Err when outside the domain (see the module doc).
fn int0(t: &[char]) -> Result<u128, ()> {
    if !t.iter().all(|c| c.is_ascii()) { return Err(()); }
    let st: String = t.iter().collect();
    if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) { return u128::from_str_radix(h, 16).map_err(|_| ()); }
    if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') { return Err(()); }
    st.parse::<u128>().map_err(|_| ())
}

fn strip_py(t: &[char]) -> Text { super::csource::strip(t).to_vec() }

fn sites(text: &[char], floats: &BTreeSet<Text>, volatiles: &BTreeSet<Text>) -> Result<Vec<Site>, ()> {
    let mut found: Vec<Site> = vec![];
    let mut add = |a: usize, b: usize, operand: &[char], lit: &[char], negative: bool, value: u128| {
        let sh = shifts(value);
        if !sh.is_empty() && pure(operand, floats, volatiles) && float_token().search(operand, 0).is_none()
            && !found.iter().any(|s| s.a == a && s.b == b) {
            found.push(Site { a, b, operand: strip_py(operand), lit: lit.to_vec(), negative, value, shifts: sh });
        }
    };
    for m in star().find_all(text) {
        let st = m[0].unwrap();
        let lit = literal().match_at(text, st + 1);
        let sp = operand_before(text, st);
        if let (Some(l), Some(sp)) = (&lit, sp) {
            if after_literal_bad().match_at(text, l[1].unwrap()).is_none() {
                let ltext = grp(text, l, 2).unwrap();
                add(sp.0, l[1].unwrap(), &text[sp.0..sp.1], ltext, grp(text, l, 1).is_some(), int0(ltext)?);
            }
        }
        // K * e
        let (ch, i) = prev_char(text, st);
        let before = if is_alnum(ch) { num_before().search(&text[..(i + 1) as usize], 0) } else { None };
        let right = operand_after(text, st + 1);
        if let (Some(bf), Some(right)) = (before, right) {
            if group_after().match_at(text, right.1).is_none() {
                let start = bf[0].unwrap();
                let (prev, _) = prev_char(text, start);
                let unary_ok = match prev { None => true, Some(c) => "(,=<>?:[{;}|^!~+-*".contains(c) };
                let head = &text[..start];
                let trimmed = super::wave3_m_util::rstrip(head);
                if unary_ok || trimmed.ends_with(&cs("return")) {
                    let ltext = grp(text, &bf, 2).unwrap();
                    add(start, right.1, &text[right.0..right.1], ltext, grp(text, &bf, 1).is_some(), int0(ltext)?);
                }
            }
        }
    }
    found.sort_by(|x, y| (x.a, x.b).cmp(&(y.a, y.b)));
    Ok(found)
}

fn enclosed(text: &[char], a: usize, b: usize) -> bool {
    let (left, _) = prev_char(text, a);
    match one_char().match_at(text, b) {
        Some(m) => left == Some('(') && grp(text, &m, 1).unwrap() == [')'],
        None => false,
    }
}

fn apply(source: &[char], text: &[char], group: &[Site], rank: usize) -> Text {
    let mut out = source.to_vec();
    let mut g = group.to_vec();
    g.sort_by(|x, y| (y.a, y.b).cmp(&(x.a, x.b)));
    for s in g {
        let shift = s.shifts[rank];
        let product = join(&[&s.operand, &cs(" * "), &spell(&s.lit, s.negative, s.value, shift)]);
        let body = join(&[&cs("("), &product, &cs(&format!(") << {shift}"))]);
        let rep = if enclosed(text, s.a, s.b) { body } else { join(&[&cs("("), &body, &cs(")")]) };
        let a = s.a.min(out.len());
        let b = s.b.min(out.len());
        out = join(&[&out[..a], &rep, &out[b..]]);
    }
    out
}

/// `variants(source, name=None, header=None)`; `None` outside the module's domain (see the top).
pub fn variants(source: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let text = mask(source);
    let both = join(&[header, &cs("\n"), &text]);
    let collect = |r: &Regex| -> BTreeSet<Text> { r.find_all(&both).iter().map(|m| grp(&both, m, 1).unwrap().to_vec()).collect() };
    let (floats, volatiles) = (collect(float_decl()), collect(volatile_decl()));
    let sites = sites(&text, &floats, &volatiles).ok()?;
    let mut kids: Vec<Text> = vec![];
    for rank in 0..2 {
        let chosen: Vec<Site> = sites.iter().filter(|s| s.shifts.len() > rank).cloned().collect();
        for s in &chosen { kids.push(apply(source, &text, std::slice::from_ref(s), rank)); }
        if chosen.len() > 1 { kids.push(apply(source, &text, &chosen, rank)); }
    }
    let mut unique: Vec<Text> = vec![];
    for k in kids { if !unique.contains(&k) { unique.push(k); } }
    let _ = find_char;
    Some(unique.into_iter().filter(|s| s != source).take(LIMIT).map(|s| (cs(FAMILY), s)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wide_constant_shift_split.variants" => {
            let header = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            let Some(r) = variants(&text(a[0]), &header) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
