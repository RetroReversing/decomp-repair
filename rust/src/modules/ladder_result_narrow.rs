//! ladder_result_narrow.py: a bit-test ladder's result as the `else if` chain, in a byte, in a function returning 32 bits.
//! `None` (keep the Python) where Python's `int(value, 0)` raises (a decimal literal with a leading zero) or the value
//! does not fit an `i128`.
use super::csource::{blank, find, rfind_char, strip};
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, Edit};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "ladder_result_narrow";
const WIDE: &str = r"(?:unsigned\s+long\s+long|signed\s+long\s+long|long\s+long|s64|u64)";
const NARROWABLE: [&str; 8] = ["s32", "u32", "int", "unsigned int", "s16", "u16", "short", "unsigned short"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn skip(text: &[char], mut at: usize) -> usize {
    while at < text.len() && py_isspace(text[at]) {
        at += 1;
    }
    at
}

/// `_statement(clean, at, var)`: `var = N;` at `at`: (value, end).
fn statement(clean: &[char], at: usize, var: &[char]) -> Option<(Text, usize)> {
    let hit = re(&format!(r"{}\s*=\s*({NUMBER})\s*;", esc(var))).match_at(clean, at)?;
    Some((group(clean, &hit, 1).to_vec(), hit[1].unwrap()))
}

/// `_test(clean, at)`: `if (!(X)) {` at `at`: (position of X, its length, position of the `{`).
fn test(clean: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let hit = re(r"if\s*\(").match_at(clean, at)?;
    let opened = hit[1].unwrap() - 1;
    let shut = close_paren(clean, opened).filter(|&s| s != 0)?;
    let condition = strip(slice(clean, opened + 1, shut - 1)).to_vec();
    if condition.first() != Some(&'!') {
        return None;
    }
    let mut positive = strip(&condition[1..]).to_vec();
    if positive.first() == Some(&'(') && close_paren(&positive, 0) == Some(positive.len()) {
        positive = strip(&positive[1..positive.len() - 1]).to_vec();
    }
    let brace = skip(clean, shut);
    if positive.is_empty() || clean.get(brace) != Some(&'{') {
        return None;
    }
    let found = (0..=condition.len().saturating_sub(positive.len())).find(|&i| condition[i..i + positive.len()] == positive[..])?;
    Some((opened + 1 + found, positive.len(), brace))
}

type Arms = (Vec<((usize, usize), Text)>, Text);

/// `_block(clean, start, end, var)`.
fn block(clean: &[char], start: usize, end: usize, var: &[char]) -> Option<Arms> {
    let at = skip(clean, start);
    let (value, at) = statement(clean, at, var)?;
    let mut rest = skip(clean, at);
    if rest >= end {
        return Some((vec![], value));
    }
    let mut inner_end = end;
    if let Some(scope) = re(r"do\s*\{").match_at(clean, rest) {
        let opened = scope[1].unwrap() - 1;
        let shut = close(clean, opened, '{', '}').filter(|&s| s != 0)?;
        let tail = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(clean, shut)?;
        if skip(clean, tail[1].unwrap()) < end {
            return None;
        }
        rest = skip(clean, opened + 1);
        inner_end = shut - 1;
    }
    let (where_, length, brace) = test(clean, rest)?;
    let shut = close(clean, brace, '{', '}').filter(|&s| s != 0)?;
    if skip(clean, shut) < inner_end {
        return None;
    }
    let below = block(clean, brace + 1, shut - 1, var)?;
    let mut arms = vec![((where_, where_ + length), value)];
    arms.extend(below.0);
    Some((arms, below.1))
}

struct Ladder {
    start: usize,
    stop: usize,
    arms: Vec<((usize, usize), Text)>,
    otherwise: Text,
}

/// `_ladders(part, var)`.
fn ladders(part: &View, var: &[char]) -> Vec<Ladder> {
    let clean = &part.clean;
    let mut found: Vec<Ladder> = vec![];
    let pattern = re(&format!(r"(?<![\w.>]){}\s*=\s*{NUMBER}\s*;", esc(var)));
    for hit in pattern.find_all(slice(clean, part.opening, part.end)) {
        let start = part.opening + hit[0].unwrap();
        let Some(t) = test(clean, skip(clean, part.opening + hit[1].unwrap())) else { continue };
        let Some(shut) = close(clean, t.2, '{', '}').filter(|&s| s != 0) else { continue };
        if let Some((arms, otherwise)) = block(clean, start, shut, var) {
            if arms.len() >= 2 {
                found.push(Ladder { start, stop: shut, arms, otherwise });
            }
        }
    }
    let keep: Vec<bool> = found.iter().map(|one| !found.iter().any(|o| o.start < one.start && one.stop <= o.stop)).collect();
    found.into_iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| l).collect()
}

fn chain(source: &[char], indent: &[char], var: &[char], arms: &[((usize, usize), Text)], otherwise: &[char]) -> Text {
    let mut lines: Vec<Text> = vec![];
    for (at, ((a, b), value)) in arms.iter().enumerate() {
        let mut l = indent.to_vec();
        l.extend(cs(if at > 0 { "else if (" } else { "if (" }));
        l.extend_from_slice(&source[*a..*b]);
        l.extend(cs(") "));
        l.extend_from_slice(var);
        l.extend(cs(" = "));
        l.extend_from_slice(value);
        l.push(';');
        lines.push(l);
    }
    let mut l = indent.to_vec();
    l.extend(cs("else "));
    l.extend_from_slice(var);
    l.extend(cs(" = "));
    l.extend_from_slice(otherwise);
    l.push(';');
    lines.push(l);
    lines.join(&'\n')
}

/// `_return_edit(source, clean, part, name)`.
fn return_edit(source: &[char], part: &View, name: &[char]) -> Option<Edit> {
    let head = find(source, name)?;
    let definition = re(&format!(r"(?<![\w])({WIDE})(\s+)(?:\w+::)*{}\s*\(", esc(name)))
        .search(slice(&part.clean, head.0, part.opening), 0)?;
    let body = slice(&part.clean, part.opening, part.end);
    let returns: Vec<Text> = re(r"\breturn\b\s*([^;]*);").find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let number = re(&format!(r"\A(?:{NUMBER})\Z"));
    if returns.is_empty() || returns.iter().any(|r| number.search(strip(r), 0).is_none()) {
        return None;
    }
    let word = if re(r"\bs32\b").search(source, 0).is_some() { "s32" } else { "int" };
    Some((head.0 + definition[2].unwrap(), head.0 + definition[3].unwrap(), cs(word)))
}

/// `_only_call_reads(clean, var, opening, end, spans, declared)`.
fn only_call_reads(clean: &[char], var: &[char], opening: usize, end: usize, spans: &[(usize, usize)], declared: usize) -> bool {
    let mut reads = 0;
    let after_assign = re(r"\s*=(?!=)");
    for hit in re(&format!(r"(?<![\w.>]){}\b", esc(var))).find_all(slice(clean, opening, end)) {
        let at = opening + hit[0].unwrap();
        if at == declared || spans.iter().any(|&(a, b)| a <= at && at < b) {
            continue;
        }
        let before = rstrip(&clean[..at]).last().copied();
        let tail = slice(clean, opening + hit[1].unwrap(), end);
        let after = lstrip(tail).first().copied();
        let bad_before = before.is_some_and(|c| c != ',' && c != '(');
        let bad_after = after.is_some_and(|c| c != ',' && c != ')');
        if bad_before || bad_after || after_assign.match_at(slice_from(clean, opening + hit[1].unwrap()), 0).is_some() {
            return false;
        }
        reads += 1;
    }
    reads > 0
}

/// `int(v.rstrip('uUlL'), 0)` for a `NUMBER` text; `None` where Python raises or the value is huge.
fn literal(v: &[char]) -> Option<i128> {
    let mut end = v.len();
    while end > 0 && "uUlL".contains(v[end - 1]) {
        end -= 1;
    }
    let t = &v[..end];
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let mut value: i128 = 0;
        for &c in &t[2..] {
            value = value.checked_mul(16)?.checked_add(c.to_digit(16)? as i128)?;
        }
        return Some(value);
    }
    if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut value: i128 = 0;
    for &c in t {
        value = value.checked_mul(10)?.checked_add(c.to_digit(10)? as i128)?;
    }
    if t.len() > 1 && t[0] == '0' && value != 0 {
        return None;
    }
    Some(value)
}

/// `variants(source, name)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (opening, end) = (part.opening, part.end);
    let ret = return_edit(source, &part, name);
    let mut out: Vec<(String, Text)> = vec![];
    let names: Vec<String> = NARROWABLE.iter().map(|n| esc(&cs(n))).collect();
    let decls = re_m(&format!(r"^[ \t]*({})\s+({IDENT})\s*;[ \t]*$", names.join("|")));
    let region = slice(&part.clean, opening, end);
    for decl in finditer(&decls, region, 0, region.len()) {
        let var = group(region, &decl, 2).to_vec();
        let declared = opening + decl[4].unwrap();
        let found = ladders(&part, &var);
        if found.len() != 1 {
            continue;
        }
        let one = &found[0];
        if !only_call_reads(&part.clean, &var, opening, end, &[(one.start, one.stop)], declared) {
            continue;
        }
        let mut values = vec![];
        for (_, v) in &one.arms {
            values.push(literal(v)?);
        }
        values.push(literal(&one.otherwise)?);
        let line = rfind_char(source, '\n', one.start);
        let from = (line + 1) as usize;
        let indent: Text = source[from..one.start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let text = chain(source, &indent, &var, &one.arms, &one.otherwise);
        let chain_edit: Edit = (one.start, one.stop, lstrip(&text).to_vec());
        let kind = if re(r"\b[su](?:8|16|32)\b").search(source, 0).is_some() { "u8" } else { "unsigned char" };
        let byte: Edit = (opening + decl[2].unwrap(), opening + decl[3].unwrap(), cs(kind));
        let narrow = *values.iter().min().unwrap() >= 0 && *values.iter().max().unwrap() <= 255;
        let mut first: Vec<Edit> = vec![];
        if let Some(r) = &ret {
            first.push(r.clone());
        }
        if narrow {
            first.push(byte.clone());
        }
        first.push(chain_edit.clone());
        let mut second: Vec<Edit> = vec![];
        if narrow {
            second.push(byte.clone());
        }
        second.push(chain_edit.clone());
        let mut pieces = vec![first, second, vec![chain_edit.clone()]];
        if let Some(r) = &ret {
            pieces.push(vec![r.clone()]);
        }
        for edits in pieces {
            let t = edit(source, &edits);
            if t != source && !out.iter().any(|(_, o)| *o == t) {
                out.push((FAMILY.to_string(), t));
            }
        }
        break;
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ladder_result_narrow.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
