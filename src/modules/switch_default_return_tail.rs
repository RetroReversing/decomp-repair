//! Rust-only repair: a `switch` whose `default:` returns one value and whose end returns another, written the other way
//! round: every `break;` returns the end's value, `default:` goes, and the end returns the default's value.
//!
//! m2c writes a dispatcher that returns 1 for an unknown command and 0 otherwise as
//! `switch (c) { case A: ...; break; case B: ...; return 0; default: return 1; } return 0;`. GCC emits a `break;` as a
//! jump to the code after the switch, so every finished case shares that one `return 0` block, and jump.c's
//! cross-jumping then merges the cases' tails onto it: a guard that fails inside a case jumps straight to the epilogue
//! with `move $v0, $zero` stolen into its delay slot. When the original returned 0 in each case and 1 after the switch,
//! each case keeps its own `v0 = 0; j epilogue` tail, the failed guard shares the tail of the case laid out after it, and
//! reorg fills the guard's slot from its fall-through instead. The rewrite also offers, as one combined child, the same
//! switch with the returns it made redundant removed: `if (x) { ...; return 0; } return 0;` inside the switch becomes
//! `if (x) { ...; } return 0;` (only inside the switch, which holds no loop, so the `}` closes an `if` or a block).
//!
//! Case: an SN GCC 2.8.1 -O2 N64 event handler (51 instructions, a bowling game) with a nested guard in its first case:
//! 210 -> 10 for the switch alone (the guard's branch still reached the first case's tail), 0 with the inner returns
//! removed. Neither half moves the score from the m2c form by itself (210 and 210).
//!
//! Offered only for a switch with no nested loop, switch or `continue`, a `default:` whose arm is just `return K;` (a
//! name or a number) not reached by falling through, and a `return R;` right after the switch with R a name or a number.
use super::aero_text::match_close;
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_default_return_tail",
    families: &["switch_default_return_tail"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_default_return_tail";

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `t[i..]` starts with the word `w` (word boundaries on both sides).
fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let n = w.chars().count();
    i + n <= t.len()
        && t[i..i + n].iter().copied().eq(w.chars())
        && (i == 0 || !ident(t[i - 1]))
        && (i + n == t.len() || !ident(t[i + n]))
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// `return X;` at `i`: (X, the index just past `;`), X a name or a number.
fn simple_return(t: &[char], i: usize) -> Option<(String, usize)> {
    if !word_at(t, i, "return") {
        return None;
    }
    let a = skip_ws(t, i + 6);
    let mut b = a;
    if b < t.len() && t[b] == '-' {
        b += 1;
    }
    while b < t.len() && ident(t[b]) {
        b += 1;
    }
    let value: String = t[a..b].iter().collect();
    let semi = skip_ws(t, b);
    (b > a && value != "-" && semi < t.len() && t[semi] == ';').then(|| (value, semi + 1))
}

/// The start of the line holding `i` (the index after the previous newline).
fn line_start(t: &[char], i: usize) -> usize {
    t[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// The index just past the newline that ends the line holding `i` (or `i` when no newline follows).
fn line_end(t: &[char], i: usize) -> usize {
    t[i..].iter().position(|&c| c == '\n').map_or(i, |p| i + p + 1)
}

/// The switch at `kw` (`switch` keyword): (body `{`, body `}`).
fn switch_body(t: &[char], kw: usize) -> Option<(usize, usize)> {
    let paren = skip_ws(t, kw + 6);
    if paren >= t.len() || t[paren] != '(' {
        return None;
    }
    let open = skip_ws(t, match_close(t, paren)? + 1);
    if open >= t.len() || t[open] != '{' {
        return None;
    }
    Some((open, match_close(t, open)?))
}

/// The text with `return R;` that is followed (past one `}`) by the same `return R;` removed, inside `(from, to)`.
fn collapse(t: &[char], from: usize, mut to: usize, value: &str) -> Vec<char> {
    let mut t = t.to_vec();
    let mut i = from;
    while i < to {
        if let Some((v, after)) = simple_return(&t, i) {
            let close = skip_ws(&t, after);
            if v == value && close < to && t[close] == '}' {
                let next = skip_ws(&t, close + 1);
                if matches!(simple_return(&t, next), Some((w, _)) if w == value) {
                    let (a, b) = (line_start(&t, i), line_end(&t, after));
                    if t[a..i].iter().all(|c| c.is_whitespace()) && b <= close {
                        t.drain(a..b);
                        to -= b - a;
                        i = from;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    t
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let mut kw = part.opening + 1;
    while kw < part.end {
        if !word_at(clean, kw, "switch") {
            kw += 1;
            continue;
        }
        let here = kw;
        kw += 6;
        let Some((open, close)) = switch_body(clean, here) else { continue };
        // the end's `return R;`
        let after = skip_ws(clean, close + 1);
        let Some((end_value, end_after)) = simple_return(clean, after) else { continue };
        let body = &clean[open + 1..close];
        let nested = (0..body.len()).any(|i| ["for", "while", "do", "switch", "continue"].iter().any(|w| word_at(body, i, w)));
        if nested {
            continue;
        }
        // `default: return K;`, the arm ending at the next `case` or the switch's `}`
        let mut defaults = (open + 1..close).filter(|&i| word_at(clean, i, "default"));
        let (Some(d), None) = (defaults.next(), defaults.next()) else { continue };
        let colon = skip_ws(clean, d + 7);
        if colon >= close || clean[colon] != ':' {
            continue;
        }
        let Some((default_value, default_after)) = simple_return(clean, skip_ws(clean, colon + 1)) else { continue };
        let next = skip_ws(clean, default_after);
        if !(next == close || word_at(clean, next, "case")) || default_value == end_value {
            continue;
        }
        // not reached by falling through: the switch's `{` or a `break;`/`return ...;`/`goto ...;` before it
        let before: String = clean[open..d].iter().collect::<String>().trim_end().to_string();
        let last_stmt = before.rsplit(|c| c == ';' || c == '{' || c == '}' || c == ':').nth(1).unwrap_or("").trim().to_string();
        let falls = !(before.ends_with('{') && before.len() == 1
            || before.ends_with(';') && ["break", "return", "goto"].iter().any(|w| last_stmt.starts_with(w)));
        if falls {
            continue;
        }
        // the edits, on the source (clean has the same length)
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut i = open + 1;
        while i < close {
            if word_at(clean, i, "break") {
                let semi = skip_ws(clean, i + 5);
                if semi < close && clean[semi] == ';' {
                    edits.push((i, semi + 1, cs(&format!("return {end_value};"))));
                    i = semi + 1;
                    continue;
                }
            }
            i += 1;
        }
        let (a, b) = (line_start(clean, d), line_end(clean, default_after));
        let (a, b) = if clean[a..d].iter().all(|c| c.is_whitespace()) && b <= next { (a, b) } else { (d, default_after) };
        edits.push((a, b, vec![]));
        edits.push((after, end_after, cs(&format!("return {default_value};"))));
        edits.sort_by_key(|e| e.0);
        let mut text: Vec<char> = vec![];
        let mut at = 0;
        for (s, e, r) in &edits {
            text.extend_from_slice(&source[at..*s]);
            text.extend_from_slice(r);
            at = *e;
        }
        text.extend_from_slice(&source[at..]);
        out.push((cs(FAMILY), text.clone()));
        // the combined child: the returns the rewrite made redundant, removed inside the switch
        let new_clean = blank(&text);
        if let Some((o2, c2)) = switch_body(&new_clean, here) {
            let collapsed = collapse(&text, o2 + 1, c2, &end_value);
            if collapsed != text {
                out.push((cs(FAMILY), collapsed));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_default_return_tail.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "s32 f(void *a, s32 c) {\n    switch (c) {\n    case 1:\n        if (x != 0) {\n            if ((p == NULL) || (p() != 0)) {\n                g(1);\n                return 0;\n            }\n            break;\n        }\n        return 0;\n    case 2:\n        h(a);\n        break;\n    case 3:\n        k(a);\n        return 0;\n    default:\n        return 1;\n    }\n    return 0;\n}\n";

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn breaks_return_the_end_value_and_the_end_returns_the_default() {
        let v = all(SRC);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0], "s32 f(void *a, s32 c) {\n    switch (c) {\n    case 1:\n        if (x != 0) {\n            if ((p == NULL) || (p() != 0)) {\n                g(1);\n                return 0;\n            }\n            return 0;\n        }\n        return 0;\n    case 2:\n        h(a);\n        return 0;\n    case 3:\n        k(a);\n        return 0;\n    }\n    return 1;\n}\n");
    }

    #[test]
    fn the_combined_child_drops_the_redundant_returns() {
        let v = all(SRC);
        assert_eq!(v[1], "s32 f(void *a, s32 c) {\n    switch (c) {\n    case 1:\n        if (x != 0) {\n            if ((p == NULL) || (p() != 0)) {\n                g(1);\n            }\n        }\n        return 0;\n    case 2:\n        h(a);\n        return 0;\n    case 3:\n        k(a);\n        return 0;\n    }\n    return 1;\n}\n");
    }

    #[test]
    fn leaves_loops_fallthrough_defaults_and_equal_values() {
        assert!(all(&SRC.replace("h(a);\n        break;", "while (h(a)) { }\n        break;")).is_empty());
        assert!(all(&SRC.replace("k(a);\n        return 0;", "k(a);")).is_empty());
        assert!(all(&SRC.replace("default:\n        return 1;", "default:\n        return 0;")).is_empty());
        assert!(all(&SRC.replace("    return 0;\n}\n", "    return g(0);\n}\n")).is_empty());
    }
}
