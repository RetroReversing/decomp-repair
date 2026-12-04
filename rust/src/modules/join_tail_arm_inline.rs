//! join_tail_arm_inline.py: a join's store copied into each arm, with the arm's own temporaries folded into it.
//! Public Python-named functions: `variants(source, name)` (plus the helpers `leaves` (`_leaves`), `tail_copies`, `sites`,
//! `moves_volatile`); `Err(Ni)` where Python raises (an index past the text, a flow nested too deep).
use super::integer_repair_support::IDENT;
use super::join_tail_arm_split_repairs::{blocks, body, cut, end as stmt_end, falls_out, items, plain, private_regions, skip, Item, Ni, R};
use super::local_flow::function_volatile;
use super::pattern_repairs::{close, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

pub const FAMILY: &str = "join_tail_arm_inline";
pub const LIMIT: usize = 6;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_ASSIGN.fullmatch(text)`: `(lhs, rhs)`.
fn assign(text: &[char]) -> Option<(Text, Text)> {
    re(r"(?:([^;=]+?)\s*=(?!=)\s*([^;]+?)\s*;)\Z").match_at(text, 0).map(|m| {
        let g = |k: usize| text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        (g(1), g(2))
    })
}

fn at(clean: &[char], i: usize) -> R<char> {
    clean.get(i).copied().ok_or(Ni)
}

fn starts(p: &str, t: &[char]) -> bool {
    re(p).match_at(t, 0).is_some()
}

/// `_leaves(clean, start, end)`: interiors (after `{`, before `}`) of the arms of the `if`/`else` at `[start, end)` nothing nests below.
pub fn leaves(clean: &[char], start: usize, e: usize) -> R<Option<Vec<Item>>> {
    if !starts(r"if\b", slice(clean, start, e)) {
        return Ok(None);
    }
    let opening = clean[start.min(clean.len())..].iter().position(|&c| c == '(').map(|k| k + start).ok_or(Ni)?;
    let stop = close(clean, opening, '(', ')').filter(|&s| s != 0);
    let then = match stop {
        Some(s) => skip(clean, s, e)?,
        None => e,
    };
    let then_end = if then < e { stmt_end(clean, then, e)?.filter(|&x| x != 0) } else { None };
    let other = match then_end {
        Some(t) => skip(clean, t, e)?,
        None => e,
    };
    let Some(then_end) = then_end else { return Ok(None) };
    if !starts(r"else\b", slice(clean, other, e)) {
        return Ok(None);
    }
    let follow = skip(clean, other + 4, e)?;
    let mut found: Vec<Item> = vec![];
    for (first, last) in [(then, then_end), (follow, e)] {
        if at(clean, first)? == '{' {
            let (lo, hi) = (first + 1, last - 1);
            let Some(list) = items(clean, lo, hi)? else { return Ok(None) };
            let inner = match list.last() {
                Some(&(a, b)) => leaves(clean, a, b)?,
                None => None,
            };
            match inner {
                Some(v) if !v.is_empty() => found.extend(v),
                _ => found.push((lo, hi)),
            }
        } else if starts(r"if\b", slice(clean, first, last)) {
            let Some(inner) = leaves(clean, first, last)? else { return Ok(None) };
            found.extend(inner);
        } else {
            return Ok(None);
        }
    }
    Ok(Some(found))
}

/// `_apply(text, edits)`: edits sorted by `(start, stop)` descending, applied one after another.
fn apply(text: &[char], edits: &[Edit]) -> Text {
    let mut ordered: Vec<Edit> = edits.to_vec();
    ordered.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut text = text.to_vec();
    for (start, stop, replacement) in ordered {
        let mut out = slice(&text, 0, start).to_vec();
        out.extend(replacement);
        out.extend_from_slice(slice_from(&text, stop));
        text = out;
    }
    text
}

fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn unique(v: Vec<Text>) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `_tail_copies(source, name)`: `(text, tail, names)` with the statement after an `if`/`else` copied to the end of each leaf arm that falls out.
pub fn tail_copies(source: &[char], name: &[char]) -> R<Vec<(Text, Text, Vec<Text>)>> {
    let mut out = vec![];
    let Some((part, e)) = body(source, name) else { return Ok(out) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, e - 1)? else { return Ok(out) };
    for (_, _, list) in &all {
        for k in 0..list.len().saturating_sub(1) {
            let (first, second) = (list[k], list[k + 1]);
            if !starts(r"if\b", slice(clean, first.0, first.1)) || !plain(clean, second.0, second.1) {
                continue;
            }
            let tail: Text = strip(slice(source, second.0, second.1)).to_vec();
            let found = assign(&tail);
            let lv = leaves(clean, first.0, first.1)?;
            let mut falling: Vec<Item> = vec![];
            for leaf in lv.unwrap_or_default() {
                if falls_out(clean, leaf.0, leaf.1)? {
                    falling.push(leaf);
                }
            }
            let Some((_, rhs)) = found else { continue };
            if falling.len() < 2 {
                continue;
            }
            let mut edits: Vec<Edit> = vec![cut(source, second.0, second.1)];
            for (a, b) in falling {
                let inside = items(clean, a, b)?.filter(|l| !l.is_empty());
                let line = rfind_nl(source, inside.as_ref().map_or(a, |l| l[l.len() - 1].0));
                let indent: Text = match &inside {
                    Some(_) => source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect(),
                    None => cs("  "),
                };
                let close_line = rfind_nl(source, b);
                let mut piece = indent.clone();
                piece.extend_from_slice(&tail);
                piece.push('\n');
                if strip(slice(source, close_line, b)).is_empty() {
                    edits.push((close_line, close_line, piece));
                } else {
                    let mut lead = cs("\n");
                    lead.extend(piece);
                    edits.push((b, b, lead));
                }
            }
            out.push((apply(source, &edits), tail.clone(), unique(idents(&rhs))));
        }
    }
    Ok(out)
}

/// `_written(statement)`: the plain local a statement assigns, or `None`.
fn written(statement: &[char]) -> Option<Text> {
    let (lhs, _) = assign(strip(statement))?;
    let lhs = strip(&lhs).to_vec();
    re(&format!(r"(?:{IDENT})\Z")).match_at(&lhs, 0).map(|_| lhs.clone())
}

/// `_fold_in(text, name, lo, hi, tail, variable)`: `(text, hi)` with `variable` folded into the copy of `tail` ending the arm `[lo, hi)`.
fn fold_in(text: &[char], name: &[char], lo: usize, hi: usize, tail: &[char], variable: &[char]) -> R<Option<(Text, usize)>> {
    let Some((part, _)) = body(text, name) else { return Ok(None) };
    let clean = &part.clean;
    let list = items(clean, lo, hi)?;
    let Some(list) = list.filter(|l| !l.is_empty()) else { return Ok(None) };
    let (tail_start, tail_stop) = list[list.len() - 1];
    let Some(last) = assign(strip(slice(text, tail_start, tail_stop))) else { return Ok(None) };
    let tail_lhs = assign(tail).ok_or(Ni)?.0;
    if strip(&last.0) != strip(&tail_lhs) {
        return Ok(None); // (the copy, as earlier folds left it, is what ends the arm)
    }
    let var_text = esc(variable);
    let region = slice(clean, lo, hi);
    let mentions: Vec<usize> = re(&format!(r"(?<![\w.>]){var_text}\b")).find_all(region).iter().map(|m| lo + m[0].unwrap()).collect();
    let inside: Vec<usize> = mentions.iter().copied().filter(|&p| tail_start <= p && p < tail_stop).collect();
    let limited = &clean[..tail_stop.min(clean.len())];
    let equals = if tail_start <= limited.len() { re(r"(?<![=!<>])=(?!=)").search(limited, tail_start) } else { None };
    let Some(equals) = equals else { return Ok(None) };
    if mentions.len() != 2 || inside.len() != 1 || inside[0] < equals[1].unwrap() {
        return Ok(None);
    }
    let impure = re(&format!(r"\b(?!sizeof\b){IDENT}\s*\(|\+\+|--"));
    for index in (0..list.len().saturating_sub(1)).rev() {
        let (start, stop) = list[index];
        let Some((hl, hr)) = assign(strip(slice(text, start, stop))) else { continue };
        if strip(&hl) != variable {
            continue;
        }
        let value = strip(&hr).to_vec();
        let read: BTreeSet<Text> = idents(&value).into_iter().collect();
        let mut blocked = impure.search(&value, 0).is_some() || read.contains(variable);
        if !blocked {
            for &(a, b) in &list[index + 1..list.len() - 1] {
                let w = written(slice(text, a, b));
                if w.is_none() || read.contains(w.as_ref().unwrap()) || !plain(clean, a, b) {
                    blocked = true;
                    break;
                }
            }
        }
        if blocked {
            return Ok(None);
        }
        let simple = re(&format!(r"(?:{IDENT}|[0-9]\w*)\Z")).match_at(&value, 0).is_some();
        let folded: Text = if simple {
            value
        } else {
            let mut w = vec!['('];
            w.extend(value);
            w.push(')');
            w
        };
        let edits: Vec<Edit> = vec![(inside[0], inside[0] + variable.len(), folded), cut(text, start, stop)];
        let new = apply(text, &edits);
        let delta = new.len() as isize - text.len() as isize;
        let new_hi = (hi as isize + delta) as usize;
        return Ok(Some((new, new_hi)));
    }
    Ok(None)
}

/// `_drop_unused(text, name, variable)`: the declaration line of `variable` when nothing else names it any more.
fn drop_unused(text: &[char], name: &[char], variable: &[char]) -> Text {
    let Some((part, e)) = body(text, name) else { return text.to_vec() };
    let region = slice(&part.clean, part.opening, e);
    let var_text = esc(variable);
    let mentions = re(&format!(r"\b{var_text}\b")).find_all(region);
    let line = re_m(&format!(r"^[ \t]*(?:[A-Za-z_][\w ]*?\s+\**)?{var_text}\s*;[ \t]*\n")).search(region, 0);
    if let (1, Some(line)) = (mentions.len(), line) {
        let (ls, le) = (line[0].unwrap(), line[1].unwrap());
        if ls <= mentions[0][0].unwrap() && mentions[0][0].unwrap() < le {
            let mut out = text[..part.opening + ls].to_vec();
            out.extend_from_slice(&text[(part.opening + le).min(text.len())..]);
            return out;
        }
    }
    text.to_vec()
}

/// `_fold(text, name, tail, names)`: every foldable temporary of every copy of `tail`, then the declarations nothing names any more.
fn fold(text: &[char], name: &[char], tail: &[char], names: &[Text]) -> R<(Text, Vec<Text>)> {
    let mut text = text.to_vec();
    let only: BTreeSet<Text> = names.iter().cloned().collect();
    let private = if body(&text, name).is_some() { private_regions(&text, name, Some(&only))? } else { None };
    let mut arms: BTreeMap<Item, Vec<Text>> = BTreeMap::new();
    for p in private.unwrap_or_default() {
        for region in &p.regions {
            arms.entry(*region).or_default().push(p.variable.clone());
        }
    }
    let mut folded: Vec<Text> = vec![];
    for (&(lo, mut hi), variables) in arms.iter().rev() {
        let mut ordered = variables.clone();
        ordered.sort_by_key(|v| names.iter().position(|n| n == v).unwrap_or(names.len()));
        for variable in ordered {
            if let Some((t, h)) = fold_in(&text, name, lo, hi, tail, &variable)? {
                text = t;
                hi = h;
                folded.push(variable);
            }
        }
    }
    for variable in unique(folded.clone()) {
        text = drop_unused(&text, name, &variable);
    }
    Ok((text, folded))
}

/// `_sites(source, name)`.
pub fn sites(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let mut out: Vec<Text> = vec![];
    for (copied, tail, names) in tail_copies(source, name)? {
        let (text, folded) = fold(&copied, name, &tail, &names)?;
        if !folded.is_empty() && text != source && !out.contains(&text) {
            out.push(text);
        }
    }
    Ok(out)
}

/// `_moves_volatile(source, text)`: whether the stretch an edit rewrote holds a volatile access.
pub fn moves_volatile(source: &[char], text: &[char]) -> bool {
    let head = source.iter().zip(text.iter()).take_while(|(a, b)| a == b).count();
    let back = source.iter().rev().zip(text.iter().rev()).take_while(|(a, b)| a == b).count();
    let tail = back.min(source.len() - head).min(text.len() - head);
    let word = cs("volatile");
    let has = |t: &[char]| t.windows(word.len()).any(|w| w == word.as_slice());
    has(&source[head..source.len() - tail]) || has(&text[head..text.len() - tail])
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, _)) = body(source, name) else { return Ok(vec![]) };
    if re(r"\bvolatile\b").search(&function_volatile(&part), 0).is_some() {
        return Ok(vec![]);
    }
    let mut singles: Vec<Text> = vec![];
    for t in sites(source, name)? {
        if !moves_volatile(source, &t) {
            singles.push(t);
        }
    }
    singles.truncate(LIMIT);
    let mut out: Vec<(&'static str, Text)> = singles.iter().map(|t| (FAMILY, t.clone())).collect();
    if singles.len() > 1 {
        let mut text = source.to_vec();
        for _ in 0..LIMIT {
            let mut more: Option<Text> = None;
            for site in sites(&text, name)? {
                if !moves_volatile(&text, &site) {
                    more = Some(site);
                    break;
                }
            }
            let Some(m) = more else { break };
            text = m;
        }
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY, text));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "join_tail_arm_inline.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
