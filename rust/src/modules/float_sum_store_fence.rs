//! float_sum_store_fence.py: a float sum split around a run of stores, the first add's operands swapped and a one-shot
//! scope inside the run. `variants(source, name)` agrees with the Python for every argument (no `None`).
use super::csource::{grp, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::fullmatch;
use super::wave5_l_util::{answer, esc, Text};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "float_sum_store_fence";
const FENCE: &str = "do { } while (0);\n";
const MOST: usize = 8;

fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| py_isspace(c)).count()
}

/// `_statements(clean, start, end)`: `(start, end)` of each `;`-ended statement, empty `{ }` blocks skipped; `None` when
/// anything else is in the way.
fn statements(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut at = start;
    let empty_block = re(r"\{\s*\}");
    let leading = re(r"\{\s*\}\s*");
    for (i, &c) in clean[start..end].iter().enumerate() {
        if c != ';' {
            continue;
        }
        let stop = start + i + 1;
        let piece = &clean[at..stop];
        // re.sub(r'\{\s*\}', ' ', piece), then a search for braces
        let mut left = false;
        let mut last = 0;
        for m in empty_block.find_all(piece) {
            if piece[last..m[0].unwrap()].iter().any(|&c| c == '{' || c == '}') {
                left = true;
            }
            last = m[1].unwrap();
        }
        if piece[last..].iter().any(|&c| c == '{' || c == '}') {
            left = true;
        }
        if left {
            return None;
        }
        let mut lead = lstrip_len(piece);
        while let Some(e) = leading.match_at(&clean[..stop], at + lead) {
            lead += e[1].unwrap() - (at + lead);
        }
        out.push((at + lead, stop));
        at = stop;
    }
    let tail = &clean[at..end];
    if !strip(tail).is_empty() && fullmatch(&[&cs(r"(?:\s|\{\s*\})*")], 0, tail).is_none() {
        return None;
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let first_re = re(&format!(r"(?<![\w.>\]])({IDENT})\s*=\s*({IDENT})\s*\+\s*({IDENT})\s*;"));
    let jump = re(r"\b(?:return|goto|break|continue|if|else|for|while|do|switch|case|asm|__asm__)\b");
    let call = re(&format!(r"\b{IDENT}\s*\(\s*(?!\s*(?:\w+\s*)+\**\s*\))"));
    let lead = re(r"\s*(?:\*|\(\*)?[\w(\[]");
    let mut found: Vec<(String, Text)> = vec![];
    for first in finditer(&first_re, clean, part.opening, part.end) {
        let v = grp(clean, &first, 1).unwrap();
        let ve = esc(v);
        let add = re(&format!(r"(?<![\w.>\]]){ve}\s*(?:\+=\s*{IDENT}|=\s*{ve}\s*\+\s*{IDENT})\s*;"));
        let limit = &clean[..part.end.min(clean.len())];
        let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
        let Some(second) = (if fe <= limit.len() { add.search(limit, fe) } else { None }) else { continue };
        let Some(run) = statements(clean, fe, second[0].unwrap()) else { continue };
        if !(2..=MOST).contains(&run.len()) {
            continue;
        }
        let word = re(&format!(r"\b{ve}\b"));
        let bad = run.iter().any(|&(s, e)| {
            let t = &clean[s..e];
            jump.search(t, 0).is_some()
                || call.search(t, 0).is_some()
                || word.search(t, 0).is_some()
                || !t.contains(&'=')
                || lead.match_at(t, 0).is_none()
        });
        if bad {
            continue;
        }
        let (a, b) = (grp(clean, &first, 2).unwrap(), grp(clean, &first, 3).unwrap());
        let (a_span, b_span) = ((first[4].unwrap(), first[5].unwrap()), (first[6].unwrap(), first[7].unwrap()));
        let swap: Vec<Edit> = vec![(a_span.0, a_span.1, b.to_vec()), (b_span.0, b_span.1, a.to_vec())];
        let _ = fs;
        if a == b {
            continue;
        }
        let fences: Vec<Edit> = (1..run.len()).map(|k| (run[k].0, run[k].0, cs(FENCE))).collect();
        found.push((FAMILY.to_string(), edit(source, &swap)));
        for f in &fences {
            found.push((FAMILY.to_string(), edit(source, &[f.clone()])));
        }
        for f in &fences {
            let mut e = swap.clone();
            e.push(f.clone());
            found.push((FAMILY.to_string(), edit(source, &e)));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (family, text) in found {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((family, text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sum_store_fence.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
