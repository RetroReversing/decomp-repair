//! case_local_narrow.py: a function-level word local that only one `case` of a switch uses, and only as a byte or halfword,
//! declared in that case's own block at the width it is read as. `variants(source, name, header='')`; `Err(())`
//! where Python raises (`int(mask, 0)` on a literal with leading zeros), which `dispatch` hands back as `ni`.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::{grp, int0, sub};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "case_local_narrow";
const LIMIT: usize = 16;
const WORD: &str = r"(?:u32|s32|int|unsigned int|unsigned|long|unsigned long)";
const NARROW8: &str = r"(?:u8|s8|unsigned char|signed char|char)";
const NARROW16: &str = r"(?:u16|s16|unsigned short|short)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn read_bits(seg: &[char], local: &[char], n8: &BTreeSet<Text>, n16: &BTreeSet<Text>) -> Result<Option<u32>, ()> {
    let l = esc(local);
    let (assign, mask_rx, tail_rx, semi_rx) = (re(r"\s*=(?!=)"), re(r"\s*&\s*(0[xX][0-9a-fA-F]+|\d+)\b"), re(r"\s*[;)]"), re(r"\s*;"));
    let cast_rx = re(r"\(\s*(u8|s8|u16|s16)\s*\)\s*\(?\s*$");
    let dest_rx = re(&format!(r"(?:^|[;{{}}\n])\s*({IDENT})\s*=\s*$"));
    let mut widest = 0;
    for m in re(&format!(r"(?<![\w.>]){l}\b")).find_all(seg) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let after = &seg[me..];
        if assign.match_at(after, 0).is_some() {
            continue;
        }
        let mask = mask_rx.match_at(after, 0);
        let cast = cast_rx.search(&seg[..ms], 0);
        let dest = dest_rx.search(&seg[..ms], 0);
        let bits;
        if mask.as_ref().is_some_and(|mk| tail_rx.match_at(slice(after, mk[1].unwrap(), after.len()), 0).is_some()) {
            let v = match int0(grp(after, mask.as_ref().unwrap(), 1).unwrap()) {
                Ok(Some(v)) => v,
                Ok(None) => u128::MAX,
                Err(()) => return Err(()),
            };
            bits = if v <= 0xFF { Some(8) } else if v <= 0xFFFF { Some(16) } else { None };
        } else if let Some(c) = &cast {
            let g = grp(&seg[..ms], c, 1).unwrap();
            bits = Some(if g == cs("u8").as_slice() || g == cs("s8").as_slice() { 8 } else { 16 });
        } else if dest.as_ref().is_some_and(|d| {
            let g = grp(&seg[..ms], d, 1).unwrap().to_vec();
            semi_rx.match_at(after, 0).is_some() && (n8.contains(&g) || n16.contains(&g))
        }) {
            let g = grp(&seg[..ms], dest.as_ref().unwrap(), 1).unwrap().to_vec();
            bits = Some(if n8.contains(&g) { 8 } else { 16 });
        } else {
            return Ok(None);
        }
        let Some(b) = bits else { return Ok(None) };
        widest = widest.max(b);
    }
    Ok(if widest == 0 { None } else { Some(widest) })
}

fn findall1(rx: &str, t: &[char]) -> BTreeSet<Text> {
    re_m(rx).find_all(t).iter().map(|m| grp(t, m, 1).unwrap().to_vec()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    let mut words: Vec<(Text, (usize, usize))> = vec![];
    for m in re_m(&format!(r"^[ \t]*(?:register\s+)?{WORD}[ \t]+({IDENT})[ \t]*;[ \t]*\n")).find_all(body) {
        let w = grp(body, &m, 1).unwrap().to_vec();
        let sp = (m[0].unwrap(), m[1].unwrap());
        match words.iter_mut().find(|(k, _)| *k == w) {
            Some(e) => e.1 = sp,
            None => words.push((w, sp)),
        }
    }
    let n8 = findall1(&format!(r"^[ \t]*(?:register\s+)?{NARROW8}[ \t]+({IDENT})[ \t]*;"), body);
    let n16 = findall1(&format!(r"^[ \t]*(?:register\s+)?{NARROW16}[ \t]+({IDENT})[ \t]*;"), body);
    let cases = finditer(&re_m(r"^([ \t]*)(?:case\s+[^:\n]+|default)\s*:[ \t]*\n"), clean, lo, hi);
    let mut out = vec![];
    for (k, case) in cases.iter().enumerate() {
        let start = case[1].unwrap();
        let end = if k + 1 < cases.len() {
            cases[k + 1][0].unwrap()
        } else {
            match re_m(r"^[ \t]*\}").search(slice(clean, start, hi), 0) {
                Some(c) => start + c[0].unwrap(),
                None => hi,
            }
        };
        let seg = slice(clean, start, end);
        let (o, c) = (seg.iter().filter(|&&x| x == '{').count(), seg.iter().filter(|&&x| x == '}').count());
        if o != c || re(r"\bbreak\s*;\s*\}?\s*$").search(seg, 0).is_none() {
            continue;
        }
        for (local, dspan) in &words {
            let l = esc(local);
            let word = re(&format!(r"\b{l}\b"));
            if word.search(seg, 0).is_none() {
                continue;
            }
            let mut outside = slice(clean, lo, start).to_vec();
            outside.extend_from_slice(slice(clean, end, hi));
            if word.find_all(&outside).len() != 1 {
                continue;
            }
            let Some(bits) = read_bits(seg, local, &n8, &n16)? else { continue };
            let kinds: Vec<&str> = if bits == 8 { vec!["u8"] } else { vec!["u16", "s16"] };
            for kind in kinds {
                let mut text = slice(source, start, end).to_vec();
                if kind == "u8" {
                    let rx = re(&format!(r"(?<![\w.>]){l}\s*&\s*(?:0[xX]0*[fF][fF]|255)\b(?=\s*[;)])"));
                    text = sub(&rx, local, &text, 0);
                }
                let ind = grp(clean, case, 1).unwrap();
                let mut inner = text.clone();
                while inner.last() == Some(&'\n') {
                    inner.pop();
                }
                let mut new: Text = ind.to_vec();
                new.extend_from_slice(&cs("{\n"));
                new.extend_from_slice(ind);
                new.extend_from_slice(&cs(&format!("  {kind} ")));
                new.extend_from_slice(local);
                new.extend_from_slice(&cs(";\n"));
                new.extend_from_slice(&inner);
                new.push('\n');
                new.extend_from_slice(ind);
                new.extend_from_slice(&cs("}\n"));
                let (d0, d1) = (lo + dspan.0, lo + dspan.1);
                let mut t = slice(source, 0, d0).to_vec();
                t.extend_from_slice(slice(source, d1, start));
                t.extend_from_slice(&new);
                t.extend_from_slice(slice(source, end, source.len()));
                out.push((cs(FAMILY), t));
                if out.len() >= LIMIT {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_local_narrow.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            Err(()) => Some("ni".into()),
        },
        _ => None,
    }
}
