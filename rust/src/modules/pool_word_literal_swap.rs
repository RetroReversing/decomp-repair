//! pool_word_literal_swap.py: a float literal written as the named pool word the target loads (the other direction of
//! `float_literal_global`). `None` (keep the Python): a `words` entry whose value is not an integer.
use super::csource::{blank, find};
use super::float_literal_global::{declared_float, float_loads, literal};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "pool_word_literal_swap";
const LIMIT: usize = 8;
const NUMBER: &str = r"(?<![\w.])-?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][-+]?\d+)?[fF](?![\w.])";

/// `_bits(text)`: the f32 bit pattern of a literal, `None` when it is not finite as an f32.
fn bits(text: &[char]) -> Option<u32> {
    let mut s: String = text.iter().collect();
    while s.ends_with('f') || s.ends_with('F') { s.pop(); }
    let value: f64 = s.parse().ok()?;
    if !value.is_finite() { return None; }
    let f = value as f32;
    if !f.is_finite() { return None; }
    Some(f.to_bits())
}

fn declared_anywhere(symbol: &[char], header: &[char], source: &[char]) -> bool {
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let clean = blank(&both);
    let sym: String = escape(symbol).iter().collect();
    re_m(&format!(r"^[ \t]*(?:(?:extern|static|const)\s+)*{IDENT}[ \t*]+{sym}\b[^;(]*;")).search(&clean, 0).is_some()
}

/// `variants(source, name, header='', asm='', words=None)`; `words` as `(symbol, word)` pairs.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(String, Text)> {
    if words.is_empty() || asm.is_empty() { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() { return vec![]; }
    let mut uses: Vec<(u32, Vec<(usize, usize)>)> = vec![];
    for hit in finditer(&re(NUMBER), &part.clean, part.opening, part.end) {
        let (mut start, mut text) = (hit[0].unwrap(), slice(&part.clean, hit[0].unwrap(), hit[1].unwrap()).to_vec());
        if text.first() == Some(&'-') {
            let before = slice(&part.clean, 0, start);
            let t = super::pattern_repairs::rstrip(before);
            if t.last().map_or(false, |&c| c == ')' || c == ']' || c == '_' || c.is_alphanumeric()) {
                start += 1;
                text.remove(0);
            }
        }
        if let Some(b) = bits(&text) {
            let span = (start, start + text.len());
            match uses.iter_mut().find(|u| u.0 == b) { Some(u) => u.1.push(span), None => uses.push((b, vec![span])) }
        }
    }
    let mut sorted: Vec<&(Text, i128)> = words.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(String, Text)> = vec![];
    for (symbol, word) in sorted {
        let Some(spans) = (if (0..=u32::MAX as i128).contains(word) { uses.iter().find(|u| u.0 as i128 == *word).map(|u| &u.1) } else { None }) else { continue };
        if fullmatch(&[&cs(IDENT)], 0, symbol).is_none() || literal(*word).is_none() { continue; }
        if !float_loads(symbol, asm) { continue; }
        let declared = declared_anywhere(symbol, header, source);
        if declared && !declared_float(symbol, &[header, source]) { continue; }
        let every: Vec<Edit> = spans.iter().map(|&(a, b)| (a, b, symbol.clone())).collect();
        let sp = find(source, name).unwrap().0;
        let at = source[..sp].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let mut forms: Vec<(&str, Vec<Edit>)> = vec![("", every.clone())];
        if !declared { forms.push(("const ", every.clone())); }
        if spans.len() > 1 { forms.push(("", every[..1].to_vec())); }
        for (konst, edits) in forms {
            let mut all = edits;
            if !declared {
                let sym: String = symbol.iter().collect();
                all.push((at, at, cs(&format!("extern {konst}f32 {sym};\n"))));
            }
            let text = edit(source, &all);
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT { break; }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for o in out { if !uniq.contains(&o) { uniq.push(o); } }
    uniq.truncate(LIMIT);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "pool_word_literal_swap.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 5 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            let asm = match a.get(3) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            let mut words: Vec<(Text, i128)> = vec![];
            if let Some(w) = a.get(4) {
                if *w != "none" && !(ffi && *w == "0") {
                    if !w.starts_with('[') { return Some("ni".into()); }
                    for p in items(w) {
                        let kv = items(p);
                        if kv.len() != 2 { return Some("ni".into()); }
                        let Some(k) = str_arg(kv[0], ffi) else { return Some("ni".into()) };
                        let Ok(v) = kv[1].parse::<i128>() else { return Some("ni".into()) };
                        words.push((k, v));
                    }
                }
            }
            Some(list(&variants(&source, &fname, &header, &asm, &words), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
