//! switch_shared_tail_chain.py: a switch whose arms share a tail kept inside one of them, written as the `else if` chain it came
//! from. `variants(source, name)` is complete; `None` (ni) where Python raises (a number text outside ASCII or beyond 127 bits
//! for `int(text, 0)`, or a statement text holding a line boundary other than `\n` that `textwrap.indent` would split at).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;

type Text = Vec<char>;
const FAMILY: &str = "switch_shared_tail_chain";
const LIMIT: usize = 4;

struct Ni;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_number(text)`: `Ok(None)` is Python's `None`.
fn number(text: &[char]) -> Result<Option<i128>, Ni> {
    let t = strip(text);
    if fullmatch(&[&cs(r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*")], 0, t).is_none() {
        return Ok(None);
    }
    if re(r"-?0\d").match_at(t, 0).is_some() {
        return Ok(None);
    }
    if !t.iter().all(|c| c.is_ascii()) {
        return Err(Ni);
    }
    let mut body = t;
    while let Some(&c) = body.last() {
        if "uUlL".contains(c) {
            body = &body[..body.len() - 1];
        } else {
            break;
        }
    }
    let s = st(body);
    let (neg, digits) = match s.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, s),
    };
    let v = if let Some(h) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).map_err(|_| Ni)?
    } else {
        digits.parse::<i128>().map_err(|_| Ni)?
    };
    Ok(Some(if neg { -v } else { v }))
}

fn squeeze(text: &[char]) -> Text {
    let mut t: Text = text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = t[1..t.len() - 1].to_vec();
    }
    t
}

fn pure(expression: &[char]) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|\bvolatile\b").search(expression, 0).is_some() {
        return false;
    }
    re(r"\b([A-Za-z_]\w*)\s*\(").find_all(expression).iter().all(|m| {
        let n = st(group(expression, m, 1));
        n == "M2C_FIELD" || n == "sizeof"
    })
}

fn simple(clean: &[char]) -> bool {
    if re(r"[{}]|\b(?:break|continue|return|goto|case|default|if|else|for|while|do|switch)\b").search(clean, 0).is_some() {
        return false;
    }
    let head: &[char] = clean.split(|&c| c == '?').next().unwrap();
    if re(r"(?<![\w?])[A-Za-z_]\w*\s*:(?!:)").search(head, 0).is_some() {
        return false;
    }
    strip(clean).is_empty() || rstrip(clean).last() == Some(&';')
}

type Arm = (usize, Option<Text>, usize, usize);

fn case_re() -> crate::pyre::Regex {
    re(r"(?<![\w])(?:case\s+([^:;{}?]+?)|(default))\s*:(?!:)")
}

fn count(t: &[char], c: char, a: usize, b: usize) -> usize {
    slice(t, a, b).iter().filter(|&&x| x == c).count()
}

fn arms_of(clean: &[char], start: usize, end: usize) -> Option<Vec<Arm>> {
    let marks: Vec<Vec<Option<usize>>> = finditer(&case_re(), clean, start, end)
        .into_iter()
        .filter(|m| count(clean, '{', start, m[0].unwrap()) == count(clean, '}', start, m[0].unwrap()))
        .collect();
    if marks.is_empty() || !strip(slice(clean, start, marks[0][0].unwrap())).is_empty() {
        return None;
    }
    let mut out = vec![];
    for (k, m) in marks.iter().enumerate() {
        let stop = if k + 1 < marks.len() { marks[k + 1][0].unwrap() } else { end };
        let value = if m[2].is_some() { Some(group(clean, m, 1).to_vec()) } else { None };
        out.push((m[0].unwrap(), value, m[1].unwrap(), stop));
    }
    Some(out)
}

/// `re.search(pattern, clean, pos, endpos)`.
fn search_in(r: &crate::pyre::Regex, clean: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    r.search(&clean[..endpos.min(clean.len())], pos)
}

struct Host {
    first: Text,
    shared: Text,
    label: Text,
    condition: Text,
    tail: Text,
    extra: Vec<Text>,
}

fn host(body: &[char], clean: &[char], start: usize, end: usize) -> Option<Host> {
    let label = search_in(&re(r"(?<![\w?])([A-Za-z_]\w*)\s*:(?!:)"), clean, start, end)?;
    let lname = group(clean, &label, 1);
    if lname == cs("case").as_slice() || lname == cs("default").as_slice() || !simple(slice(clean, start, label[0].unwrap())) {
        return None;
    }
    let test = search_in(&re(r"(?<![\w])if\s*\("), clean, label[1].unwrap(), end)?;
    if !simple(slice(clean, label[1].unwrap(), test[0].unwrap())) {
        return None;
    }
    let condition_end = close(clean, test[1].unwrap() - 1, '(', ')')?;
    let rest = slice(clean, condition_end, end);
    let brace = condition_end + rest.len() - super::pattern_repairs::lstrip(rest).len();
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let stop = close(clean, brace, '{', '}')?;
    fullmatch(&[&cs(r"\s*(?:break\s*;)?\s*")], 0, slice(clean, stop, end))?;
    let mut inner = brace + 1;
    let mut labels: Vec<Option<Text>> = vec![];
    let cr = case_re();
    loop {
        let region = slice(clean, inner, stop.wrapping_sub(1));
        let at = inner + region.len() - super::pattern_repairs::lstrip(region).len();
        let Some(found) = cr.match_at(clean, at) else { break };
        labels.push(if found[2].is_some() { Some(group(clean, &found, 1).to_vec()) } else { None });
        inner = found[1].unwrap();
    }
    if labels.iter().filter(|l| l.is_none()).count() != 1 {
        return None;
    }
    if re(r"\b(?:break|case|default)\b").search(slice(clean, inner, stop.wrapping_sub(1)), 0).is_some() {
        return None;
    }
    Some(Host {
        first: slice(body, start, label[0].unwrap()).to_vec(),
        shared: slice(body, label[1].unwrap(), test[0].unwrap()).to_vec(),
        label: lname.to_vec(),
        condition: slice(body, test[1].unwrap(), condition_end - 1).to_vec(),
        tail: slice(body, inner, stop.wrapping_sub(1)).to_vec(),
        extra: labels.into_iter().flatten().collect(),
    })
}

/// `_lines(text, indent)`.
fn lines(text: &[char], indent: &[char]) -> Result<Text, Ni> {
    let kept: Vec<Text> = text.split(|&c| c == '\n').filter(|l| !strip(l).is_empty()).map(|l| super::pattern_repairs::rstrip(l).to_vec()).collect();
    if kept.is_empty() {
        return Ok(vec![]);
    }
    if kept.iter().any(|l| l.iter().any(|c| "\x0b\x0c\x1c\x1d\x1e\u{85}\u{2028}\u{2029}\r".contains(*c))) {
        return Err(Ni);
    }
    let leads: Vec<Text> = kept.iter().map(|l| l.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()).collect();
    let mut margin = leads[0].clone();
    for l in &leads[1..] {
        let n = margin.iter().zip(l.iter()).take_while(|(a, b)| a == b).count();
        margin.truncate(n);
    }
    let mut out: Text = vec![];
    for (i, l) in kept.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(indent);
        out.extend_from_slice(&l[margin.len()..]);
    }
    out.push('\n');
    Ok(out)
}

fn rewrite(body: &[char], clean: &[char], sw: &[Option<usize>]) -> Result<Option<Text>, Ni> {
    let Some(value_end) = close(clean, sw[1].unwrap() - 1, '(', ')') else { return Ok(None) };
    let Some(opening) = clean.iter().enumerate().skip(value_end).find(|(_, &c)| c == '{').map(|(i, _)| i) else { return Ok(None) };
    if !strip(slice(clean, value_end, opening)).is_empty() {
        return Ok(None);
    }
    let Some(block_end) = close(clean, opening, '{', '}') else { return Ok(None) };
    let mut value: Text = strip(slice(body, sw[1].unwrap(), value_end - 1)).to_vec();
    while value.first() == Some(&'(') && close(&value, 0, '(', ')') == Some(value.len()) {
        value = strip(&value[1..value.len() - 1]).to_vec();
    }
    if !pure(&value) && re(r"[A-Za-z_]\w*\s*=(?!=)").match_at(&value, 0).is_none() {
        return Ok(None);
    }
    let Some(arms) = arms_of(clean, opening + 1, block_end - 1) else { return Ok(None) };
    if arms.len() < 2 || arms.iter().any(|a| a.1.is_none()) {
        return Ok(None);
    }
    let mut numbers: Vec<Option<i128>> = vec![];
    for a in &arms {
        numbers.push(number(a.1.as_ref().unwrap())?);
    }
    if numbers.iter().any(|n| n.is_none()) {
        return Ok(None);
    }
    let values: Vec<i128> = numbers.into_iter().flatten().collect();
    let mut seen = values.clone();
    seen.sort();
    seen.dedup();
    if seen.len() != values.len() {
        return Ok(None);
    }
    let hosts: Vec<(usize, Host)> = arms.iter().enumerate().filter_map(|(i, a)| host(body, clean, a.2, a.3).map(|h| (i, h))).collect();
    if hosts.len() != 1 {
        return Ok(None);
    }
    let (host_index, h) = hosts.into_iter().next().unwrap();
    let label = st(&h.label);
    if re(&format!(r"\bgoto\s+{label}\b")).find_all(clean).len() != arms.len() - 1 {
        return Ok(None);
    }
    let mut statements: Vec<Text> = vec![];
    for (index, arm) in arms.iter().enumerate() {
        if index == host_index {
            statements.push(h.first.clone());
            continue;
        }
        let (start, end) = (arm.2, arm.3);
        let region = slice(clean, start, end);
        let Some(jump) = re(&format!(r"\bgoto\s+{label}\s*;\s*(?:break\s*;\s*)?$")).search(region, 0) else { return Ok(None) };
        if !simple(slice(clean, start, start + jump[0].unwrap())) {
            return Ok(None);
        }
        statements.push(slice(body, start, start + jump[0].unwrap()).to_vec());
    }
    let sq = squeeze(&h.condition);
    let Some(compare) = fullmatch(&[&cs(r"(.+?)!=([^=&|?]+)")], DOTALL, &sq) else { return Ok(None) };
    let right = group(&sq, &compare, 2);
    match number(right)? {
        Some(v) if values.contains(&v) => {}
        _ => return Ok(None),
    }
    for item in &h.extra {
        if let Some(v) = number(item)? {
            if values.contains(&v) {
                return Ok(None);
            }
        }
    }
    let start = sw[0].unwrap();
    let assigned = fullmatch(&[&cs(r"([A-Za-z_]\w*)\s*=(?!=)(.+)")], DOTALL, &value);
    let (named, mut source): (Text, Option<Text>) = match &assigned {
        Some(a) => (group(&value, a, 1).to_vec(), Some(group(&value, a, 2).to_vec())),
        None => (value.clone(), None),
    };
    if source.is_none() {
        let before = rstrip(slice(clean, 0, start));
        if before.last() == Some(&';') && fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, &named).is_some() {
            let head = &before[..before.len() - 1];
            let from = [';', '{', '}'].iter().map(|&m| head.iter().rposition(|&c| c == m).map_or(-1, |p| p as isize)).max().unwrap() + 1;
            let pat = cs(&format!(r"\s*{}\s*=(?!=)(.+);", st(&super::escape(&named))));
            let seg = slice(body, from as usize, before.len());
            if let Some(l) = fullmatch(&[&pat], DOTALL, seg) {
                source = Some(group(seg, &l, 1).to_vec());
            }
        }
    }
    let left = squeeze(group(&sq, &compare, 1));
    let mut read_again: Vec<Text> = vec![squeeze(&named)];
    if let Some(s) = &source {
        read_again.push(squeeze(s));
    }
    if !read_again.contains(&left) || !pure(&left) {
        return Ok(None);
    }
    let line = body[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut indent: Text = body[line..start].to_vec();
    if !strip(&indent).is_empty() {
        indent = vec![];
    }
    let mut inside = indent.clone();
    inside.extend_from_slice(&cs("    "));
    let mut chain: Vec<Text> = vec![];
    for (index, arm) in arms.iter().enumerate() {
        let test: Text = if assigned.is_some() && index == 0 {
            let mut t = cs("(");
            t.extend_from_slice(&value);
            t.push(')');
            t
        } else {
            named.clone()
        };
        let mut s = cs("if (");
        s.extend_from_slice(&test);
        s.extend_from_slice(&cs(" == "));
        s.extend_from_slice(strip(arm.1.as_ref().unwrap()));
        s.extend_from_slice(&cs(") {\n"));
        s.extend_from_slice(&lines(&statements[index], &inside)?);
        s.extend_from_slice(&lines(&h.shared, &inside)?);
        s.extend_from_slice(&indent);
        s.push('}');
        chain.push(s);
    }
    let mut out: Text = body[..start].to_vec();
    for (i, c) in chain.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(&cs(" else "));
        }
        out.extend_from_slice(c);
    }
    out.push('\n');
    out.extend_from_slice(&indent);
    out.extend_from_slice(&cs("if ("));
    out.extend_from_slice(strip(&h.condition));
    out.extend_from_slice(&cs(") {\n"));
    out.extend_from_slice(&lines(&h.tail, &inside)?);
    out.extend_from_slice(&indent);
    out.push('}');
    out.extend_from_slice(slice_from(body, block_end));
    Ok(Some(out))
}

/// `variants(source, name)`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let body = slice(source, span.0, span.1).to_vec();
    let clean = blank(&body);
    let mut found = vec![];
    for sw in re(r"(?<![\w])switch\s*\(").find_all(&clean) {
        let Ok(r) = rewrite(&body, &clean, &sw) else { return None };
        if let Some(text) = r {
            let mut t = slice(source, 0, span.0).to_vec();
            t.extend_from_slice(&text);
            t.extend_from_slice(slice_from(source, span.1));
            found.push((FAMILY.to_string(), t));
        }
    }
    found.truncate(LIMIT);
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_shared_tail_chain.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".to_string()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
