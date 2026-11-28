//! field_mask_defer.py: bit fields pulled out of one word (`a = (v >> 5) & 0x1F;`) written shifts first, masks after.
//! `variants(source, name)` returns `[(family, new_source)]`.
use super::c_scan;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::wave3_m_util::strip;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Names = BTreeSet<Text>;
const FAMILY: &str = "field_mask_defer";
const LIMIT: usize = 10;
const TYPES: [&str; 9] = ["u8", "s8", "u16", "s16", "u32", "s32", "int", "unsigned", "signed"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}

/// A match of `STATEMENT`.
#[derive(Clone)]
struct Hit {
    start: usize,
    end: usize,
    lhs_start: usize,
    lhs: Text,
    op: Option<Text>,
    rhs: Text,
}

fn statement_regex() -> crate::pyre::Regex {
    re(&format!(r"([ \t]*)({IDENT})\s*([-+*/|&^]|<<|>>)?=(?!=)\s*([^;{{}}]+?)\s*;"))
}
fn split_pattern() -> String {
    format!(r"\(\s*([^;{{}}]*?>>\s*{NUMBER})\s*\)\s*&\s*({NUMBER})")
}

fn names(text: &[char]) -> Names {
    let mut out: Names = BTreeSet::new();
    for m in re(&format!(r"(?<![\w.>]){IDENT}(?!\s*\()")).find_all(text) {
        let n = text[m[0].unwrap()..m[1].unwrap()].to_vec();
        if !TYPES.contains(&st(&n).as_str()) && st(&n) != "char" && st(&n) != "short" {
            out.insert(n);
        }
    }
    out
}

fn statements(clean: &[char], lo: usize, hi: usize) -> Vec<Vec<Hit>> {
    let (mut runs, mut run, mut at): (Vec<Vec<Hit>>, Vec<Hit>, usize) = (vec![], vec![], lo);
    let bad = re(&format!(r"\+\+|--|\b{IDENT}\s*\("));
    for m in finditer(&statement_regex(), clean, lo, hi) {
        let hit = Hit {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            lhs_start: m[4].unwrap(),
            lhs: group(clean, &m, 2).to_vec(),
            op: m[6].map(|_| group(clean, &m, 3).to_vec()),
            rhs: group(clean, &m, 4).to_vec(),
        };
        let simple = bad.search(&hit.rhs, 0).is_none();
        if !strip(slice(clean, at, hit.start)).is_empty() || !simple {
            if run.len() > 1 {
                runs.push(std::mem::take(&mut run));
            }
            run = vec![];
        }
        at = hit.end;
        if simple {
            run.push(hit);
        }
    }
    if run.len() > 1 {
        runs.push(run);
    }
    runs
}

fn indent(clean: &[char], hit: &Hit) -> Text {
    let line = clean[..hit.lhs_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let head = &clean[line..hit.lhs_start];
    if strip(head).is_empty() { head.to_vec() } else { head.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect() }
}

#[derive(Clone)]
struct Piece {
    mask: bool,
    text: Text,
    writes: Names,
    reads: Names,
}

fn one(x: &[char]) -> Names {
    let mut s = BTreeSet::new();
    s.insert(x.to_vec());
    s
}

/// `_pieces(hit)`: the pieces of a statement and whether it was split.
fn pieces(hit: &Hit) -> (Vec<Piece>, bool) {
    let (lhs, rhs) = (&hit.lhs, &hit.rhs);
    let split = if hit.op.is_none() { fullmatch(&split_pattern(), rhs) } else { None };
    if let Some(sp) = split {
        let (shift, mask) = (group(rhs, &sp, 1), group(rhs, &sp, 2));
        return (
            vec![
                Piece { mask: false, text: cs(&format!("{} = {};", st(lhs), st(strip(shift)))), writes: one(lhs), reads: names(shift) },
                Piece { mask: true, text: cs(&format!("{} &= {};", st(lhs), st(mask))), writes: one(lhs), reads: one(lhs) },
            ],
            true,
        );
    }
    let is_mask = (hit.op.as_deref() == Some(&['&'][..]) && fullmatch(NUMBER, strip(rhs)).is_some())
        || (hit.op.is_none() && fullmatch(&format!(r"{IDENT}\s*&\s*{NUMBER}"), strip(rhs)).is_some());
    let mut reads = names(rhs);
    if hit.op.is_some() {
        reads.insert(lhs.clone());
    }
    let op = hit.op.as_ref().map(|o| st(o)).unwrap_or_default();
    (vec![Piece { mask: is_mask, text: cs(&format!("{} {}= {};", st(lhs), op, st(rhs))), writes: one(lhs), reads }], false)
}

fn order(ps: &[Piece]) -> Option<Vec<Piece>> {
    let mut moved: Vec<(usize, &Piece)> = ps.iter().enumerate().filter(|(_, p)| !p.mask).collect();
    moved.extend(ps.iter().enumerate().filter(|(_, p)| p.mask));
    for i in 0..moved.len() {
        for j in i + 1..moved.len() {
            let (a, b) = (moved[i], moved[j]);
            let ab: Names = b.1.writes.union(&b.1.reads).cloned().collect();
            if a.0 > b.0 && (a.1.writes.intersection(&ab).next().is_some() || b.1.writes.intersection(&a.1.reads).next().is_some()) {
                return None;
            }
        }
    }
    Some(moved.into_iter().map(|(_, p)| p.clone()).collect())
}

fn rewrite(clean: &[char], run: &[Hit]) -> Option<Vec<Edit>> {
    let (mut all, mut any_split) = (vec![], false);
    for hit in run {
        let (parts, _split) = pieces(hit);
        any_split |= _split;
        all.extend(parts);
    }
    if !any_split {
        return None;
    }
    let ordered = order(&all)?;
    if ordered.is_empty() {
        return None;
    }
    let mut sep: Text = vec!['\n'];
    sep.extend(indent(clean, &run[0]));
    let mut text: Text = vec![];
    for (i, p) in ordered.iter().enumerate() {
        if i > 0 {
            text.extend_from_slice(&sep);
        }
        text.extend_from_slice(&p.text);
    }
    Some(vec![(run[0].lhs_start, run.last().unwrap().end, text)])
}

fn defer_one(clean: &[char], run: &[Hit], index: usize) -> Option<Vec<Edit>> {
    let hit = &run[index];
    let (parts, split) = pieces(hit);
    let later = &run[index + 1..];
    if !split || later.is_empty() || later.iter().any(|h| names(&h.rhs).contains(&hit.lhs) || h.lhs == hit.lhs) {
        return None;
    }
    let mut ins: Text = vec!['\n'];
    ins.extend(indent(clean, &run[0]));
    ins.extend_from_slice(&parts[1].text);
    let last_end = run.last().unwrap().end;
    Some(vec![(hit.lhs_start, hit.end, parts[0].text.clone()), (last_end, last_end, ins)])
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut runs: Vec<Vec<Hit>> = vec![];
    let mut openings = vec![part.opening];
    let seg = slice(clean, part.opening + 1, part.end);
    openings.extend(re(r"\{").find_all(seg).iter().map(|m| m[0].unwrap()));
    for o in openings {
        let opening = if o == part.opening { o } else { o + part.opening + 1 };
        let close = c_scan::close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1);
        if close < 0 {
            continue;
        }
        let close = close as usize;
        let mut inner: Text = slice(clean, opening + 1, close).to_vec();
        for nested in re(r"\{").find_all(slice(clean, opening + 1, close)) {
            let start = nested[0].unwrap() + opening + 1;
            let end = c_scan::close(clean, start as isize, &['{'], &['}']).unwrap_or(-1);
            if end > 0 {
                // Python: `inner[start - opening - 1:end - opening] = '#' * (end - start + 1)`
                let a = (start - opening - 1).min(inner.len());
                let b = (end as usize - opening).min(inner.len()).max(a);
                inner.splice(a..b, std::iter::repeat('#').take(end as usize - start + 1));
            }
        }
        let mut text: Text = clean[..opening + 1].to_vec();
        text.extend_from_slice(&inner);
        text.extend_from_slice(&clean[close.min(clean.len())..]);
        for run in statements(&text, opening + 1, close) {
            let split = split_pattern();
            if run.iter().any(|h| fullmatch(&split, &h.rhs).is_some() && h.op.is_none()) {
                runs.push(run);
            }
        }
    }
    let mut results: Vec<(String, Text)> = vec![];
    let mut add = |edits: Option<Vec<Edit>>| {
        if let Some(edits) = edits {
            if !edits.is_empty() {
                let out = edit(source, &edits);
                let item = (FAMILY.to_string(), out);
                if item.1 != source && !results.contains(&item) {
                    results.push(item);
                }
            }
        }
    };
    let full: Vec<Option<Vec<Edit>>> = runs.iter().map(|run| rewrite(clean, run)).collect();
    for e in &full {
        add(e.clone());
    }
    for run in &runs {
        for i in 0..run.len() {
            add(defer_one(clean, run, i));
        }
    }
    if full.iter().filter(|e| e.as_ref().map_or(false, |v| !v.is_empty())).count() > 1 {
        add(Some(full.iter().flatten().flatten().cloned().collect()));
    }
    results.truncate(LIMIT);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_mask_defer.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
