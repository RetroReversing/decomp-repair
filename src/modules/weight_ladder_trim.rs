//! weight_ladder_trim.py: a weight ladder lowered (the one-shot `do { S } while (0);` scopes round one statement removed,
//! or one fewer), plus the pair with one `loop_goto_form` child. `difflib` is `modules::difflib`.
//! Public Python-named function: `variants(source, name)`. Hands back (`None`) when `loop_goto_form_repairs` does.
use super::csource::splitlines_keep;
use super::difflib::Matcher;
use super::integer_repair_support::{edit, view, View};
use super::loop_goto_form_repairs;
use super::pattern_repairs::{close, lstrip, re, re_m, rstrip, slice};

type Text = Vec<char>;

const FULL: &str = "ladder_trim";
const ONE: &str = "ladder_trim_one";
const PAIR: &str = "ladder_trim_goto";
const LIMIT: usize = 20;
const PAIR_LIMIT: usize = 40;

/// `_wrapper(clean, at, end)`: `(open_brace, after_close_brace, tail_end)` of the `do { } while (0);` at `at`.
fn wrapper(clean: &[char], at: usize, end: usize) -> Option<(usize, usize, usize)> {
    let cut = &clean[..end.min(clean.len())];
    if at > cut.len() {
        return None;
    }
    let hit = re(r"\bdo\s*\{").match_at(cut, at)?;
    let opening = hit[1].unwrap() - 1;
    let stop = close(clean, opening, '{', '}').filter(|&s| s != 0)?;
    if stop > cut.len() {
        return None;
    }
    let tail = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(cut, stop)?;
    Some((opening, stop, tail[1].unwrap()))
}

/// `_chains(part)`: `(start, end, depth, (first, last))` of each outermost chain of one-shot scopes round one statement.
fn chains(part: &View) -> Vec<(usize, usize, usize, (usize, usize))> {
    let clean = &part.clean;
    let mut found = vec![];
    let (mut at, end) = (part.opening + 1, part.end - 1);
    let open = re(r"\bdo\s*\{");
    let bad = re(r"[{}:]|\b(?:break|continue|goto|return)\b");
    while at < end {
        let cut = &clean[..end.min(clean.len())];
        let Some(hit) = open.search(cut, at) else { break };
        let Some(outer) = wrapper(clean, hit[0].unwrap(), end) else {
            at = hit[1].unwrap();
            continue;
        };
        let mut depth = 1;
        let (mut inner_start, mut inner_end) = (outer.0 + 1, outer.1 - 1);
        loop {
            let lead = slice(clean, inner_start, inner_end);
            let skip = lead.len() - lstrip(lead).len();
            if let Some(nested) = wrapper(clean, inner_start + skip, inner_end) {
                if slice(clean, nested.2, inner_end).iter().all(|&c| crate::scan::py_isspace(c)) {
                    depth += 1;
                    inner_start = nested.0 + 1;
                    inner_end = nested.1 - 1;
                    continue;
                }
            }
            break;
        }
        let body = slice(clean, inner_start, inner_end);
        let r = rstrip(body);
        if body.iter().filter(|&&c| c == ';').count() == 1 && r.last() == Some(&';') && bad.search(body, 0).is_none() {
            found.push((hit[0].unwrap(), outer.2, depth, (inner_start + body.len() - lstrip(body).len(), inner_start + r.len())));
        }
        at = outer.2;
    }
    found
}

/// `_merge(base, first, second)`: `base` with the line edits of both children, `None` when they touch the same lines.
fn merge(base: &[char], first: &[char], second: &[char]) -> Option<Text> {
    let lines = splitlines_keep(base);
    let mut changes: Vec<(usize, usize, Vec<&[char]>)> = vec![];
    for child in [first, second] {
        let rows = splitlines_keep(child);
        for (tag, a, b, c, d) in Matcher::new(&lines, &rows).opcodes() {
            if tag != "equal" {
                changes.push((a, b, rows[c..d].to_vec()));
            }
        }
    }
    changes.sort_by_key(|c| (c.0, c.1));
    if changes.windows(2).any(|w| w[1].0 < w[0].1 || w[1].0 == w[0].0) {
        return None;
    }
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for (a, b, replacement) in &changes {
        for l in &lines[at..*a] {
            out.extend_from_slice(l);
        }
        for l in replacement {
            out.extend_from_slice(l);
        }
        at = *b;
    }
    for l in &lines[at..] {
        out.extend_from_slice(l);
    }
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (start, stop, depth, (first, last)) in chains(&part) {
        let statement = &source[first..last];
        result.push((FULL.to_string(), edit(source, &[(start, stop, statement.to_vec())])));
        if depth > 1 {
            let mut shallow: Text = "do { ".repeat(depth - 1).chars().collect();
            shallow.extend_from_slice(statement);
            shallow.extend(" } while (0);".repeat(depth - 1).chars());
            result.push((ONE.to_string(), edit(source, &[(start, stop, shallow)])));
        }
    }
    result.truncate(LIMIT);
    let gotos = loop_goto_form_repairs::variants(source, name)?;
    let mut pairs: Vec<(String, Text)> = vec![];
    for (family, trim) in &result {
        if family != FULL {
            continue;
        }
        for (_, goto) in &gotos {
            if let Some(merged) = merge(source, trim, goto) {
                if !merged.is_empty() && merged != source {
                    pairs.push((PAIR.to_string(), merged));
                }
            }
        }
    }
    pairs.truncate(PAIR_LIMIT);
    result.extend(pairs);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "weight_ladder_trim.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
