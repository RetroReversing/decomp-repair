//! join_call_arm_copy.py: the call a switch's join makes, made at the end of each arm that reaches it.
//!
//! The switch has a `default`, or its cases are every value a range test in front of it lets through: m2c drafts a jump
//! table's bounds check as `if (v > 5U) { } else { switch (v) { case 0: .. case 5: } .. }`, with no `default`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::{cs, escape};
use crate::scan::py_isalnum;

const FAMILY: &str = "join_call_arm_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const RESULT: &str = "join_result";
const KEYWORDS: [&str; 11] = ["switch", "for", "while", "do", "if", "else", "return", "sizeof", "case", "default", "goto"];

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is_kw(t: &[char]) -> bool {
    KEYWORDS.contains(&st(t).as_str())
}
fn is_word(c: char) -> bool {
    py_isalnum(c) || c == '_'
}
fn truthy_close(t: &[char], at: usize, l: char, r: char) -> Option<usize> {
    close(t, at, l, r).filter(|&e| e != 0)
}

fn statement_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for pos in at..clean.len() {
        let ch = clean[pos];
        if "([{".contains(ch) {
            depth += 1;
        } else if ")]}".contains(ch) {
            depth -= 1;
            if depth < 0 {
                return None;
            }
        } else if ch == ';' && depth == 0 {
            return Some(pos);
        }
    }
    None
}

fn switches(clean: &[char], start: usize, stop: usize) -> Vec<(usize, usize, usize)> {
    let mut found = vec![];
    let mut depth = 0i32;
    let mut pos = start;
    let head = re(r"switch\s*\(");
    let brace_re = re(r"\s*\{");
    while pos < stop {
        let ch = clean[pos];
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
        } else if depth == 0 && clean[pos..].starts_with(&['s', 'w', 'i', 't', 'c', 'h']) && !is_word(clean[pos - 1]) {
            if let Some(h) = head.match_at(clean, pos) {
                if let Some(after) = truthy_close(clean, h[1].unwrap() - 1, '(', ')') {
                    if let Some(brace) = brace_re.match_at(clean, after) {
                        let opening = brace[1].unwrap() - 1;
                        if let Some(end) = truthy_close(clean, opening, '{', '}') {
                            found.push((pos, opening, end));
                            pos = end;
                            continue;
                        }
                    }
                }
            }
        }
        pos += 1;
    }
    found
}

/// The switches of the function's own block and of the `else` blocks of its range tests.
fn all_switches(clean: &[char], start: usize, stop: usize) -> Vec<(usize, usize, usize)> {
    let mut found = switches(clean, start, stop);
    for guard in range_guard().find_all(&clean[..stop]) {
        let brace = guard[1].unwrap() - 1;
        if guard[0].unwrap() < start {
            continue;
        }
        if let Some(end) = truthy_close(clean, brace, '{', '}') {
            found.extend(switches(clean, brace + 1, end - 1));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// `if (v > N) { } else {`: what m2c writes for the bounds check of a jump table whose default is the function's end.
fn range_guard() -> crate::pyre::Regex {
    re(&format!(r"\bif\s*\(\s*({IDENT})\s*>\s*(0[xX][0-9A-Fa-f]+|\d+)[uU]?\s*\)\s*\{{\s*\}}\s*else\s*\{{"))
}

/// Whether the switch at `at` is the first statement behind such a test of its own selector and has a case for every value
/// from 0 to the bound: one of its arms always runs.
fn covered(clean: &[char], opening: usize, at: usize, brace: usize, after: usize) -> bool {
    let head = slice(clean, opening, at);
    let Some(guard) = range_guard().find_all(head).pop() else { return false };
    if !strip(&head[guard[1].unwrap()..]).is_empty() {
        return false;
    }
    let selector = slice(clean, at, brace);
    let Some(name) = re(&format!(r"\Aswitch\s*\(\s*({IDENT})\s*\)\s*\Z")).match_at(selector, 0) else { return false };
    if group(selector, &name, 1) != group(head, &guard, 1) {
        return false;
    }
    let value = |t: &[char]| super::integer_repair_support::integer(t);
    let Some(last) = value(group(head, &guard, 2)).filter(|n| (0..256).contains(n)) else { return false };
    let body = slice(clean, brace, after);
    let cases: Vec<i128> =
        re(r"\bcase\s+(0[xX][0-9A-Fa-f]+|\d+)[uU]?\s*:").find_all(body).iter().filter_map(|m| value(group(body, m, 1))).collect();
    (0..=last).all(|n| cases.contains(&n))
}

fn rfind_before(t: &[char], c: char, pos: usize) -> isize {
    t[..pos.min(t.len())].iter().rposition(|&x| x == c).map(|p| p as isize).unwrap_or(-1)
}

/// `_exits`: `None` where the Python gives `None`.
fn exits(clean: &[char], opening: usize, end: usize, label: Option<&[char]>) -> Option<Vec<(usize, usize)>> {
    let body = slice(clean, opening + 1, end.saturating_sub(1));
    let loops = re(r"\b(?:for|while)\s*\(");
    if loops.search(body, 0).is_some() {
        for head in loops.find_all(body) {
            let after = close(body, head[1].unwrap() - 1, '(', ')');
            match after {
                None => return None,
                Some(a) => {
                    if re(r"\s*[{;]").match_at(slice(body, a, body.len()), 0).is_none() {
                        return None;
                    }
                }
            }
        }
    }
    let mut spots = vec![];
    let mut stack: Vec<bool> = vec![];
    let mut last: Option<usize> = None;
    let mut pos = opening + 1;
    let kw = re(r"\b(?:switch|for|while|do)\b");
    let word_re = re(&format!(r"(?:break|goto\s+({IDENT}))\s*;"));
    while pos < end - 1 {
        let ch = clean[pos];
        if ch == '{' {
            let m = rfind_before(clean, ';', pos).max(rfind_before(clean, '{', pos)).max(rfind_before(clean, '}', pos));
            let header = slice(clean, (m + 1) as usize, pos);
            stack.push(kw.search(header, 0).is_some());
        } else if ch == '}' {
            stack.pop();
        } else if !is_word(clean[pos - 1]) {
            if let Some(w) = word_re.match_at(clean, pos) {
                let g1 = if w[2].is_some() { Some(group(clean, &w, 1)) } else { None };
                if g1.is_none() && !stack.iter().any(|&b| b) {
                    spots.push((pos, w[1].unwrap()));
                } else if g1.is_some() && label.is_some() && g1 == label && !label.unwrap().is_empty() {
                    spots.push((pos, w[1].unwrap()));
                }
                pos = w[1].unwrap();
                last = Some(pos);
                continue;
            }
        }
        pos += 1;
    }
    let from = match last {
        Some(l) if l != 0 => l,
        _ => opening + 1,
    };
    let tail = slice(clean, from, end.saturating_sub(1));
    if re(r"\w").search(tail, 0).is_some() && re(r"\b(?:return|continue)\b[^;]*;\s*$").search(tail, 0).is_none() {
        spots.push((end - 1, end - 1));
    }
    Some(spots)
}

fn is_local(clean: &[char], opening: usize, end: usize, var: &[char]) -> bool {
    let v: String = escape(var).iter().collect();
    super::pattern_repairs::re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;")).search(slice(clean, opening, end), 0).is_some()
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(span) = find(source, name) else { return result };
    let clean = blank(source);
    let Some(opening) = clean[..span.1.min(clean.len())].iter().skip(span.0).position(|&c| c == '{').map(|p| p + span.0) else { return result };
    let Some(end) = truthy_close(&clean, opening, '{', '}') else { return result };
    let label_re = re(&format!(r"\s*({IDENT})\s*:(?!:)"));
    let direct_re = re(&format!(r"^({IDENT})\s*=(?!=)\s*({IDENT}\s*\(([^;{{}}]*)\))\s*\Z"));
    let outer_re = re(&format!(r"({IDENT})\s*\("));
    let callre = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let plain = re(r"^[\w\s,.+\-*/&|^~<>()\[\]]*$");
    let ws = re(r"\s*");
    for (at, brace, after) in all_switches(&clean, opening + 1, end - 1) {
        if re(r"\bdefault\s*:").search(slice(&clean, brace, after), 0).is_none() && !covered(&clean, opening, at, brace, after) {
            continue;
        }
        let label = label_re.match_at(&clean, after);
        let label_name: Option<Text> = label.as_ref().and_then(|l| {
            let g = group(&clean, l, 1);
            if is_kw(g) { None } else { Some(g.to_vec()) }
        });
        let start = if label_name.is_some() { label.as_ref().unwrap()[1].unwrap() } else { after };
        let stmt_at = ws.match_at(&clean, start).unwrap()[1].unwrap();
        let Some(stop) = statement_end(&clean, stmt_at) else { continue };
        let statement = slice(&clean, stmt_at, stop);
        let direct = direct_re.match_at(statement, 0);
        let mut inner: Option<(usize, usize, Option<Text>)> = None;
        match direct.filter(|d| !is_kw(group(statement, d, 1)) && is_local(&clean, opening, end, group(statement, d, 1))) {
            Some(d) => inner = Some((stmt_at + d[4].unwrap(), stmt_at + d[5].unwrap(), Some(group(statement, &d, 1).to_vec()))),
            None => {
                if let Some(outer) = outer_re.match_at(statement, 0) {
                    if !is_kw(group(statement, &outer, 1)) {
                        for call in callre.find_all(statement) {
                            if call[0].unwrap() == 0 || is_kw(group(statement, &call, 1)) {
                                continue;
                            }
                            let before = &statement[..call[0].unwrap()];
                            let bal = before.iter().filter(|&&c| c == '(').count() as isize - before.iter().filter(|&&c| c == ')').count() as isize;
                            if let Some(ca) = truthy_close(statement, call[1].unwrap() - 1, '(', ')') {
                                if bal == 1 {
                                    inner = Some((stmt_at + call[0].unwrap(), stmt_at + ca, None));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        let Some(inner) = inner else { continue };
        let call_text = slice(source, inner.0, inner.1);
        let callee = re(IDENT).match_at(call_text, 0).map(|m| call_text[..m[1].unwrap()].to_vec()).unwrap_or_default();
        let lp = call_text.iter().position(|&c| c == '(').unwrap_or(0);
        let rp = call_text.iter().rposition(|&c| c == ')').unwrap_or(0);
        let args = slice(call_text, lp + 1, rp);
        if plain.match_at(args, 0).is_none() || re(&format!(r"{IDENT}\s*\(")).search(args, 0).is_some() {
            continue;
        }
        let kind = super::pattern_repairs::re_m(&format!(r"^[ \t]*(?:extern\s+)?([A-Za-z_][\w \t*]*?)[ \t*]*\b{}\s*\(", st(&callee)))
            .search(slice(&clean, 0, opening), 0);
        let ctype: Text = match &kind {
            Some(k) => strip(group(&clean, k, 1)).to_vec(),
            None => cs("s32"),
        };
        let ctype = if ctype.is_empty() { cs("s32") } else { ctype };
        if st(&ctype) == "void" {
            continue;
        }
        let Some(spots) = exits(&clean, brace, after, label_name.as_deref()) else { continue };
        if spots.is_empty() {
            continue;
        }
        if let Some(ln) = &label_name {
            let gre = re(&format!(r"\bgoto\s+{}\s*;", st(&escape(ln))));
            if gre.find_all(&clean).iter().any(|g| !(brace < g[0].unwrap() && g[0].unwrap() < after)) {
                continue;
            }
        }
        let target: Text = inner.2.clone().unwrap_or_else(|| cs(RESULT));
        if inner.2.is_none() && re(&format!(r"\b{RESULT}\b")).search(source, 0).is_some() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &(lo, hi) in &spots {
            let piece: &[char] = if hi > lo { slice(source, lo, hi) } else { &[] };
            let mut rep = cs("{ ");
            rep.extend_from_slice(&target);
            rep.extend(cs(" = "));
            rep.extend_from_slice(call_text);
            rep.extend(cs("; "));
            rep.extend_from_slice(piece);
            rep.extend(cs(" }"));
            edits.push((lo, hi, rep));
        }
        if inner.2.is_none() {
            edits.push((inner.0, inner.1, cs(RESULT)));
        } else {
            let line_start = source[..stmt_at.min(source.len())].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
            let line_end = match source.iter().skip(stop).position(|&c| c == '\n') {
                Some(p) => p + stop + 1,
                None => source.len(),
            };
            edits.push((line_start, line_end, vec![]));
        }
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut text = source.to_vec();
        for (lo, hi, new) in &edits {
            let mut t = slice(&text, 0, *lo).to_vec();
            t.extend_from_slice(new);
            t.extend_from_slice(super::pattern_repairs::slice_from(&text, *hi));
            text = t;
        }
        if inner.2.is_none() {
            let line = source.iter().skip(opening).position(|&c| c == '\n').map(|p| p + opening + 1).unwrap_or(0);
            let mut t = slice(&text, 0, line).to_vec();
            t.extend(cs("    "));
            t.extend_from_slice(&ctype);
            t.push(' ');
            t.extend(cs(RESULT));
            t.extend(cs(";\n"));
            t.extend_from_slice(super::pattern_repairs::slice_from(&text, line));
            text = t;
        }
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((FAMILY.into(), text));
        }
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_call_arm_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("join_call_arm_copy.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guarded(cases: &str, bound: &str) -> Vec<String> {
        let src = format!(
            "int g(int);\nvoid f(unsigned int *p) {{\n    int v;\n    int r;\n    unsigned int k;\n\n    k = *p;\n    if (k > {bound}) {{\n\n    }} else {{\n        switch (k) {{\n{cases}        }}\n        r = g(v);\n        h(r);\n    }}\n}}\n"
        );
        variants(&cs(&src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const TWO: &str = "        case 1:\n            v = 7;\n            break;\n        case 0:\n            v = 4;\n            break;\n";

    #[test]
    fn a_switch_behind_its_range_test_needs_no_default() {
        let out = guarded(TWO, "1U");
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].matches("{ r = g(v); break; }").count(), 2, "{}", out[0]);
        assert!(!out[0].contains("        r = g(v);\n        h(r);"));
    }

    #[test]
    fn a_value_without_a_case_leaves_the_call_where_it_is() {
        assert!(guarded(TWO, "2U").is_empty());
    }
}
