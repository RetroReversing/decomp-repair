//! Rust-only repair: a float literal written many times held in one new local, every use at once.
//!
//! When the target loads a constant once into a saved register, clamps with it and reuses it for every later
//! `1.0f - x`, the source kept it in a variable; written as literals the compiler loads or recomputes it per use and
//! allocates differently. The last `1.0f - x` may also overwrite the variable (`k -= x;` before a branch, the use
//! then reading `k`). Case: an N64 vehicle update under KMC GCC 2.7.2 -g, 797 -> 0, only with every site in one child.
//!
//! A literal other than zero with at least three uses in the body; `k = L;` goes before the statement of the first
//! use, and every use must be inside the block that holds it. At most three literals and three children each.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "held_float_literal",
    families: &["held_float_literal"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "held_float_literal";
const LOCAL: &str = "heldConstant";

/// Where the statement holding `at` begins: after the `;`, `{` or `}` before it, outside parentheses.
fn statement_start(clean: &[char], open: usize, at: usize) -> usize {
    let mut depth = 0i32;
    let mut i = at;
    while i > open + 1 {
        match clean[i - 1] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth <= 0 => break,
            _ => {}
        }
        i -= 1;
    }
    while clean[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Whether a statement may be put at `at`: not the arm of a brace-less `if`/`else`.
fn is_boundary(clean: &[char], open: usize, at: usize) -> bool {
    let before: String = clean[open + 1..at].iter().collect();
    let tail = before.trim_end();
    !(tail.ends_with("else") || tail.ends_with(')') || tail.ends_with("do"))
}

/// The `{` of the block holding `at`.
fn block_open(clean: &[char], open: usize, at: usize) -> usize {
    let mut depth = 0usize;
    for i in (open..at).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return i,
            '{' => depth -= 1,
            _ => {}
        }
    }
    open
}

fn block_close(clean: &[char], open: usize) -> usize {
    let mut depth = 0usize;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    clean.len()
}

/// `text` with each `(start, end, new)` edit applied; insertions have `start == end`.
fn apply(text: &[char], edits: &mut Vec<(usize, usize, String)>) -> Vec<char> {
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out = vec![];
    let mut from = 0;
    for (s, e, new) in edits.iter() {
        out.extend_from_slice(&text[from..*s]);
        out.extend(new.chars());
        from = *e;
    }
    out.extend_from_slice(&text[from..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, open) = (&part.clean, part.opening);
    let end = part.end.min(source.len());
    let text: String = clean.iter().collect();
    if !text.is_ascii() || text.contains(LOCAL) {
        return vec![];
    }
    let literal = re(r"(?<![\w.])(\d+\.\d*(?:[eE]-?\d+)?f)(?![\w.])");
    let mut uses: Vec<(String, Vec<(usize, usize)>)> = vec![];
    for m in finditer(&literal, clean, open, end) {
        let (Some(s), Some(e)) = (m[0], m[1]) else { continue };
        let spelled: String = clean[s..e].iter().collect();
        if spelled.trim_end_matches('f').parse::<f64>().map_or(true, |v| v == 0.0) {
            continue;
        }
        match uses.iter_mut().find(|(l, _)| *l == spelled) {
            Some((_, at)) => at.push((s, e)),
            None => uses.push((spelled, vec![(s, e)])),
        }
    }
    uses.retain(|(_, at)| at.len() >= 3);
    uses.sort_by_key(|(_, at)| usize::MAX - at.len());
    let mut out = vec![];
    for (value, at) in uses.into_iter().take(3) {
        let first = statement_start(clean, open, at[0].0);
        let holder = block_open(clean, open, first);
        let last = *at.last().unwrap();
        if last.0 > block_close(clean, holder) {
            continue;
        }
        let before_first: String = clean[open + 1..first].iter().collect();
        let tail = before_first.trim_end();
        if tail.ends_with("else") || tail.ends_with(')') || tail.ends_with("do") {
            continue;
        }
        let edits = |uses: &[(usize, usize)]| {
            let mut edits = vec![(open + 1, open + 1, format!("\n    f32 {LOCAL};")), (first, first, format!("{LOCAL} = {value};\n    "))];
            edits.extend(uses.iter().map(|&(s, e)| (s, e, LOCAL.to_string())));
            edits
        };
        out.push((cs(FAMILY), apply(source, &mut edits(&at))));
        // a `L - x` of a plain local as `k -= x;` and a read of `k`; later uses stay literals, `k` no longer holds it
        let updated: Vec<(usize, String, usize)> = (1..at.len())
            .rev()
            .filter_map(|i| {
                let from = at[i].1;
                let after: String = clean[from..end].iter().collect();
                let minus = after.trim_start().strip_prefix('-')?.trim_start();
                let operand: String = minus.chars().take_while(|&c| c.is_ascii_alphanumeric() || c == '_').collect();
                if !operand.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                    return None;
                }
                let stop = from + after.find(&operand)? + operand.len();
                text[stop..].trim_start().starts_with([',', ')', ';']).then_some((i, operand, stop))
            })
            .take(2)
            .collect();
        if text[open..end].contains("for (") || text[open..end].contains("while (") {
            continue;
        }
        for (i, operand, stop) in updated {
            let used = at[i];
            let statement = statement_start(clean, open, used.0);
            let block = block_open(clean, open, statement);
            let mut places = vec![statement];
            // or before the `if` whose body holds the use
            if block > open {
                let header = statement_start(clean, open, block.saturating_sub(1));
                if text[header..block].starts_with("if") {
                    places.insert(0, header);
                }
            }
        for place in places {
            if place <= first || !is_boundary(clean, open, place) {
                continue;
            }
            let mut list = edits(&at[..i]);
            list.push((place, place, format!("{LOCAL} -= {operand};\n    ")));
            list.push((used.0, stop, LOCAL.to_string()));
            out.push((cs(FAMILY), apply(source, &mut list)));
        }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_float_literal.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn every_use_reads_one_local_and_the_last_may_update_it() {
        let src = "void f(f32 b, f32 d, s32 n) {\n    if (b > 1.0f) {\n        b = 1.0f;\n    }\n    g(1.0f - b);\n    if (n == 0) {\n        g(1.0f - d);\n    }\n}\n";
        let r = run(src);
        assert_eq!(r.len(), 4, "{r:?}");
        assert!(r[0].contains("heldConstant = 1.0f;\n    if (b > heldConstant)") && r[0].contains("g(heldConstant - d);"));
        assert!(r.iter().any(|t| t.contains("heldConstant -= d;\n    if (n == 0) {\n        g(heldConstant);")), "{r:?}");
    }

    #[test]
    fn two_uses_or_zero_give_nothing() {
        assert!(run("void f(f32 b) {\n    g(1.0f, 1.0f);\n    h(0.0f, 0.0f, 0.0f);\n}\n").is_empty());
    }
}
