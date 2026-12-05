//! store_order_climb.py: a hill climb over the order of a long block of independent statements.
//! `blocks` and `moves` answer `None` (ni) where Python raises. `climb` takes the caller's scorer as a closure and has no
//! dispatch arm (a callback cannot cross the text wire); `blocks` answers the group's `(start, end)` spans only.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, slice};
use super::store_run_order::{find_records, gather_names, moves as group_moves, rebuild, segments, Group};
use super::cs;
use std::collections::HashSet;

type Text = Vec<char>;

pub const MINIMUM: usize = 8;
pub const PLATEAU: usize = 60;
pub const BUDGET: usize = 300;

/// `blocks(source, name, header, minimum)`: the runs of `minimum` or more candidates; `None` when Python raises.
pub fn blocks(source: &[char], name: &[char], header: &[char], minimum: usize) -> Option<Vec<Group>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let names = gather_names(&part, source);
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let records = find_records(&both);
    let segs = segments(source, &part, &names, &records, &HashSet::new(), &HashSet::new()).ok()?;
    Some(segs.into_iter().filter(|g| g.len() >= minimum).collect())
}

/// `moves(source, name, header, minimum)`: every single-line move of every long block, best-ranked first.
pub fn moves(source: &[char], name: &[char], header: &[char], minimum: usize) -> Option<Vec<Text>> {
    let mut ranked = vec![];
    let groups = blocks(source, name, header, minimum)?;
    for (number, group) in groups.iter().enumerate() {
        for (rank, distance, order) in group_moves(group, &HashSet::new()) {
            ranked.push((rank, distance, number, order));
        }
    }
    ranked.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    let mut children: Vec<Text> = vec![];
    for (_, _, number, order) in ranked {
        let child = rebuild(source, &groups[number], &order);
        if child != source && !children.contains(&child) {
            children.push(child);
        }
    }
    Some(children)
}

/// `climb(source, name, scorer, header, budget, minimum, plateau)`: (best source, its score, scorer calls). `scorer` returns
/// the number to minimise or `None` for a candidate that does not compile. `None` when Python would raise.
pub fn climb(source: &[char], name: &[char], scorer: &mut dyn FnMut(&[char]) -> Option<i64>, header: &[char], budget: usize, minimum: usize, plateau: usize) -> Option<(Text, Option<i64>, usize)> {
    let mut calls = 0usize;
    let mut score = |t: &[char], calls: &mut usize| {
        *calls += 1;
        scorer(t)
    };
    let mut current = source.to_vec();
    let mut current_score = score(&current, &mut calls);
    let mut best = current.clone();
    let mut best_score = current_score;
    if current_score.is_none() {
        return Some((source.to_vec(), None, calls));
    }
    let mut seen: HashSet<Text> = HashSet::from([source.to_vec()]);
    let mut ties = 0usize;
    while current_score != Some(0) && calls < budget {
        let mut fallback: Option<Text> = None;
        let mut moved = false;
        for child in moves(&current, name, header, minimum)? {
            if seen.contains(&child) { continue; }
            if calls >= budget { break; }
            seen.insert(child.clone());
            let Some(value) = score(&child, &mut calls) else { continue };
            if value < current_score.unwrap() {
                current = child;
                current_score = Some(value);
                ties = 0;
                moved = true;
                break;
            }
            if Some(value) == current_score && fallback.is_none() {
                fallback = Some(child);
            }
        }
        if !moved {
            match fallback {
                Some(f) if ties < plateau => {
                    current = f;
                    ties += 1;
                }
                _ => break,
            }
        }
        if current_score < best_score {
            best = current.clone();
            best_score = current_score;
        }
    }
    Some((best, best_score, calls))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_order_climb.blocks" => Some(match blocks(&text(a[0]), &text(a[1]), &text(a[2]), int(a[3]) as usize) {
            Some(v) => list(&v, |g| list(g, |(st, en, _)| tuple(&[st.to_string(), en.to_string()]))),
            None => "ni".to_string(),
        }),
        "store_order_climb.moves" => Some(match moves(&text(a[0]), &text(a[1]), &text(a[2]), int(a[3]) as usize) {
            Some(v) => list(&v, |t| s(t)),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}

#[allow(dead_code)]
fn _unused() -> Text { cs("") }
