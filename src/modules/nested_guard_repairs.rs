//! nested_guard_repairs.py: `if ((A) && (B)) { ... }` as two nested `if`s. A site the cut can't be found for
//! (the second operand's first spelling in the condition comes before every `&&`) is skipped, not the function.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, re, rstrip, slice};

type Text = Vec<char>;

const FAMILY: &str = "nested_guard";

fn starts_at(t: &[char], i: usize, p: &str) -> bool {
    let p: Vec<char> = p.chars().collect();
    t.len() >= i + p.len() && t[i..i + p.len()] == p[..]
}

/// `_python_operands(condition)`: the two top-level `&&` operands, or None.
fn operands(condition: &[char]) -> Option<(Text, Text)> {
    let (mut depth, mut cut) = (0i64, vec![]);
    for (i, &ch) in condition.iter().enumerate() {
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        if depth == 0 && starts_at(condition, i, "&&") {
            cut.push(i);
        }
    }
    let flat = re(r"\([^()]*\)");
    let mut stripped = vec![];
    let mut at = 0;
    for m in flat.find_all(condition) {
        stripped.extend_from_slice(&condition[at..m[0].unwrap()]);
        at = m[1].unwrap();
    }
    stripped.extend_from_slice(&condition[at..]);
    if cut.len() != 1 || stripped.windows(2).any(|w| w == ['|', '|']) {
        return None;
    }
    Some((strip(&condition[..cut[0]]).to_vec(), strip(&condition[cut[0] + 2..]).to_vec()))
}

fn find_sub(t: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    t.windows(needle.len()).position(|w| w == needle)
}

/// `variants(source, name)`; `None`: the Python raises `ValueError` there.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&re(r"\bif\s*\("), &clean[opening..end], 0, end - opening) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let cond_open = opening + he - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let Some(block) = re(r"\s*\{").match_at(slice(&clean, cond_close, end), 0) else { continue };
        let block_open = cond_close + block[1].unwrap() - 1;
        let Some(block_close) = close(&clean, block_open, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice(&clean, block_close, end), 0).is_some() {
            continue;
        }
        let cond = &clean[cond_open + 1..cond_close - 1];
        let Some(parts) = operands(cond) else { continue };
        let call = re(r"\b\w+\s*\(");
        if [&parts.0, &parts.1].iter().any(|p| call.search(p, 0).is_some() && p.first() != Some(&'(')) {
            continue;
        }
        let raw = &source[cond_open + 1..cond_close - 1];
        let Some(cut) = find_sub(cond, &parts.1) else { continue };
        let last = (0..=cut.saturating_sub(2)).rev().find(|&i| i + 2 <= cut && raw[i] == '&' && raw[i + 1] == '&');
        // A site whose second operand also spells earlier in the condition (`x && x`) can't be cut here: skip that
        // site only, so the function's other guards still get proposals.
        let Some(last) = last else { continue };
        let first = strip(&raw[..last]).to_vec();
        let second = strip(&raw[cut..]).to_vec();
        let lstart = hs + opening;
        let line = source[..lstart].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let inner = &source[block_open + 1..block_close - 1];
        let (mut a, mut b) = (0, inner.len());
        while a < b && inner[a] == '\n' {
            a += 1;
        }
        while b > a && inner[b - 1] == '\n' {
            b -= 1;
        }
        let trimmed = rstrip(&inner[a..b]);
        let mut body: Text = vec![];
        for l in trimmed.split(|&c| c == '\n') {
            if !strip(l).is_empty() {
                body.extend("    ".chars());
                body.extend_from_slice(l);
            }
            body.push('\n');
        }
        let mut text: Text = source[..lstart].to_vec();
        let ind: String = indent.iter().collect();
        let (f, s): (String, String) = (first.iter().collect(), second.iter().collect());
        text.extend(format!("if ({f}) {{\n{ind}    if ({s}) {{\n").chars());
        text.extend(body);
        text.extend(format!("{ind}    }}\n{ind}}}").chars());
        text.extend_from_slice(&source[block_close..]);
        result.push((FAMILY.to_string(), text));
        if result.len() >= 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_guard_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn unsplittable_site_is_skipped_not_the_function() {
        let src = "void f(int x, int y) {\n    if (x && x) {\n        g();\n    }\n    if (x && y) {\n        h();\n    }\n}\n";
        let v = variants(&t(src), &t("f")).expect("whole function must not give up");
        assert_eq!(v.len(), 1);
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("if (x) {\n        if (y) {"));
        assert!(out.contains("if (x && x)"));
    }
}
