//! literal_mask_conjunction.py: `x & (A & B)` of two literals, the kept literal and the order of the `|` chain around it.
//! `None` (keep the Python): a literal Python's `int(x, 0)` rejects (leading-zero decimal) or one over 30 digits.
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 12;
const TERMS: usize = 3;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn pat(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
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

/// `_value(text)`: `int(re.sub('[uUlL]+$', '', text), 0)`; `Err` where Python raises (or out of range here).
fn value(t: &[char]) -> Result<u128, ()> {
    let n = t.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    let s = st(&t[..n]);
    if !s.is_ascii() || s.len() > 30 || s.is_empty() {
        return Err(());
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).map_err(|_| ());
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return Err(());
    }
    s.parse().map_err(|_| ())
}

fn matching(text: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for at in opening..text.len() {
        depth += (text[at] == '(') as i64 - (text[at] == ')') as i64;
        if depth == 0 {
            return at as isize;
        }
    }
    -1
}

fn strip(t: &[char]) -> &[char] {
    csource::strip(t)
}

fn split(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for at in 0..text.len() {
        let c = text[at];
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == '|' && depth == 0 && !(at > 0 && text[at - 1] == '|') && !(at + 1 < text.len() && text[at + 1] == '|') {
            parts.push(&text[start..at]);
            start = at + 1;
        }
    }
    parts.push(&text[start..]);
    parts.into_iter().map(|p| strip(p).to_vec()).collect()
}

fn flatten(text: &[char]) -> Option<Vec<Text>> {
    let parts = split(text);
    if parts.len() == 1 {
        let stripped = strip(text);
        if stripped.first() == Some(&'(') && matching(stripped, 0) == stripped.len() as isize - 1 {
            return flatten(&stripped[1..stripped.len() - 1]);
        }
        return None;
    }
    let mut terms = vec![];
    for part in parts {
        match flatten(&part) {
            Some(inner) if !inner.is_empty() => terms.extend(inner),
            _ => terms.push(part),
        }
    }
    Some(terms)
}

type Chain = (usize, usize, Vec<Text>);

fn enclosing_chain(text: &[char], at: usize) -> Option<Chain> {
    let mut best = None;
    let mut stack: Vec<usize> = vec![];
    for (index, &c) in text[..at.min(text.len())].iter().enumerate() {
        if c == '(' {
            stack.push(index);
        } else if c == ')' && !stack.is_empty() {
            stack.pop();
        }
    }
    for &opening in stack.iter().rev() {
        let closing = matching(text, opening);
        if closing < at as isize {
            continue;
        }
        let closing = closing as usize;
        if let Some(terms) = flatten(sl(text, opening + 1, closing)) {
            if terms.len() >= 2 {
                best = Some((opening + 1, closing, terms));
            }
        }
    }
    best
}

fn statement_chain(text: &[char], at: usize) -> Option<Chain> {
    let (mut depth, mut start) = (0i64, 0usize);
    for index in (0..at.min(text.len())).rev() {
        depth += (text[index] == ')') as i64 - (text[index] == '(') as i64;
        if depth <= 0 && ";{}".contains(text[index]) {
            start = index + 1;
            break;
        }
    }
    let (mut depth, mut end) = (0i64, text.len());
    for index in at..text.len() {
        depth += (text[index] == '(') as i64 - (text[index] == ')') as i64;
        if depth <= 0 && text[index] == ';' {
            end = index;
            break;
        }
    }
    let statement = sl(text, start, end);
    let begin = if let Some(w) = pat(r"\s*return\b").match_at(statement, 0) {
        w[1].unwrap()
    } else {
        let mut marks = vec![];
        for mark in pat(r"(?<![=!<>|&+\-*/%^])=(?!=)").find_all(statement) {
            let before = &statement[..mark[0].unwrap()];
            if before.iter().filter(|&&c| c == '(').count() == before.iter().filter(|&&c| c == ')').count() {
                marks.push(mark[1].unwrap());
            }
        }
        *marks.last()?
    };
    let expression = &statement[begin..];
    let terms = flatten(expression)?;
    if terms.len() < 2 {
        return None;
    }
    let lead = expression.iter().take_while(|&&c| py_isspace(c)).count();
    let trail_end = expression.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    Some((start + begin + expression.len() - (expression.len() - lead), start + begin + trail_end, terms))
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(cur: &mut Vec<usize>, used: &mut Vec<bool>, n: usize, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for i in 0..n {
            if !used[i] {
                used[i] = true;
                cur.push(i);
                go(cur, used, n, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    go(&mut vec![], &mut vec![false; n], n, &mut out);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let family = cs("literal_mask_conjunction");
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let text = &source[span.0..span.1];
    let pair = pat(&format!(r"&\s*\(\s*({NUMBER})\s*&\s*({NUMBER})\s*\)"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in pair.find_all(text) {
        let (ha, hb) = (&text[hit[2].unwrap()..hit[3].unwrap()], &text[hit[4].unwrap()..hit[5].unwrap()]);
        let (a, b) = (value(ha).ok()?, value(hb).ok()?);
        if a & b == a || a & b == b {
            continue;
        }
        for keep in [ha, hb] {
            let kept = cs(&format!("& {}", st(keep)));
            let fixed = join(&[&text[..hit[0].unwrap()], &kept, &text[hit[1].unwrap()..]]);
            let here = hit[0].unwrap() + kept.len();
            let chain = enclosing_chain(&fixed, here).or_else(|| statement_chain(&fixed, here));
            let mut orders = vec![fixed.clone()];
            if let Some((start, end, terms)) = &chain {
                if terms.len() <= TERMS {
                    for order in permutations(terms.len()) {
                        let mut joined: Text = vec![];
                        for (j, &k) in order.iter().enumerate() {
                            if j > 0 {
                                joined.extend(cs(" | "));
                            }
                            joined.extend_from_slice(&terms[k]);
                        }
                        orders.push(join(&[sl(&fixed, 0, *start), &joined, sl(&fixed, *end, usize::MAX)]));
                    }
                }
            }
            for child in orders {
                out.push((family.clone(), join(&[&source[..span.0], &child, &source[span.1..]])));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "literal_mask_conjunction.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
