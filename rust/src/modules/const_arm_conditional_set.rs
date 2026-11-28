//! const_arm_conditional_set.py: a variable set to a constant and overwritten under a test, written with the constant
//! as the arm of the negated test.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, finditer, group, negate, re, rstrip, slice, slice_from, span};
use super::wave7_i_util::*;
use super::{cs, escape};

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "const_arm_conditional_set";

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

fn full(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(t, 0)
}

/// `_negated(cond)`: the condition inverted (`None`: not one this can invert). Empty answers are falsy in Python and
/// are returned as `Some(empty)` here; callers test `is_empty` where the Python tests truthiness.
pub fn negated(cond: &[char]) -> Option<Text> {
    let cond = strip(cond);
    if let Some(flipped) = negate(cond) {
        if !flipped.is_empty() {
            return Some(flipped);
        }
    }
    if full(&format!(r"!\s*\(?{IDENT}\)?"), cond).is_some() {
        let a = cond.iter().position(|&c| c != '!').unwrap_or(cond.len());
        let b = strip(&cond[a..]);
        let s = b.iter().position(|&c| c != '(' && c != ')').unwrap_or(b.len());
        let e = b.iter().rposition(|&c| c != '(' && c != ')').map_or(s, |i| i + 1);
        return Some(b[s..e.max(s)].to_vec());
    }
    if full(&format!(r"{IDENT}|\({IDENT}\)"), cond).is_some() {
        let mut out = cs("!(");
        out.extend_from_slice(cond);
        out.push(')');
        return Some(out);
    }
    None
}

/// `_arm(clean, at)`: `(start, end, statement)` of a braced or braceless arm that is one assignment, from `at`.
pub fn arm(clean: &[char], at: usize) -> Option<(usize, usize, Text)> {
    let rest = slice_from(clean, at);
    if let Some(m) = re(&format!(r"\s*\{{\s*({IDENT}\s*=\s*[^;{{}}]+;)\s*\}}")).match_at(rest, 0) {
        return Some((at + span(&m, 0).0, at + span(&m, 0).1, group(rest, &m, 1).to_vec()));
    }
    let m = re(&format!(r"\s*({IDENT}\s*=\s*[^;{{}}]+;)")).match_at(rest, 0)?;
    Some((at + span(&m, 0).0, at + span(&m, 0).1, group(rest, &m, 1).to_vec()))
}

/// `_assignment(statement)`: `(variable, expression)` or `(None, None)`.
pub fn assignment(statement: &[char]) -> (Option<Text>, Option<Text>) {
    match full(&format!(r"({IDENT})\s*=\s*([^;]+);"), statement) {
        Some(m) => (Some(group(statement, &m, 1).to_vec()), Some(strip(group(statement, &m, 2)).to_vec())),
        None => (None, None),
    }
}

fn is_number(t: &Option<Text>) -> bool {
    full(NUMBER, t.as_deref().unwrap_or(&[])).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        let Some(shut) = close_paren(clean, h1 - 1).filter(|&s| s != 0) else { continue };
        let cond = slice(clean, h1, shut - 1);
        let flipped = negated(cond);
        let then = arm(clean, shut);
        let (Some(flipped), Some(then)) = (flipped, then) else { continue };
        if flipped.is_empty() {
            continue;
        }
        let (v, expr) = assignment(&then.2);
        let rest = slice_from(clean, then.1);
        if let Some(otherwise) = re(r"\s*else\b").match_at(rest, 0) {
            // if (C) { V = E; } else { V = K; }
            let Some(a) = arm(clean, then.1 + span(&otherwise, 0).1) else { continue };
            let (v2, konst) = assignment(&a.2);
            if v2 != v || !is_number(&konst) || is_number(&expr) {
                continue;
            }
            let text = format!(
                "if ({}) {{ {} = {}; }} else {{ {} = {}; }}",
                st(&flipped),
                st(v.as_deref().unwrap()),
                st(konst.as_deref().unwrap()),
                st(v.as_deref().unwrap()),
                st(expr.as_deref().unwrap())
            );
            out.push((FAMILY.to_string(), edit(source, &[(h0, a.1, cs(&text))])));
            continue;
        }
        // V = K;  if (C) { V = E; }
        let before = rstrip(slice(clean, 0, h0));
        let prev = re(&format!(r"(({IDENT})\s*=\s*({NUMBER})\s*;)\Z")).search(before, 0);
        let Some(prev) = prev else { continue };
        if Some(group(before, &prev, 2).to_vec()) != v || is_number(&expr) {
            continue;
        }
        let tail = rstrip(&before[..span(&prev, 0).0]);
        if !matches!(tail.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let text = format!(
            "if ({}) {{ {} = {}; }} else {{ {} = {}; }}",
            st(&flipped),
            st(v.as_deref().unwrap()),
            st(group(before, &prev, 3)),
            st(v.as_deref().unwrap()),
            st(expr.as_deref().unwrap())
        );
        out.push((FAMILY.to_string(), edit(source, &[(span(&prev, 0).0, then.1, cs(&text))])));
    }
    let _ = escape;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "const_arm_conditional_set.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
