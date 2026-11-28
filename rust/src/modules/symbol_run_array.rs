//! symbol_run_array.py: scalars inside a block the function clears, written as the elements of that block's array.
//! `None` (keep the Python): an integer literal with a `u`/`l` suffix, which Python's `int(text, 0)` rejects.
use super::csource::sl;
use super::integer_repair_support::{edit, view, NUMBER};
use super::pattern_repairs::Edit;
use super::wave3_m_util::{finditer, grp, span};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "symbol_run_array";
const WORD: &str = r"(?:s32|u32|int|unsigned int|unsigned|long|unsigned long|vs32|vu32)";

type Text = Vec<char>;

fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn st(t: &[char]) -> String { t.iter().collect() }

/// `int(text, 0)` for a `NUMBER` match: `None` when Python raises (a suffix, a leading zero) or it is huge.
fn int0(t: &[char]) -> Option<i128> {
    let s = st(t);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return None; }
    s.parse().ok()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let limit = &clean[..part.end.min(clean.len())];
    let clear_re = re(&format!(r"\bmemset\s*\(\s*(?:\(\s*void\s*\*\s*\)\s*)?(&\s*)?(D_([0-9A-Fa-f]{{8}}))\s*,\s*0\s*,\s*({NUMBER})\s*\)"));
    let Some(clear) = clear_re.search(limit, part.opening + 1) else { return Some(vec![]) };
    let base = grp(limit, &clear, 2).unwrap().to_vec();
    let size = int0(grp(limit, &clear, 4).unwrap())?;
    let start = i128::from_str_radix(&st(grp(limit, &clear, 3).unwrap()), 16).ok()?;
    let mut words: Vec<Text> = vec![];
    let decl_re = re(&format!(r"\bextern\s+(?:volatile\s+)?{WORD}\s+(D_[0-9A-Fa-f]{{8}})\s*;"));
    for m in decl_re.find_all(source) { words.push(grp(source, &m, 1).unwrap().to_vec()); }
    if !words.contains(&base) || size % 4 != 0 || size <= 4 { return Some(vec![]); }
    let mut edits: Vec<Edit> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    let element = |address: i128| -> Option<Text> {
        let delta = address - start;
        if 0 <= delta && delta < size && delta % 4 == 0 {
            let mut t = base.clone();
            t.extend(cs(&format!("[{}]", delta / 4)));
            Some(t)
        } else { None }
    };
    let cast_re = re(&format!(
        r"\*\s*\(\s*\(\s*{WORD}\s*\*\s*\)\s*\(*\s*\(\s*(?:char|u8|s8|unsigned char)\s*\*\s*\)\s*\(*\s*&\s*(D_([0-9A-Fa-f]{{8}}))\s*\)*\s*(?:([+-])\s*({NUMBER}))?\s*\)\s*\)"));
    for hit in finditer(&cast_re, clean, part.opening + 1, part.end) {
        let off = match grp(limit, &hit, 4) { Some(o) => int0(o)?, None => 0 };
        let neg = grp(limit, &hit, 3).map_or(false, |g| g == ['-']);
        let offset = off * if neg { -1 } else { 1 };
        let sym = grp(limit, &hit, 1).unwrap();
        let addr = i128::from_str_radix(&st(grp(limit, &hit, 2).unwrap()), 16).ok()?;
        let target = element(addr + offset);
        if let Some(t) = target {
            if sym == base.as_slice() || words.iter().any(|w| w == sym) {
                let (a, b) = span(&hit, 0);
                edits.push((a, b, t));
                taken.push((a, b));
            }
        }
    }
    let bare_re = re(r"(?<![\w&.>])(D_([0-9A-Fa-f]{8}))\b(?!\s*\[)");
    let (clear_sym_a, clear_sym_b) = span(&clear, 2);
    for hit in finditer(&bare_re, clean, part.opening + 1, part.end) {
        let (a, b) = span(&hit, 0);
        if taken.iter().any(|&(x, y)| x <= a && a < y) { continue; }
        let sym = grp(limit, &hit, 1).unwrap();
        let addr = i128::from_str_radix(&st(grp(limit, &hit, 2).unwrap()), 16).ok()?;
        let target = element(addr);
        let Some(t) = target else { continue };
        if !words.iter().any(|w| w == sym) || (clear_sym_a <= a && a < clear_sym_b) { continue; }
        edits.push((a, b, t));
    }
    if edits.len() < 2 { return Some(vec![]); }
    let amp_start = if grp(limit, &clear, 1).is_some() { span(&clear, 1).0 } else { clear_sym_a };
    edits.push((amp_start, clear_sym_b, base.clone()));
    let be = st(&escape(&base));
    let dre = re(&format!(r"\bextern\s+((?:volatile\s+)?{WORD})\s+{be}\s*;"));
    let d = dre.search(source, 0)?;
    let (ds, de) = span(&d, 0);
    let mut rep = cs("extern ");
    rep.extend_from_slice(grp(source, &d, 1).unwrap());
    rep.push(' ');
    rep.extend_from_slice(&base);
    rep.extend(cs("[];"));
    edits.push((ds, de, rep));
    let _ = sl;
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_run_array.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
