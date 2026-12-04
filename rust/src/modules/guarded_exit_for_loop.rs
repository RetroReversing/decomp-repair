//! guarded_exit_for_loop.py: a guarded loop m2c left by a `goto` or a `do { } while`, written as the `for` loop that
//! walks it. Complete; `variants` answers `ni` where Python's `int(text, 0)` raises on a leading-zero decimal.
use super::cs;
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::line_scan::{apply, block_end, lines, mentions, Line};
use super::pattern_repairs::{group, re};
use super::wave3_m_util::int0;
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guarded_exit_for_loop";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

type Caps = Vec<Option<usize>>;

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn mt(p: &str, t: &[char]) -> Option<Caps> {
    re(p).match_at(t, 0)
}

fn text_of(t: &[char], m: &Caps, k: usize) -> Text {
    group(t, m, k).to_vec()
}

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn is(t: &[char], s: &str) -> bool {
    t == &cs(s)[..]
}

fn ends_with(t: &[char], c: char) -> bool {
    t.last() == Some(&c)
}

/// `_number(text)`; `Err`: Python's `int` raises or the value is beyond 128 bits.
fn number(t: &[char]) -> Result<Option<u128>, ()> {
    if fm(NUMBER, t).is_none() {
        return Ok(None);
    }
    let mut n = t.len();
    while n > 0 && matches!(t[n - 1], 'u' | 'U' | 'l' | 'L') {
        n -= 1;
    }
    match int0(&t[..n]) {
        Ok(Some(v)) => Ok(Some(v)),
        _ => Err(()),
    }
}

const OP: &str = r"(?:[-+*/%&|^]|<<|>>)?=(?!=)";

fn set_to(body: &[Line], name: &[char], before: usize) -> Result<Option<(usize, u128)>, ()> {
    for at in (0..before).rev() {
        let s = body[at].stripped();
        if let Some(h) = fm(&format!(r"{}\s*=\s*({NUMBER})\s*;", esc(name)), s) {
            return Ok(number(group(s, &h, 1))?.map(|v| (at, v)));
        }
        if mt(&format!(r"{}\s*{OP}", esc(name)), s).is_some() {
            return Ok(None);
        }
    }
    Ok(None)
}

fn initialiser(body: &[Line], name: &[char], before: usize) -> Option<(usize, Text)> {
    for at in (0..before).rev() {
        let s = body[at].stripped();
        if let Some(h) = fm(&format!(r"({}\s*=\s*(&?{IDENT}))\s*;", esc(name)), s) {
            let value = group(s, &h, 2);
            let read: Text = value.iter().skip_while(|&&c| c == '&').copied().collect();
            for between in &body[(at + 1).min(before)..before] {
                let b = between.stripped();
                if mentions(b, name) || mt(&format!(r"{}\s*{OP}", esc(&read)), b).is_some() {
                    return None;
                }
                if b.contains(&'(') {
                    return None;
                }
            }
            return Some((at, text_of(s, &h, 1)));
        }
        if mentions(s, name) || is(s, "{") || is(s, "}") {
            return None;
        }
    }
    None
}

fn close(body: &[Line], at: usize) -> Option<(usize, usize)> {
    let opening = if ends_with(body[at].stripped(), '{') {
        at
    } else if at + 1 < body.len() && is(body[at + 1].stripped(), "{") {
        at + 1
    } else {
        return None;
    };
    block_end(body, opening).map(|c| (opening, c))
}

fn nonblank(body: &[Line], lo: usize, hi: usize) -> Vec<usize> {
    (lo..hi).filter(|&i| !body[i].stripped().is_empty()).collect()
}

fn joined(body: &[Line], idx: &[usize]) -> Text {
    let mut out = vec![];
    for (k, &i) in idx.iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        out.extend_from_slice(body[i].stripped());
    }
    out
}

/// `_loop(body, first, last, bound)`: (the loop body's line indexes, the counter, the exit label).
fn loop_of(body: &[Line], first: usize, last: usize, bound: &[char]) -> Option<(Vec<usize>, Text, Option<Text>)> {
    let head = body[first].stripped();
    if fm(r"for\s*\(\s*;\s*;\s*\)\s*\{?", head).is_some() {
        let block = close(body, first)?;
        if block.1 != last {
            return None;
        }
        let mut inner = nonblank(body, block.0 + 1, block.1);
        if inner.last().is_some_and(|&i| is(body[i].stripped(), "break;")) {
            inner.pop();
        }
        if inner.last().is_some_and(|&i| is(body[i].stripped(), "continue;")) {
            inner.pop();
        } else {
            return None;
        }
        let text = joined(body, &inner);
        let e = re(&format!(r"if \(({IDENT}) >= ({IDENT})\) \{{ ?goto ({IDENT}); ?\}}$")).search(&text, 0)?;
        if group(&text, &e, 2) != bound {
            return None;
        }
        let count = if is(body[*inner.last()?].stripped(), "}") { 3 } else { 1 };
        let keep = inner.len().saturating_sub(count);
        return Some((inner[..keep].to_vec(), text_of(&text, &e, 1), Some(text_of(&text, &e, 3))));
    }
    if fm(r"do\s*\{?", head).is_some() {
        let block = close(body, first)?;
        let idx: Vec<usize> = (block.1..=last).collect();
        let joined_text = joined(body, &idx);
        let n = joined_text.iter().take_while(|&&c| c == '}' || c == ' ').count();
        let tail = &joined_text[n..];
        let test = fm(&format!(r"while \(\s*({IDENT})\s*<\s*({IDENT})\s*\);"), tail)?;
        if group(tail, &test, 2) != bound {
            return None;
        }
        return Some((nonblank(body, block.0 + 1, block.1), text_of(tail, &test, 1), None));
    }
    None
}

fn indent_len(l: &Line) -> usize {
    l.indent().len()
}

fn rewrite(source: &[char], body: &[Line], at: usize) -> Result<Option<Text>, ()> {
    let s = body[at].stripped();
    let Some(g) = fm(&format!(r"if\s*\(\s*(?:({IDENT})\s*>\s*({IDENT}|{NUMBER})|({IDENT}|{NUMBER})\s*<\s*({IDENT}))\s*\)\s*\{{?"), s) else { return Ok(None) };
    let pick = |a: usize, b: usize| if g[2 * a].is_some() { text_of(s, &g, a) } else { text_of(s, &g, b) };
    let (bound, floor) = (pick(1, 4), pick(2, 3));
    let Some((opening, closing)) = close(body, at) else { return Ok(None) };
    let mut inside = nonblank(body, opening + 1, closing);
    let mut copies: Vec<(Text, Text)> = vec![];
    while let Some(&f) = inside.first() {
        let t = body[f].stripped();
        let Some(m) = fm(&format!(r"({IDENT})\s*=\s*({IDENT})\s*;"), t) else { break };
        copies.push((text_of(t, &m, 1), text_of(t, &m, 2)));
        inside.remove(0);
    }
    if inside.is_empty() {
        return Ok(None);
    }
    let Some((statements, counter, label)) = loop_of(body, inside[0], *inside.last().unwrap(), &bound) else { return Ok(None) };
    let start = set_to(body, &counter, at)?;
    let mut low = number(&floor)?;
    if low.is_none() {
        low = set_to(body, &floor, at)?.map(|h| h.1);
    }
    let Some(start) = start else { return Ok(None) };
    if low != Some(start.1) {
        return Ok(None);
    }
    for i in start.0 + 1..at {
        let t = body[i].stripped();
        if mentions(t, &counter) || copies.iter().any(|c| mentions(t, &c.0)) {
            return Ok(None);
        }
    }
    let mut drop: Vec<usize> = vec![];
    if let Some(label) = &label {
        let Some(after) = (closing + 1..body.len()).find(|&i| !body[i].stripped().is_empty()) else { return Ok(None) };
        let mut lab = label.clone();
        lab.push(':');
        if !body[after].stripped().starts_with(&lab[..]) {
            return Ok(None);
        }
        let go = re(&format!(r"\bgoto\s+{}\b", esc(label)));
        let total: usize = body.iter().map(|l| go.find_all(l.stripped()).len()).sum();
        if total != 1 {
            return Ok(None);
        }
        if body[after].stripped() == &lab[..] {
            drop.push(after);
        }
    }
    let outside: Vec<usize> = (0..body.len()).filter(|&i| i < at || i > closing).collect();
    for c in &copies {
        let declared = format!(r"(?:[A-Za-z_]\w*[\s*]+)+\*?{}\s*;", esc(&c.0));
        if outside.iter().any(|&i| {
            let t = body[i].stripped();
            mentions(t, &c.0) && fm(&declared, t).is_none()
        }) {
            return Ok(None);
        }
    }
    let jumps = re(r"(?<![\w.>])(?:break|continue|goto)\b");
    if statements.iter().any(|&i| jumps.search(body[i].stripped(), 0).is_some()) {
        return Ok(None);
    }
    let cv = esc(&counter);
    let step = format!(r"{cv}\s*(?:\+=\s*1|\+\+)\s*;|{cv}\s*=\s*{cv}\s*\+\s*1\s*;");
    let assign = format!(r"{cv}\s*{OP}");
    let (mut depth, mut steps): (i64, Vec<usize>) = (0, vec![]);
    for &i in &statements {
        let t = body[i].stripped();
        if fm(&step, t).is_some() && depth == 0 {
            steps.push(i);
        } else if !steps.is_empty() && mentions(t, &counter) {
            return Ok(None);
        } else if mt(&assign, t).is_some() {
            return Ok(None);
        }
        let count = |c: char| body[i].text.iter().filter(|&&x| x == c).count() as i64;
        depth += count('{') - count('}');
    }
    if steps.len() != 1 {
        return Ok(None);
    }
    let mut kept: Vec<usize> = statements.iter().copied().filter(|&i| i != steps[0]).collect();
    let mut cursors: Vec<(Text, Text)> = vec![];
    let stepper = format!(r"({IDENT})\s*\+=\s*({NUMBER})\s*;");
    while let Some(&k) = kept.last() {
        let t = body[k].stripped();
        let Some(m) = fm(&stepper, t) else { break };
        let var = text_of(t, &m, 1);
        if var == counter || var == bound {
            break;
        }
        cursors.insert(0, (var, text_of(t, &m, 2)));
        kept.pop();
    }
    if kept.is_empty() {
        return Ok(None);
    }
    let mut names: Vec<Text> = copies.iter().map(|c| c.1.clone()).collect();
    names.extend(cursors.iter().map(|c| c.0.clone()));
    let mut uniq: Vec<Text> = vec![];
    for n in names {
        if !uniq.contains(&n) {
            uniq.push(n);
        }
    }
    let mut starts: Vec<(usize, Text)> = vec![];
    for n in &uniq {
        if let Some(h) = initialiser(body, n, at) {
            if h.0 != start.0 {
                starts.push(h);
            }
        }
    }
    starts.sort();
    let mut first: Vec<Text> = vec![];
    let mut head = counter.clone();
    head.extend(cs(&format!(" = {}", start.1)));
    first.push(head);
    first.extend(starts.iter().map(|s| s.1.clone()));
    for c in &copies {
        let mut t = c.0.clone();
        t.extend(cs(" = "));
        t.extend_from_slice(&c.1);
        first.push(t);
    }
    let join = |parts: &[Text]| -> Text {
        let mut out = vec![];
        for (k, p) in parts.iter().enumerate() {
            if k > 0 {
                out.extend(cs(", "));
            }
            out.extend_from_slice(p);
        }
        out
    };
    let indent = body[at].indent().to_vec();
    let cut = kept.iter().map(|&i| indent_len(&body[i])).min().unwrap() as isize - indent.len() as isize - 4;
    let mut steps_text: Vec<Text> = vec![{
        let mut t = counter.clone();
        t.extend(cs(" += 1"));
        t
    }];
    for c in &cursors {
        let mut t = c.0.clone();
        t.extend(cs(" += "));
        t.extend_from_slice(&c.1);
        steps_text.push(t);
    }
    let mut lines_out: Vec<Text> = vec![];
    let mut l0 = indent.clone();
    l0.extend(cs("for ("));
    l0.extend(join(&first));
    l0.extend(cs("; "));
    l0.extend_from_slice(&counter);
    l0.extend(cs(" < "));
    l0.extend_from_slice(&bound);
    l0.extend(cs("; "));
    l0.extend(join(&steps_text));
    l0.extend(cs(") {"));
    lines_out.push(l0);
    for &i in &kept {
        let line = &body[i].source;
        if cut > 0 {
            let c = (cut as usize).min(line.len());
            if strip(&line[..c]).is_empty() {
                lines_out.push(line[c..].to_vec());
                continue;
            }
        }
        lines_out.push(line.clone());
    }
    let mut last = indent.clone();
    last.push('}');
    lines_out.push(last);
    let mut replacement = join_nl(&lines_out);
    replacement.push('\n');
    let mut edits = vec![(body[at].start, body[closing].end, replacement)];
    let mut gone = vec![start.0];
    gone.extend(&drop);
    gone.extend(starts.iter().map(|s| s.0));
    for i in gone {
        edits.push((body[i].start, body[i].end, vec![]));
    }
    Ok(Some(apply(source, &edits)))
}

fn join_nl(parts: &[Text]) -> Text {
    let mut out = vec![];
    for (k, p) in parts.iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        out.extend_from_slice(p);
    }
    out
}

/// `variants(source, name)`; `None`: a numeric literal Python's `int` rejects (`ni`).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let body = lines(&part, source);
    let mut out = vec![];
    for at in 0..body.len() {
        if let Some(text) = rewrite(source, &body, at).ok()? {
            if text != source {
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_exit_for_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
