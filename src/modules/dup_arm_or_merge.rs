//! dup_arm_or_merge.py: an `||` the decompiler split into nested `if`s that write one arm twice, written back as one.
//! Functions that can hand over (c_scan's walkers refusing an index, or no `{` after the function's start) return an
//! outer `None`: `dispatch` answers `ni` and the Python stays in charge.
use super::c_scan::{close as c_close, enclosing_block as c_enclosing, header_before as c_header, normal};
use super::csource::{blank, find, grp, sl, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "dup_arm_or_merge";
const AND_FAMILY: &str = "dup_arm_and_merge";
const LIMIT: usize = 10;
type S = Vec<char>;
type R<T> = Option<T>; // outer None: keep the Python

fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn re_m(p: &str) -> Regex { rx(&[&cs(p)], MULTILINE) }
fn cat(parts: &[&[char]]) -> S { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn t(s: &str) -> S { cs(s) }

fn finditer(re: &Regex, t: &[char], start: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], start, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

fn close_pair(clean: &[char], at: isize, l: char, r: char) -> isize { c_close(clean, at, &[l], &[r]).unwrap_or(-1) }
fn close_br(clean: &[char], at: isize) -> isize { close_pair(clean, at, '{', '}') }
fn starts(clean: &[char], at: isize, p: &str) -> bool {
    at >= 0 && { let p = cs(p); let a = at as usize; clean.len() >= a + p.len() && clean[a..a + p.len()] == p[..] }
}

fn skip(clean: &[char], mut at: usize) -> usize {
    while at < clean.len() && py_isspace(clean[at]) { at += 1; }
    at
}

fn simple(p: &[char]) -> bool { re(r"!?\s*(?:[A-Za-z_]\w*|\d\w*)\Z").match_at(p, 0).is_some() }

struct Parsed { first: usize, last: usize, opening: usize, closing: usize, other: isize, tail: isize }

fn parse(clean: &[char], at: usize) -> Option<Parsed> {
    let m = re(r"\bif\s*\(").match_at(clean, at)?;
    let mend = m[1].unwrap();
    let end = close_pair(clean, mend as isize - 1, '(', ')');
    if end < 0 { return None; }
    let opening = skip(clean, end as usize + 1);
    if !starts(clean, opening as isize, "{") { return None; }
    let closing = close_br(clean, opening as isize);
    if closing < 0 { return None; }
    let Some(other) = re(r"\s*else\b\s*").match_at(clean, closing as usize + 1) else {
        return Some(Parsed { first: mend, last: end as usize, opening, closing: closing as usize, other: -1, tail: -1 });
    };
    let oe = other[1].unwrap();
    if !starts(clean, oe as isize, "{") { return None; }
    let tail = close_br(clean, oe as isize);
    if tail < 0 { return None; }
    Some(Parsed { first: mend, last: end as usize, opening, closing: closing as usize, other: oe as isize, tail })
}

fn parenthesised(text: &[char]) -> bool {
    text.first() == Some(&'(') && close_pair(text, 0, '(', ')') == text.len() as isize - 1
}

fn top(condition: &[char]) -> S {
    let (mut out, mut depth) = (vec![], 0i64);
    for &c in condition {
        if c == ')' || c == ']' { depth -= 1; }
        out.push(if depth == 0 { c } else { ' ' });
        if c == '(' || c == '[' { depth += 1; }
    }
    out
}

fn opposite(op: &str) -> &'static str {
    match op { "==" => "!=", "!=" => "==", "<" => ">=", ">=" => "<", ">" => "<=", _ => ">" }
}

fn has(t: &[char], p: &str) -> bool { let p = cs(p); t.windows(p.len()).any(|w| w == &p[..]) }

fn negate(condition: &[char]) -> S {
    let mut text = strip(condition).to_vec();
    while parenthesised(&text) { text = strip(&text[1..text.len() - 1]).to_vec(); }
    if text.first() == Some(&'!') && !starts(&text, 0, "!=") {
        let rest = strip(&text[1..]).to_vec();
        if parenthesised(&rest) { return strip(&rest[1..rest.len() - 1]).to_vec(); }
        if simple(&rest) { return rest; }
    }
    let tp = top(&text);
    let found = re(r"(?<![<>\-=!])(==|!=|<=|>=|<|>)(?![<>=])").find_all(&tp);
    if found.len() == 1 && !["&&", "||", "?", ","].iter().any(|m| has(&tp, m)) {
        let m = &found[0];
        if re(r"(?<!&)&(?!&)|(?<!\|)\|(?!\|)|\^").search(&tp, 0).is_none() {
            let op: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            return cat(&[&text[..m[0].unwrap()], &t(opposite(&op)), &text[m[1].unwrap()..]]);
        }
    }
    if simple(&text) && text.first() != Some(&'!') { cat(&[&t("!"), &text]) } else { cat(&[&t("!("), &text, &t(")")]) }
}

fn join(first: &[char], second: &[char], operator: &str) -> S {
    let parts: Vec<S> = [strip(first), strip(second)].iter().map(|p| {
        let ok = simple(p) || parenthesised(p) || (p.first() == Some(&'!') && parenthesised(strip(&p[1..])));
        if ok { p.to_vec() } else { cat(&[&t("("), p, &t(")")]) }
    }).collect();
    let mut out = parts[0].clone();
    out.extend(t(&format!(" {operator} ")));
    out.extend_from_slice(&parts[1]);
    out
}

fn in_removed(removed: &[(usize, usize)], at: usize) -> bool { removed.iter().any(|&(a, b)| a <= at && at < b) }

fn rstrip_len(t: &[char]) -> usize { t.iter().rposition(|c| !py_isspace(*c)).map_or(0, |i| i + 1) }

fn assigned_before(clean: &[char], lo: usize, at: usize, variable: &[char], removed: &[(usize, usize)]) -> R<bool> {
    let r = rx(&[&cs(r"(?<=[;{}])\s*"), variable, &cs(r"\s*=(?!=)")], 0);
    let seg = &clean[lo..at];
    let label = re_m(r"^\s*(?!default\b|case\b)[A-Za-z_]\w*\s*:(?!:)");
    for m in r.find_all(seg).iter().rev() {
        let (start, end) = (lo + m[0].unwrap(), lo + m[1].unwrap());
        if in_removed(removed, end - 1) { continue; }
        let block = c_enclosing(clean, start as isize, lo as isize)?;
        if block >= 0 && close_br(clean, block) < at as isize { continue; }
        if !clean[end..at].contains(&';') || !finditer(&label, clean, start, at).is_empty() { return Some(false); }
        return Some(true);
    }
    Some(false)
}

fn read_elsewhere(clean: &[char], lo: usize, hi: usize, variable: &[char], removed: &[(usize, usize)]) -> R<bool> {
    let seg = &clean[lo..hi.min(clean.len()).max(lo)];
    let r = rx(&[&cs(r"(?<![\w.])(?<!->)"), variable, &cs(r"\b")], 0);
    let eq = re(r"\s*=(?!=)");
    let tailw = re(r"[\w*]\s*$");
    let semi = re(r"\s*;");
    let ret = re(r"\breturn\s*$");
    let decl = re(r"\s*(?:(?:unsigned|signed|register|struct)\s+)*\w+[\s*]*\Z");
    for m in r.find_all(seg) {
        let at = lo + m[0].unwrap();
        if in_removed(removed, at) { continue; }
        let before = &clean[lo..at][..rstrip_len(&clean[lo..at])];
        if before.last() == Some(&'&') && !(before.len() >= 2 && before[before.len() - 2] == '&') { return Some(true); }
        let after = &clean[lo + m[1].unwrap()..hi.min(clean.len()).max(lo + m[1].unwrap())];
        if eq.match_at(after, 0).is_some() { continue; }
        if tailw.search(before, 0).is_some() && semi.match_at(after, 0).is_some() && ret.search(before, 0).is_none() {
            let cut = before.iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(0, |i| i + 1);
            if decl.match_at(&before[cut..], 0).is_some() { continue; }
        }
        if !assigned_before(clean, lo, at, variable, removed)? { return Some(true); }
    }
    Some(false)
}

fn local(clean: &[char], lo: usize, hi: usize, variable: &[char]) -> bool {
    let r = rx(&[&cs(r"^[ \t]*(?:(?:unsigned|signed|register|struct)[ \t]+)*(?!return\b|goto\b)[A-Za-z_]\w*[ \t*]+"), variable, &cs(r"[ \t]*;")], MULTILINE);
    r.search(&clean[lo..hi.min(clean.len()).max(lo)], 0).is_some()
}

struct Staged { condition: S, parsed: Parsed }

fn staged(source: &[char], clean: &[char], lo: usize, hi: usize, block: (usize, usize)) -> R<Option<Staged>> {
    let (opening, closing) = block;
    let mut at = opening + 1;
    let mut st: Vec<(S, S, usize, usize)> = vec![];
    let assign = re(r"\s*([A-Za-z_]\w*)\s*=(?!=)\s*([^;{}=]*?)\s*;");
    let lim = &clean[..closing.min(clean.len())];
    while let Some(m) = assign.match_at(lim, at) {
        st.push((grp(lim, &m, 1).unwrap().to_vec(), source[m[4].unwrap()..m[5].unwrap()].to_vec(), m[0].unwrap(), m[1].unwrap()));
        at = m[1].unwrap();
    }
    let at = skip(clean, at);
    let Some(parsed) = parse(clean, at) else { return Some(None) };
    let end = if parsed.other >= 0 { parsed.tail } else { parsed.closing as isize } as usize;
    if !strip(sl(clean, end + 1, closing)).is_empty() { return Some(None); }
    let mut condition = source[parsed.first..parsed.last].to_vec();
    let mut removed: Vec<(usize, usize)> = st.iter().map(|s| (s.2, s.3)).collect();
    removed.push((parsed.first, parsed.last));
    let call = re(r"[A-Za-z_]\w*\s*\(|\+\+|--");
    for (variable, value, _, _) in st.iter().rev() {
        let uses = finditer(&rx(&[&cs(r"(?<![\w.])(?<!->)"), variable, &cs(r"\b")], 0), &condition, 0, condition.len());
        if uses.len() != 1 || call.search(value, 0).is_some() || !local(clean, lo, hi, variable) { return Some(None); }
        if read_elsewhere(clean, lo, hi, variable, &removed)? { return Some(None); }
        let value = if simple(value) || parenthesised(value) { value.clone() } else { cat(&[&t("("), value, &t(")")]) };
        condition = cat(&[&condition[..uses[0][0].unwrap()], &value, &condition[uses[0][1].unwrap()..]]);
    }
    Some(Some(Staged { condition, parsed }))
}

fn plain_block(clean: &[char], opening: isize) -> R<bool> {
    let header = c_header(clean, opening)?;
    let header = match re(r"\Aelse\b\s*").search(&header, 0) {
        Some(m) if m[0] == Some(0) => header[m[1].unwrap()..].to_vec(),
        _ => header,
    };
    if header.is_empty() { return Some(true); }
    let Some(m) = re(r"\bif\s*\(").match_at(&header, 0) else { return Some(false) };
    Some(close_pair(&header, m[1].unwrap() as isize - 1, '(', ')') == header.len() as isize - 1)
}

fn falls_to(clean: &[char], closing: usize, label: &[char], lo: usize) -> R<bool> {
    let lab = rx(&[label, &cs(r"\s*:(?!:)")], 0);
    let else_re = re(r"\s*else\b\s*");
    let if_re = re(r"\bif\s*\(");
    let mut at = closing + 1;
    loop {
        at = skip(clean, at);
        if lab.match_at(clean, at).is_some() { return Some(true); }
        if let Some(o) = else_re.match_at(clean, at) {
            at = o[1].unwrap();
            if starts(clean, at as isize, "if") {
                let end = match if_re.match_at(clean, at) { Some(m) => close_pair(clean, m[1].unwrap() as isize - 1, '(', ')'), None => -1 };
                if end < 0 { return Some(false); }
                at = skip(clean, end as usize + 1);
            }
            if !starts(clean, at as isize, "{") { return Some(false); }
            let c = close_br(clean, at as isize) + 1;
            if c <= 0 { return Some(false); }
            at = c as usize;
            continue;
        }
        if !starts(clean, at as isize, "}") { return Some(false); }
        let opening = c_enclosing(clean, at as isize, lo as isize)?;
        if opening < 0 || !plain_block(clean, opening)? { return Some(false); }
        at += 1;
    }
}

fn same(l: &[char], r: &[char]) -> bool { normal(l) == normal(r) }

struct Site { start: usize, end: usize, first: S, second: S, shared: S, rest: S }

fn case_search(clean: &[char], a: usize, b: usize) -> bool {
    !finditer(&re(r"\b(?:case|default)\b"), clean, a, b).is_empty()
}
fn label_in(text: &[char]) -> bool {
    re_m(r"^\s*(?!default\b|case\b)[A-Za-z_]\w*\s*:(?!:)").search(&blank(text), 0).is_some()
}

fn site(source: &[char], clean: &[char], lo: usize, hi: usize, at: usize) -> R<Option<Site>> {
    let Some(outer) = parse(clean, at) else { return Some(None) };
    let Parsed { first, last, opening, closing, other, tail } = outer;
    let condition = source[first..last].to_vec();
    if other >= 0 {
        let (other, tail) = (other as usize, tail as usize);
        let neg = negate(&condition);
        let rounds = [((opening, closing), (other, tail), neg), ((other, tail), (opening, closing), condition.clone())];
        for (nested, plain, reach) in rounds {
            let Some(inner) = staged(source, clean, lo, hi, nested)? else { continue };
            let p = &inner.parsed;
            if p.other < 0 { continue; }
            let shared = sl(source, plain.0 + 1, plain.1).to_vec();
            let then = sl(source, p.opening + 1, p.closing).to_vec();
            let otherwise = sl(source, p.other as usize + 1, p.tail as usize).to_vec();
            if strip(&shared).is_empty() || case_search(clean, opening, tail) { continue; }
            let (test_for, rest) = if same(&then, &shared) { (inner.condition.clone(), otherwise) }
                else if same(&otherwise, &shared) { (negate(&inner.condition), then) } else { continue };
            if label_in(&shared) || label_in(&rest) { continue; }
            return Some(Some(Site { start: at, end: tail + 1, first: reach, second: test_for, shared, rest }));
        }
        return Some(None);
    }
    let Some(inner) = staged(source, clean, lo, hi, (opening, closing))? else { return Some(None) };
    if inner.parsed.other >= 0 { return Some(None); }
    let p = &inner.parsed;
    let body0 = sl(source, p.opening + 1, p.closing);
    let body = &body0[..rstrip_len(body0)];
    let jump = re(r"\bgoto\s+([A-Za-z_]\w*)\s*;\s*$").search(body, 0);
    let block = c_enclosing(clean, at as isize, lo as isize)?;
    let Some(jump) = jump else { return Some(None) };
    if block < 0 { return Some(None); }
    let end = close_br(clean, block);
    if end < 0 { return Some(None); }
    let end = end as usize;
    let rest0 = sl(source, closing + 1, end).to_vec();
    let label = grp(body, &jump, 1).unwrap().to_vec();
    if strip(&rest0).is_empty() || !falls_to(clean, end, &label, lo)? || case_search(clean, at, end) { return Some(None); }
    let rr = &rest0[..rstrip_len(&rest0)];
    let g = rx(&[&cs(r"\bgoto\s+"), &label, &cs(r"\s*;\s*$")], 0);
    let rest = match g.search(rr, 0) { Some(m) => cat(&[&rr[..m[0].unwrap()], &rr[m[1].unwrap()..]]), None => rr.to_vec() };
    if !plain_block(clean, block)? || strip(&rest).is_empty() || label_in(body) { return Some(None); }
    Some(Some(Site { start: at, end, first: negate(&condition), second: negate(&inner.condition), shared: rest, rest: body[..jump[0].unwrap()].to_vec() }))
}

fn braced(text: &[char], indent: &[char]) -> S {
    let a = text.iter().position(|c| *c != '\n').unwrap_or(text.len());
    let b = text.iter().rposition(|c| *c != '\n').map_or(a, |i| i + 1).max(a);
    let inner = &text[a..b];
    cat(&[&t("{\n"), &inner[..rstrip_len(inner)], &t("\n"), indent, &t("}")])
}

fn write(source: &[char], s: &Site, family: &str) -> S {
    let ls = (0..s.start).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
    let indent0 = &source[ls..s.start];
    let indent: S = if strip(indent0).is_empty() { indent0.to_vec() } else { vec![] };
    let (head, one, two) = if family == FAMILY { (join(&s.first, &s.second, "||"), &s.shared, &s.rest) }
        else { (join(&negate(&s.first), &negate(&s.second), "&&"), &s.rest, &s.shared) };
    let mut text = cat(&[&t("if ("), &head, &t(") "), &braced(one, &indent)]);
    if !strip(two).is_empty() {
        text.extend(t(" else "));
        text.extend(braced(two, &indent));
    }
    if starts(source, s.end as isize, "}") {
        text.push('\n');
        text.extend_from_slice(&indent[..indent.len().saturating_sub(4)]);
    }
    cat(&[&source[..s.start], &text, &source[s.end.min(source.len())..]])
}

fn sites(source: &[char], name: &[char]) -> R<Vec<Site>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let lo = (span.0..clean.len()).find(|&i| clean[i] == '{')?;
    let hi = span.1;
    let (mut out, mut done) = (vec![], lo);
    for m in finditer(&re(r"\bif\s*\("), &clean, lo, hi) {
        if m[0].unwrap() < done { continue; }
        if let Some(s) = site(source, &clean, lo, hi, m[0].unwrap())? {
            done = s.end;
            out.push(s);
        }
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(S, S)>> {
    let list = if has(source, "if") { sites(source, name)? } else { vec![] };
    if list.is_empty() { return Some(vec![]); }
    let mut result = vec![];
    for family in [FAMILY, AND_FAMILY] {
        let mut every = source.to_vec();
        for s in list.iter().rev() { every = write(&every, s, family); }
        result.push((cs(family), every));
    }
    if list.len() > 1 {
        for family in [FAMILY, AND_FAMILY] {
            for s in &list { result.push((cs(family), write(source, s, family))); }
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dup_arm_or_merge.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
