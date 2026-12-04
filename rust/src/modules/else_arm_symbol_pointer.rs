//! else_arm_symbol_pointer.py: a dispatch's later arms reading a small global array through a pointer of their own, set
//! inside a one-shot scope. `None` (`ni`) where the Python raises: `_split_top` indexing past the end of an expression, or
//! `_statements` of statement_across_call that never ends.
use super::integer_repair_support::{edit, view, IDENT};
use super::interpreter_arm_steps::split_top;
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::run_weight_scope::{match_close, statement_end};
use super::statement_across_call::{blocks, statements};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "else_arm_symbol_pointer";
const LIMIT: usize = 24;

fn reads(text: &[char], symbol: &[char]) -> BTreeSet<Text> {
    let rx = re(&format!(r"(?<![\w.>&]){}\s*\[\s*(\d+)\s*\]", escape(symbol).iter().collect::<String>()));
    finditer(&rx, text, 0, text.len()).iter().map(|m| group(text, m, 1).to_vec()).collect()
}

/// The innermost block statement starting with `if` (its whole `else` chain) that holds position `at`.
fn chain(clean: &[char], opening: usize, end: usize, at: usize) -> Option<Option<(usize, usize)>> {
    let mut found: Option<(usize, usize)> = None;
    let if_rx = re(r"if\b");
    for (lo, hi) in blocks(clean, opening + 1, end) {
        for (start, _, _) in statements(clean, lo, hi)? {
            if start >= at || if_rx.match_at(slice(clean, start, clean.len()), 0).is_none() {
                continue;
            }
            let stop = statement_end(clean, start, end - 1);
            if stop > 0 && (at as isize) < stop {
                let stop = stop as usize;
                if found.map_or(true, |f| stop - start < f.1 - f.0) {
                    found = Some((start, stop));
                }
            }
        }
    }
    Some(found)
}

/// The first `if (A || B) S;` inside [start, end) written as two `if`s: (from, to, text). Outer `None`: Python raises.
fn split_or(source: &[char], clean: &[char], start: usize, end: usize) -> Option<Option<(usize, usize, Text)>> {
    let if_rx = re(r"(?<![\w.])if\s*\(");
    let region = slice(clean, start, end);
    let stmt = re(&format!(r"\s*({IDENT}\s*=(?!=)\s*[^;{{}}()=]+;)"));
    for m in finditer(&if_rx, region, 0, region.len()) {
        let head = start + m[0].unwrap();
        let paren = start + m[1].unwrap() - 1;
        let close = match_close(clean, paren, '(', ')');
        if close < 0 {
            continue;
        }
        let close = close as usize;
        let op = cs("||");
        let Some((first, second)) = split_top(slice(source, paren + 1, close - 1), &op).ok()? else { continue };
        if split_top(&second, &op).ok()?.is_some() {
            continue;
        }
        let Some(sm) = stmt.match_at(clean, close) else { continue };
        let (ss, se) = span(&sm, 1);
        let st = slice(source, ss, se);
        let mut text = cs("if (");
        text.extend_from_slice(&first);
        text.extend(cs(") "));
        text.extend_from_slice(st);
        text.extend(cs(" else if ("));
        text.extend_from_slice(&second);
        text.extend(cs(") "));
        text.extend_from_slice(st);
        return Some(Some((head, se, text)));
    }
    Some(None)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let barred = re(r"\b(?:break|continue|goto|case|default|asm|__asm__|volatile|setjmp|longjmp)\b|(?<![\w?])[A-Za-z_]\w*\s*:(?!:)");
    if barred.search(body, 0).is_some() || !body.windows(4).any(|w| w == cs("else").as_slice()) {
        return Some(vec![]);
    }
    let array_rx = re(&format!(r"\bextern\s+((?:(?:unsigned|signed|const)\s+)?{IDENT})\s+({IDENT})\s*\[[^\]\n]*\]\s*;"));
    let before = slice(clean, 0, part.opening);
    let arrays: Vec<(Text, Text)> = finditer(&array_rx, before, 0, before.len())
        .iter()
        .map(|m| (group(before, m, 1).to_vec(), group(before, m, 2).to_vec()))
        .filter(|(_, n)| !reads(body, n).is_empty())
        .collect();
    if arrays.is_empty() {
        return Some(vec![]);
    }
    let else_if = re(r"\belse\s+(?=if\b)");
    let mut out: Vec<(String, Text)> = vec![];
    let clip = &clean[..part.end.min(clean.len())];
    for m in finditer(&else_if, clip, part.opening, part.end) {
        let start = m[1].unwrap();
        let end = statement_end(clean, start, part.end - 1);
        if end < 0 {
            continue;
        }
        let end = end as usize;
        let Some(found) = chain(clean, part.opening, part.end, m[0].unwrap())? else { continue };
        for (ty, symbol) in &arrays {
            let inner_region = slice(clean, start, end);
            if reads(inner_region, symbol).len() < 2 || reads(slice(clean, found.0, m[0].unwrap()), symbol).is_empty() {
                continue;
            }
            let mut local = cs("p_");
            local.extend_from_slice(symbol);
            let le: String = escape(&local).iter().collect();
            if re(&format!(r"\b{le}\b")).search(source, 0).is_some() {
                continue;
            }
            let mut decl = cs(" ");
            decl.extend_from_slice(ty);
            decl.extend(cs(" *"));
            decl.extend_from_slice(&local);
            decl.push(';');
            let declare: Edit = (part.opening + 1, part.opening + 1, decl);
            let se: String = escape(symbol).iter().collect();
            let sym_rx = re(&format!(r"(?<![\w.>&]){se}(?=\s*\[)"));
            let read_edits: Vec<Edit> = finditer(&sym_rx, inner_region, 0, inner_region.len())
                .iter()
                .map(|r| (r[0].unwrap(), r[0].unwrap() + symbol.len(), local.clone()))
                .collect();
            for split in [true, false] {
                let found_or = if split { split_or(source, clean, start, end)? } else { None };
                if split && found_or.is_none() {
                    continue;
                }
                let inner = slice(source, start, end);
                let mut shifted = read_edits.clone();
                if let Some((a, b, text)) = found_or {
                    let rep = sym_rx_replace(&sym_rx, &text, &local);
                    shifted.retain(|item| !(a - start <= item.0 && item.0 < b - start));
                    shifted.push((a - start, b - start, rep));
                }
                let mut tail = cs("{ do { ");
                tail.extend_from_slice(&local);
                tail.extend(cs(" = "));
                tail.extend_from_slice(symbol);
                tail.extend(cs("; } while (0); "));
                tail.extend(edit(inner, &shifted));
                tail.extend(cs(" }"));
                for wrap in [true, false] {
                    let edits: Vec<Edit> = if wrap {
                        let mut whole = slice(source, found.0, start).to_vec();
                        whole.extend_from_slice(&tail);
                        whole.extend_from_slice(slice(source, end, found.1));
                        let mut w = cs("do { ");
                        w.extend(whole);
                        w.extend(cs(" } while (0);"));
                        vec![(found.0, found.1, w), declare.clone()]
                    } else {
                        vec![(start, end, tail.clone()), declare.clone()]
                    };
                    out.push((FAMILY.to_string(), edit(source, &edits)));
                }
            }
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for item in out {
        if item.1 != source && !uniq.contains(&item) {
            uniq.push(item);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq)
}

/// `re.sub(sym_rx, local, text)`.
fn sym_rx_replace(rx: &crate::pyre::Regex, text: &[char], local: &[char]) -> Text {
    let mut out = vec![];
    let mut last = 0;
    for m in finditer(rx, text, 0, text.len()) {
        out.extend_from_slice(&text[last..m[0].unwrap()]);
        out.extend_from_slice(local);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&text[last..]);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_arm_symbol_pointer.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
