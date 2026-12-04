//! shared_decrement_in_place.py: `(n - 1) + A` and `(n - 1) + B` in one block, written with `n` decremented once.
use super::fmt::*;
use super::integer_repair_support::{edit, locals_for, view};
use super::pattern_repairs::{close, finditer, group, lstrip, re, slice, slice_from, Edit};
use super::wave3_m_util::{find_ch, int0, rfind_ch};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "shared_decrement_in_place";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";
const LIMIT: usize = 4;

/// `_loops(clean, opening, end)`. `None`: a `for`/`while` with no `(` after it while the text ends in a bracket (Python's `close(clean, -1)`).
fn loops(clean: &[char], opening: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    for hit in re(r"\b(?:for|while|do)\b").find_all(slice(clean, opening, end)) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut at = opening + he;
        if &clean[opening + hs..opening + he] != ['d', 'o'] {
            match find_ch(clean, '(', at, usize::MAX) {
                Some(paren) => at = close(clean, paren, '(', ')').unwrap_or(at),
                // Python's `close(clean, -1)` reads the last character: not a bracket it answers 0 (falsy, `or at`)
                None => match clean.last() {
                    Some('(') | Some(')') => return None,
                    _ => {}
                },
            }
        }
        at = clean.len() - lstrip(slice_from(clean, at)).len();
        let stop = if clean.get(at) == Some(&'{') { close(clean, at, '{', '}') } else { Some(find_ch(clean, ';', at, usize::MAX).map_or(0, |i| i + 1)) };
        out.push((opening + hs, match stop { Some(s) if s != 0 => s, _ => end }));
    }
    Some(out)
}

/// `variants(source, name)`. `None`: a missing `(`, or a constant Python's `int(.., 0)` rejects.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bgoto\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let loops = loops(clean, part.opening, part.end)?;
    let mut out = vec![];
    for decl in locals_for(&part) {
        let local: String = decl.name(&part).iter().collect();
        let pattern = re(&format!(r"(?<![\w*/%.>-])\b{local}\s*-\s*({NUMBER})\b\s*(?=\+\s*{NUMBER}\s*;)"));
        let hits = finditer(&pattern, clean, part.opening, part.end);
        if hits.len() < 2 {
            continue;
        }
        let ks: BTreeSet<&[char]> = hits.iter().map(|h| group(clean, h, 1)).collect();
        if ks.len() != 1 {
            continue;
        }
        let first = hits[0][0].unwrap();
        let last = hits[hits.len() - 1][1].unwrap();
        let start = [';', '{', '}'].iter().map(|&c| rfind_ch(clean, c, part.opening, first).map_or(-1, |i| i as i64)).max().unwrap() + 1;
        let start = start as usize;
        let stop = find_ch(clean, ';', last, usize::MAX).map_or(0, |i| i + 1);
        let window = slice(clean, start, stop);
        let word = re(&format!(r"\b{local}\b"));
        if window.contains(&'{') || window.contains(&'}') || word.find_all(window).len() != hits.len() || loops.iter().any(|&(a, b)| a <= first && first < b) {
            continue;
        }
        let rest = slice(clean, stop, part.end);
        if let Some(later) = word.search(rest, 0) {
            if re(r"\s*=(?!=)").match_at(slice_from(clean, stop + later[1].unwrap()), 0).is_none() {
                continue;
            }
        }
        let k = group(clean, &hits[0], 1);
        let kt: Text = {
            let mut t = k.to_vec();
            while matches!(t.last(), Some('u') | Some('U')) {
                t.pop();
            }
            t
        };
        let one = match int0(&kt) {
            Ok(v) => v == Some(1),
            Err(()) => return None,
        };
        let step = if one { format!("{local}--;") } else { format!("{local} -= {};", k.iter().collect::<String>()) };
        let first_line = clean.len() - lstrip(slice_from(clean, start)).len();
        let mut changes: Vec<Edit> = vec![(first_line, first_line, cs(&format!("{step}\n        ")))];
        for h in &hits {
            changes.push((h[0].unwrap(), h[1].unwrap(), cs(&format!("{local} "))));
        }
        out.push((FAMILY.to_string(), edit(source, &changes)));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "shared_decrement_in_place.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
