//! guarded_sentinel_while.py: a sentinel guard over a do-while with the same test, written as the plain `while` it stands for.
//! The Python's optional typed `_scan.conjuncts` kernel answers the same as `_python_conjuncts`, which is what is ported here.
//! `dispatch` answers `ni` for a `None`/non-string `source`, `name` or `header` (Python raises).
use super::c_scan::{close, normal};
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, lstrip, py_int, re, re_m, slice, slice_from, span};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "guarded_sentinel_while";
const PREFIX: &str = "guard_prefix_while";
const FIRST: &str = "guard_first_test_while";
const LIMIT: usize = 8;

fn cl(clean: &[char], at: usize, l: char, r: char) -> isize {
    close(clean, at as isize, &[l], &[r]).unwrap_or(-1)
}
fn cb(clean: &[char], at: usize) -> isize {
    cl(clean, at, '{', '}')
}

/// `_python_conjuncts(clean, low, high)`.
fn conjuncts(clean: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut start, mut i) = (vec![], 0i32, low, low);
    while i < high {
        let c = clean[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && c == '&' && clean.get(i + 1) == Some(&'&') {
            spans.push((start, i));
            start = i + 2;
            i += 1;
        }
        i += 1;
    }
    spans.push((start, high));
    spans
}

/// `_prefix(clean, low, high, test)`.
fn prefix(clean: &[char], low: usize, high: usize, test: &[char]) -> Option<usize> {
    let spans = conjuncts(clean, low, high);
    for k in 1..spans.len() {
        if normal(slice(clean, spans[k].0, high)) == normal(test) {
            return Some(spans[k - 1].1);
        }
    }
    None
}

struct Pair {
    start: usize,
    end: usize,
    text: Text,
    family: &'static str,
}

fn patterns() -> (Regex, Regex, Regex, Regex, Regex) {
    (
        re(r"\bif\s*\("),
        re(r"\s*do\b\s*"),
        re(r"\s*while\s*\("),
        re(r"\+\+|--|(?<![=!<>])=(?!=)|[A-Za-z_]\w*\s*\(|\bvolatile\b"),
        re_m(r"\bgoto\b|\bcase\b|\bdefault\b|^\s*[A-Za-z_]\w*\s*:(?!:)"),
    )
}

/// `_pairs(clean, source, low, high)`.
fn pairs(clean: &[char], source: &[char], low: usize, high: usize) -> Vec<Pair> {
    let (if_re, do_re, while_re, impure, blocked) = patterns();
    let (semi, else_re, close_re) = (re(r"\s*;"), re(r"\s*else\b"), re(r"\s*\}"));
    let mut found = vec![];
    for hit in super::pattern_repairs::finditer(&if_re, clean, low, high) {
        let opening = hit[1].unwrap() - 1;
        let closing = cl(clean, opening, '(', ')');
        if closing < 0 {
            continue;
        }
        let closing = closing as usize;
        let condition = slice(clean, opening + 1, closing);
        if impure.search(condition, 0).is_some() || strip(condition).is_empty() {
            continue;
        }
        let mut position = closing + 1;
        let rest = slice_from(clean, position);
        let braced = lstrip(rest).first() == Some(&'{');
        if braced {
            position += rest.iter().position(|&c| c == '{').unwrap() + 1;
        }
        let Some(d) = do_re.match_at(clean, position) else { continue };
        let body_open = d[1].unwrap();
        if clean.get(body_open) != Some(&'{') {
            continue;
        }
        let body_close = cb(clean, body_open);
        if body_close < 0 {
            continue;
        }
        let body_close = body_close as usize;
        let Some(tail) = while_re.match_at(clean, body_close + 1) else { continue };
        let test_open = tail[1].unwrap() - 1;
        let test_close = cl(clean, test_open, '(', ')');
        let after = if test_close > 0 { semi.match_at(slice_from(clean, test_close as usize + 1), 0) } else { None };
        let Some(after) = after else { continue };
        let test_close = test_close as usize;
        let test = slice(clean, test_open + 1, test_close);
        let (mut family, mut head) = (FAMILY, None);
        if normal(test) != normal(condition) {
            head = prefix(clean, opening + 1, closing, test);
            if head.is_none() {
                continue;
            }
            family = PREFIX;
        }
        let mut end = test_close + 1 + after[1].unwrap();
        if braced {
            let Some(r) = close_re.match_at(slice_from(clean, end), 0) else { continue };
            end += r[1].unwrap();
        }
        if else_re.match_at(slice_from(clean, end), 0).is_some() || blocked.search(slice(clean, body_open, body_close), 0).is_some() {
            continue;
        }
        let mut lp = cs("while (");
        lp.extend_from_slice(strip(slice(source, test_open + 1, test_close)));
        lp.extend(cs(") "));
        lp.extend_from_slice(slice(source, body_open, body_close + 1));
        if let Some(head) = head {
            let mut w = cs("if (");
            w.extend_from_slice(strip(slice(source, opening + 1, head)));
            w.extend(cs(") { "));
            w.extend(lp);
            w.extend(cs(" }"));
            lp = w;
        }
        found.push(Pair { start: hit[0].unwrap(), end, text: lp, family });
    }
    found
}

/// `_at_start(text, counter, value)`.
fn at_start(text: &[char], counter: &[char], value: &[char]) -> Text {
    let text = super::csource::sub(&re(&format!(r"\b{}\b", super::escape(counter).iter().collect::<String>())), text, value);
    let squeezed = super::csource::sub(&re(r"\s+"), &text, &[]);
    super::csource::sub(&re(r"\+0(?![\w.])|(?<![\w.])0\+"), &squeezed, &[])
}

/// `_first_tests(clean, source, low, high)`. `None`: Python raises (an `int()` too long for the port).
fn first_tests(clean: &[char], source: &[char], low: usize, high: usize) -> Option<Vec<(usize, usize, Text)>> {
    let (if_re, _, while_re, impure, blocked) = patterns();
    let start_re = re(r"\s*\{\s*([A-Za-z_]\w*)\s*=\s*(0)\s*;\s*do\b\s*");
    let (semi, else_re) = (re(r"\s*;"), re(r"\s*else\b"));
    let assign = re(r"\s*[A-Za-z_]\w*\s*=\s*[A-Za-z_]\w*\s*\Z");
    let mut found = vec![];
    for hit in super::pattern_repairs::finditer(&if_re, clean, low, high) {
        let opening = hit[1].unwrap() - 1;
        let closing = cl(clean, opening, '(', ')');
        if closing < 0 || impure.search(slice(clean, opening + 1, closing as usize), 0).is_some() {
            continue;
        }
        let closing = closing as usize;
        let rest = slice_from(clean, closing + 1);
        let brace = closing + 1 + (rest.len() - lstrip(rest).len());
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        let block_end = cb(clean, brace);
        let Some(start) = start_re.match_at(clean, brace) else { continue };
        let s_end = start[1].unwrap();
        if block_end < 0 || clean.get(s_end) != Some(&'{') {
            continue;
        }
        let block_end = block_end as usize;
        let body_close = cb(clean, s_end);
        let tail = if body_close > 0 { while_re.match_at(clean, body_close as usize + 1) } else { None };
        let Some(tail) = tail else { continue };
        let body_close = body_close as usize;
        let test_open = tail[1].unwrap() - 1;
        let test_close = cl(clean, test_open, '(', ')');
        let after = if test_close > 0 { semi.match_at(slice_from(clean, test_close as usize + 1), 0) } else { None };
        let Some(after) = after else { continue };
        let test_close = test_close as usize;
        let test = slice(clean, test_open + 1, test_close);
        if impure.search(test, 0).is_some() || blocked.search(slice(clean, s_end, body_close), 0).is_some() {
            continue;
        }
        let (counter, value) = (group(clean, &start, 1), group(clean, &start, 2));
        let guards = conjuncts(clean, opening + 1, closing);
        let lp = conjuncts(clean, test_open + 1, test_close);
        if guards.len() < 2 {
            continue;
        }
        let first = at_start(slice(clean, lp[0].0, lp[0].1), counter, value);
        let bound_re = re(&format!(r"{}\s*<\s*(\d+)\Z", super::escape(counter).iter().collect::<String>()));
        let mut bounds_ok = true;
        for &(a, b) in &lp[1..] {
            let other = strip(slice(clean, a, b));
            match bound_re.match_at(other, 0) {
                Some(m) => {
                    if py_int(group(other, &m, 1), 10)? <= 0 {
                        bounds_ok = false;
                    }
                }
                None => bounds_ok = false,
            }
        }
        let last = guards[guards.len() - 1];
        if at_start(slice(clean, last.0, last.1), counter, value) != first || !bounds_ok {
            continue;
        }
        let rest_start = test_close + 1 + after[1].unwrap();
        let before = normal(slice(clean, 0, hit[0].unwrap()));
        let mut bad = false;
        for part in slice(clean, rest_start, block_end).split(|&c| c == ';') {
            if strip(part).is_empty() {
                continue;
            }
            let mut want = normal(part);
            want.push(';');
            if assign.match_at(part, 0).is_none() || !before.ends_with(&want) {
                bad = true;
                break;
            }
        }
        if bad || else_re.match_at(slice_from(clean, block_end + 1), 0).is_some() {
            continue;
        }
        let guard = strip(slice(source, opening + 1, guards[guards.len() - 2].1));
        let mut r = cs("if (");
        r.extend_from_slice(guard);
        r.extend(cs(") { "));
        r.extend_from_slice(counter);
        r.extend(cs(" = "));
        r.extend_from_slice(value);
        r.extend(cs("; while ("));
        r.extend_from_slice(strip(slice(source, test_open + 1, test_close)));
        r.extend(cs(") "));
        r.extend_from_slice(slice(source, s_end, body_close + 1));
        r.extend_from_slice(slice(source, rest_start, block_end));
        r.push('}');
        found.push((hit[0].unwrap(), block_end + 1, r));
    }
    found.truncate(LIMIT);
    Some(found)
}

/// `variants(source, name, header='')`. `None`: Python raises.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let all = pairs(&part.clean, source, part.opening + 1, part.end);
    let keep: Vec<usize> = (0..all.len())
        .filter(|&p| !(0..all.len()).any(|q| q != p && all[q].start < all[p].start && all[p].end <= all[q].end))
        .take(LIMIT)
        .collect();
    let kept: Vec<&Pair> = keep.iter().map(|&k| &all[k]).collect();
    let mut children: Vec<(String, Text)> =
        kept.iter().map(|p| (p.family.to_string(), edit(source, &[(p.start, p.end, p.text.clone())]))).collect();
    for family in [FAMILY, PREFIX] {
        let same: Vec<(usize, usize, Text)> =
            kept.iter().filter(|p| p.family == family).map(|p| (p.start, p.end, p.text.clone())).collect();
        if same.len() > 1 {
            children.push((family.to_string(), edit(source, &same)));
        }
    }
    for f in first_tests(&part.clean, source, part.opening + 1, part.end)? {
        children.push((FIRST.to_string(), edit(source, &[f])));
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "guarded_sentinel_while.variants" => {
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
            Some(match variants(&source, &fname, &header) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
