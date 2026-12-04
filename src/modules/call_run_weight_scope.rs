//! call_run_weight_scope.py: three to eight consecutive calls to distinct-then-repeating callees wrapped in
//! `do { } while (0);` scopes of depth 1, 4, 8, 12 and 15.
//! `None` from `variants`: the brace or statement scan declines (Python wraps or raises there).
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice};
use super::cs;
use std::collections::HashSet;

const FAMILY: &str = "call_run_weight_scope";
const DEPTHS: [usize; 5] = [1, 4, 8, 12, 15];
const LIMIT: usize = 30;

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&both, 0).is_some() {
        return Some(vec![]);
    }
    let define = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b"));
    let macros: HashSet<Vec<char>> = finditer(&define, &both, 0, both.len()).iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let clean = &part.clean;
    let hi = if clean.get(part.end) == Some(&'}') { part.end + 1 } else { part.end };
    let found = brace_pairs(clean, part.opening as isize, hi as isize)?;
    let mut pairs = found.unwrap_or_default();
    if pairs.is_empty() {
        return Some(vec![]);
    }
    pairs.sort();
    let call = re(&format!(r"\s*({IDENT})\s*\("));
    let ident = re(IDENT);
    let mut result = vec![];
    let keywords: [&str; 6] = ["if", "while", "for", "switch", "sizeof", "return"];
    for (opening, closing) in pairs {
        let spans = statements(clean, opening as isize + 1, closing as isize)?;
        let mut runs: Vec<Vec<(usize, usize, Vec<char>)>> = vec![];
        let mut run: Vec<(usize, usize, Vec<char>)> = vec![];
        for (start, end) in spans {
            let text = slice(clean, start, end);
            let hit = call.match_at(text, 0);
            let ok = match &hit {
                Some(h) => {
                    let callee = group(text, h, 1);
                    let stop = close_paren(clean, start + h[1].unwrap() - 1);
                    let tail_ok = stop.is_some_and(|s| {
                        let tail = slice(clean, s, end);
                        re(r"\s*;").match_at(tail, 0).is_some_and(|m| m[1] == Some(tail.len()))
                    });
                    let mentions = finditer(&ident, text, 0, text.len()).iter().any(|m| macros.contains(group(text, m, 0)));
                    !macros.contains(callee) && !keywords.iter().any(|k| cs(k) == callee) && tail_ok && !mentions
                }
                None => false,
            };
            if ok {
                let callee = group(text, hit.as_ref().unwrap(), 1).to_vec();
                if run.last().is_some_and(|r| r.2 != callee) {
                    runs.push(std::mem::take(&mut run));
                }
                run.push((start, end, callee));
            } else {
                runs.push(std::mem::take(&mut run));
            }
        }
        runs.push(run);
        for run in runs {
            if run.len() < 3 || run.len() > 8 {
                continue;
            }
            let (start, end) = (run[0].0, run[run.len() - 1].1);
            let block = slice(source, start, end);
            for depth in DEPTHS {
                let mut wrapped = cs(&"do { ".repeat(depth));
                wrapped.extend_from_slice(block);
                wrapped.extend_from_slice(&cs(&" } while (0);".repeat(depth)));
                result.push((cs(FAMILY), edit(source, &[(start, end, wrapped)])));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_run_weight_scope.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
