//! narrow_value_in_counter.py: a narrow value kept in a loop counter that no loop needs at that point, its reads cast back.
use super::jutil::*;
use super::{cs, csource, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "narrow_value_in_counter";
const LIMIT: usize = 6;

type Hit = Vec<Option<usize>>;

fn mentions(clean: &[char], word: &[char], lo: usize, hi: usize) -> Vec<Hit> {
    let re = rx(&[&cs(r"(?<![\w.])(?<!->)"), word, &cs(r"\b")], 0);
    finditer(&re, clean, lo as isize, hi)
}

/// `_sets`: the mention is the left side of a plain `=`.
fn sets(clean: &[char], hit: &Hit) -> bool {
    let e = hit[1].unwrap();
    let re = rx(&[&cs(r"\s*=(?!=)")], 0);
    re.match_at(sl(clean, e, e + 40), 0).is_some()
}

pub fn rewrites(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some((start, end)) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let region = sl(&clean, opening, end);
    if rx(&[&cs(r"\bgoto\b")], 0).search(region, 0).is_some() {
        return vec![];
    }
    let narrow_re = rx(&[&cs(r"^[ \t]*(u8|u16|s16)[ \t]+([A-Za-z_]\w*);[ \t]*\n")], MULTILINE);
    let wide_re = rx(&[&cs(r"^[ \t]*(?:s32|u32|int)[ \t]+([A-Za-z_]\w*);[ \t]*\n")], MULTILINE);
    let mut counters: Vec<(Vec<char>, Hit)> = vec![];
    for hit in finditer(&wide_re, &clean, opening as isize, end) {
        let w = group(&clean, &hit, 1).unwrap().to_vec();
        if rx(&[&cs(r"\bfor\s*\(\s*"), &w, &cs(r"\s*=")], 0).search(region, 0).is_some() {
            counters.push((w, hit));
        }
    }
    let mut result: Vec<Vec<char>> = vec![];
    for decl in finditer(&narrow_re, &clean, opening as isize, end) {
        let kind = group(&clean, &decl, 1).unwrap().to_vec();
        let narrow = group(&clean, &decl, 2).unwrap().to_vec();
        let uses = mentions(&clean, &narrow, decl[1].unwrap(), end);
        if uses.is_empty() || !sets(&clean, &uses[0]) {
            continue;
        }
        let bad = rx(&[&cs(r"(?:&\s*|\+\+|--)"), &narrow, &cs(r"\b|\b"), &narrow, &cs(r"\s*(?:\+\+|--|[-+*/%|&^]=|<<=|>>=)")], 0);
        if bad.search(region, 0).is_some() {
            continue;
        }
        let first = uses[0][0].unwrap();
        let last = uses[uses.len() - 1][1].unwrap();
        for (counter, counter_decl) in &counters {
            if rx(&[&cs(r"(?&)\s*"), counter, &cs(r"\b")], 0).search(region, 0).is_some() {
                continue;
            }
            let others = mentions(&clean, counter, counter_decl[1].unwrap(), end);
            if others.iter().any(|h| first <= h[0].unwrap() && h[0].unwrap() < last) {
                continue;
            }
            let later: Vec<&Hit> = others.iter().filter(|h| h[0].unwrap() >= last).collect();
            if !later.is_empty() && !sets(&clean, later[0]) {
                continue;
            }
            let mut pieces: Vec<char> = vec![];
            let mut at = 0;
            for u in &uses {
                pieces.extend_from_slice(sl(source, at, u[0].unwrap()));
                if sets(&clean, u) {
                    pieces.extend_from_slice(counter);
                } else {
                    pieces.extend(join(&[&cs("("), &kind, &cs(")"), counter]));
                }
                at = u[1].unwrap();
            }
            pieces.extend_from_slice(sl(source, at, usize::MAX));
            let text = join(&[sl(&pieces, 0, decl[0].unwrap()), sl(&pieces, decl[1].unwrap(), usize::MAX)]);
            if !result.contains(&text) {
                result.push(text);
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    rewrites(source, name).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "narrow_value_in_counter.variants" => Some(variants_out(Some(variants(&text(a[0]), &text(a[1]))))),
        "narrow_value_in_counter.rewrites" => {
            Some(super::fmt::list(&rewrites(&text(a[0]), &text(a[1])), |t| super::fmt::s(t)))
        }
        _ => None,
    }
}
