//! arm_scratch_block_locals.py: a scratch local shared by the arms of a switch, given a block of its own in every arm that sets
//! it before reading it. `variants(source, name)` is complete; it answers `None` (ni) where Python raises (`block_end` is
//! `None` in a comparison: unbalanced braces).
use super::csource::find;
use super::pattern_repairs::{close, group, re, slice, slice_from, splice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::DOTALL;
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "arm_scratch_block_locals";
const MAX_CHILDREN: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";
const SCALAR: &str = r"(?:[su](?:8|16|32)|unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|char|short|int)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn count(t: &[char], c: char, a: usize, b: usize) -> usize {
    slice(t, a, b).iter().filter(|&&x| x == c).count()
}

fn arms(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let text = slice(clean, start, end);
    let mut labels: Vec<(usize, usize)> = vec![];
    let mut depth = 0i64;
    for hit in re(r"[{}]|\b(?:case\b[^:;{}]*|default)\s*:(?!:)").find_all(text) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if b - a == 1 && text[a] == '{' {
            depth += 1;
        } else if b - a == 1 && text[a] == '}' {
            depth -= 1;
        } else if depth == 0 {
            labels.push((start + a, start + b));
        }
    }
    let mut out = vec![];
    for k in 0..labels.len() {
        let label_end = labels[k].1;
        let stop = if k + 1 < labels.len() { labels[k + 1].0 } else { end };
        if fullmatch(&[&cs(r"\s*")], 0, slice(clean, label_end, stop)).is_some() {
            continue;
        }
        out.push((label_end, stop));
    }
    out
}

fn prefix(clean: &[char], start: usize, stop: usize) -> usize {
    let text = slice(clean, start, stop);
    let mut depth = 0i64;
    for hit in re(r"[{}]|\b(?:goto\s+\w+|break|return\b[^;]*|continue)\s*;|(?<![\w:?])[A-Za-z_]\w*[ \t]*:(?![:=])").find_all(text) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if b - a == 1 && text[a] == '{' {
            depth += 1;
        } else if b - a == 1 && text[a] == '}' {
            depth -= 1;
        } else if depth == 0 {
            return start + a;
        }
    }
    stop
}

/// `_enclosing(clean, pos)`: braces around `pos` and where they close (`None`: never).
fn enclosing(clean: &[char], pos: usize) -> (usize, Option<usize>) {
    let mut depth = 0i64;
    for at in (0..pos.min(clean.len())).rev() {
        if clean[at] == '}' {
            depth += 1;
        } else if clean[at] == '{' {
            if depth == 0 {
                return (at, close(clean, at, '{', '}'));
            }
            depth -= 1;
        }
    }
    (0, None)
}

struct Decl {
    start: usize,
    end: usize,
    type_start: usize,
    ty: Text,
    name: Text,
}

fn starts_assignment(clean: &[char], var: &[char], at: usize) -> bool {
    re(&format!(r"{}\s*=(?!=)", esc(var))).match_at(slice_from(clean, at), 0).is_some()
}

/// `variants(source, name)`; `None`: Python raises, keep it.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let text = slice(source, span.0, span.1).to_vec();
    let mut clean = text.clone();
    let comment = crate::pyre::Regex::new(&cs(r"/\*.*?\*/"), DOTALL).unwrap();
    for m in comment.find_all(&text) {
        for c in &mut clean[m[0].unwrap()..m[1].unwrap()] {
            *c = ' ';
        }
    }
    let Some(sw) = re(r"\bswitch\s*\(").search(&clean, 0) else { return Some(vec![]) };
    let paren = close(&clean, sw[1].unwrap() - 1, '(', ')');
    let brace = clean.iter().position(|&c| c == '{');
    let brace = match (brace, paren) {
        // `clean.find('{', paren)`: from `paren` on; `None` start is the whole text
        (_, Some(p)) => clean.iter().enumerate().skip(p).find(|(_, &c)| c == '{').map(|(i, _)| i),
        (b, None) => b,
    };
    let (Some(paren), Some(brace)) = (paren, brace) else { return Some(vec![]) };
    if paren == 0 {
        return Some(vec![]);
    }
    let Some(shut) = close(&clean, brace, '{', '}') else { return Some(vec![]) };
    if shut == 0 {
        return Some(vec![]);
    }
    let arms = arms(&clean, brace + 1, shut.wrapping_sub(1).min(clean.len()));
    if arms.len() < 2 {
        return Some(vec![]);
    }
    let wraps: Vec<(usize, usize)> = arms.iter().map(|&(s, e)| (s, prefix(&clean, s, e))).collect();
    let decl_re = re(&format!(r"(?m)^([ \t]*)({SCALAR})[ \t]+({ID})[ \t]*;[ \t]*\n"));
    let mut candidates: Vec<Decl> = vec![];
    for d in decl_re.find_all(&clean) {
        let start = d[0].unwrap();
        if start < brace && count(&clean, '{', 0, start) as i64 - count(&clean, '}', 0, start) as i64 == 1 {
            let nd = Decl { start, end: d[1].unwrap(), type_start: d[4].unwrap(), ty: group(&clean, &d, 2).to_vec(), name: group(&clean, &d, 3).to_vec() };
            match candidates.iter().position(|c| c.name == nd.name) {
                Some(i) => candidates[i] = nd,
                None => candidates.push(nd),
            }
        }
    }
    // var -> (decl index, good arms, has outside)
    let mut plans: Vec<(usize, BTreeMap<usize, ()>, bool)> = vec![];
    'vars: for (ci, decl) in candidates.iter().enumerate() {
        let var = &decl.name;
        let v = esc(var);
        if re(&format!(r"(?&)\s*{v}\b")).search(&clean, 0).is_some() {
            continue;
        }
        let scopes: Vec<(usize, Option<usize>)> = re(&format!(r"\b{SCALAR}\s+{v}\s*;"))
            .find_all(&clean)
            .iter()
            .filter(|m| m[0].unwrap() != decl.type_start)
            .map(|m| enclosing(&clean, m[0].unwrap()))
            .collect();
        let refs: Vec<usize> = re(&format!(r"(?<![\w.>]){v}\b"))
            .find_all(&clean)
            .iter()
            .map(|m| m[0].unwrap())
            .filter(|&p| !(decl.start <= p && p < decl.end) && !scopes.iter().any(|&(a, b)| b.map_or(false, |b| a <= p && p < b)))
            .collect();
        let mut inside: Vec<(usize, usize)> = vec![];
        let mut outside: Vec<(usize, Vec<usize>)> = vec![];
        let mut ok = true;
        for &pos in &refs {
            if let Some(arm) = wraps.iter().position(|&(s, e)| s <= pos && pos < e) {
                inside.push((arm, pos));
                continue;
            }
            let Some(whole) = arms.iter().position(|&(s, e)| s <= pos && pos < e) else {
                ok = false;
                break;
            };
            match outside.iter_mut().find(|o| o.0 == whole) {
                Some(o) => o.1.push(pos),
                None => outside.push((whole, vec![pos])),
            }
        }
        if ok && outside.iter().any(|(_, places)| !starts_assignment(&clean, var, *places.iter().min().unwrap())) {
            ok = false;
        }
        if !ok || inside.is_empty() {
            continue;
        }
        let mut per_arm: Vec<(usize, Vec<usize>)> = vec![];
        for &(arm, pos) in &inside {
            match per_arm.iter_mut().find(|o| o.0 == arm) {
                Some(o) => o.1.push(pos),
                None => per_arm.push((arm, vec![pos])),
            }
        }
        let mut good: BTreeMap<usize, ()> = BTreeMap::new();
        for (arm, positions) in &per_arm {
            let (s, e) = wraps[*arm];
            if scopes.iter().any(|&(a, b)| b.is_some() && s <= a && a < e) {
                continue;
            }
            let first = positions[0];
            if !starts_assignment(&clean, var, first) {
                continue 'vars;
            }
            let depth_at = count(&clean, '{', s, first) as i64 - count(&clean, '}', s, first) as i64;
            let mut block_start = 0;
            for m in re(r"\{").find_all(slice(&clean, s, first)) {
                let end_ = s + m[1].unwrap();
                if count(&clean, '{', end_, first) == count(&clean, '}', end_, first) {
                    block_start = block_start.max(m[1].unwrap());
                }
            }
            let block_start = block_start + s;
            let block_end = if block_start > s { close(&clean, block_start - 1, '{', '}') } else { Some(e) };
            if depth_at != 0 && block_end.map_or(true, |b| b == 0) {
                continue 'vars;
            }
            let Some(block_end) = block_end else { return None };
            if positions.iter().any(|&p| !(block_start <= p && p < block_end)) {
                continue 'vars;
            }
            let before = slice(&clean, block_start, first);
            if re(r"\b(?:if|else|while|for|switch)\b[^;{}]*$").search(before, 0).is_some() || re(r"\bif\s*\([^;{}]*\)\s*$").search(before, 0).is_some() {
                continue 'vars;
            }
            good.insert(*arm, ());
        }
        if !good.is_empty() {
            plans.push((ci, good, !outside.is_empty()));
        }
    }
    if plans.is_empty() {
        return Some(vec![]);
    }
    let mut groups: Vec<(Vec<usize>, Vec<usize>)> = vec![]; // (sorted good arms, plan indexes)
    for (pi, (_, good, _)) in plans.iter().enumerate() {
        let key: Vec<usize> = good.keys().copied().collect();
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(pi),
            None => groups.push((key, vec![pi])),
        }
    }
    let mut wanted: Vec<(Vec<usize>, Option<usize>)> = groups.iter().map(|g| (g.1.clone(), None)).collect();
    if groups.len() > 1 {
        wanted.push(((0..plans.len()).collect(), None));
    }
    for g in &groups {
        let good = &plans[g.1[0]].1;
        if good.len() > 1 {
            for &arm in good.keys() {
                wanted.push((g.1.clone(), Some(arm)));
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (chosen, only_arm) in wanted.into_iter().take(MAX_CHILDREN) {
        let mut inserts: Vec<(usize, Vec<usize>)> = vec![];
        let mut removals: Vec<usize> = vec![];
        for &pi in &chosen {
            let (ci, good, outside) = &plans[pi];
            for &arm in good.keys() {
                if only_arm.map_or(true, |o| o == arm) {
                    match inserts.iter_mut().find(|i| i.0 == arm) {
                        Some(i) => i.1.push(*ci),
                        None => inserts.push((arm, vec![*ci])),
                    }
                }
            }
            if !outside && only_arm.is_none() {
                removals.push(*ci);
            }
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for (arm, decls) in &inserts {
            let (s, e) = wraps[*arm];
            let ind = re(r"\s*").match_at(slice(&clean, s, e), 0).unwrap();
            let indent: Text = slice(&clean, s, e)[..ind[1].unwrap()].to_vec();
            let mut ds = decls.clone();
            ds.sort_by_key(|&c| candidates[c].start);
            let mut names: Text = vec![];
            for c in ds {
                names.extend_from_slice(&indent);
                names.extend_from_slice(&candidates[c].ty);
                names.push(' ');
                names.extend_from_slice(&candidates[c].name);
                names.push(';');
            }
            let mut tail = vec!['\n'];
            let stripped: Text = indent.iter().copied().skip_while(|&c| c == '\n').collect();
            tail.extend_from_slice(&stripped);
            tail.push('}');
            edits.push((e, e, tail));
            let mut head = cs(" {");
            head.extend_from_slice(&names);
            edits.push((s, s, head));
        }
        for c in &removals {
            edits.push((candidates[*c].start, candidates[*c].end, vec![]));
        }
        edits.sort();
        edits.reverse();
        let child = splice(text.clone(), &edits);
        let mut whole = slice(source, 0, span.0).to_vec();
        whole.extend_from_slice(&child);
        whole.extend_from_slice(slice_from(source, span.1));
        out.push((FAMILY.to_string(), whole));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_scratch_block_locals.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".to_string()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
