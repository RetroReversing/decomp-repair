//! Split a two-operand conjunction into nested short-circuit guards.
//! Keep malformed conditions out of proposals and preserve the other sites
//! when an individual well-formed condition is outside this repair's scope.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, re, rstrip, slice};

type Text = Vec<char>;

const FAMILY: &str = "nested_guard";
/// Children per call, each a compile. Guards written the same way share one child, so a state machine with four
/// `if (prevSign && angle < 0)` guards still offers the sixth guard of its function, the one its target nests.
const SITES: usize = 5;

/// Whether GCC may fold `A && B` into one branch, which the nested form never is: B compares only names and constants
/// (fold_truthop evaluates it without a branch), or both sides compare the same value (a range test).
fn folds(left: &[char], right: &[char]) -> bool {
    let text: String = right.iter().collect();
    let simple = !["->", ".", "[", "(", "*"].iter().any(|m| text.contains(m))
        || re(r"^\s*\(?\s*[A-Za-z_]\w*\s*[&|]?\s*\w*\s*\)?\s*(?:(?:==|!=|<=?|>=?)\s*-?\w+)?\s*$").search(right, 0).is_some();
    let subject = |side: &[char]| -> String {
        let side: String = side.iter().filter(|c| !c.is_whitespace()).collect();
        side.split(['<', '>', '=', '!']).next().unwrap_or("").to_string()
    };
    simple || subject(left) == subject(right)
}

/// The top-level conjunction boundary. An empty operand is malformed.
fn conjunction(condition: &[char]) -> Result<Option<usize>, ()> {
    let mut depth = 0;
    let mut boundary = None;
    let mut multiple = false;
    let mut other_operator = false;
    let mut start = 0;
    let mut i = 0;
    while i < condition.len() {
        match condition[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '?' | ',' if depth == 0 => other_operator = true,
            '|' if depth == 0 && condition.get(i + 1) == Some(&'|') => other_operator = true,
            '&' if depth == 0 && condition.get(i + 1) == Some(&'&') => {
                if strip(&condition[start..i]).is_empty() {
                    return Err(());
                }
                multiple |= boundary.replace(i).is_some();
                i += 1;
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if boundary.is_some() && strip(&condition[start..]).is_empty() {
        return Err(());
    }
    Ok(boundary.filter(|_| !multiple && !other_operator && depth == 0))
}

/// Rewrite one eligible guard per candidate.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    // One entry per condition as written: whether it may fold, its text, and each guard's replacement.
    let mut guards: Vec<(bool, Text, Vec<(usize, usize, Text)>)> = vec![];
    for hit in finditer(&re(r"\bif\s*\("), &clean[opening..end], 0, end - opening) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let cond_open = opening + he - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let cond = &clean[cond_open + 1..cond_close - 1];
        let cut = match conjunction(cond) {
            Ok(Some(cut)) => cut,
            Ok(None) => continue,
            Err(()) => return Some(vec![]),
        };
        let Some(block) = re(r"\s*\{").match_at(slice(&clean, cond_close, end), 0) else { continue };
        let block_open = cond_close + block[1].unwrap() - 1;
        let Some(block_close) = close(&clean, block_open, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice(&clean, block_close, end), 0).is_some() {
            continue;
        }
        let left = strip(&cond[..cut]);
        let right = strip(&cond[cut + 2..]);
        let call = re(r"\b\w+\s*\(");
        if [left, right].iter().any(|p| call.search(p, 0).is_some() && p.first() != Some(&'('))
            || left.windows(right.len()).any(|w| w == right)
        {
            continue;
        }
        let raw = &source[cond_open + 1..cond_close - 1];
        let first = strip(&raw[..cut]);
        let second = strip(&raw[cut + 2..]);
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
        let mut text: Text = vec![];
        let ind: String = indent.iter().collect();
        let (f, s): (String, String) = (first.iter().collect(), second.iter().collect());
        text.extend(format!("if ({f}) {{\n{ind}    if ({s}) {{\n").chars());
        text.extend(body);
        text.extend(format!("{ind}    }}\n{ind}}}").chars());
        let key: Text = raw.iter().copied().filter(|c| !c.is_whitespace()).collect();
        match guards.iter_mut().find(|g| g.1 == key) {
            Some(g) => g.2.push((lstart, block_close, text)),
            None => guards.push((folds(left, right), key, vec![(lstart, block_close, text)])),
        }
    }
    // Over the limit, the ones that can differ first; otherwise in source order.
    if guards.len() > SITES {
        guards.sort_by_key(|g| !g.0);
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (_, _, mut sites) in guards.into_iter().take(SITES) {
        // From the end, so earlier places stay where they were. A guard inside another of the same kind is left.
        let mut text: Text = source.to_vec();
        let mut before = source.len();
        sites.sort_by_key(|s| std::cmp::Reverse(s.0));
        for (from, to, new) in sites {
            if to <= before {
                text.splice(from..to, new);
                before = from;
            }
        }
        result.push((FAMILY.to_string(), text));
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
    fn does_not_propagate_an_empty_conjunction_from_a_different_site() {
        for condition in ["a &&", "&& a", "a && && b", "a && /* no operand */"] {
            let src = format!("void f(int a, int b) {{\n    if (a && b) {{ g(); }}\n    if ({condition}) {{ h(); }}\n}}");
            assert!(variants(&t(&src), &t("f")).unwrap().is_empty(), "{condition}");
        }
    }

    #[test]
    fn does_not_split_a_conjunction_inside_a_lower_precedence_expression() {
        for condition in ["a && b ? c : d", "a && b, c", "a && b || c"] {
            let src = format!("void f(void) {{ if ({condition}) {{ g(); }} }}");
            assert!(variants(&t(&src), &t("f")).unwrap().is_empty(), "{condition}");
        }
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

#[cfg(test)]
mod site_tests {
    use super::*;

    #[test]
    fn guards_written_alike_share_a_child() {
        let same = "    if (a && b < 0) {\n        g();\n    }\n".repeat(4);
        let source: Text = format!("void f(int a, int b) {{\n{same}    if (c && b > 9) {{\n        h();\n    }}\n}}\n").chars().collect();
        let kids = variants(&source, &['f']).unwrap();
        assert_eq!(kids.len(), 2);
        let first: String = kids[0].1.iter().collect();
        assert_eq!(first.matches("if (a) {").count(), 4, "{first}");
        assert!(first.contains("c && b > 9"), "{first}");
    }

    #[test]
    fn at_most_five_and_the_foldable_first() {
        let mut body: String = (0..6).map(|n| format!("    if (a && p->m{n}) {{\n        g();\n    }}\n")).collect();
        body.push_str("    if (a && b) {\n        h();\n    }\n");
        let source: Text = format!("void f(int a, int b) {{\n{body}}}\n").chars().collect();
        let kids = variants(&source, &['f']).unwrap();
        assert_eq!(kids.len(), 5);
        assert!(kids[0].1.iter().collect::<String>().contains("if (b) {"));
    }
}
