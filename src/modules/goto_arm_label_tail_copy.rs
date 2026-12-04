//! goto_arm_label_tail_copy.py: a labelled arm that falls out of its `if` into a `goto`, copied in place of each `goto` into it.
//! Public Python-named functions: `variants(source, name)`; `Err(Ni)` where Python raises (answered `ni`).
use super::csource::strip;
use super::goto_arm_label_copy::RUN_LIMIT;
use super::join_tail_arm_split_repairs::{blocks, body, gotos, label, Block, Item, Ni, R};
use super::pattern_repairs::{close, close_paren, group, negate, re, rstrip, slice, slice_from, splice, Edit};
use super::{cs, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;

pub const FAMILY: &str = "goto_arm_label_tail_copy";
pub const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

fn rfind_c(t: &[char], c: char, end: usize) -> Option<usize> {
    t[..end.min(t.len())].iter().rposition(|&x| x == c)
}

/// `_parent(blocks, lo, hi)`: `(items, index of the statement holding the block that starts at lo)` in the smallest enclosing block.
fn parent(all: &[Block], lo: usize, hi: usize) -> Option<(&Vec<Item>, usize)> {
    let mut best: Option<(&Vec<Item>, usize, usize)> = None;
    for (plo, phi, items) in all {
        if (*plo, *phi) == (lo, hi) || !(*plo <= lo && lo < hi && hi <= *phi) {
            continue;
        }
        for (index, &(start, end)) in items.iter().enumerate() {
            if start <= lo && lo < end && best.map_or(true, |b| end - start < b.2) {
                best = Some((items, index, end - start));
            }
        }
    }
    best.map(|b| (b.0, b.1))
}

/// `_swapped(source, clean, start, end)`: the `if (C) {A} else {B}` at `[start, end)` written `if (!C) {B} else {A}`, or `None`.
fn swapped(source: &[char], clean: &[char], start: usize, end: usize) -> Option<Edit> {
    let head = re(r"if\s*\(").match_at(slice(clean, start, end), 0)?;
    let paren = start + head[1].unwrap() - 1;
    let stop = close_paren(clean, paren).filter(|&s| s != 0);
    let opening = re(r"\s*\{").match_at(clean, stop.unwrap_or(0));
    let (stop, opening) = (stop?, opening?);
    let a_open = opening[1].unwrap() - 1;
    let a_end = close(clean, a_open, '{', '}').filter(|&e| e != 0);
    let other = re(r"(\s*)else(\s*)\{").match_at(clean, a_end.unwrap_or(0));
    let (a_end, other) = (a_end?, other?);
    let b_open = other[1].unwrap() - 1;
    let b_end = close(clean, b_open, '{', '}').filter(|&e| e != 0)?;
    if b_end > end {
        return None;
    }
    let condition = strip(slice(source, paren + 1, stop - 1));
    let inner = rx(&[&cs(r"(?:!\s*\((.*)\))\Z")], DOTALL).match_at(condition, 0);
    let negated: Text = match inner {
        Some(m) if condition.iter().position(|&c| c == '(').and_then(|i| close_paren(condition, i)) == Some(condition.len()) => strip(group(condition, &m, 1)).to_vec(),
        _ => negate(condition)?,
    };
    if negated.is_empty() {
        return None;
    }
    let mut text = cs("if (");
    text.extend(&negated);
    text.push(')');
    text.extend_from_slice(slice(source, stop, a_open));
    text.extend_from_slice(slice(source, b_open, b_end));
    text.extend_from_slice(group(clean, &other, 1));
    text.extend(cs("else"));
    text.extend_from_slice(group(clean, &other, 2));
    text.extend_from_slice(slice(source, a_open, a_end));
    Some((start, b_end, text))
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort_by(|a, b| b.cmp(a));
    splice(source.to_vec(), &ordered)
}

fn trim_ws_end(t: &[char]) -> &[char] {
    rstrip(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let Some((part, end)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, end - 1)? else { return Ok(vec![]) };
    let bad_run = re(&format!(r"\b(?:case|default|while|for|do|switch)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    let decl = re(&format!(r"(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}\s+\**\s*{IDENT}\s*(?:=|;|\[)"));
    let jump_start = re(r"(?:goto|return|break|continue)\b");
    let if_word = re(r"if\b");
    let goto_re = rx(&[&cs(&format!(r"(?:goto\s+({IDENT})\s*;)\Z"))], 0);
    let plain = rx(&[&cs(r"(?:[^;{}()]*(?:\([^;{}()]*\))?[^;{}()]*=(?!=)[^;{}]*;)\Z")], 0);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (lo, hi, items) in all.iter().skip(1) {
        if items.len() < 2 {
            continue;
        }
        let Some(lab) = label(clean, items[0].0, items[0].1) else { continue };
        let run = &items[1..];
        let last = run[run.len() - 1];
        let text = slice(clean, run[0].0, last.1);
        if run.len() > RUN_LIMIT
            || bad_run.search(text, 0).is_some()
            || run.iter().any(|&(a, b)| decl.match_at(slice(clean, a, b), 0).is_some())
            || jump_start.match_at(slice(clean, last.0, last.1), 0).is_some()
        {
            continue;
        }
        let Some((holder_items, index)) = parent(&all, *lo, *hi) else { continue };
        if index + 1 >= holder_items.len() {
            continue;
        }
        let holder = holder_items[index];
        if if_word.match_at(slice(clean, holder.0, holder.1), 0).is_none() {
            continue;
        }
        let nxt = holder_items[index + 1];
        let after = strip(slice(clean, nxt.0, nxt.1));
        let Some(join) = goto_re.match_at(after, 0) else { continue };
        let join_name = group(after, &join, 1).to_vec();
        if join_name == lab {
            continue;
        }
        let run_text = slice(source, run[0].0, last.1);
        let jumps: Vec<_> = gotos(clean, &part, &lab).into_iter().filter(|m| !(run[0].0 <= m.start && m.start < last.1)).collect();
        let mut built: Vec<(&'static str, Text)> = vec![];
        for order in ["after", "before"] {
            let mut edits: Vec<Edit> = vec![];
            for jump in &jumps {
                let (at, stop) = (jump.start, jump.end);
                let head = rstrip(&clean[..at]);
                if !matches!(head.last(), Some(';') | Some('{') | Some('}')) {
                    continue;
                }
                let line = rfind_nl(source, at);
                let indent: Text = slice_from(source, line).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
                let mut goto_join = cs("\n");
                goto_join.extend(&indent);
                goto_join.extend(cs("goto "));
                goto_join.extend(&join_name);
                goto_join.push(';');
                if order == "after" {
                    let mut r = strip(run_text).to_vec();
                    r.extend(goto_join);
                    edits.push((at, stop, r));
                } else {
                    let n = head.len();
                    let cut = [rfind_c(head, ';', n - 1), rfind_c(head, '{', n), rfind_c(head, '}', n)].into_iter().flatten().max();
                    let previous = strip(&head[cut.map_or(0, |c| c + 1)..]);
                    if plain.match_at(previous, 0).is_none() {
                        continue;
                    }
                    let pos = n - trim_ws_end(previous).len();
                    let first = rfind_nl(source, pos);
                    let mut r = indent.clone();
                    r.extend_from_slice(strip(run_text));
                    r.push('\n');
                    r.extend_from_slice(slice(source, first, pos + previous.len()));
                    r.extend(goto_join);
                    edits.push((first, stop, r));
                }
            }
            if edits.is_empty() {
                continue;
            }
            built.push((FAMILY, apply(source, &edits)));
            if let Some(flip) = swapped(source, clean, holder.0, holder.1) {
                if !edits.iter().any(|e| (flip.0 <= e.0 && e.0 < flip.1) || (e.0 <= flip.0 && flip.0 < e.1)) {
                    let mut both = edits.clone();
                    both.push(flip);
                    built.push((FAMILY, apply(source, &both)));
                }
            }
        }
        out.extend(built);
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "goto_arm_label_tail_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(Ni) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
