//! stored_pair_slide.py: a computed value and the store of it, moved together past the independent statements around them.
//! Complete (`Err` from a sibling that raises in Python answers `ni`).
use super::hand_found_support::store_target;
use super::integer_repair_support::view;
use super::statement_slide::{commutes, locals_of, runs};
use super::stored_member_readback::{readbacks, unfence};
use super::cs;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "stored_pair_slide";
const READBACK: &str = "stored_pair_slide_readback";
const REACH: isize = 8;
const LIMIT: usize = 24;

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

/// `_moves(source, name)`.
fn moves(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let safe = locals_of(&part);
    let mut found: Vec<(isize, isize, Text)> = vec![];
    let last = part.clean[part.opening..part.end].iter().rposition(|&c| c == '}').map(|p| part.opening + p).ok_or(())?;
    for run in runs(&part.clean, part.opening + 1, last)? {
        let texts: Vec<&[char]> = run.iter().map(|&(s, e)| &source[s..e]).collect();
        let parsed: Vec<Option<(Text, Text)>> = run.iter().map(|&(s, e)| store_target(&part.clean[s..e])).collect();
        for index in 0..run.len().saturating_sub(1) {
            let (Some(first), Some(second)) = (&parsed[index], &parsed[index + 1]) else { continue };
            if !safe.contains(&first.0) || second.1 != first.0 {
                continue;
            }
            if safe.contains(strip(&second.0)) {
                continue;
            }
            let pair = [texts[index], texts[index + 1]];
            for sign in [-1isize, 1] {
                for step in 1..=REACH {
                    let passed = if sign < 0 { index as isize - step } else { index as isize + 1 + step };
                    if !(0 <= passed && (passed as usize) < run.len()) {
                        break;
                    }
                    let mut all = true;
                    for one in pair {
                        if !commutes(one, texts[passed as usize])? {
                            all = false;
                            break;
                        }
                    }
                    if !all {
                        break;
                    }
                    let mut order: Vec<usize> = (0..run.len()).filter(|&k| k != index && k != index + 1).collect();
                    let at = if sign < 0 { index as isize - step } else { index as isize + step } as usize;
                    order.splice(at..at, [index, index + 1]);
                    let mut child: Text = source[..run[0].0].to_vec();
                    for (place, &k) in order.iter().enumerate() {
                        if place > 0 {
                            child.extend_from_slice(&source[run[place - 1].1..run[place].0]);
                        }
                        child.extend_from_slice(texts[k]);
                    }
                    child.extend_from_slice(&source[run[run.len() - 1].1..]);
                    found.push((sign, -step, child));
                }
            }
        }
    }
    found.sort_by_key(|f| (f.0, f.1));
    let mut out: Vec<Text> = vec![];
    for (_, _, c) in found {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let opened = unfence(source, name);
    let forms: Vec<&[char]> = [opened.as_deref(), Some(source)].into_iter().flatten().filter(|b| !b.is_empty()).collect();
    let mut out: Vec<(String, Text)> = vec![];
    for base in &forms {
        for read in readbacks(base, name)?.into_iter().take(2) {
            for child in moves(&read, name)? {
                out.push((READBACK.to_string(), child));
            }
        }
    }
    for base in &forms {
        for child in moves(base, name)? {
            out.push((FAMILY.to_string(), child));
        }
    }
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut res = vec![];
    for (f, c) in out {
        if !seen.contains(&c) {
            seen.push(c.clone());
            res.push((f, c));
        }
    }
    Ok(res)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_pair_slide.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))),
        _ => None,
    }
}
