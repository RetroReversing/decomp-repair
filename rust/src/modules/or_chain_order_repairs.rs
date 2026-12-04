//! or_chain_order_repairs.py: a chain of `|` operands written in another association and order than the game's: the constant first.
//! The pure-Python `_split`, `_close` and `_chains` are ported (the typed kernels answer the same).
//! Complete for every `str` argument; `dispatch` answers `ni` for `None`.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "or_chain_order";
const WEIGHTED_FAMILY: &str = "weighted_or_pack";
const LIMIT: usize = 10;
const PER_CHAIN: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}
fn nows(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `_python_split(text)`: `None` when a top-level `|` is part of `||` or `|=`.
pub fn split(text: &[char]) -> Option<Vec<Text>> {
    let (mut parts, mut depth, mut start) = (vec![], 0i32, 0usize);
    for (i, &ch) in text.iter().enumerate() {
        if ch == '(' || ch == '[' {
            depth += 1;
        }
        if ch == ')' || ch == ']' {
            depth -= 1;
        }
        if ch == '|' && depth == 0 {
            let next = text.get(i + 1);
            let prev = if i >= 1 { text.get(i - 1) } else { None };
            if next == Some(&'|') || next == Some(&'=') || prev == Some(&'|') {
                return None;
            }
            parts.push(text[start..i].to_vec());
            start = i + 1;
        }
    }
    parts.push(text[start..].to_vec());
    Some(parts)
}

/// `_python_close(text, start)`.
fn close_at(text: &[char], start: usize) -> isize {
    let mut depth = 0i32;
    for i in start..text.len() {
        if text[i] == '(' {
            depth += 1;
        }
        if text[i] == ')' {
            depth -= 1;
        }
        if depth == 0 {
            return i as isize;
        }
    }
    -1
}

/// `_flatten(operand)`.
pub fn flatten(operand: &[char]) -> Vec<Text> {
    let mut inner = strip(operand).to_vec();
    while inner.first() == Some(&'(') && close_at(&inner, 0) == inner.len() as isize - 1 {
        let pieces = split(&inner[1..inner.len() - 1]);
        match pieces {
            Some(p) if p.len() > 1 => return p.iter().flat_map(|piece| flatten(piece)).collect(),
            _ => {
                inner = strip(&inner[1..inner.len() - 1]).to_vec();
                if inner.first() != Some(&'(') {
                    break;
                }
            }
        }
    }
    vec![inner]
}

fn has_single_bar(t: &[char]) -> bool {
    let mut i = 0;
    while i < t.len() {
        if t[i] == '|' {
            if t.get(i + 1) == Some(&'|') {
                i += 2;
                continue;
            }
            return true;
        }
        i += 1;
    }
    false
}

/// `_python_chains(clean, start, end)`.
fn chains(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut found, mut stack, mut begin, mut i) = (vec![], vec![], start, start);
    while i < end {
        let ch = clean[i];
        if ch == '(' || ch == '[' {
            stack.push(begin);
            begin = i + 1;
        } else if ch == ')' || ch == ']' {
            if let Some(old) = stack.pop() {
                if has_single_bar(slice(clean, begin, i)) {
                    found.push((begin, i));
                }
                begin = old;
            }
        } else if matches!(ch, ';' | '{' | '}' | '=' | ',') && stack.is_empty() {
            if has_single_bar(slice(clean, begin, i)) {
                found.push((begin, i));
            }
            begin = i + 1;
        }
        i += 1;
    }
    found
}

fn macros_of(text: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).collect()
}

fn weighted_pack(source: &[char], part: &View, header: &[char]) -> Vec<(String, Text)> {
    let mut hs = header.to_vec();
    hs.extend_from_slice(source);
    if re(r"__repair_or_part").search(&hs, 0).is_some() || re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let pattern = re_m(&format!(
        r"\bu32\s+(?P<high>{IDENT})\s*=\s*(?P<value>{IDENT})\s*<<\s*16\s*;\s*u32\s+(?P<low>{IDENT})\s*=\s*(?P=value)\s*<<\s*8\s*;\s*do\s*\{{\s*(?P<dest>{IDENT}(?:(?:->|\.){IDENT})*)\s*=\s*(?P<expr>[^;{{}}]+);\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let mut hn = header.to_vec();
    hn.push('\n');
    hn.extend_from_slice(source);
    let macros = macros_of(&hn);
    if ["u32", "do", "while"].iter().any(|m| macros.contains(&cs(m))) {
        return vec![];
    }
    let clean = &part.clean;
    let literal = r"(0[xX][0-9a-fA-F]{1,8}[uU]?)";
    for hit in pattern.find_all(clean) {
        let (hs_, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !(part.opening < hs_ && hs_ < he && he < part.end) {
            continue;
        }
        let (high, value, low) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec(), group(clean, &hit, 3).to_vec());
        if high == value || high == low || low == value || [&high, &low, &value].iter().any(|n| macros.contains(*n)) {
            continue;
        }
        if re(r"\b(?:volatile|const|static|register)\s*$").search(slice(clean, 0, hs_), 0).is_some() {
            continue;
        }
        if re(&format!(r"\bu32\s+{}\b", esc(&value))).find_all(clean).len() != 1 {
            continue;
        }
        if [&high, &low, &value].iter().any(|n| re(&format!(r"\b{IDENT}\s+(?:\*\s*)*{}\b", esc(n))).find_all(clean).len() != 1) {
            continue;
        }
        if re(&format!(r"\bvolatile\s+u32\s+{}\b", esc(&value))).search(clean, 0).is_some() {
            continue;
        }
        if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bu32\s*;").search(&hn, 0).is_some() {
            continue;
        }
        let after = slice(clean, he, part.end);
        if [&high, &low].iter().any(|n| re(&format!(r"\b{}\b", esc(n))).search(after, 0).is_some()) {
            continue;
        }
        let expr = group(clean, &hit, 5);
        let Some(pieces) = split(expr) else { continue };
        if pieces.is_empty() {
            continue;
        }
        let operands: Vec<Text> = pieces.iter().flat_map(|p| flatten(p)).map(|i| nows(&i)).collect();
        let want_a: Vec<Text> = vec![high.clone(), low.clone(), value.clone()];
        let want_b: Vec<Text> = vec![low.clone(), value.clone()];
        let constant: Option<Text> = if operands.len() == 4 && operands[1..] == want_a[..] {
            re(&format!(r"{literal}\Z")).match_at(&operands[0], 0).map(|m| group(&operands[0], &m, 1).to_vec())
        } else if operands.len() == 4 && operands[0] == high && operands[2..] == want_b[..] {
            re(&format!(r"~{}&{literal}\Z", esc(&low))).match_at(&operands[1], 0).map(|m| group(&operands[1], &m, 1).to_vec())
        } else {
            None
        };
        let Some(constant) = constant else { continue };
        let (h, l, v, c) = (st(&high), st(&low), st(&value), st(&constant));
        let wrap = |s: &str, depth: usize| format!("{}{}{}", "do { ".repeat(depth), s, " } while (0);".repeat(depth));
        let staged = format!(
            "u32 {h}, {l}, __repair_or_part; {} {} do {{ __repair_or_part = {l} | {c}; do {{ {h} |= __repair_or_part; }} while (0); {} = {h} | {v}; }} while (0);",
            wrap(&format!("{h} = {v} << 16;"), 3),
            wrap(&format!("{l} = {v} << 8;"), 3),
            st(group(clean, &hit, 4))
        );
        return vec![(WEIGHTED_FAMILY.to_string(), edit(source, &[(hs_, he, cs(&staged))]))];
    }
    vec![]
}

fn permutations(items: &[Text]) -> Vec<Vec<Text>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, first.clone());
            out.push(p);
        }
    }
    out
}

fn join_bar(parts: &[Text]) -> Text {
    let mut out = vec![];
    for (k, p) in parts.iter().enumerate() {
        if k > 0 {
            out.extend(cs(" | "));
        }
        out.extend_from_slice(strip(p));
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut unsigned: Vec<(Text, usize)> = vec![];
    for d in re(&format!(r"\b(?P<type>u32|unsigned\s+int|unsigned)\s+(?P<name>{IDENT})\b")).find_all(clean) {
        let v = group(clean, &d, 2).to_vec();
        match unsigned.iter_mut().find(|(n, _)| *n == v) {
            Some(s) => s.1 += 1,
            None => unsigned.push((v, 1)),
        }
    }
    let mut hn = header.to_vec();
    hn.push('\n');
    hn.extend_from_slice(source);
    let macros = macros_of(&hn);
    let volatile_u32 = re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bu32\s*;").search(&hn, 0).is_some();
    let mut spans = chains(clean, part.opening + 1, part.end.saturating_sub(1));
    spans.retain(|s| split(slice(clean, s.0, s.1)).map_or(0, |p| p.len()) > 1);
    let all = spans.clone();
    spans.retain(|s| !all.iter().any(|o| o != s && o.0 <= s.0 && s.1 <= o.1));
    let mut result = weighted_pack(source, &part, header);
    spans.sort();
    let unsafe_re = re(&format!(r"{IDENT}\s*\(|[^=!<>]=[^=]|\+\+|--|==|!=|<=|>=|&&|\|\||\?|[^<]<[^<]|[^>]>[^>]|\bvolatile\b|[,;{{}}]"));
    let literal_re = re(r"\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\Z");
    for (first, last) in spans {
        let text = slice(clean, first, last);
        if unsafe_re.search(text, 0).is_some() {
            continue;
        }
        let Some(pieces) = split(text) else { continue };
        let operands: Vec<Text> = pieces.iter().flat_map(|p| flatten(p)).collect();
        if !(3..=4).contains(&operands.len()) || operands.iter().any(|o| o.is_empty()) {
            continue;
        }
        let lit_idx: Vec<usize> = (0..operands.len()).filter(|&i| literal_re.match_at(&operands[i], 0).is_some()).collect();
        if lit_idx.len() != 1 {
            continue;
        }
        let literal = operands[lit_idx[0]].clone();
        let rest: Vec<Text> = (0..operands.len()).filter(|&i| i != lit_idx[0]).map(|i| operands[i].clone()).collect();
        let original = join_bar(&operands);
        let source_text = slice(source, first, last);
        let lead = &source_text[..source_text.len() - lstrip(source_text).len()];
        let trail = &source_text[rstrip(source_text).len()..];
        let mut count = 0;
        for order in permutations(&rest) {
            let mut parts = vec![literal.clone()];
            parts.extend(order);
            let chain = join_bar(&parts);
            if chain == original || chain == strip(text) {
                continue;
            }
            let mut rep = lead.to_vec();
            rep.extend(chain);
            rep.extend_from_slice(trail);
            result.push((FAMILY.to_string(), edit(source, &[(first, last, rep)])));
            count += 1;
            if count == PER_CHAIN {
                break;
            }
        }
        let lit = strip(&literal).to_vec();
        let identity_literal = re(r"0[xX][0-9a-fA-F]{1,8}[uU]?\Z").match_at(&lit, 0).is_some();
        if identity_literal && re(r"\bvolatile\b").search(part.body(), 0).is_none() {
            let mut insertion = result.len() - count + count.min(2);
            for chosen in &rest {
                let chosen = strip(chosen).to_vec();
                if re(&format!(r"{IDENT}\Z")).match_at(&chosen, 0).is_none()
                    || unsigned.iter().find(|(n, _)| *n == chosen).map(|x| x.1) != Some(1)
                    || macros.contains(&chosen)
                {
                    continue;
                }
                if volatile_u32 && re(&format!(r"\bu32\s+{}\b", esc(&chosen))).search(clean, 0).is_some() {
                    continue;
                }
                if re(&format!(r"\b{IDENT}\s+(?:\*\s*)*{}\b", esc(&chosen))).find_all(clean).len() != 1 {
                    continue;
                }
                if re(&format!(r"\bvolatile\s+(?:u32|unsigned(?:\s+int)?)\s+{}\b", esc(&chosen))).search(clean, 0).is_some() {
                    continue;
                }
                let replaced: Vec<Text> = rest
                    .iter()
                    .map(|o| {
                        if strip(o) == chosen.as_slice() {
                            let mut t = cs("((~");
                            t.extend_from_slice(&chosen);
                            t.extend(cs(" & "));
                            t.extend_from_slice(&lit);
                            t.extend(cs(") | "));
                            t.extend_from_slice(&chosen);
                            t.push(')');
                            t
                        } else {
                            strip(o).to_vec()
                        }
                    })
                    .collect();
                if rest.iter().filter(|o| strip(o) == chosen.as_slice()).count() != 1 {
                    continue;
                }
                let mut rep = lead.to_vec();
                rep.extend(join_bar(&replaced));
                rep.extend_from_slice(trail);
                result.insert(insertion, (FAMILY.to_string(), edit(source, &[(first, last, rep)])));
                insertion += 1;
            }
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.truncate(LIMIT);
    let _ = (finditer, slice_from, span);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "or_chain_order_repairs.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) {
                None => vec![],
                Some(h) => match str_arg(h, ffi) {
                    Some(h) => h,
                    None => return Some("ni".into()),
                },
            };
            let v = variants(&source, &fname, &header);
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

/// `UNSAFE`: operands with side effects, comparisons, assignments, calls or separators.
pub fn unsafe_re() -> crate::pyre::Regex {
    re(&format!(r"{IDENT}\s*\(|[^=!<>]=[^=]|\+\+|--|==|!=|<=|>=|&&|\|\||\?|[^<]<[^<]|[^>]>[^>]|\bvolatile\b|[,;{{}}]"))
}
