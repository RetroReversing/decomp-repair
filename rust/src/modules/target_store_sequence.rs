//! target_store_sequence.py: a run of field stores through one pointer, written in the order the target's stores have.
//! Complete for every argument; where the Python raises (an octal-looking literal) the answer is `ni`.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::wave3_m_util::{find_ch, strip};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "target_store_sequence";
const LIMIT: usize = 6;
const NUMBER: &str = r"0[xX][0-9A-Fa-f]+|\d+";

fn txt(t: &[char]) -> String { t.iter().collect() }

fn width_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "long" | "unsigned" | "unsigned int" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `int(text, 0)` for `[-]0x..` or decimal digits; `Err` when Python raises or the value exceeds 128 bits.
fn int0(t: &str) -> R<i128> {
    let (neg, body) = match t.strip_prefix('-') { Some(b) => (true, b), None => (false, t) };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).map_err(|_| ())?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return Err(()); }
        body.parse::<i128>().map_err(|_| ())?
    };
    Ok(if neg { -v } else { v })
}

/// `_unwrap(text)`.
fn unwrap(t: &[char]) -> Text {
    let mut t = strip(t).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) { t = strip(&t[1..t.len() - 1]).to_vec(); }
    t
}

type Store = (Text, i128, i128, Text);

/// `_store(text)`: `(base, offset, width, value)`.
fn store(t: &[char]) -> R<Option<Store>> {
    let Some(assigned) = re(r"(?<![=!<>])(?:<<|>>|[-+*/%&|^])?=(?!=)").search(t, 0) else { return Ok(None) };
    let lhs = unwrap(&t[..assigned[0].unwrap()]);
    let value = t[assigned[1].unwrap()..t.len().saturating_sub(1)].to_vec();
    let field = re(&format!(r"M2C_FIELD\s*\(\s*([^,;]+?)\s*,\s*(?:volatile\s+)?([A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*)\s*(\**)\s*\*\s*,\s*({NUMBER})\s*\)\Z"))
        .match_at(&lhs, 0);
    let (base, off, kind, stars) = if let Some(f) = field {
        (group(&lhs, &f, 1).to_vec(), group(&lhs, &f, 4).to_vec(), group(&lhs, &f, 2).to_vec(), group(&lhs, &f, 3).to_vec())
    } else {
        let Some(cast) = re(r"\*\s*\(\s*(?:volatile\s+)?([A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*)\s*(\**)\s*\*\s*\)\s*(?=\()").match_at(&lhs, 0) else { return Ok(None) };
        if close(&lhs, cast[1].unwrap(), '(', ')') != Some(lhs.len()) { return Ok(None); }
        let inner = strip(&lhs[(cast[1].unwrap() + 1).min(lhs.len())..lhs.len().saturating_sub(1)]).to_vec();
        let Some(f) = re(&format!(r"\(\s*(?:char|u8|s8|unsigned char|signed char)\s*\*\s*\)\s*(.+?)\s*\+\s*({NUMBER})\Z")).match_at(&inner, 0) else { return Ok(None) };
        (group(&inner, &f, 1).to_vec(), group(&inner, &f, 2).to_vec(), group(&lhs, &cast, 1).to_vec(), group(&lhs, &cast, 2).to_vec())
    };
    let width = if !stars.is_empty() { Some(4) } else {
        let k: Vec<String> = txt(&kind).split_whitespace().map(|s| s.to_string()).collect();
        width_of(&k.join(" "))
    };
    let Some(width) = width else { return Ok(None) };
    let base: Text = unwrap(&base).into_iter().filter(|&c| !crate::scan::py_isspace(c)).collect();
    Ok(Some((base, int0(&txt(&off))?, width, value)))
}

/// `_movable(run)`.
fn movable(run: &[Store]) -> R<bool> {
    let offsets: Vec<i128> = run.iter().map(|s| s.1).collect();
    let mut cells: Vec<(i128, i128)> = run.iter().map(|s| (s.1, s.2)).collect();
    cells.sort();
    cells.dedup();
    if cells.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) { return Ok(false); }
    let cast = re(r"\(\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*\s*\**\s*\)");
    let effect = re(r"(?<![\w.>])(?!(?:sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(|[\])]\s*\(|\+\+|--|(?<![=!<>])=(?!=)");
    let plus = re(&format!(r"\+\s*({NUMBER})\s*\)"));
    for (base, offset, _, value) in run {
        if effect.search(&sub(&cast, value, &[' ']), 0).is_some() { return Ok(false); }
        let squeezed: Text = value.iter().copied().filter(|&c| !crate::scan::py_isspace(c) && c != '(' && c != ')').collect();
        if squeezed.windows(base.len().max(1)).any(|w| w == base.as_slice()) || base.is_empty() {
            let mut read = vec![];
            for m in plus.find_all(value) { read.push(int0(&txt(group(value, &m, 1)))?); }
            if read.iter().any(|r| r != offset && offsets.contains(r)) { return Ok(false); }
        }
    }
    Ok(true)
}

type Line = (usize, usize); // the `text` group's span
type Run = Vec<(Line, Store)>;

/// `_runs(source, clean, start, end)`.
fn runs(source: &[char], clean: &[char], start: usize, end: usize) -> R<Vec<Run>> {
    let line_re = re_m(r"^[ \t]*([^;{}\n#]+;)[ \t]*(?=\n)");
    let (mut out, mut run): (Vec<Run>, Run) = (vec![], vec![]);
    let mut prev_end = 0usize; // `run[-1][0].end()`: the end of the whole line match
    for line in finditer(&line_re, clean, start, end) {
        let span = (line[2].unwrap(), line[3].unwrap());
        let st = store(&source[span.0..span.1])?;
        let joined = match (&st, run.last()) {
            (Some(s), Some(last)) => s.0 == last.1 .0 && strip(&clean[prev_end..line[0].unwrap()]).is_empty(),
            _ => false,
        };
        if !joined {
            if run.len() > 1 { out.push(std::mem::take(&mut run)); }
            run = vec![];
        }
        if let Some(s) = st { run.push((span, s)); prev_end = line[1].unwrap(); }
    }
    if run.len() > 1 { out.push(run); }
    Ok(out)
}

/// `_orders(keys, target)`.
fn orders(keys: &[(i128, i128)], target: &[(i128, i128)]) -> Vec<Vec<(i128, i128)>> {
    let size = keys.len();
    if size > target.len() { return vec![]; }
    let windows: Vec<&[(i128, i128)]> = (0..=target.len() - size).map(|i| &target[i..i + size]).collect();
    if windows.iter().any(|w| *w == keys) { return vec![]; }
    let mut want = keys.to_vec();
    want.sort();
    let mut found: Vec<Vec<(i128, i128)>> = vec![];
    for w in windows {
        let mut s = w.to_vec();
        s.sort();
        if s == want && !found.iter().any(|f| f.as_slice() == w) { found.push(w.to_vec()); }
    }
    found
}

/// `_reordered(source, run, order)`.
fn reordered(source: &[char], run: &Run, order: &[(i128, i128)]) -> Vec<(usize, usize, Text)> {
    let mut queues: BTreeMap<(i128, i128), Vec<Text>> = BTreeMap::new();
    for (span, (_, offset, width, _)) in run {
        queues.entry((*width, *offset)).or_default().push(source[span.0..span.1].to_vec());
    }
    run.iter().zip(order).map(|((span, _), key)| (span.0, span.1, queues.get_mut(key).unwrap().remove(0))).collect()
}

/// `_apply(source, edits)`.
fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    let mut s = source.to_vec();
    for (start, stop, t) in e.into_iter().rev() {
        let mut n = s[..start].to_vec();
        n.extend(t);
        n.extend_from_slice(&s[stop..]);
        s = n;
    }
    s
}

/// `variants(source, name, asm)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let span = find(source, name);
    let mut target: Vec<(i128, i128)> = vec![];
    for m in re(r"\b(sb|sh|sw|swc1)\s+\$\w+\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))?\s*\(\s*\$(\w+)\s*\)").find_all(asm) {
        if txt(group(asm, &m, 3)) == "sp" { continue; }
        let w = match txt(group(asm, &m, 1)).as_str() { "sb" => 1, "sh" => 2, _ => 4 };
        let off = if m[4].is_some() { int0(&txt(group(asm, &m, 2))).ok()? } else { 0 };
        target.push((w, off));
    }
    let Some(span) = span else { return Some(vec![]) };
    if target.len() < 2 { return Some(vec![]); }
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let mut sites: Vec<Vec<Vec<(usize, usize, Text)>>> = vec![];
    for run in runs(source, &clean, opening + 1, end - 1).ok()? {
        let keys: Vec<(i128, i128)> = run.iter().map(|(_, (_, o, w, _))| (*w, *o)).collect();
        let stores: Vec<Store> = run.iter().map(|(_, s)| s.clone()).collect();
        if !movable(&stores).ok()? { continue; }
        let os = orders(&keys, &target);
        if !os.is_empty() { sites.push(os.iter().take(3).map(|o| reordered(source, &run, o)).collect()); }
    }
    let mut result: Vec<Text> = vec![];
    if sites.len() > 1 {
        let all: Vec<(usize, usize, Text)> = sites.iter().flat_map(|s| s[0].iter().cloned()).collect();
        result.push(apply(source, &all));
    }
    for site in &sites { for edits in site { result.push(apply(source, edits)); } }
    let mut seen: Vec<Text> = vec![];
    for t in result { if !seen.contains(&t) { seen.push(t); } }
    Some(seen.into_iter().filter(|t| t.as_slice() != source).take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_store_sequence.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
