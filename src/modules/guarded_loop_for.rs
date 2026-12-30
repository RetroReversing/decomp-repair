//! guarded_loop_for.py: a guarded do-while over a bound copied from an unsigned field, written as the counted `for` it
//! came from. Complete for every argument (no keep-Python domain).
use std::collections::HashMap;
use std::rc::Rc;
use super::csource::blank;
use super::integer_repair_support::{edit, view, words, View, IDENT, INTEGER};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{grp, rfind_ch, strip, sub};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guarded_loop_for";
const LIMIT: usize = 6;
const UNSIGNED: &str = r"(?:u8|u16|u32|unsigned(?:\s+(?:char|short|int))?)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

/// `_names(text, name)`: spans of `name` as a word that is no member access.
pub fn names(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    // looked back at directly: searching all of the text before each use for it made a large function quadratic
    let member = |s: usize| {
        let mut at = s;
        while at > 0 && py_isspace(text[at - 1]) {
            at -= 1;
        }
        at > 0 && (text[at - 1] == '.' || (text[at - 1] == '>' && at > 1 && text[at - 2] == '-'))
    };
    re(&format!(r"\b{}\b", esc(name)))
        .find_all(text)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, _)| !member(s))
        .collect()
}

/// `names` of `clean[start..high]`. Asked for one name after another, from one place after another: the places a
/// whole-word name stands are looked up, where the range does not cut a word, rather than searched for each time.
pub(super) fn names_within(clean: &[char], start: usize, high: usize, name: &[char]) -> Vec<(usize, usize)> {
    let id = |c: char| c.is_alphanumeric() || c == '_';
    let high = high.min(clean.len());
    let cuts = |at: usize| at > 0 && at < clean.len() && id(clean[at - 1]) && id(clean[at]);
    if start > high || name.is_empty() || !name.iter().all(|&c| id(c)) || cuts(start) || cuts(high) {
        return names(slice(clean, start, high), name);
    }
    let words = words(clean);
    let Some(at) = words.at.get(name) else { return vec![] };
    at[at.partition_point(|&i| i < start)..]
        .iter()
        .take_while(|&&i| i + name.len() <= high)
        .filter(|&&i| {
            let mut p = i;
            while p > start && py_isspace(clean[p - 1]) {
                p -= 1;
            }
            !(p > start && (clean[p - 1] == '.' || (clean[p - 1] == '>' && p > start + 1 && clean[p - 2] == '-')))
        })
        .map(|&i| (i - start, i - start + name.len()))
        .collect()
}

/// `_enclosing(text, position, low, high)`.
fn enclosing(text: &[char], position: usize, low: usize, high: usize) -> (usize, usize) {
    // the braces around each place, read once for a text: asked for every write of every name tried
    let braces = crate::index::cached(text, "guarded_loop_for.braces", || Rc::new(braces(text)));
    match braces.0[position.min(text.len())] {
        Some(s) if s >= low => (s, braces.1.get(&s).copied().filter(|&e| e != 0).unwrap_or(high)),
        _ => (low, high),
    }
}

/// The `{` open around each place, and where each `{` closes.
fn braces(text: &[char]) -> (Vec<Option<usize>>, HashMap<usize, usize>) {
    let (mut around, mut closes, mut stack) = (Vec::with_capacity(text.len() + 1), HashMap::new(), Vec::new());
    around.push(None);
    for (k, &c) in text.iter().enumerate() {
        if c == '{' {
            stack.push(k);
        } else if c == '}' {
            if let Some(open) = stack.pop() {
                closes.insert(open, k);
            }
        }
        around.push(stack.last().copied());
    }
    (around, closes)
}

/// `_written_before_read(clean, start, low, high, name)`.
pub fn written_before_read(clean: &[char], start: usize, low: usize, high: usize, name: &[char]) -> bool {
    let assign = re(r"\s*=(?!=)");
    let mut writes: Vec<(usize, usize)> = vec![];
    for (s, e) in names_within(clean, start, high, name) {
        let at = start + s;
        if assign.match_at(slice_from(clean, start + e), 0).is_some() {
            writes.push(enclosing(clean, at, low, high));
        } else if !writes.iter().any(|&(a, b)| a <= at && at < b) {
            return false;
        }
    }
    true
}

fn unsigned_field(context: &[char], field: &[char]) -> bool {
    let pat = re(&format!(r"\b({IDENT}(?:\s+{IDENT})?)\s+([^;{{}}]*\b{}\b[^;{{}}]*);", esc(field)));
    let unsigned = full(UNSIGNED);
    for hit in pat.find_all(context) {
        let ty = grp(context, &hit, 1).unwrap();
        let mut squashed: Text = vec![];
        let mut k = 0;
        while k < ty.len() {
            if py_isspace(ty[k]) {
                while k < ty.len() && py_isspace(ty[k]) {
                    k += 1;
                }
                squashed.push(' ');
            } else {
                squashed.push(ty[k]);
                k += 1;
            }
        }
        if unsigned.match_at(&squashed, 0).is_some() {
            return true;
        }
    }
    false
}

fn plain() -> crate::pyre::Regex {
    full(&format!(r"\s*{IDENT}\s*=(?!=)\s*[^;{{}}]*?\s*;"))
}

fn body_ok(i: &[char], body: &[char]) -> bool {
    let iv = esc(i);
    if re(&format!(r"\b{iv}\s*\+\+")).find_all(body).len() != 1
        || re(&format!(r"\+\+\s*{iv}\b|\b{iv}\s*(?:--|[-+*/&|^]?=(?!=))")).search(body, 0).is_some()
    {
        return false;
    }
    body.iter().filter(|&&c| c == ';').count() == 1
        && body.last() == Some(&';')
        && re(r"\b(?:if|for|while|do|return|break|continue)\b").search(body, 0).is_none()
}

fn children(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend(blank(source));
    let clean = &part.clean;
    let loop_re = re(&format!(
        r"({IDENT})\s*=\s*0\s*;\s*if\s*\(\s*({IDENT})\s*\)\s*\{{\s*do\s*\{{\s*([^{{}}]*?)\s*\}}\s*while\s*\(\s*\1\s*<\s*\2\s*\)\s*;\s*\}}"
    ));
    let decl = re_m(&format!(r"^[ \t]*{INTEGER}\s+[^;=(]*;"));
    let assign = re(r"\s*=(?!=)");
    let mut result: Vec<(String, Text)> = vec![];
    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let (i, b) = (grp(clean, &lp, 1).unwrap().to_vec(), grp(clean, &lp, 2).unwrap().to_vec());
        let body = strip(grp(clean, &lp, 3).unwrap()).to_vec();
        if !body_ok(&i, &body) {
            continue;
        }
        let before = slice(clean, part.opening + 1, ls);
        let copy_re = re(&format!(r"\b{}\s*=\s*({IDENT})\s*->\s*({IDENT})\s*;", esc(&b)));
        let copies = copy_re.find_all(before);
        if copies.len() != 1 || !unsigned_field(&context, grp(before, &copies[0], 2).unwrap()) {
            continue;
        }
        let copy = &copies[0];
        let (cstart, cend) = (copy[0].unwrap(), copy[1].unwrap());
        let between = slice_from(before, cend);
        if !strip(between).is_empty() {
            let statements: Vec<Text> = strip(between).split(|&c| c == ';').filter(|s| !strip(s).is_empty()).map(|s| {
                let mut t = s.to_vec();
                t.push(';');
                t
            }).collect();
            let ident_call = re(&format!(r"{IDENT}\s*\("));
            if !statements.iter().all(|s| plain().match_at(s, 0).is_some() && names(s, &b).is_empty() && ident_call.search(s, 0).is_none()) {
                continue;
            }
        }
        if !written_before_read(clean, le, part.opening, part.end, &b) {
            continue;
        }
        let mut earlier = slice(before, 0, cstart).to_vec();
        for m in decl.find_all(&earlier.clone()) {
            for k in m[0].unwrap()..m[1].unwrap() {
                earlier[k] = ' ';
            }
        }
        if names(&earlier, &b).iter().any(|&(_, e)| assign.match_at(slice_from(&earlier, e), 0).is_none()) {
            continue;
        }
        let mut bound = grp(before, copy, 1).unwrap().to_vec();
        bound.extend(cs("->"));
        bound.extend_from_slice(grp(before, copy, 2).unwrap());
        let new_body = sub(&re(&format!(r"\b{}\s*\+\+", esc(&i))), &i, &body, 0);
        let base = part.opening + 1;
        let start = base + cstart;
        let line = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
        let whole_line = strip(slice(source, line, start)).is_empty() && source.get(base + cend) == Some(&'\n');
        let removal: Edit = if whole_line { (line, base + cend + 1, vec![]) } else { (start, base + cend, vec![]) };
        let mut loop_text = cs("for (");
        loop_text.extend_from_slice(&i);
        loop_text.extend(cs(" = 0; "));
        loop_text.extend_from_slice(&i);
        loop_text.extend(cs(" < "));
        loop_text.extend_from_slice(&bound);
        loop_text.extend(cs("; "));
        loop_text.extend_from_slice(&i);
        loop_text.extend(cs("++) "));
        loop_text.extend(new_body);
        result.push((FAMILY.to_string(), edit(source, &[removal, (ls, le, loop_text)])));
    }
    result.truncate(LIMIT);
    result
}

/// `_statements_before(clean, low, end)`: (start, end, text) of plain statements right before `end`, last first.
fn statements_before(clean: &[char], low: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    let mut at = end;
    let ident_call = re(&format!(r"{IDENT}\s*\("));
    let plain = plain();
    loop {
        let mut head = slice(clean, low, at);
        while let Some(&c) = head.last() {
            if py_isspace(c) { head = &head[..head.len() - 1] } else { break }
        }
        if head.last() != Some(&';') {
            return found;
        }
        let rf = |c: char, hi: usize| (0..hi).rev().find(|&k| head[k] == c).map_or(-1isize, |k| k as isize);
        let start = (rf(';', head.len() - 1).max(rf('{', head.len())).max(rf('}', head.len()) ) + 1) as usize;
        let text = &head[start..];
        if plain.match_at(strip(text), 0).is_none() || ident_call.search(text, 0).is_some() {
            return found;
        }
        found.push((low + start, low + head.len(), strip(text).to_vec()));
        at = low + start;
    }
}

fn start_children(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let loop_re = re(&format!(
        r"if\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)\s*\{{\s*do\s*\{{\s*([^{{}}]*?)\s*\}}\s*while\s*\(\s*\1\s*<\s*\2\s*\)\s*;\s*\}}"
    ));
    let mut result: Vec<(String, Text)> = vec![];
    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let (i, b) = (grp(clean, &lp, 1).unwrap().to_vec(), grp(clean, &lp, 2).unwrap().to_vec());
        let body = strip(grp(clean, &lp, 3).unwrap()).to_vec();
        if !body_ok(&i, &body) {
            continue;
        }
        let statements = statements_before(clean, part.opening + 1, ls);
        let copy_re = full(&format!(r"\s*{}\s*=\s*({IDENT})\s*->\s*({IDENT})\s*;", esc(&b)));
        let start_re = full(&format!(r"\s*{}\s*=[^;]+;", esc(&i)));
        let Some(ci) = statements.iter().position(|s| copy_re.match_at(&s.2, 0).is_some()) else { continue };
        let Some(si) = statements.iter().position(|s| start_re.match_at(&s.2, 0).is_some()) else { continue };
        let (copy, start) = (&statements[ci], &statements[si]);
        let reach = copy.0.min(start.0);
        let between_hit = statements.iter().enumerate().any(|(k, s)| {
            s.0 >= reach && k != ci && k != si && (!names(&s.2, &b).is_empty() || !names(&s.2, &i).is_empty())
        });
        let eq = start.2.iter().position(|&c| c == '=').unwrap();
        if between_hit || !names(&start.2[eq + 1..], &b).is_empty() {
            continue;
        }
        if !written_before_read(clean, le, part.opening, part.end, &b) {
            continue;
        }
        let member = copy_re.match_at(&copy.2, 0).unwrap();
        let mut bound = grp(&copy.2, &member, 1).unwrap().to_vec();
        bound.extend(cs("->"));
        bound.extend_from_slice(grp(&copy.2, &member, 2).unwrap());
        let mut value: &[char] = &start.2[eq + 1..];
        while value.last() == Some(&';') {
            value = &value[..value.len() - 1];
        }
        let value = strip(value).to_vec();
        let new_body = sub(&re(&format!(r"\b{}\s*\+\+", esc(&i))), &i, &body, 0);
        let mut text = cs("for (");
        text.extend_from_slice(&i);
        text.extend(cs(" = "));
        text.extend(value);
        text.extend(cs("; "));
        text.extend_from_slice(&i);
        text.extend(cs(" < "));
        text.extend_from_slice(&bound);
        text.extend(cs("; "));
        text.extend_from_slice(&i);
        text.extend(cs("++) "));
        text.extend(new_body);
        let mut edits: Vec<Edit> = vec![(ls, le, text)];
        for removed in [copy, start] {
            let line = rfind_ch(source, '\n', 0, removed.0).map_or(0, |p| p + 1);
            let lead = strip(slice(source, line, removed.0)).is_empty();
            edits.push((if lead { line } else { removed.0 }, removed.1 + (lead && source.get(removed.1) == Some(&'\n')) as usize, vec![]));
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut out = children(source, name, header);
    out.extend(start_children(source, name));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_loop_for.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::*;

    #[test]
    fn a_looked_up_name_stands_where_a_search_found_it() {
        let clean = cs(&format!("{{ n = 0; a.n = n; b->n += n2; c -> n; .n; {} }}", "n++; ".repeat(60)));
        let name = cs("n");
        for (start, high) in [(0, clean.len()), (2, clean.len() - 3), (13, 40), (14, 40), (5, 5), (30, 9999)] {
            assert_eq!(names_within(&clean, start, high, &name), names(slice(&clean, start, high), &name), "{start}..{high}");
        }
    }
}
