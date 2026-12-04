//! Rust-only repair: a `goto` into a labelled `if` in another arm, written as that arm's own copy of the `if`.
//!
//! m2c prints `if (a) { v = X; goto L; } ... else { v = Y; L: if (v != 0) { BODY } }` when the compiler's
//! cross-jumping (jump2) merged identical tails of two arms into one. In the source each arm had its own
//! `if (...) { BODY }`; written once with a `goto`, the shared copy is laid out where m2c put it and cse loses the
//! values each arm already held (an index still in a register is loaded again), so the tails cross-jump at another
//! instruction. A 970-instruction scoring routine (SN64 GCC 2.8.1, `-O2`) had four counter arms whose "add 0x190 to
//! the score" tails were merged this way: the copies took it 2925 -> 1585, the `goto`s alone could not be routed to
//! the same layout.
//!
//! The copy is only offered when it keeps the program: past only the ends of `if`/`else` arms (and the `else` arms
//! after them), the `goto` and the end of the labelled `if` reach the same statement, and the copied `if` has no
//! labels, `case`s or `goto`s of its own. The label is dropped once no `goto` names it.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "label_if_goto_copy",
    families: &["label_if_goto_copy"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "label_if_goto_copy";
const MAX_BODY: usize = 2000;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub(super) fn close_of(clean: &[char], open: usize) -> Option<usize> {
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

pub(super) fn skip_ws(clean: &[char], mut i: usize) -> usize {
    while i < clean.len() && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn starts_word(clean: &[char], i: usize, w: &str) -> bool {
    let n = w.len();
    i + n <= clean.len()
        && s(&clean[i..i + n]) == w
        && clean.get(i + n).map_or(true, |c| !(c.is_alphanumeric() || *c == '_'))
}

/// Skip an `else` arm starting at `i` (`else { ... }` or `else if (...) { ... } [else ...]`); the index after it.
fn skip_else(clean: &[char], i: usize) -> Option<usize> {
    let mut j = skip_ws(clean, i + 4);
    if starts_word(clean, j, "if") {
        j = skip_ws(clean, j + 2);
        if clean.get(j) != Some(&'(') {
            return None;
        }
        j = skip_ws(clean, close_of(clean, j)? + 1);
    }
    if clean.get(j) != Some(&'{') {
        return None;
    }
    let mut k = close_of(clean, j)? + 1;
    let n = skip_ws(clean, k);
    if starts_word(clean, n, "else") {
        k = skip_else(clean, n)?;
    }
    Some(k)
}

/// Whether the block closing at `close` is an `if` or `else` arm (falling off it goes on after the whole `if`).
fn closes_if_arm(clean: &[char], close: usize) -> bool {
    let mut depth = 0i64;
    let mut open = None;
    for i in (0..=close).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open) = open else { return false };
    let mut k = open;
    while k > 0 && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    if k >= 4 && s(&clean[k - 4..k]) == "else" && (k == 4 || !(clean[k - 5].is_alphanumeric() || clean[k - 5] == '_')) {
        return true;
    }
    if k == 0 || clean[k - 1] != ')' {
        return false;
    }
    let mut depth = 0i64;
    let mut j = k - 1;
    loop {
        match clean[j] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        if j == 0 {
            return false;
        }
        j -= 1;
    }
    while j > 0 && clean[j - 1].is_whitespace() {
        j -= 1;
    }
    j >= 2 && s(&clean[j - 2..j]) == "if" && (j == 2 || !(clean[j - 3].is_alphanumeric() || clean[j - 3] == '_'))
}

/// Where control goes on from the end of a statement at `i`: past every `}` that closes an `if`/`else` arm (and the
/// `else` arms after it), to the next statement or the closing brace of any other block. None when unsure.
pub(super) fn landing(clean: &[char], mut i: usize, end: usize) -> Option<usize> {
    loop {
        i = skip_ws(clean, i);
        if i >= end || clean[i] != '}' || !closes_if_arm(clean, i) {
            return Some(i);
        }
        let n = skip_ws(clean, i + 1);
        if starts_word(clean, n, "else") {
            i = skip_else(clean, n)?;
        } else {
            i += 1;
        }
    }
}

fn line_start(text: &[char], at: usize) -> usize {
    text[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let head = re(r"\b([A-Za-z_]\w*)\s*:(?!:)\s*if\s*\(");
    for m in finditer(&head, clean, part.opening, part.end) {
        let (ls, le) = (m[2].unwrap(), m[3].unwrap());
        let label = s(&clean[ls..le]);
        if label == "default" || label == "case" {
            continue;
        }
        let colon = (le..clean.len()).find(|&i| clean[i] == ':').unwrap();
        let if_start = skip_ws(clean, colon + 1);
        let cond_open = m[1].unwrap() - 1;
        let Some(cond_close) = close_of(clean, cond_open) else { continue };
        let then_open = skip_ws(clean, cond_close + 1);
        if clean.get(then_open) != Some(&'{') {
            continue;
        }
        let Some(then_close) = close_of(clean, then_open) else { continue };
        let after = skip_ws(clean, then_close + 1);
        if starts_word(clean, after, "else") {
            continue;
        }
        let stmt = s(&clean[if_start..then_close + 1]);
        if stmt.len() > MAX_BODY || re(r"\bgoto\b|\bcase\b|\bdefault\b|[A-Za-z_]\w*\s*:(?!:)").search(&cs(&stmt), 0).is_some() {
            continue;
        }
        let Some(label_lands) = landing(clean, then_close + 1, part.end) else { continue };
        let goto_re = re(&format!(r"\bgoto\s+{label}\s*;"));
        let gotos: Vec<(usize, usize)> =
            finditer(&goto_re, clean, part.opening, part.end).iter().map(|g| (g[0].unwrap(), g[1].unwrap())).collect();
        if gotos.is_empty() {
            continue;
        }
        let copy = s(&source[if_start..then_close + 1]);
        let mut edits = vec![];
        for &(a, b) in &gotos {
            if landing(clean, b, part.end) != Some(label_lands) {
                continue;
            }
            edits.push((a, b, cs(&copy)));
        }
        if edits.is_empty() {
            continue;
        }
        if edits.len() == gotos.len() {
            // drop `L:` (and the line it leaves empty)
            let lstart = line_start(source, ls);
            let only_label = source[lstart..ls].iter().all(|c| *c == ' ' || *c == '\t')
                && source[colon + 1..if_start].iter().all(|c| c.is_whitespace());
            if only_label && source[colon + 1..if_start].contains(&'\n') {
                edits.push((lstart, line_start(source, if_start), vec![]));
            } else {
                edits.push((ls, colon + 1, vec![]));
            }
        }
        let cand = edit(source, &edits);
        if cand != source {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "label_if_goto_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 *p, s32 k) {\n    s32 v;\n    if (k == 1) {\n        if (p[1] != 0) {\n            v = p[2];\n            goto block;\n        }\n    } else if (k == 3) {\n        if (p[2] != 0) {\n            v = p[3];\nblock:\n            if (v != 0) {\n                p[p[6]] += 0x190;\n            }\n        }\n    }\n    g(k);\n}\n";

    #[test]
    fn copies_the_labelled_if_over_its_goto() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(!t.contains("goto"), "{t}");
        assert!(!t.contains("block:"), "{t}");
        assert_eq!(t.matches("p[p[6]] += 0x190;").count(), 2, "{t}");
        assert!(t.contains("v = p[2];\n            if (v != 0) {"), "{t}");
    }

    #[test]
    fn leaves_a_goto_whose_continuation_differs() {
        let src = "void f(s32 *p, s32 k) {\n    s32 v;\n    if (k == 1) {\n        v = p[2];\n        goto block;\n    }\n    h();\n    if (k == 3) {\n        v = p[3];\nblock:\n        if (v != 0) {\n            p[0] = 1;\n        }\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_labelled_if_with_an_else() {
        let src = "void f(s32 *p, s32 k) {\n    s32 v;\n    if (k == 1) {\n        v = 1;\n        goto block;\n    } else {\n        v = 2;\nblock:\n        if (v != 0) {\n            p[0] = 1;\n        } else {\n            p[0] = 2;\n        }\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
