//! else_if_arm_swap.py: an `if (a < b) { A } else { B }` written with the opposite test and the arms in the other order.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, span};

type Text = Vec<char>;
const FAMILY: &str = "else_if_arm_swap";
const LIMIT: usize = 6;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn inverse(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "<" => ">=",
        "<=" => ">",
        ">" => "<=",
        ">=" => "<",
        "==" => "!=",
        _ => "==",
    }
}

fn mirror(op: &str) -> &'static str {
    match op {
        "<" => ">",
        "<=" => ">=",
        ">" => "<",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

/// `_close(text, at)`: the index of the brace that closes the one at `at`, `None` when it never does.
fn close(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for position in at..text.len() {
        depth += (text[position] == '{') as i64;
        depth -= (text[position] == '}') as i64;
        if depth == 0 {
            return Some(position);
        }
    }
    None
}

fn dedup(out: Vec<(String, Text)>) -> Vec<(String, Text)> {
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen
}

/// `variants(source, name)`: at most `LIMIT` proposals.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let side = r"[^&|!()\n;{}=<>]*(?:\([^()\n]*\)[^&|!()\n;{}=<>]*)*";
    let test = re(&format!(r"if[ \t]*\(({side}?)[ \t]*(<=|>=|==|!=|<|>)[ \t]*({side})\)[ \t]*\{{"));
    let else_arm = re(r"[ \t\n]*else[ \t\n]*\{");
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&test, clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        let first = h1 - 1;
        let Some(then_end) = close(clean, first).filter(|&e| e != 0) else { continue };
        let Some(other) = else_arm.match_at(clean, then_end + 1) else { continue };
        let second = other[1].unwrap() - 1;
        let Some(else_end) = close(clean, second) else { continue };
        let (then_body, else_body) = (&source[first + 1..then_end], &source[second + 1..else_end]);
        let (left, right) = (lstrip(rstrip(group(clean, &hit, 1))), lstrip(rstrip(group(clean, &hit, 3))));
        if left.is_empty() || right.is_empty() {
            continue;
        }
        let inv = inverse(group(clean, &hit, 2));
        let sp = |t: &[char]| t.iter().collect::<String>();
        for tests in [format!("{} {} {}", sp(left), inv, sp(right)), format!("{} {} {}", sp(right), mirror(inv), sp(left))] {
            let mut text = chars(&format!("if ({tests}) {{"));
            text.extend_from_slice(else_body);
            text.extend(chars("} else {"));
            text.extend_from_slice(then_body);
            text.push('}');
            out.push((FAMILY.to_string(), edit(source, &[(h0, else_end + 1, text)])));
            if out.len() >= LIMIT {
                return dedup(out);
            }
        }
    }
    dedup(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_if_arm_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
