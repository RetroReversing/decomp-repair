//! Rust-only repair: a `goto` from one arm into the other arm's tail, written as one `||` test.
//!
//! ```text
//! if (p == NULL) {                    if (p != NULL || c) {
//!     if (c) { S; goto L; }               if (p != NULL) { BODY }
//! } else {                       ->       else { S; }
//!     BODY                                TAIL
//! L:  TAIL                            }
//! }
//! ```
//!
//! m2c draws this when the game's test was `A || B` and the two paths shared their tail. The target places `S` after
//! `BODY`, which only the nested form does: an N64 sports game's status drawer (SN GCC 2.8.1) went from 970 to 240 by
//! this edit alone. A rule cannot say it, as `BODY` holds nested braces. The mirrored form (`if (p != NULL) { BODY;
//! L: TAIL } else { if (c) { S; goto L; } }`) is read too.
//!
//! The first test is evaluated twice, so it may hold no call or write, and `L` may have no other `goto`.
use super::arm_flow_kit::{has_label, keyword_at, line_indent, matching, skip_ws, units, word_at};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "goto_into_else_arm";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// The test that is true when `test` is false.
fn negate(test: &str) -> String {
    let test = test.trim();
    let top: Vec<char> = test.chars().collect();
    let (mut depth, mut found) = (0i32, vec![]);
    for (i, &c) in top.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' | '!' if depth == 0 && top.get(i + 1) == Some(&'=') => found.push((i, c)),
            '&' | '|' | '?' if depth == 0 => return format!("!({test})"),
            _ => {}
        }
    }
    if let [(i, c)] = found[..] {
        let flipped = if c == '=' { "!=" } else { "==" };
        let head: String = top[..i].iter().collect();
        let tail: String = top[i + 2..].iter().collect();
        return format!("{head}{flipped}{tail}");
    }
    if let Some(rest) = test.strip_prefix('!') {
        if rest.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return rest.to_string();
        }
    }
    if test.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return format!("!{test}");
    }
    format!("!({test})")
}

/// The body between a block's braces, without the blank lines at its ends, moved by `from` -> `to` indentation.
fn moved(source: &[char], lo: usize, hi: usize, from: &str, to: &str) -> String {
    let text: String = source[lo..hi].iter().collect();
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines
        .iter()
        .map(|l| match l.strip_prefix(from) {
            Some(rest) if !l.trim().is_empty() => format!("{to}{rest}\n"),
            _ => format!("{l}\n"),
        })
        .collect()
}

/// The arm that is one `if (C) { S...; goto L; }`: its test's brackets, its braces, the `goto` and `L`.
struct Jump {
    cond: (usize, usize),
    braces: (usize, usize),
    goto: usize,
    label: String,
}

fn jump(clean: &[char], open: usize, close: usize) -> Option<Jump> {
    let list = units(clean, open + 1, close)?;
    let [(a, b)] = list[..] else { return None };
    if !keyword_at(clean, a, "if") {
        return None;
    }
    let p = skip_ws(clean, a + 2);
    let cond = matching(clean, p)?;
    let brace = skip_ws(clean, cond + 1);
    if clean.get(brace) != Some(&'{') || matching(clean, brace) != Some(b - 1) {
        return None;
    }
    let inner = units(clean, brace + 1, b - 1)?;
    let &(g, e) = inner.last()?;
    if word_at(clean, g) != "goto" || has_label(clean, brace + 1, b - 1) {
        return None;
    }
    let label: String = clean[g + 4..e - 1].iter().collect::<String>().trim().to_string();
    Some(Jump { cond: (p, cond), braces: (brace, b - 1), goto: g, label })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let else_before = re(r"\belse\s*$");
    let mut out = vec![];
    for m in finditer(&re(r"(?<![\w.])if\s*\("), clean, lo, hi) {
        let start = m[0].unwrap();
        if else_before.search(&clean[..start], 0).is_some() {
            continue;
        }
        let p = skip_ws(clean, start + 2);
        let Some(cond) = matching(clean, p) else { continue };
        let open1 = skip_ws(clean, cond + 1);
        if clean.get(open1) != Some(&'{') {
            continue;
        }
        let Some(close1) = matching(clean, open1) else { continue };
        let kw = skip_ws(clean, close1 + 1);
        if !keyword_at(clean, kw, "else") {
            continue;
        }
        let open2 = skip_ws(clean, kw + 4);
        if clean.get(open2) != Some(&'{') {
            continue;
        }
        let Some(close2) = matching(clean, open2) else { continue };
        let test: String = clean[p + 1..cond].iter().collect();
        if re(r"[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=!<>])=(?!=)").search(&cs(&test), 0).is_some() {
            continue;
        }
        let real: String = source[p + 1..cond].iter().collect();
        for (mine, other, first) in [((open1, close1), (open2, close2), true), ((open2, close2), (open1, close1), false)] {
            let Some(found) = jump(clean, mine.0, mine.1) else { continue };
            let Some(list) = units(clean, other.0 + 1, other.1) else { continue };
            let label: String = format!("{}:", found.label);
            let Some(at) = list.iter().position(|&(a, b)| clean[a..b].iter().filter(|c| !c.is_whitespace()).collect::<String>() == label) else {
                continue;
            };
            if finditer(&re(&format!(r"\bgoto\s+{}\s*;", found.label)), clean, lo, hi).len() != 1 {
                continue;
            }
            // the arm that keeps the value of the first test, and what that value is
            let holds = if first { negate(&real) } else { real.trim().to_string() };
            let inner_test: String = source[found.cond.0 + 1..found.cond.1].iter().collect();
            let inner_test = if re(r"\|\||&&|\?").search(&cs(&inner_test), 0).is_some() {
                format!("({})", inner_test.trim())
            } else {
                inner_test.trim().to_string()
            };
            let indent: String = line_indent(source, start).into_iter().collect();
            let body_indent: String = line_indent(source, list[0].0).into_iter().collect();
            let step = body_indent.strip_prefix(&indent).filter(|s| !s.is_empty()).unwrap_or("    ").to_string();
            let one = format!("{indent}{step}");
            let two = format!("{one}{step}");
            let (label_start, label_end) = list[at];
            let body = moved(source, other.0 + 1, label_start, &body_indent, &two);
            let tail = moved(source, label_end, other.1, &body_indent, &one);
            let jumped_indent: String = line_indent(source, skip_ws(clean, found.braces.0 + 1)).into_iter().collect();
            let jumped = moved(source, found.braces.0 + 1, found.goto, &jumped_indent, &two);
            let other_arm = if jumped.trim().is_empty() { String::new() } else { format!(" else {{\n{jumped}{one}}}") };
            let text = format!(
                "if ({holds} || {inner_test}) {{\n{one}if ({holds}) {{\n{body}{one}}}{other_arm}\n{tail}{indent}}}"
            );
            let edits: Vec<Edit> = vec![(start, close2 + 1, cs(&text))];
            out.push((cs(FAMILY), edit(source, &edits)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_into_else_arm.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn joins_the_two_tests_and_nests_the_first() {
        let source = "void f(void) {\n    if (p == NULL) {\n        if (c != 0) {\n            g(1);\n            goto end;\n        }\n    } else {\n        h(p);\n        if (q) {\n            h(q);\n        }\nend:\n        k();\n    }\n}\n";
        assert_eq!(
            texts(source),
            vec!["void f(void) {\n    if (p != NULL || c != 0) {\n        if (p != NULL) {\n            h(p);\n            if (q) {\n                h(q);\n            }\n        } else {\n            g(1);\n        }\n        k();\n    }\n}\n"]
        );
    }

    #[test]
    fn leaves_a_label_with_another_goto_and_a_test_with_a_call() {
        assert!(texts("void f(void) {\n    goto end;\n    if (p == 0) {\n        if (c) {\n            goto end;\n        }\n    } else {\nend:\n        k();\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (g() == 0) {\n        if (c) {\n            goto end;\n        }\n    } else {\nend:\n        k();\n    }\n}\n").is_empty());
    }
}
