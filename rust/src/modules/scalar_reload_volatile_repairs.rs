//! scalar_reload_volatile_repairs.py: an extern scalar global stored and read back is declared `volatile`, one global at
//! a time and all together. Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice_from, span};
use super::{cs, escape};

const FAMILY: &str = "scalar_reload_volatile";
const SCALAR: &str = r"(?:(?:unsigned|signed|const)\s+)*(?:u8|s8|u16|s16|u32|s32|u64|s64|f32|f64|int|short|char|long|float|double|unsigned|signed|bool|size_t)(?:\s+(?:int|long|char|short))*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_reloaded(body, glob)`: `glob` is assigned and read again afterwards.
fn reloaded(body: &[char], glob: &[char]) -> bool {
    let word = re(&format!(r"\b{}\b", esc(glob)));
    let index = re(r"\s*\[");
    let store_rx = re(r"\s*(?:[-+*/|&^%]|<<|>>)?=(?!=)");
    let (mut stored, mut read_after) = (false, false);
    for m in word.find_all(body) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let before = rstrip(&body[..ms]);
        let ends = |s: &str| { let s = cs(s); before.ends_with(&s) };
        if ends("&") || ends(".") || ends("->") || index.match_at(&body[me..], 0).is_some() {
            return false;
        }
        let store = store_rx.match_at(&body[me..], 0).is_some() && !(ends("*") || ends("("));
        if store {
            stored = true;
        } else if stored {
            read_after = true;
        }
    }
    stored && read_after
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[span_.0..span_.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span_.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let body = &clean[opening..end];
    let extern_rx = re_m(&format!(r"^[ \t]*extern\s+(?P<type>{SCALAR})\s+(?P<g>[A-Za-z_]\w*)\s*;"));
    let (gt, gg) = (extern_rx.names["type"], extern_rx.names["g"]);
    let mut found: Vec<(usize, ())> = vec![];
    for decl in finditer(&extern_rx, &clean, 0, span_.0) {
        let ty = group(&clean, &decl, gt);
        let g = group(&clean, &decl, gg);
        let define = re_m(&format!(r"^[ \t]*#\s*define[^\n]*\b{}\b", g.iter().collect::<String>()));
        if ty.windows(8).any(|w| w == &cs("volatile")[..]) || define.search(&clean, 0).is_some() {
            continue;
        }
        if reloaded(body, g) {
            found.push((span(&decl, gt).0, ()));
        }
    }
    found.truncate(4);
    let apply = |starts: &[usize]| -> Text {
        let mut sorted = starts.to_vec();
        sorted.sort_by(|a, b| b.cmp(a));
        let mut text = source.to_vec();
        for st in sorted {
            let mut t = text[..st].to_vec();
            t.extend(cs("volatile "));
            t.extend_from_slice(slice_from(&text, st));
            text = t;
        }
        text
    };
    let mut result: Vec<(String, Text)> = found.iter().map(|&(st, _)| (FAMILY.to_string(), apply(&[st]))).collect();
    if found.len() > 1 {
        let all: Vec<usize> = found.iter().map(|f| f.0).collect();
        result.push((FAMILY.to_string(), apply(&all)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_reload_volatile_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
