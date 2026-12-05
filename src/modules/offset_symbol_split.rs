//! offset_symbol_split.py: constant offsets from one symbol written as the separate globals the game declared.
//! `variants` answers `None` (keep the Python) when an offset in the assembly or the source is one Python's `int(text, 0)`
//! rejects (a decimal with a leading zero), holds a non-ASCII digit, or has more than 30 digits.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from};
use crate::pyre::Regex;

const FAMILY: &str = "offset_symbol_split";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    s.parse().ok()
}

const SYM: &str = r"D_[0-9A-Fa-f]{8}";
const TYPE: &str = r"(?P<type>(?:s|u)(?:8|16|32)|f32)";
const NUM: &str = r"(?P<off>0[xX][0-9A-Fa-f]+|\d+)";

fn forms() -> Vec<String> {
    let bytes = r"(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?";
    vec![
        format!(r"\*\s*\(\s*\(\s*{TYPE}\s*\*\s*\)\s*\(\s*\(\s*(?:u8|s8|char)\s*\*\s*\)\s*(?P<sym>{SYM})\s*\)\s*\+\s*{NUM}\s*\)\s*\)"),
        format!(r"\*\s*\(\s*\(\s*{TYPE}\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:u8|s8|char)\s*\*\s*\)\s*(?P<sym>{SYM})\s*\)\s*\+\s*{NUM}\s*\)\s*\)"),
        format!(r"\*\s*\(\s*{TYPE}\s*\*\s*\)\s*\(\s*{bytes}(?P<sym>{SYM})\s*\+\s*{NUM}\s*\)"),
        format!(r"\*\s*\(\s*{TYPE}\s*\*\s*\)\s*\(\s*\(\s*(?:u8|s8|char)\s*\*\s*\)\s*(?P<sym>{SYM})\s*\)\s*\+\s*{NUM}(?!\w)(?!\s*[-+*/])"),
        format!(r"M2C_FIELD\s*\(\s*&?\s*(?P<sym>{SYM})\s*,\s*{TYPE}\s*\*\s*,\s*{NUM}\s*\)"),
    ]
}

fn gname(re: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> S {
    group(t, m, re.names[n]).to_vec()
}

/// `_declared(text, symbol)`.
fn declared(text: &[char], symbol: &str) -> Option<String> {
    let r = re(&format!(r"\bextern\s+(?:volatile\s+)?(u8|s8|char|M2C_UNK)\s+{symbol}\s*\[[^\]]*\]\s*;"));
    r.search(text, 0).map(|m| group(text, &m, 1).iter().collect())
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let mut shown: Vec<(String, Vec<i128>)> = vec![];
    let target = re(r"%lo\(\s*(D_[0-9A-Fa-f]{8})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\(\$at\)");
    for m in finditer(&target, asm, 0, asm.len()) {
        let symbol: String = group(asm, &m, 1).iter().collect();
        let off = int0(group(asm, &m, 2))?;
        match shown.iter_mut().find(|(s, _)| *s == symbol) {
            Some((_, v)) => {
                if !v.contains(&off) {
                    v.push(off)
                }
            }
            None => shown.push((symbol, vec![off])),
        }
    }
    if shown.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let hi = sp.1.min(clean.len());
    let opening = clean[sp.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut edits: Vec<(usize, usize, S)> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    let mut wanted: Vec<(S, S)> = vec![];
    let mut claim = |start: usize, stop: usize, symbol: &str, offset: i128, kind: S| {
        let ok = shown.iter().find(|(s, _)| s == symbol).map_or(false, |(_, v)| v.contains(&offset));
        if !ok || taken.iter().any(|&(a, b)| start < b && a < stop) {
            return;
        }
        let value = i128::from_str_radix(&symbol[2..], 16).unwrap() + offset;
        let new = chars(&format!("D_{value:08X}"));
        match wanted.iter().find(|(n, _)| *n == new) {
            Some((_, k)) if *k != kind => return,
            Some(_) => {}
            None => wanted.push((new.clone(), kind)),
        }
        taken.push((start, stop));
        edits.push((start, stop, new));
    };
    for form in forms() {
        let r = re(&form);
        for m in finditer(&r, &clean, opening, end) {
            let symbol: String = gname(&r, &clean, &m, "sym").iter().collect();
            let off = int0(&gname(&r, &clean, &m, "off"))?;
            claim(m[0].unwrap(), m[1].unwrap(), &symbol, off, gname(&r, &clean, &m, "type"));
        }
    }
    for (symbol, _) in &shown {
        let kind = declared(&clean, symbol);
        if matches!(kind.as_deref(), Some("u8") | Some("s8")) {
            let r = re(&format!(r"(?<![\w&.>]){symbol}\s*\[\s*{NUM}\s*\]"));
            for m in finditer(&r, &clean, 0, end) {
                if m[0].unwrap() > opening {
                    let off = int0(&gname(&r, &clean, &m, "off"))?;
                    claim(m[0].unwrap(), m[1].unwrap(), symbol, off, chars(kind.as_deref().unwrap()));
                }
            }
        }
    }
    if edits.len() < 2 {
        return Some(vec![]);
    }
    let mut externs: Vec<S> = vec![];
    for (new, kind) in &wanted {
        if !edits.iter().any(|(_, _, t)| t == new) {
            continue;
        }
        let n: String = new.iter().collect();
        let old = re(&format!(r"\bextern\s+([^;{{}}()]*?)\s*\b{n}\b([^;]*);")).search(&clean, 0);
        if let Some(old) = old {
            let words: Vec<&[char]> = group(&clean, &old, 1).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
            let rest = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(group(&clean, &old, 2)));
            if words.len() != 1 || words[0] != kind.as_slice() || !rest.is_empty() {
                return Some(vec![]);
            }
        } else {
            let mut e = chars("extern ");
            e.extend_from_slice(kind);
            e.push(' ');
            e.extend_from_slice(new);
            e.push(';');
            externs.push(e);
        }
    }
    let mut sorted = edits.clone();
    sorted.sort();
    sorted.reverse();
    let mut text = source.to_vec();
    for (start, stop, new) in &sorted {
        let mut out = slice(&text, 0, *start).to_vec();
        out.extend_from_slice(new);
        out.extend_from_slice(slice_from(&text, *stop));
        text = out;
    }
    if !externs.is_empty() {
        let at = (rfind_char(source, '\n', sp.0) + 1) as usize;
        let mut out = slice(&text, 0, at).to_vec();
        for (i, e) in externs.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend_from_slice(e);
        }
        out.push('\n');
        out.extend_from_slice(slice_from(&text, at));
        text = out;
    }
    Some(vec![(chars(FAMILY), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_symbol_split.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        _ => None,
    }
}
