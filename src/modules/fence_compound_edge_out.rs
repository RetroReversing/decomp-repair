//! Rust-only repair: the first (or last) statement of a one-shot `do { ... } while (0);` fence moved out of it when
//! that statement is a compound one (an `if`/`else` chain, a loop, a `switch` or a nested block).
//!
//! A `do { } while (0)` puts loop notes around its body, and GCC 2.7.2's first scheduler (`sched.c`) makes the insn
//! after a loop note depend on every insn before it. So a fence that opens one statement too early pins the first
//! insn of its body below everything above it: in an SN GCC 2.7.2 `-O2` camera updater (518 instructions, a trail
//! ring buffer written then its index wrapped) the fence opened at `if (idx >= 100) idx = 0;`, which kept the
//! wrap test's `slti` below the trail's third store, where the target computes it right after the index's store.
//! Opening the fence one statement later (the `if` outside it, the rest and the fence's end where they were) put the
//! `slti` in place (165 -> 105). `fence_edge_move` only moves a plain expression statement across a fence edge, so
//! no child reached this. This is one function's evidence; the dependence rule is read from `sched.c`.
//!
//! Each child moves the fence's first statement out above it (`fence_compound_edge_out`), or its last statement out
//! below it, when that statement is compound and the fence's body holds at least one more statement. A fence whose
//! body has a `break`, `continue`, `case` or label that could bind to it is left alone.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, rstrip, slice};
use super::statement_scope_weight::{breaks_out, statement_end};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fence_compound_edge_out",
    families: &["fence_compound_edge_out"],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fence_compound_edge_out";
const LIMIT: usize = 24;

type Text = Vec<char>;

/// The first non-whitespace position in `clean[at..stop]`.
fn solid(clean: &[char], at: usize, stop: usize) -> Option<usize> {
    (at..stop.min(clean.len())).find(|&i| !clean[i].is_whitespace())
}

/// The statements of `clean[at..stop]`, or `None` when one cannot be delimited.
fn statements(clean: &[char], mut at: usize, stop: usize) -> Option<Vec<(usize, usize)>> {
    let mut found = vec![];
    loop {
        let Some(hit) = solid(clean, at, stop) else { return Some(found) };
        match statement_end(clean, hit, stop).ok()? {
            Some(end) if end > hit && end <= stop => {
                found.push((hit, end));
                at = end;
            }
            _ => return None,
        }
    }
}

/// A compound statement: an `if`, a loop, a `switch` or a nested block (not a declaration, label or jump).
fn compound(clean: &[char], start: usize, end: usize) -> bool {
    let text = strip(slice(clean, start, end));
    if text.first() == Some(&'{') {
        return text.last() == Some(&'}');
    }
    re(r"(?:if|for|while|switch)\s*\(").match_at(text, 0).is_some() && text.last() == Some(&'}')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let latch_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&re(r"\bdo\s*\{"), clean, part.opening, part.end) {
        let (begin, opening) = (hit[0].unwrap(), hit[1].unwrap() - 1);
        let Some(shut) = close(clean, opening, '{', '}').filter(|&s| s != 0) else { continue };
        let Some(latch) = latch_re.match_at(clean, shut) else { continue };
        let (last, stop) = (shut - 1, latch[1].unwrap());
        let Some(body) = statements(clean, opening + 1, last) else { continue };
        if body.len() < 2 || breaks_out(slice(clean, opening + 1, last)).unwrap_or(true) {
            continue;
        }
        let src = |a: usize, b: usize| slice(source, a, b).to_vec();
        // Indentation of the line the fence starts on, so the moved statement reads as its own line.
        let line_start = clean[..begin].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = clean[line_start..begin].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let (first, tail_stmt) = (body[0], body[body.len() - 1]);
        if compound(clean, first.0, first.1) {
            let mut text = src(0, begin);
            text.extend(src(first.0, first.1));
            text.push('\n');
            text.extend(indent.iter());
            text.extend(src(begin, opening + 1));
            text.push(' ');
            text.extend(src(body[1].0, source.len()));
            out.push((cs(FAMILY), text));
        }
        if compound(clean, tail_stmt.0, tail_stmt.1) {
            let mut text = src(0, opening + 1);
            text.extend(rstrip(&src(opening + 1, tail_stmt.0)).iter());
            text.push(' ');
            text.extend(src(last, stop));
            text.push('\n');
            text.extend(indent.iter());
            text.extend(src(tail_stmt.0, tail_stmt.1));
            text.extend(src(stop, source.len()));
            out.push((cs(FAMILY), text));
        }
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_compound_edge_out.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_a_leading_if_out_of_the_fence() {
        let src = "void f(void) {\n    g++;\n    do { if (g >= 100) {\n        g = 0;\n    }\n    h = g + k;\n    p = h; } while (0);\n    q = 1;\n}\n";
        let got = run(src);
        let want = "void f(void) {\n    g++;\n    if (g >= 100) {\n        g = 0;\n    }\n    do { h = g + k;\n    p = h; } while (0);\n    q = 1;\n}\n";
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn moves_a_trailing_if_out_of_the_fence() {
        let src = "void f(void) {\n    do { h = g + k;\n    if (h >= 100) {\n        h -= 100;\n    } } while (0);\n    q = h;\n}\n";
        let got = run(src);
        let want = "void f(void) {\n    do { h = g + k; } while (0);\n    if (h >= 100) {\n        h -= 100;\n    }\n    q = h;\n}\n";
        assert!(got.iter().any(|t| t == want), "{got:#?}");
    }

    #[test]
    fn leaves_plain_edges_and_lone_statements_alone() {
        // Plain edges are fence_edge_move's; a one-statement body would leave an empty fence.
        assert!(run("void f(void) {\n    do { a = 1;\n    b = 2; } while (0);\n}\n").is_empty());
        assert!(run("void f(void) {\n    do { if (a) {\n        b = 2;\n    } } while (0);\n}\n").is_empty());
    }

    #[test]
    fn leaves_a_fence_a_break_binds_to() {
        assert!(run("void f(void) {\n    do { if (a) {\n        break;\n    }\n    b = 2; } while (0);\n}\n").is_empty());
    }
}
