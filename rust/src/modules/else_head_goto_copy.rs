//! Rust-only repair: m2c's `goto` into the head of an `else` arm, written as the copy of that arm the source had.
//!
//! m2c prints `if (c) { ...; if (ok) { goto L; } } else { L: BODY }` when the compiler's cross-jumping (jump2, after
//! register allocation) merged two copies of BODY, one in each path, into one. Before that merge each copy sat in its
//! own extended basic block, so cse kept the values the code before it had in registers (an address already in a
//! pseudo stays shared instead of becoming a single-use constant), and every use of BODY's locals counted twice in
//! the allocation priorities. A 537-instruction collision response (SN64 GCC 2.8.1, `-O2 -mfp32`) went 2844 -> 0 by
//! writing BODY at each `goto` and the response arm first: `if (!a || !b) { R } else { BODY }` became
//! `if (a && b) { BODY } else { R'; }`. Two children: the copy alone, and the copy with the arms swapped. The swap is
//! also its own family, `or_not_arm_swap` (`if (!(a) || !(b)) { A } else { B }` as `if (a && b) { B } else { A }`),
//! so a chain that took the copy first (a later edit made the swap pay) can still reach it.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "else_head_goto_copy",
    families: &["else_head_goto_copy", "or_not_arm_swap"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "else_head_goto_copy";
const MAX_BODY: usize = 4000;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// Index of the bracket that closes the one at `open` (in comment- and string-blanked text).
fn close_of(clean: &[char], open: usize) -> Option<usize> {
    let (o, c) = match clean.get(open)? {
        '{' => ('{', '}'),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    for (i, &ch) in clean.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Index of the bracket that opens the one closing at `close`.
fn open_of(clean: &[char], close: usize) -> Option<usize> {
    let (o, c) = match clean.get(close)? {
        '}' => ('{', '}'),
        ')' => ('(', ')'),
        _ => return None,
    };
    let mut depth = 0i64;
    let mut i = close as i64;
    while i >= 0 {
        let ch = clean[i as usize];
        if ch == c {
            depth += 1;
        } else if ch == o {
            depth -= 1;
            if depth == 0 {
                return Some(i as usize);
            }
        }
        i -= 1;
    }
    None
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn indent_at(text: &[char], at: usize) -> Text {
    text[line_start(text, at)..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `body`'s lines with their common indentation replaced by `indent` (blank lines dropped).
fn reindent(body: &str, indent: &str) -> String {
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    let common = lines.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    lines.iter().map(|l| format!("{indent}{}", &l[common.min(l.len() - l.trim_start().len())..])).collect::<Vec<_>>().join("\n")
}

/// Split `cond` at its top-level `||` (None when it has none).
fn or_terms(cond: &str) -> Vec<String> {
    let chars: Vec<char> = cond.chars().collect();
    let (mut depth, mut start, mut out) = (0i64, 0usize, vec![]);
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '|' if depth == 0 && chars.get(i + 1) == Some(&'|') => {
                out.push(chars[start..i].iter().collect::<String>().trim().to_string());
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(chars[start..].iter().collect::<String>().trim().to_string());
    out
}

/// The condition that holds when `cond` does not: De Morgan over `!(a) || !(b)`, else `!(cond)`.
fn negate(cond: &str) -> String {
    let terms = or_terms(cond);
    let inner: Option<Vec<String>> = terms
        .iter()
        .map(|t| {
            let t = t.trim();
            let chars: Vec<char> = t.chars().collect();
            if t.starts_with("!(") && close_of(&chars, 1) == Some(chars.len() - 1) {
                Some(t[2..t.len() - 1].trim().to_string())
            } else {
                None
            }
        })
        .collect();
    match inner {
        Some(parts) if !parts.is_empty() => parts.join(" && "),
        _ => format!("!({})", cond.trim()),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out = goto_copies(source, name);
    out.extend(arm_swaps(source, name));
    out
}

fn goto_copies(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let head = re(r"\}\s*else\s*\{\s*([A-Za-z_]\w*)\s*:(?!:)");
    for m in finditer(&head, clean, part.opening, part.end) {
        let then_close = m[0].unwrap();
        let Some(else_open) = (then_close + 1..m[1].unwrap()).find(|&i| clean[i] == '{') else { continue };
        let (ls, le) = (m[2].unwrap(), m[3].unwrap());
        let label = s(&clean[ls..le]);
        if label == "default" || label == "case" {
            continue;
        }
        let Some(else_close) = close_of(clean, else_open) else { continue };
        // label's colon, then BODY up to the else arm's close
        let Some(colon) = (le..else_close).find(|&i| clean[i] == ':') else { continue };
        let body_clean = &clean[colon + 1..else_close];
        let body = s(&source[colon + 1..else_close]);
        if body.len() > MAX_BODY || body.trim().is_empty() {
            continue;
        }
        let body_text = s(body_clean);
        if re(r"\bgoto\b|\bcase\b|\bdefault\b|\breturn\b|^\s*[A-Za-z_]\w*\s*:(?!:)").search(&cs(&body_text), 0).is_some() {
            continue;
        }
        let Some(then_open) = open_of(clean, then_close) else { continue };
        // `if (COND)` just before the then-arm
        let mut k = then_open;
        while k > 0 && clean[k - 1].is_whitespace() {
            k -= 1;
        }
        if k == 0 || clean[k - 1] != ')' {
            continue;
        }
        let Some(cond_open) = open_of(clean, k - 1) else { continue };
        let mut j = cond_open;
        while j > 0 && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        if j < 2 || s(&clean[j - 2..j]) != "if" || (j > 2 && (clean[j - 3].is_alphanumeric() || clean[j - 3] == '_')) {
            continue;
        }
        let if_start = j - 2;
        // `else if` chains keep their shape
        let before: String = s(&clean[line_start(clean, if_start)..if_start]);
        if before.trim_end().ends_with("else") {
            continue;
        }
        let cond = s(&source[cond_open + 1..k - 1]);
        // every goto to the label lies in the then-arm
        let goto_re = re(&format!(r"\bgoto\s+{label}\s*;"));
        let all: Vec<(usize, usize)> = finditer(&goto_re, clean, part.opening, part.end).iter().map(|g| (g[0].unwrap(), g[1].unwrap())).collect();
        if all.is_empty() || all.iter().any(|&(a, _)| a < then_open || a > then_close) {
            continue;
        }
        let mut edits = vec![];
        for &(a, b) in &all {
            let ind = s(&indent_at(source, a));
            let at_line_start = source[line_start(source, a)..a].iter().all(|c| *c == ' ' || *c == '\t');
            let copy = reindent(&body, &ind);
            let copy = if at_line_start { copy.trim_start().to_string() } else { format!("\n{copy}\n{ind}") };
            edits.push((a, b, cs(&copy)));
        }
        // drop `L:` from the else arm
        edits.push((ls, colon + 1, vec![]));
        let copied = edit(source, &edits);
        if copied != source && seen.insert(copied.clone()) {
            out.push((cs(FAMILY), copied.clone()));
        }
        // the arms swapped: `if (!COND) { BODY } else { THEN' }`
        let mut then_edits = vec![];
        for &(a, b) in &all {
            let ind = s(&indent_at(source, a));
            let at_line_start = source[line_start(source, a)..a].iter().all(|c| *c == ' ' || *c == '\t');
            let copy = reindent(&body, &ind);
            let copy = if at_line_start { copy.trim_start().to_string() } else { format!("\n{copy}\n{ind}") };
            then_edits.push((a - (then_open + 1), b - (then_open + 1), cs(&copy)));
        }
        let then_text = edit(&source[then_open + 1..then_close], &then_edits);
        let else_text = s(&source[colon + 1..else_close]);
        let arm_ind = s(&indent_at(source, if_start));
        let mut swapped = s(&source[..if_start]);
        swapped.push_str(&format!("if ({}) {{", negate(&cond)));
        swapped.push_str(&format!("\n{}\n{arm_ind}}} else {{", reindent(&else_text, &format!("{arm_ind}    "))));
        swapped.push_str(&s(&then_text).trim_end().to_string());
        swapped.push_str(&format!("\n{arm_ind}}}"));
        swapped.push_str(&s(&source[else_close + 1..]));
        let swapped = cs(&swapped);
        if swapped != source && seen.insert(swapped.clone()) {
            out.push((cs(FAMILY), swapped));
        }
    }
    out
}

/// `or_not_arm_swap`: `if (!(a) || !(b)) { A } else { B }` written as `if (a && b) { B } else { A }`.
pub fn arm_swaps(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let head = re(r"\bif\s*\(");
    for m in finditer(&head, clean, part.opening, part.end) {
        let if_start = m[0].unwrap();
        let before: String = s(&clean[line_start(clean, if_start)..if_start]);
        if before.trim_end().ends_with("else") {
            continue;
        }
        let cond_open = m[1].unwrap() - 1;
        let Some(cond_close) = close_of(clean, cond_open) else { continue };
        let cond = s(&source[cond_open + 1..cond_close]);
        let terms = or_terms(&cond);
        if terms.len() < 2 || !terms.iter().all(|t| t.starts_with("!(")) {
            continue;
        }
        let Some(then_open) = (cond_close + 1..clean.len()).find(|&i| !clean[i].is_whitespace()) else { continue };
        if clean[then_open] != '{' {
            continue;
        }
        let Some(then_close) = close_of(clean, then_open) else { continue };
        let rest = s(&clean[then_close + 1..clean.len().min(then_close + 64)]);
        let trimmed = rest.trim_start();
        if !trimmed.starts_with("else") || trimmed[4..].trim_start().starts_with("if") {
            continue;
        }
        let Some(else_open) = (then_close + 1..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if !s(&clean[then_close + 1..else_open]).trim().eq("else") {
            continue;
        }
        let Some(else_close) = close_of(clean, else_open) else { continue };
        let neg = negate(&cond);
        if neg.starts_with("!(") {
            continue;
        }
        let ind = s(&indent_at(source, if_start));
        let text = format!(
            "if ({neg}) {{{}\n{ind}}} else {{{}\n{ind}}}",
            s(&source[else_open + 1..else_close]).trim_end(),
            s(&source[then_open + 1..then_close]).trim_end()
        );
        let cand = edit(source, &[(if_start, else_close + 1, cs(&text))]);
        if cand != source {
            out.push((cs("or_not_arm_swap"), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_head_goto_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(f32 a, f32 b, f32 *v) {\n    if (!(a >= 0.0f) || !(b >= 0.0f)) {\n        b = g(a);\n        if (b >= 0.0f) {\n            goto hit;\n        }\n    } else {\n    hit:\n        v[0] = a;\n        h(v);\n    }\n}\n";

    #[test]
    fn copies_the_else_arm_over_its_goto() {
        let res = variants(&cs(SRC), &cs("f"));
        let first = s(&res[0].1);
        assert!(!first.contains("goto"), "{first}");
        assert!(!first.contains("hit:"), "{first}");
        assert_eq!(first.matches("h(v);").count(), 2, "{first}");
    }

    #[test]
    fn swaps_the_arms_with_the_negated_test() {
        let res: Vec<_> = variants(&cs(SRC), &cs("f")).into_iter().filter(|(f, _)| s(f) == FAMILY).collect();
        assert_eq!(res.len(), 2);
        let swapped = s(&res[1].1);
        assert!(swapped.contains("if (a >= 0.0f && b >= 0.0f) {\n        v[0] = a;\n        h(v);\n    } else {"), "{swapped}");
        assert!(swapped.contains("if (b >= 0.0f) {\n            v[0] = a;\n            h(v);\n        }"), "{swapped}");
        assert!(!swapped.contains("goto"), "{swapped}");
    }

    #[test]
    fn leaves_a_label_with_a_goto_outside_the_arm() {
        let src = "void f(s32 a, s32 *v) {\n    if (a) {\n        goto hit;\n    } else {\n    hit:\n        v[0] = a;\n    }\n    if (v[1]) {\n        goto hit;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn swaps_a_copied_or_not_test() {
        let src = "void f(f32 a, f32 b, f32 *v) {\n    if (!(a >= 0.0f) || !(b >= 0.0f)) {\n        b = g(a);\n    } else {\n        h(v);\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        assert_eq!(s(&res[0].0), "or_not_arm_swap");
        assert!(s(&res[0].1).contains("if (a >= 0.0f && b >= 0.0f) {\n        h(v);\n    } else {\n        b = g(a);\n    }"), "{}", s(&res[0].1));
    }

    #[test]
    fn negates_a_plain_condition() {
        assert_eq!(negate("x == 1"), "!(x == 1)");
        assert_eq!(negate("!(a) || !(b > c)"), "a && b > c");
    }
}
