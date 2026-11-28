//! indexed_record_stores.py: constant stores through a record's pointer member, `T[i].p`, in one spelling, offset order and
//! the target's widths. `None`: the Python raises (`int('010', 0)` on an offset) or an offset exceeds 128 bits.
use super::jutil::*;
use super::{cs, csource, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::{HashMap, HashSet};

const FAMILY: &str = "indexed_record_stores";
const NAME: &str = r"[A-Za-z_]\w*";

fn spelled(source: &[char]) -> Vec<char> {
    let pats = [
        format!(r"\(\s*({NAME})\s*\+\s*({NAME})\s*\)\s*->\s*({NAME})\b"),
        format!(r"\(\s*\*\s*\(\s*&\s*({NAME})\s*\[\s*({NAME})\s*\]\s*\)\s*\)\s*\.\s*({NAME})\b"),
    ];
    let mut cur = source.to_vec();
    for p in pats {
        let re = rx(&[&cs(&p)], 0);
        let mut out = vec![];
        let mut at = 0;
        for m in re.find_all(&cur) {
            out.extend_from_slice(&cur[at..m[0].unwrap()]);
            out.extend(join(&[group(&cur, &m, 1).unwrap(), &cs("["), group(&cur, &m, 2).unwrap(), &cs("]."), group(&cur, &m, 3).unwrap()]));
            at = m[1].unwrap();
        }
        out.extend_from_slice(&cur[at..]);
        cur = out;
    }
    cur
}

fn store_re() -> Regex {
    let base = format!(r"(?P<base>{NAME}\s*\[\s*{NAME}\s*\]\s*\.\s*{NAME})");
    let value = r"(?P<value>-?(?:0[xX][0-9a-fA-F]+|\d+))";
    let ty = r"(?P<type>s8|u8|s16|u16|s32|u32)";
    let p = format!(
        r"^[ \t]*(?P<text>\*\s*\(\s*\(\s*{ty}\s*\*\s*\)\s*(?:\(\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*\)\s*\+\s*(?P<offset>0[xX][0-9a-fA-F]+|\d+)\s*\)|(?P<bare>{NAME}\s*\[\s*{NAME}\s*\]\s*\.\s*{NAME}))\s*\)\s*=\s*{value}\s*;)[ \t]*$"
    );
    rx(&[&cs(&p)], MULTILINE)
}

type Hit = Vec<Option<usize>>;

fn offset(re: &Regex, clean: &[char], s: &Hit) -> Option<u128> {
    match named(re, clean, s, "offset") {
        None => Some(0),
        Some(o) => int0(o),
    }
}

fn base_of(re: &Regex, clean: &[char], s: &Hit) -> Vec<char> {
    let b = named(re, clean, s, "base").or_else(|| named(re, clean, s, "bare")).unwrap();
    // `.split()` then comparison: whitespace-insensitive, so compare the words.
    let mut words: Vec<Vec<char>> = vec![];
    let mut cur = vec![];
    for &c in b {
        if py_isspace(c) {
            if !cur.is_empty() { words.push(std::mem::take(&mut cur)); }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() { words.push(cur); }
    let mut out = vec![];
    for (i, w) in words.iter().enumerate() {
        if i > 0 { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

/// `_runs`: lists of consecutive store matches through one base, apart only by assignments to locals nothing reads.
fn runs(clean: &[char], lo: usize, hi: usize, re: &Regex) -> Vec<Vec<Hit>> {
    let assign_re = rx(&[&cs(&format!(r"({NAME})\s*=(?!=)"))], 0);
    let assign_all = rx(&[&cs(&format!(r"\s*(?:({NAME})\s*=(?!=)[^;]*;\s*)*\Z"))], 0);
    let region = sl(clean, lo, hi);
    let (mut out, mut run): (Vec<Vec<Hit>>, Vec<Hit>) = (vec![], vec![]);
    for store in finditer(re, clean, lo as isize, hi) {
        if let Some(last) = run.last() {
            let gap = sl(clean, last[1].unwrap(), store[0].unwrap());
            let mut unread = true;
            for m in assign_re.find_all(gap) {
                let n = group(gap, &m, 1).unwrap();
                let count = rx(&[&cs(r"\b"), n, &cs(r"\b")], 0).find_all(region).len();
                if count > 2 {
                    unread = false;
                }
            }
            let same = base_of(re, clean, &store) == base_of(re, clean, last);
            if !(same && assign_all.match_at(gap, 0).is_some() && unread) {
                out.push(std::mem::take(&mut run));
            }
        }
        run.push(store);
    }
    out.push(run);
    out.into_iter().filter(|r| r.len() > 1).collect()
}

fn ordered(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let Some(span) = csource::find(source, name) else { return Some(source.to_vec()) };
    let re = store_re();
    let clean = csource::blank(source);
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for run in runs(&clean, span.0, span.1, &re) {
        let offs: Vec<u128> = run.iter().map(|s| offset(&re, &clean, s)).collect::<Option<_>>()?;
        let set: HashSet<u128> = offs.iter().copied().collect();
        if set.len() != run.len() {
            continue;
        }
        let mut idx: Vec<usize> = (0..run.len()).collect();
        idx.sort_by_key(|&i| offs[i]);
        for (slot, &i) in run.iter().zip(idx.iter()) {
            let (ss, se) = named_span(&re, slot, "text").unwrap();
            let (ts, te) = named_span(&re, &run[i], "text").unwrap();
            edits.push((ss, se, source[ts..te].to_vec()));
        }
    }
    edits.sort();
    edits.reverse();
    let mut src = source.to_vec();
    for (s, e, t) in edits {
        src = join(&[sl(&src, 0, s), &t, sl(&src, e, usize::MAX)]);
    }
    Some(src)
}

fn widths(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<char>> {
    let Some(span) = csource::find(source, name) else { return Some(source.to_vec()) };
    if asm.is_empty() {
        return Some(source.to_vec());
    }
    let asm_store = rx(&[&cs(r"\b(s[bhw])\s+\$\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$(?!sp\b)\w+\)")], 0);
    let mut seen: HashMap<u128, HashSet<u32>> = HashMap::new();
    for m in asm_store.find_all(asm) {
        let w = match group(asm, &m, 1).unwrap() {
            ['s', 'b'] => 8,
            ['s', 'h'] => 16,
            _ => 32,
        };
        seen.entry(int0(group(asm, &m, 2).unwrap())?).or_default().insert(w);
    }
    let re = store_re();
    let clean = csource::blank(source);
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for store in finditer(&re, &clean, span.0 as isize, span.1) {
        let off = offset(&re, &clean, &store)?;
        if let Some(ws) = seen.get(&off) {
            if ws.len() == 1 {
                let width = *ws.iter().next().unwrap();
                let ty = named(&re, &clean, &store, "type").unwrap();
                let cur: u32 = ty[1..].iter().collect::<String>().parse().unwrap();
                if width != cur {
                    let (ts, te) = named_span(&re, &store, "type").unwrap();
                    edits.push((ts, te, join(&[&ty[..1], &cs(&width.to_string())])));
                }
            }
        }
    }
    let mut src = source.to_vec();
    for (s, e, t) in edits.into_iter().rev() {
        src = join(&[sl(&src, 0, s), &t, sl(&src, e, usize::MAX)]);
    }
    Some(src)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if csource::find(source, name).is_none() {
        return Some(vec![]);
    }
    let sp = spelled(source);
    let a = widths(&ordered(&sp, name)?, name, asm)?;
    let d = ordered(source, name)?;
    let e = widths(source, name, asm)?;
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    for child in [a, sp, d, e] {
        if child != source && !result.iter().any(|(_, c)| *c == child) {
            result.push((cs(FAMILY), child));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "indexed_record_stores.variants" => Some(variants_out(variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        _ => None,
    }
}
