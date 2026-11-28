//! masked_counter_guard_for.py: a wide counter masked in the loop test of a guarded `do`/`while`, written as the narrow counter's `for` loop.
//! `variants` returns `None` where the Python raises (`int(literal, 0)` on a decimal with a leading zero): the caller keeps the Python.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::{int0, strip};
use crate::pyre::DOTALL;

const FAMILY: &str = "masked_counter_guard_for";

type Out = Result<Vec<(String, Text)>, ()>;

fn norm(text: &[char]) -> Text {
    rxf(r"\s+", 0).find_all(text).iter().rev().fold(text.to_vec(), |mut acc, m| {
        acc.drain(m[0].unwrap()..m[1].unwrap());
        acc
    })
}

/// `_bare(text)`: without spaces and without parentheses around the whole of it.
fn bare(text: &[char]) -> Text {
    let mut text = norm(text);
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = text[1..text.len() - 1].to_vec();
    }
    text
}

fn guarded(condition: &[char]) -> Text {
    let text = strip(condition);
    let r = fm(r"(.*?)\s*(?:!=|>)\s*0[uU]?", DOTALL);
    match r.match_at(text, 0) {
        Some(h) => bare(&text[h[2].unwrap()..h[3].unwrap()]),
        None => bare(text),
    }
}

/// `_test(condition, counter)`: (mask, bound) of `[(u32)] (counter & MASK) < bound`; mask `None` for no match or a mask beyond 128 bits.
fn test(condition: &[char], counter: &[char]) -> Result<(Option<u128>, Text), ()> {
    let r = fm(
        &format!(r"\s*(?:\(\s*(?:u32|s32|int|unsigned int)\s*\)\s*)?\(\s*{}\s*&\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*<\s*([^<>=&|?]+(?:&\s*(?:0x[0-9A-Fa-f]+|\d+)\s*\)?)?)\s*", st(counter)),
        0,
    );
    let Some(h) = r.match_at(condition, 0) else { return Ok((None, vec![])) };
    let mask = int0(&condition[h[2].unwrap()..h[3].unwrap()])?;
    Ok((mask, bare(&condition[h[4].unwrap()..h[5].unwrap()])))
}

fn spellings(bound: &[char], kind: &str, mask: u128) -> Result<Vec<Text>, ()> {
    let r = fm(r"(.+?)&(0x[0-9A-Fa-f]+|\d+)", 0);
    if let Some(h) = r.match_at(bound, 0) {
        let value = int0(&bound[h[4].unwrap()..h[5].unwrap()])?;
        let inner = bare(&bound[h[2].unwrap()..h[3].unwrap()]);
        if value == Some(mask) && fm(r"@ID@", 0).match_at(&inner, 0).is_some() {
            let i = st(&inner);
            return Ok(vec![tx(&format!("({kind}) {i}")), tx(&format!("{i} & 0x{mask:X}"))]);
        }
    }
    Ok(vec![bound.to_vec()])
}

fn lp(source: &[char], clean: &[char], span: (usize, usize), guard: &[Option<usize>]) -> Out {
    let at = span.0 + guard[0].unwrap();
    let Some(end) = close_paren(clean, span.0 + guard[1].unwrap() - 1) else { return Ok(vec![]) };
    let condition = slice(clean, span.0 + guard[1].unwrap(), end - 1);
    let open_rx = rxf(r"\s*\{\s*(?:(@ID@)\s*=\s*([^;{}]+);\s*)?do\s*\{", 0);
    let Some(opening) = open_rx.match_at(clean, end) else { return Ok(vec![]) };
    let brace = opening[1].unwrap() - 1;
    let body_end = close(clean, brace, '{', '}');
    let tail = body_end.and_then(|b| rxf(r"\s*while\s*\(", 0).match_at(clean, b));
    let Some(tail) = tail else { return Ok(vec![]) };
    let test_open = tail[1].unwrap() - 1;
    let body_end = body_end.unwrap();
    let test_end = close_paren(clean, test_open);
    let after = test_end.and_then(|t| rxf(r"\s*;\s*\}", 0).match_at(clean, t));
    let Some(after) = after else { return Ok(vec![]) };
    let stop = after[1].unwrap();
    let test_end = test_end.unwrap();
    if rxf(r"\s*else\b", 0).match_at(clean, stop).is_some() {
        return Ok(vec![]);
    }
    let inside = slice(clean, brace + 1, body_end - 1);
    let step_rx = rxf(r"(?<![\w.>])(?:(@ID@)\s*\+\+|\+\+\s*(@ID@)|(@ID@)\s*\+=\s*1)\s*;\s*$", 0);
    let step = step_rx.search(inside, 0);
    let Some(step) = step else { return Ok(vec![]) };
    if rxf(r"\b(?:continue|goto)\b", 0).search(inside, 0).is_some() {
        return Ok(vec![]);
    }
    let counter: Text = (1..=3).find_map(|k| step[2 * k].map(|a| inside[a..step[2 * k + 1].unwrap()].to_vec())).unwrap();
    let (mask, bound) = test(slice(clean, test_open + 1, test_end - 1), &counter)?;
    let (kind, mask) = match mask {
        Some(0xFF) => ("u8", 0xFFu128),
        Some(0xFFFF) => ("u16", 0xFFFF),
        _ => return Ok(vec![]),
    };
    let guarded_ = guarded(condition);
    let cache: Option<Text> = opening[2].map(|a| clean[a..opening[3].unwrap()].to_vec());
    let value: Option<Text> = opening[4].map(|a| bare(&clean[a..opening[5].unwrap()]));
    let region = slice(clean, span.0, span.1);
    let pre = slice(clean, span.0, at);
    let cn = st(&counter);
    if let Some(cache) = &cache {
        let cs_ = st(cache);
        if value.as_ref() != Some(&guarded_) || bound != *cache || *cache == counter {
            return Ok(vec![]);
        }
        let reads = rxf(&format!(r"(?<![\w.>]){cs_}\b"), 0).find_all(region).len();
        let decls = rxf(&format!(r"\b@ID@\s+{cs_}\s*;"), 0).find_all(pre).len();
        if reads != 2 + decls {
            return Ok(vec![]);
        }
    } else if bound != guarded_ {
        return Ok(vec![]);
    }
    let decl_rx = rxf(&format!(r"\b(?:s32|u32|int|unsigned int|{kind})\s+({cn})\s*;"), 0);
    let Some(declared) = decl_rx.search(pre, 0) else { return Ok(vec![]) };
    let zeros = rxf(&format!(r"(?<![\w.>]){cn}\s*=\s*0\s*;"), 0).find_all(pre);
    if zeros.len() != 1 {
        return Ok(vec![]);
    }
    let zero = (span.0 + zeros[0][0].unwrap(), span.0 + zeros[0][1].unwrap());
    let between = slice(clean, zero.1, at);
    let word = rxf(&format!(r"(?<![\w.>]){cn}\b"), 0);
    if between.iter().filter(|&&c| c == '{').count() != between.iter().filter(|&&c| c == '}').count() || word.search(between, 0).is_some() {
        return Ok(vec![]);
    }
    let masked = rxf(&format!(r"\(\s*{cn}\s*&\s*(?:0x{mask:X}|0x{mask:x}|{mask})\s*\)"), 0);
    let strip_masked = |t: &[char], repl: &[char]| super::wave3_m_util::sub(&masked, repl, t, 0);
    let body = slice(source, brace + 1, brace + 1 + step[0].unwrap());
    if word.search(&strip_masked(slice(inside, 0, step[0].unwrap()), &[]), 0).is_some() {
        return Ok(vec![]);
    }
    let body = strip(&strip_masked(body, &counter)).to_vec();
    let outside: Text = [slice(clean, span.0, zero.0), slice(clean, zero.1, at), slice(clean, stop, span.1)].concat();
    if word.find_all(&outside).len() != 1 {
        return Ok(vec![]);
    }
    let mut result = vec![];
    for spelled in spellings(&guarded_, kind, mask)? {
        let lp = tx(&format!("for ({cn} = 0; {cn} < ({}); {cn}++) {{\n{}\n}}", st(&spelled), st(&body)));
        let text: Text = [slice(source, 0, zero.0), slice(source, zero.1, at), &lp[..], slice_from(source, stop)].concat();
        let head = slice(&text, 0, zero.0);
        let names = (span.0 + declared[0].unwrap(), span.0 + declared[1].unwrap());
        let head: Text = [slice(head, 0, names.0), &tx(&format!("{kind} {cn};"))[..], slice_from(head, names.1)].concat();
        let mut text: Text = [&head[..], slice_from(&text, zero.0)].concat();
        if let Some(cache) = &cache {
            let r = rxf(&format!(r"[ \t]*\b(?:s32|u32|int|unsigned int|s16|u16|u8)\s+{}\s*;[ \t]*\n?", st(cache)), 0);
            let tail = super::wave3_m_util::sub(&r, &[], slice_from(&text, span.0), 1);
            text = [slice(&text, 0, span.0), &tail[..]].concat();
        }
        result.push((FAMILY.to_string(), text));
    }
    Ok(result)
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut result = vec![];
    let if_rx = rxf(r"\bif\s*\(", 0);
    for guard in if_rx.find_all(slice(&clean, span.0, span.1)) {
        result.extend(lp(source, &clean, span, &guard).ok()?);
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_counter_guard_for.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)]))),
        },
        _ => None,
    }
}
