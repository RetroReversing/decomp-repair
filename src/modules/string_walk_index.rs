//! string_walk_index.py: a byte string walked by a pointer, written as the index loop it came from.
//! Public Python-named function: `variants(source, name, header='')`. The typed `_scan.open_every` kernel answers as the
//! pure Python `_unary` loop does, so the loop is ported.
use super::cs;
use super::csource::{strip, sub};
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, re_m, rstrip, slice};
use super::rx;
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Span = (usize, usize);

const FAMILY: &str = "string_walk_index";
const NAMES: [&str; 4] = ["i", "index", "pos", "n_index"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn t_of(s: &str) -> Text {
    s.chars().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn casts() -> Regex {
    re(r"\(\s*(?:(?:const|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s+\w+)*\s*\**\s*\)")
}
fn step_pattern(p: &str) -> String {
    format!(r"(?:{p}\s*\+\+|\+\+\s*{p}|{p}\s*\+=\s*1|{p}\s*=\s*{p}\s*\+\s*1)")
}
fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|c| py_isspace(**c)).count()
}
fn fullmatch(pattern: &str, text: &[char], flags: u32) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(&format!(r"(?:{pattern})\Z"))], flags).match_at(text, 0)
}

/// `_uses(text, name)`: every `(start, end)` of `name` as a word not preceded by `.` or `>`.
fn uses(text: &[char], name: &[char]) -> Vec<Span> {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

/// `_terms(text)`.
fn terms(text: &[char]) -> Vec<Text> {
    let c = casts();
    let mut text = strip(&sub(&c, text, &[])).to_vec();
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        let inner = sub(&c, &text[1..text.len() - 1], &[]);
        text = strip(&inner).to_vec();
    }
    let (mut depth, mut out, mut last) = (0i64, vec![], 0usize);
    for (at, &ch) in text.iter().enumerate() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
        }
        let prev_plus = at > 0 && text[at - 1] == '+';
        if ch == '+' && depth == 0 && text.get(at + 1) != Some(&'+') && !prev_plus {
            out.push(text[last..at].to_vec());
            last = at + 1;
        }
    }
    out.push(text[last..].to_vec());
    out.iter().map(|t| strip(&sub(&c, t, &[])).to_vec()).collect()
}

fn strip_chars(t: &[char]) -> &[char] {
    let a = t.iter().position(|c| !"() ".contains(*c)).unwrap_or(t.len());
    let b = t.iter().rposition(|c| !"() ".contains(*c)).map_or(a, |p| p + 1);
    &t[a..b.max(a)]
}

/// `_limit(test, pointer, base)`.
fn limit(test: &[char], pointer: &[char], base: &[char]) -> Option<Text> {
    let hit = fullmatch(&format!(r"\s*\(*\s*{}\s*\)*\s*<\s*(.+?)\s*", esc(pointer)), test, DOTALL)?;
    let ts = terms(group(test, &hit, 1));
    if ts.len() != 2 {
        return None;
    }
    let rest: Vec<&Text> = ts.iter().filter(|t| strip_chars(t) != base).collect();
    if rest.len() != 1 || rest.len() == ts.len() {
        return None;
    }
    let l = rest[0].clone();
    if fullmatch(&format!(r"{IDENT}|\d+|\(.+\)"), &l, DOTALL).is_some() {
        Some(l)
    } else {
        Some(t_of(&format!("({})", st(&l))))
    }
}

struct Loop {
    start: usize,
    init: Option<Span>,
    test: Span,
    step: Option<Span>,
    body: Span,
}

/// `_loops(clean, opening, end)`.
fn loops(clean: &[char], opening: usize, end: usize) -> Vec<Loop> {
    let mut out = vec![];
    let region = slice(clean, opening, end);
    for hit in re(r"\bdo\s*\{").find_all(region) {
        let body_open = opening + hit[1].unwrap() - 1;
        let body_end = close(clean, body_open, '{', '}');
        let tail = body_end.and_then(|b| re(r"\s*while\s*\(").match_at(clean, b));
        let test_end = tail.as_ref().and_then(|t| close_paren(clean, t[1].unwrap() - 1));
        let after = test_end.and_then(|t| re(r"\s*;").match_at(clean, t));
        if let (Some(after), Some(tail), Some(test_end), Some(body_end)) = (after, tail, test_end, body_end) {
            let _ = after;
            out.push(Loop { start: opening + hit[0].unwrap(), init: None, test: (tail[1].unwrap(), test_end - 1), step: None, body: (body_open + 1, body_end - 1) });
        }
    }
    for hit in re(r"\bfor\s*\(").find_all(region) {
        let head = opening + hit[1].unwrap() - 1;
        let head_end = close_paren(clean, head);
        let brace = head_end.and_then(|h| re(r"\s*\{").match_at(clean, h));
        let parts: Vec<Text> = match head_end {
            Some(h) => slice(clean, head + 1, h - 1).split(|c| *c == ';').map(|p| p.to_vec()).collect(),
            None => vec![],
        };
        let body_end = brace.as_ref().and_then(|b| close(clean, b[1].unwrap() - 1, '{', '}'));
        if let (Some(body_end), Some(brace), Some(head_end)) = (body_end, brace, head_end) {
            if parts.len() == 3 {
                let first = head + 1;
                let second = first + parts[0].len() + 1;
                let third = second + parts[1].len() + 1;
                out.push(Loop {
                    start: opening + hit[0].unwrap(),
                    init: Some((first, first + parts[0].len())),
                    test: (second, third - 1),
                    step: Some((third, head_end - 1)),
                    body: (brace[1].unwrap(), body_end - 1),
                });
            }
        }
    }
    out
}

/// `_unary(text)`: a `*` that follows `text` dereferences rather than multiplies.
fn unary(text: &[char]) -> bool {
    let text = rstrip(text);
    match text.last() {
        None => return true,
        Some(c) if "(,=!<>+-*/%&|^?:;{}[~".contains(*c) => return true,
        _ => {}
    }
    if re(r"\breturn$").search(text, 0).is_some() {
        return true;
    }
    if text.last() == Some(&')') {
        let mut depth = 0i64;
        for at in (0..text.len()).rev() {
            depth += (text[at] == ')') as i64 - (text[at] == '(') as i64;
            if depth == 0 {
                return fullmatch(&st(&casts_pat()), &text[at..], 0).is_some();
            }
        }
    }
    false
}

fn casts_pat() -> Text {
    t_of(r"\(\s*(?:(?:const|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s+\w+)*\s*\**\s*\)")
}

/// `_decl(clean, opening, end, pointer)`: `(start, end, indent)`.
fn decl(clean: &[char], opening: usize, end: usize, pointer: &[char]) -> Option<(usize, usize, Text)> {
    let region = slice(clean, opening, end);
    let hit = re_m(&format!(r"^([ \t]*)(?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]*\*[ \t]*{}[ \t]*;[ \t]*\n", esc(pointer))).search(region, 0)?;
    Some((opening + hit[0].unwrap(), opening + hit[1].unwrap(), group(region, &hit, 1).to_vec()))
}

/// `_keep(clean, span, text)`.
fn keep(clean: &[char], sp: Span, text: &str) -> Text {
    let piece = slice(clean, sp.0, sp.1);
    let mut out = piece[..lstrip_len(piece)].to_vec();
    out.extend(text.chars());
    out
}


/// `_rewrite(source, part, loop, pointer, counter, decl)`.
fn rewrite(source: &[char], part: &View, lp: &Loop, pointer: &[char], counter: &str, dl: &(usize, usize, Text)) -> Option<Text> {
    let clean = &part.clean;
    let pe = esc(pointer);
    let (base, init_edit, init_stmt): (Text, (usize, usize, Text), Span) = match lp.init {
        Some(init) => {
            let region = slice(clean, init.0, init.1);
            let hit = fullmatch(&format!(r"\s*{pe}\s*=\s*({IDENT})\s*"), region, 0)?;
            (group(region, &hit, 1).to_vec(), (init.0, init.1, keep(clean, init, &format!("{counter} = 0"))), init)
        }
        None => {
            let region = slice(clean, part.opening, lp.start);
            let sets = re(&format!(r"(?<![\w.>]){pe}\s*=\s*({IDENT})\s*;")).find_all(region);
            if sets.len() != 1 {
                return None;
            }
            let found = &sets[0];
            let stmt = (part.opening + found[0].unwrap(), part.opening + found[1].unwrap());
            (group(region, found, 1).to_vec(), (stmt.0, stmt.1, t_of(&format!("{counter} = 0;"))), stmt)
        }
    };
    let lim = limit(slice(clean, lp.test.0, lp.test.1), pointer, &base);
    let inside = slice(clean, lp.body.0, lp.body.1);
    let be = esc(&base);
    let lim = lim?;
    if re(&format!(
        r"(?<![\w.>]){be}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{be}\b|(?<![\w.>]){be}\s*(?:\+\+|--)"
    ))
    .search(inside, 0)
    .is_some()
    {
        return None;
    }
    let mut edits: Vec<(usize, usize, Text)> =
        vec![init_edit, (lp.test.0, lp.test.1, keep(clean, lp.test, &format!("{counter} < {}", st(&lim))))];
    let mut claimed: Vec<Span> = vec![init_stmt, lp.test, (dl.0, dl.1)];
    if let Some(step) = lp.step {
        fullmatch(&format!(r"\s*{}\s*", step_pattern(&pe)), slice(clean, step.0, step.1), 0)?;
        edits.push((step.0, step.1, keep(clean, step, &format!("{counter}++"))));
        claimed.push(step);
    }
    let guard = re(r"(?:[;{}:)]|\belse|\bdo)\s*$");
    for u in re(&format!(r"{}\s*;", step_pattern(&pe))).find_all(inside) {
        if guard.search(&clean[..lp.body.0 + u[0].unwrap()], 0).is_none() {
            continue;
        }
        let sp = (lp.body.0 + u[0].unwrap(), lp.body.0 + u[1].unwrap());
        edits.push((sp.0, sp.1, t_of(&format!("{counter}++;"))));
        claimed.push(sp);
    }
    let after_re = re(r"\s*(?:\+\+|--|[-+*/|&^]?=(?!=)|<<=|>>=)");
    for (us, ue) in uses(inside, pointer) {
        let (at, to) = (lp.body.0 + us, lp.body.0 + ue);
        if claimed.iter().any(|&(a, b)| a <= at && at < b) {
            continue;
        }
        let before = rstrip(&clean[..at]);
        let after = &clean[to..];
        let ends = |s: &str| before.len() >= s.len() && st(&before[before.len() - s.chars().count()..]) == s;
        if after_re.match_at(after, 0).is_some() || ((ends("++") || ends("--") || ends("&")) && !ends("&&")) {
            return None;
        }
        if let Some(sub_) = re(r"\s*\[").match_at(after, 0) {
            let sub_end = sub_[1].unwrap();
            let end = close(clean, to + sub_end - 1, '[', ']')?;
            let inner = strip(&clean[to + sub_end..end - 1]);
            edits.push((at, end, t_of(&format!("{}[{counter} + {}]", st(&base), st(inner)))));
            claimed.push((at, end));
        } else if ends("*") && unary(&before[..before.len() - 1]) {
            edits.push((before.len() - 1, to, t_of(&format!("{}[{counter}]", st(&base)))));
        } else {
            edits.push((at, to, t_of(&format!("({} + {counter})", st(&base)))));
        }
    }
    for (ms, _) in uses(slice(clean, part.opening, part.end), pointer) {
        let p = part.opening + ms;
        if !claimed.iter().any(|&(a, b)| a <= p && p < b) && !edits.iter().any(|e| e.0 <= p && p < e.1) {
            return None;
        }
    }
    edits.push((dl.0, dl.1, t_of(&format!("{}u32 {counter};\n", st(&dl.2)))));
    Some(edit(source, &edits))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    if re_m(r"\b(?:asm|__asm__|goto|volatile)\b|^\s*#").search(region, 0).is_some() {
        return vec![];
    }
    let counter = NAMES.iter().find(|n| uses(region, &t_of(n)).is_empty());
    let mut out: Vec<(String, Text)> = vec![];
    for lp in loops(clean, part.opening, part.end) {
        let test = slice(clean, lp.test.0, lp.test.1);
        let head = re(&format!(r"\s*\(*\s*({IDENT})\s*\)*\s*<")).match_at(test, 0);
        let pointer = head.map(|h| group(test, &h, 1).to_vec());
        let dl = pointer.as_ref().and_then(|p| decl(clean, part.opening, part.end, p));
        if let (Some(counter), Some(dl), Some(pointer)) = (counter, dl, pointer) {
            if let Some(text) = rewrite(source, &part, &lp, &pointer, counter, &dl) {
                if text != source {
                    let item = (FAMILY.to_string(), text);
                    if !out.contains(&item) {
                        out.push(item);
                    }
                }
            }
        }
    }
    out.truncate(3);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "string_walk_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
