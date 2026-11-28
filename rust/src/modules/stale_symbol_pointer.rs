//! stale_symbol_pointer.py: a pointer local m2c read where it was never set to that array, written as the array itself.
//! `variants` answers `Err(())` (`ni`) where Python raises (`int('010', 0)` of a read's offset, or the brace scan hands
//! the function back); complete otherwise.
use super::arm_block_support::brace_pairs;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "stale_symbol_pointer";
const FAMILY_READ: &str = "stale_symbol_pointer_read";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn size(t: &str) -> Option<i128> {
    match t {
        "char" | "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "int" => Some(4),
        _ => None,
    }
}

fn access(array: &str, element: &str, cast: &str, offset: i128) -> String {
    let (sz, wanted) = (size(element), size(cast));
    if let Some(s) = sz {
        if wanted == Some(s) && offset % s == 0 {
            let text = format!("{array}[{}]", offset / s);
            return if element == cast || s == 1 { text } else { format!("(({cast} *) {array})[{}]", offset / s) };
        }
    }
    if let Some(w) = wanted {
        if offset % w == 0 {
            return format!("(({cast} *) {array})[{}]", offset / w);
        }
    }
    format!("*(({cast} *) (((char *) {array}) + {offset}))")
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// `int(text, 0)` of `0x[0-9A-Fa-f]+` or `\d+`; `None` where Python raises or the value is huge.
fn int0(t: &[char]) -> Option<i128> {
    let s = string(t);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') {
        return if s.chars().all(|c| c == '0') { Some(0) } else { None };
    }
    s.parse().ok()
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end);
    let mut arrays: Vec<(String, String)> = vec![];
    let ext = re(&format!(r"\bextern\s+(?P<type>{IDENT})\s+(?P<name>{IDENT})\s*\[\s*\w*\s*\]\s*;"));
    for m in ext.find_all(clean) {
        let (ty, n) = (string(group(clean, &m, 1)), string(group(clean, &m, 2)));
        match arrays.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = ty,
            None => arrays.push((n, ty)),
        }
    }
    if arrays.is_empty() {
        return Ok(vec![]);
    }
    let body = slice(clean, lo, hi);
    let Some(pairs) = brace_pairs(clean, lo as isize, hi as isize) else { return Err(()) };
    let Some(blocks) = pairs else { return Ok(vec![]) };
    let mut out: Vec<(Text, Text)> = vec![];
    let assigned = re(&format!(r"(?<![\w.>])(?P<local>{IDENT})\s*=\s*(?P<array>{IDENT})\s*;"));
    for hit in finditer(&assigned, body, 0, body.len()) {
        let (local, array) = (string(group(body, &hit, 1)), string(group(body, &hit, 2)));
        let element = arrays.iter().find(|(k, _)| *k == array).map(|(_, v)| v.clone());
        let Some(element) = element else { continue };
        let l = string(&escape(&cs(&local)));
        if arrays.iter().any(|(k, _)| *k == local) || re(&format!(r"\*\s*{l}\s*[;,]")).search(body, 0).is_none() {
            continue;
        }
        let (start, end) = (lo + hit[2].unwrap(), lo + hit[1].unwrap());
        let home = blocks.iter().filter(|(o, c)| *o < start && start < *c).fold(None, |best: Option<(usize, usize)>, &(o, c)| match best {
            Some(b) if o <= b.0 => Some(b),
            _ => Some((o, c)),
        });
        let Some(home) = home else { continue };
        let again = re(&format!(r"(?<![\w.>*])\b{l}\s*=(?!=)")).search(&clean[..hi.min(clean.len())], end);
        let stop = again.map_or(hi, |a| a[0].unwrap());
        let read = re(&format!(
            r"\*\s*\(\s*\(\s*(?P<cast>{IDENT})\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*{l}\s*\)\s*\+\s*(?P<offset>0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)"
        ));
        let reads = finditer(&read, clean, end, stop);
        let stale: Vec<&Vec<Option<usize>>> = reads.iter().filter(|r| r[0].unwrap() > home.1).collect();
        if stale.is_empty() {
            continue;
        }
        let mut rewrite: Vec<(usize, Edit)> = vec![];
        for r in &reads {
            let offset = int0(group(clean, r, 2)).ok_or(())?;
            let t = access(&array, &element, &string(group(clean, r, 1)), offset);
            rewrite.push((r[0].unwrap(), (r[0].unwrap(), r[1].unwrap(), cs(&t))));
        }
        let uses = re(&format!(r"(?<![\w.>])\b{l}\b")).find_all(slice(clean, end, stop)).len();
        let mut edits: Vec<Edit> = rewrite.iter().map(|(_, e)| e.clone()).collect();
        if uses == reads.len() {
            edits.push((start, end, vec![]));
        }
        out.push((cs(FAMILY), edit(source, &edits)));
        let only: Vec<Edit> = stale.iter().map(|r| rewrite.iter().find(|(k, _)| *k == r[0].unwrap()).unwrap().1.clone()).collect();
        out.push((cs(FAMILY_READ), edit(source, &only)));
    }
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut unique = vec![];
    for (family, child) in out {
        if !seen.contains(&child) {
            seen.push(child.clone());
            unique.push((family, child));
        }
    }
    unique.truncate(LIMIT);
    Ok(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "stale_symbol_pointer.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
