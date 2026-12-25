//! value_repairs.py: small type/lifetime and addition hypotheses isolated from repair suggestions.
//! `variants(source, name)` answers `[(family, new_source)]`. `close` is the module's own helper (also public in Python).
use super::csource::{blank, find, strip, unbraced_body};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};

/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn gs(t: &[char], m: &[Option<usize>], k: usize) -> String {
    let (a, b) = g(m, k);
    t[a..b].iter().collect()
}

/// `close(text, start)` (`_python_close`, which the typed kernel answers identically): the index just past the `)` that
/// brings the depth (counted from `start`) back to 0, tested at every character (so a non-paren `start` answers
/// `start + 1`); `None` when it never does.
pub fn close(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

type Out = Vec<(String, Vec<char>)>;

/// The module's inner `add(family, edits)`: apply `(start, end, new)` edits last-first, keep a new, distinct candidate.
fn add(result: &mut Out, source: &[char], family: &str, mut edits: Vec<(usize, usize, Vec<char>)>) {
    let mut text = source.to_vec();
    edits.sort();
    for (a, b, new) in edits.into_iter().rev() {
        let mut next = text[..a].to_vec();
        next.extend(new);
        next.extend_from_slice(&text[b..]);
        text = next;
    }
    if text != source && !result.iter().any(|(_, s)| *s == text) {
        result.push((family.to_string(), text));
    }
}

fn n_of(result: &Out, family: &str) -> usize {
    result.iter().filter(|(f, _)| f == family).count()
}

/// `variants(source, name)`: `[(family, new_source)]` (families `parameter_width`, `value_lifetime`, `sum_shape`), at most 12.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = &clean[span.0..span.1];
    let Some(definition) = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*{{", esc(name))).search(region, 0) else { return vec![] };
    let opening = span.0 + definition[1].unwrap() - 1;
    let parameter_start = span.0 + g(&definition, 1).0;
    let body = &clean[opening..span.1];
    if body.contains(&'#') {
        return vec![];
    }
    let mut result: Out = vec![];

    // Narrow only ordinary integer formals with source evidence of a byte/halfword mask/store.
    let signature = &clean[parameter_start..opening];
    let param_re = re(&format!(r"\b(s32|u32|int|unsigned\s+int)\s+({IDENT})\s*(?=[,)])"));
    for param in param_re.find_all(signature).into_iter().take(6) {
        let variable = gs(signature, &param, 2);
        for bits in [16, 8] {
            let mask = if bits == 16 { "FFFF" } else { "FF" };
            let evidence = rx(&[&cs(&format!(r"\b{variable}\s*&\s*0x{mask}\b"))], IGNORECASE).search(body, 0).is_some()
                || re(&format!(r"\*\s*\(\s*[su]{bits}\s*\*\s*\)[^;{{}}=]+\s*=\s*{variable}\s*;")).search(body, 0).is_some();
            if !evidence {
                continue;
            }
            let (p0, p1) = g(&param, 1);
            for typ in [format!("u{bits}"), format!("s{bits}")] {
                add(&mut result, source, "parameter_width", vec![(parameter_start + p0, parameter_start + p1, cs(&typ))]);
            }
        }
        if n_of(&result, "parameter_width") >= 6 {
            break;
        }
    }

    // A pointer local reused only as integer bits for the rest of the function.
    let assign_re = re(&format!(r"\b({IDENT})\s*=\s*\(\s*s32\s*\*\s*\)\s*({IDENT}\s*\[\s*\d+\s*\])\s*;"));
    for m in assign_re.find_all(body).into_iter().take(4) {
        let pointer = gs(body, &m, 1);
        let (m0, m1) = g(&m, 0);
        if re(&format!(r"\bs32\s*\*\s*{pointer}\s*;")).search(&body[..m0], 0).is_none() {
            continue;
        }
        let rest = &body[m1..];
        let casts = re(&format!(r"\(\s*s32\s*\)\s*\b{pointer}\b")).find_all(rest);
        let refs = re(&format!(r"\b{pointer}\b")).find_all(rest);
        if casts.is_empty() || casts.len() != refs.len() {
            continue;
        }
        for decl in re(&format!(r"\bs32\s+({IDENT})\s*;")).find_all(&body[..m0]).into_iter().take(12) {
            let scalar = gs(body, &decl, 1);
            if re(&format!(r"\b{scalar}\b")).find_all(body).len() != 1 {
                continue;
            }
            let (v0, v1) = g(&m, 2);
            let value: String = source[opening + v0..opening + v1].iter().collect();
            let mut edits = vec![(opening + m0, opening + m1, cs(&format!("{scalar} = {value};")))];
            for c in &casts {
                let (c0, c1) = g(c, 0);
                edits.push((opening + m1 + c0, opening + m1 + c1, cs(&scalar)));
            }
            add(&mut result, source, "value_lifetime", edits);
            break;
        }
    }

    if re(r"\bvolatile\b").search(body, 0).is_none() {
        // Split an addition at depth zero, preserving the ordering of its two evaluations.
        let sum_re = re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}]+);"));
        let bad = re(&format!(r"\b{IDENT}\s*\(|\+\+|--|="));
        for m in sum_re.find_all(body).into_iter().take(20) {
            let lhs = gs(body, &m, 1);
            let (r0, r1) = g(&m, 2);
            let rhs = &body[r0..r1];
            let (mut depth, mut plus) = (0i64, None);
            for (i, &ch) in rhs.iter().enumerate() {
                depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
                if ch == '+' && depth == 0 {
                    plus = Some(i);
                    break;
                }
            }
            let Some(plus) = plus else { continue };
            if bad.search(rhs, 0).is_some() {
                continue;
            }
            let (left, right) = (strip(&rhs[..plus]), strip(&rhs[plus + 1..]));
            if left.is_empty() || right.is_empty() || re(&format!(r"\b{lhs}\b")).search(right, 0).is_some() {
                continue;
            }
            let before = &body[..m[0].unwrap()];
            let pointer = re(&format!(r"\b(?:void|char|[su](?:8|16|32))\s*\*\s*{lhs}\s*;")).search(before, 0).is_some();
            let declared = pointer
                || re(&format!(r"\b(?:s32|u32|int|unsigned\s+int)\s+{lhs}\s*;")).search(before, 0).is_some();
            if !declared {
                continue;
            }
            let (l, r): (String, String) = (left.iter().collect(), right.iter().collect());
            // (byte arithmetic for any pointer, see value_repairs.py)
            let text = if pointer {
                format!("{lhs} = (void *)({l}); {lhs} = (void *)((char *){lhs} + (s32)({r}));")
            } else {
                format!("{lhs} = {l}; {lhs} += {r};")
            };
            let (m0, m1) = g(&m, 0);
            // two statements under an unbraced `if`, `else` or loop need the braces
            let text = if unbraced_body(&clean, opening + m0) { format!("{{ {text} }}") } else { text };
            add(&mut result, source, "sum_shape", vec![(opening + m0, opening + m1, cs(&text))]);
            if n_of(&result, "sum_shape") >= 4 {
                break;
            }
        }
        // A scaled offset plus a typed load used as a call argument: commute the two operands.
        let commute = re(&format!(r"\b({IDENT})\s*\+\s*(\*\s*\(\s*(?:s32|u32|int)\s*\*\s*\)\s*\()"));
        let bad2 = re(&format!(r"\+\+|--|=|\b{IDENT}\s*\("));
        for m in commute.find_all(body).into_iter().take(4) {
            let (m0, m1) = g(&m, 0);
            let Some(end) = close(body, m1 - 1) else { continue };
            if bad2.search(&body[m1..end - 1], 0).is_some() {
                continue;
            }
            let (l0, _) = g(&m, 2);
            let load: String = source[opening + l0..opening + end].iter().collect();
            let first = gs(body, &m, 1);
            add(&mut result, source, "sum_shape", vec![(opening + m0, opening + end, cs(&format!("{load} + {first}")))]);
        }
    }
    result.truncate(12);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "value_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sum_split_under_an_unbraced_if_gets_braces() {
        let children = |line: &str| -> Vec<String> {
            let source = format!("void f(s32 b, s32 c) {{\n    s32 a;\n    {line}\n    g(a);\n}}\n");
            variants(&cs(&source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
        };
        assert!(children("a = b + c;").iter().any(|s| s.contains("\n    a = b; a += c;\n")));
        assert!(children("if (c) { a = b + c; }").iter().any(|s| s.contains("if (c) { a = b; a += c; }")));
        assert!(children("if (c)\n        a = b + c;").iter().any(|s| s.contains("if (c)\n        { a = b; a += c; }\n")));
        assert!(children("while (g(c)) a = b + c;").iter().all(|s| !s.contains(") a = b; a += c;")));
    }
}
