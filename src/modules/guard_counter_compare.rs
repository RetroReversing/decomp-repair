//! guard_counter_compare.py: a loop's entry guard written as the loop's own first test (`if (n != 0)` -> `if (n > v)`).
//! `None` (keep the Python): nothing (every input is in domain; `arch` other than `mips` answers `[]`).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 24;
const ID: &str = r"[A-Za-z_]\w*";

fn pat(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    csource::sl(t, a, b)
}
fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn close(clean: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == left) as i64 - (clean[pos] == right) as i64;
        if depth == 0 {
            return Some(pos + 1);
        }
    }
    None
}

fn rstrip(t: &[char]) -> &[char] {
    let mut n = t.len();
    while n > 0 && py_isspace(t[n - 1]) {
        n -= 1;
    }
    &t[..n]
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Found {
    start: usize,
    end: usize,
    text: Text,
    counter: Text,
    operand: Text,
    inner: Option<usize>,
}

fn guards(source: &[char], clean: &[char], opening: usize, closing: usize) -> Vec<Found> {
    let mut found = vec![];
    let region = sl(clean, opening, closing);
    let effect = pat(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(", 0);
    let compare_re = pat(r"\s*(.+?)\s*!=\s*0\s*\Z", DOTALL);
    let brace_re = pat(r"\s*\{", 0);
    let before_re = pat(&format!(r"({ID})\s*=\s*0\s*;\s*$"), 0);
    let inside_re = pat(
        &format!(
            r"\s*(?:((?:unsigned|signed|const|[us](?:8|16|32)|int|long|short|char)(?:\s+\w+)*)\s+({ID})\s*;)?\s*({ID})\s*=\s*0\s*;"
        ),
        0,
    );
    let else_re = pat(r"\s*else\b", 0);
    let while_re = pat(r"while\((.*?)\);", 0);
    for guard in pat(r"\bif\s*\(", 0).find_all(region) {
        let at = opening + guard[0].unwrap();
        let paren = opening + guard[1].unwrap() - 1;
        let Some(paren_end) = close(clean, paren, '(', ')') else { continue };
        let condition = sl(clean, paren + 1, paren_end - 1);
        let operand: Text = match compare_re.match_at(condition, 0) {
            Some(c) => g(condition, &c, 1).unwrap().to_vec(),
            None => csource::strip(condition).to_vec(),
        };
        let squashed_arrow: Text = st(&operand).replace("->", "").chars().collect();
        if operand.is_empty()
            || effect.search(&operand, 0).is_some()
            || squashed_arrow.iter().any(|c| "<>=!&|".contains(*c))
        {
            continue;
        }
        let Some(brace) = brace_re.match_at(clean, paren_end) else { continue };
        let brace_end = brace[1].unwrap();
        let Some(body_end) = close(clean, brace_end - 1, '{', '}') else { continue };
        let prior = rstrip(sl(clean, opening + 1, at));
        let previous = before_re.search(prior, 0);
        let mut inside: Option<Vec<Option<usize>>> = None;
        let counter: Text;
        if let Some(p) = previous {
            counter = g(prior, &p, 1).unwrap().to_vec();
        } else {
            let Some(ins) = inside_re.match_at(clean, brace_end) else { continue };
            let d2 = g(clean, &ins, 2);
            let d3 = g(clean, &ins, 3).unwrap();
            if (d2.is_some() && d2 != Some(d3)) || else_re.match_at(sl(clean, body_end, usize::MAX), 0).is_some() {
                continue;
            }
            counter = d3.to_vec();
            inside = Some(ins);
        }
        let body = squash(sl(clean, brace_end, body_end));
        let flat = squash(&operand);
        let tests: Vec<Text> = while_re.find_all(&body).iter().map(|m| g(&body, m, 1).unwrap().to_vec()).collect();
        let ok = tests.iter().any(|t| contains(t, &counter) && t.contains(&'<') && contains(t, &flat));
        if !ok {
            continue;
        }
        let stripped = csource::strip(&operand).to_vec();
        match inside {
            None => found.push(Found {
                start: paren + 1,
                end: paren_end - 1,
                text: sl(source, paren + 1, paren_end - 1).to_vec(),
                counter,
                operand: stripped,
                inner: None,
            }),
            Some(ins) => {
                if pat(&format!(r"\b{}\b", st(&counter)), 0).search(&operand, 0).is_none() {
                    found.push(Found {
                        start: at,
                        end: body_end,
                        text: sl(source, brace_end, ins[1].unwrap()).to_vec(),
                        counter,
                        operand: stripped,
                        inner: Some(brace_end),
                    });
                }
            }
        }
    }
    found
}

fn rewrite(source: &[char], chosen: &[Found]) -> Text {
    let mut sorted: Vec<&Found> = chosen.iter().collect();
    sorted.sort_by(|a, b| b.cmp(a));
    let mut new = source.to_vec();
    for f in sorted {
        match f.inner {
            None => {
                new = join(&[sl(&new, 0, f.start), &f.operand, &cs(" > "), &f.counter, sl(&new, f.end, usize::MAX)]);
            }
            Some(inner) => {
                let body = sl(&new, inner + f.text.len(), f.end).to_vec();
                let words: Vec<String> = st(&f.text).split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).map(String::from).collect();
                let head = format!("{{ {} if ({} > {}) {{", words.join(" "), st(&f.operand), st(&f.counter));
                new = join(&[sl(&new, 0, f.start), &cs(&head), &body, &cs(" }"), sl(&new, f.end, usize::MAX)]);
            }
        }
    }
    new
}

/// `variants(source, name, arch='mips')`; `arch` is `None` for Python's None.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    if arch != Some(&cs("mips")[..]) {
        return Some(vec![]);
    }
    let family = cs("guard_counter_compare");
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let Some(closing) = clean[..span.1.min(clean.len())].iter().rposition(|&c| c == '}') else { return Some(vec![]) };
    if closing < opening || pat(r"^\s*#", MULTILINE).search(&clean[span.0..span.1], 0).is_some() {
        return Some(vec![]);
    }
    let found = guards(source, &clean, opening, closing);
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<Text> = found.iter().map(|one| rewrite(source, std::slice::from_ref(one))).collect();
    if found.len() > 1 {
        out.push(rewrite(source, &found));
        for skip in 0..found.len() {
            let rest: Vec<Found> = found.iter().enumerate().filter(|(i, _)| *i != skip).map(|(_, f)| f.clone()).collect();
            out.push(rewrite(source, &rest));
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) && t != source {
            seen.push(t.clone());
            unique.push((family.clone(), t));
        }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_counter_compare.variants" => {
            let arch: Option<Text> = if a.len() > 2 { if a[2] == "none" { None } else { Some(text(a[2])) } } else { Some(cs("mips")) };
            Some(variants(&text(a[0]), &text(a[1]), arch.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
