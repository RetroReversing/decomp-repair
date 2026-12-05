//! Rust-only repair: a loop bound m2c staged in a local set by both arms of an `if`/`else` and compared once
//! (`for (;;) { if (c) { v = a + b; } else { v = a; } if (i >= v) { break; } ... }`), written as the conditional
//! expression in the loop's test that the game had (`while (i < (c ? a + b : a)) { ... }`).
//!
//! GCC folds a comparison with a conditional operand into the conditional (fold-const.c: `i < (c ? x : y)` becomes
//! `c ? i < x : i < y` when `i` is a plain variable). Each arm then computes its bound and compares it in its own block,
//! so the bound is a block-local value that local-alloc gives the first free register, and the two compare-and-branch
//! tails are merged by cross-jumping afterwards. A local set in two arms and read after the join is one pseudo live
//! across blocks, which global.c allocates: the bound lands in another register (`adds r1, r1, r0` for the target's
//! `adds r0, r0, r1`) while every instruction stays the same.
//!
//! Children: the compare with the conditional written in place (`if (i >= (c ? .. : ..)) { break; }`); and, when the two
//! statements open a `for (;;)` or `while (1)` loop, the loop as `while (<negated compare>) { ... }`.
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 35-instruction loop over a list whose only rows were
//! the five registers of the bound went 25 -> 0 with the `while` child (the in-place child alone 360).

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "branch_value_loop_test",
    families: &["branch_value_loop_test"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "branch_value_loop_test";
const LIMIT: usize = 6;

type Edit = (usize, usize, String);

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(word) && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn skip(s: &[char], mut at: usize) -> usize {
    while at < s.len() && s[at].is_whitespace() {
        at += 1;
    }
    at
}

fn skip_back(s: &[char], mut at: usize) -> usize {
    while at > 0 && s[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// The index of the bracket closing the one at `open`.
fn closing(s: &[char], open: usize) -> Option<usize> {
    let (left, right) = match s.get(open)? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        if c == left {
            depth += 1;
        } else if c == right {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn occurrences(s: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (from..to)
        .filter(|&i| {
            s[i..].starts_with(&n)
                && (i == 0 || (!word(s[i - 1]) && s[i - 1] != '.' && !(s[i - 1] == '>' && i > 1 && s[i - 2] == '-')))
                && !s.get(i + n.len()).is_some_and(|&c| word(c))
        })
        .collect()
}

fn keyword(s: &[char], at: usize, kw: &str) -> bool {
    let k: Vec<char> = kw.chars().collect();
    s[at..].starts_with(&k) && (at == 0 || !word(s[at - 1])) && !s.get(at + k.len()).is_some_and(|&c| word(c))
}

/// `{ v = E; }` (or a bare `v = E;`) from `at`: `(v, E's span, end past the block)`.
fn single_assignment(s: &[char], at: usize) -> Option<(String, (usize, usize), usize)> {
    let (from, to, end) = if s.get(at) == Some(&'{') {
        let close = closing(s, at)?;
        let from = skip(s, at + 1);
        // An empty arm has no assignment; trimming from both ends would cross over.
        (from, skip_back(s, close).max(from), close + 1)
    } else {
        let semi = (at..s.len()).find(|&i| s[i] == ';')?;
        (at, semi + 1, semi + 1)
    };
    let statement = &s[from..to];
    if statement.last() != Some(&';') || statement[..statement.len() - 1].contains(&';') || statement.contains(&'{') {
        return None;
    }
    let eq = statement.iter().position(|&c| c == '=')?;
    let name = text(&statement[..eq]).trim().to_string();
    if !ident(&name) || matches!(statement.get(eq + 1), Some('=')) || matches!(statement[eq - 1], '!' | '<' | '>' | '+' | '-' | '*' | '/' | '&' | '|' | '^' | '%') {
        return None;
    }
    Some((name, (from + eq + 1, to - 1), end))
}

fn negate(op: &str) -> &'static str {
    match op {
        ">=" => "<",
        ">" => "<=",
        "<=" => ">",
        "<" => ">=",
        "==" => "!=",
        _ => "==",
    }
}

/// `L op R` split at its one top-level comparison operator.
fn comparison(s: &str) -> Option<(String, &'static str, String)> {
    let c: Vec<char> = s.chars().collect();
    let mut depth = 0;
    let mut found = None;
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '<' | '>' | '=' | '!' if depth == 0 => {
                let two = c.get(i + 1) == Some(&'=');
                let op: &'static str = match (c[i], two) {
                    ('<', true) => "<=",
                    ('>', true) => ">=",
                    ('=', true) => "==",
                    ('!', true) => "!=",
                    ('<', false) if c.get(i + 1) != Some(&'<') && (i == 0 || c[i - 1] != '<') => "<",
                    ('>', false) if c.get(i + 1) != Some(&'>') && (i == 0 || c[i - 1] != '>' && c[i - 1] != '-') => ">",
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                if found.is_some() {
                    return None;
                }
                found = Some((i, op));
                i += op.len();
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    let (at, op) = found?;
    Some((text(&c[..at]).trim().to_string(), op, text(&c[at + op.len()..]).trim().to_string()))
}

/// The span to delete for `from..to`: its whole line when it stands alone on one.
fn removal(source: &[char], from: usize, to: usize) -> (usize, usize) {
    let mut line = from;
    while line > 0 && matches!(source[line - 1], ' ' | '\t') {
        line -= 1;
    }
    let mut stop = to;
    while stop < source.len() && matches!(source[stop], ' ' | '\t') {
        stop += 1;
    }
    if (line == 0 || source[line - 1] == '\n') && source.get(stop) == Some(&'\n') {
        (line, stop + 1)
    } else {
        (from, to)
    }
}

fn rewrite(source: &[char], clean: &[char], opening: usize, end: usize, at: usize) -> Option<Vec<Vec<Edit>>> {
    // `if (c) { v = A; } else { v = B; }`
    let paren = skip(clean, at + 2);
    if clean.get(paren) != Some(&'(') {
        return None;
    }
    let paren_end = closing(clean, paren)?;
    let (name, a, then_end) = single_assignment(clean, skip(clean, paren_end + 1))?;
    let else_at = skip(clean, then_end);
    if !keyword(clean, else_at, "else") {
        return None;
    }
    let (other, b, else_end) = single_assignment(clean, skip(clean, else_at + 4))?;
    if other != name {
        return None;
    }
    // `if (x op v) { break; }` next.
    let test_at = skip(clean, else_end);
    if !keyword(clean, test_at, "if") {
        return None;
    }
    let test_paren = skip(clean, test_at + 2);
    let test_end = closing(clean, test_paren)?;
    let arm = skip(clean, test_end + 1);
    let (arm_text, after_test) = if clean.get(arm) == Some(&'{') {
        let close = closing(clean, arm)?;
        (text(&clean[arm + 1..close]), close + 1)
    } else {
        let semi = (arm..end).find(|&i| clean[i] == ';')?;
        (text(&clean[arm..semi + 1]), semi + 1)
    };
    let (left, op, right) = comparison(&text(&clean[test_paren + 1..test_end]))?;
    let (value_left, other_side) = if left == name {
        (true, right)
    } else if right == name {
        (false, left)
    } else {
        return None;
    };
    if occurrences(&other_side.chars().collect::<Vec<_>>(), &name, 0, other_side.chars().count()).len() > 0 {
        return None;
    }
    // The local is used nowhere else but in its one declaration.
    let uses = occurrences(clean, &name, opening + 1, end);
    if uses.len() != 4 {
        return None;
    }
    let declaration = uses[0];
    let decl_from = (opening + 1..declaration).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(opening + 1, |i| i + 1);
    let decl_end = (declaration..end).find(|&i| clean[i] == ';')?;
    if declaration >= at || tight(&text(&clean[declaration + name.len()..decl_end])) != "" || text(&clean[decl_from..declaration]).trim().is_empty() {
        return None;
    }
    let decl_from = skip(clean, decl_from);
    let cond = text(&source[paren + 1..paren_end]).trim().to_string();
    let ternary = format!("({cond} ? {} : {})", text(&source[a.0..a.1]).trim(), text(&source[b.0..b.1]).trim());
    let compare = |op: &str| {
        if value_left {
            format!("{ternary} {op} {other_side}")
        } else {
            format!("{other_side} {op} {ternary}")
        }
    };
    let declaration_cut = removal(source, decl_from, decl_end + 1);
    let mut out = vec![];
    // In place.
    let mut test_line = test_at;
    while test_line > 0 && matches!(source[test_line - 1], ' ' | '\t') {
        test_line -= 1;
    }
    let (from, upto) = if test_line > 0 && source[test_line - 1] == '\n' {
        (removal(source, at, else_end).0, test_line)
    } else {
        (at, test_at)
    };
    out.push(vec![
        (declaration_cut.0, declaration_cut.1, String::new()),
        (from, upto, String::new()),
        (test_paren + 1, test_end, compare(op)),
    ]);
    // As the loop's test, when the two statements open an endless loop and the arm only breaks.
    let before = skip_back(clean, at);
    if tight(&arm_text) == "break;" && before > 0 && clean[before - 1] == '{' {
        let brace = before - 1;
        let head_end = skip_back(clean, brace);
        // The loop header: `for (;;)` or `while (1)` right before the brace.
        let mut head = head_end;
        if head > 0 && clean[head - 1] == ')' {
            let mut depth = 0;
            while head > 0 {
                head -= 1;
                match clean[head] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            head = skip_back(clean, head);
            while head > 0 && word(clean[head - 1]) {
                head -= 1;
            }
        }
        let header = tight(&text(&clean[head..head_end]));
        if header == "for(;;)" || header == "while(1)" {
            let (stmts_from, stmts_to) = removal(source, at, after_test);
            out.push(vec![
                (declaration_cut.0, declaration_cut.1, String::new()),
                (head, head_end, format!("while ({})", compare(negate(op)))),
                (stmts_from, stmts_to, String::new()),
            ]);
        }
    }
    Some(out)
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| e.0);
    let mut out = source.to_vec();
    for (start, stop, new) in edits.into_iter().rev() {
        out.splice(start..stop, new.chars());
    }
    text(&out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    occurrences(clean, "if", opening + 1, end)
        .into_iter()
        .filter_map(|at| rewrite(source, clean, opening, end, at))
        .flatten()
        .map(|edits| (cs(FAMILY), cs(&apply(source, edits))))
        .take(LIMIT)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_value_loop_test.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    const LOOP: &str = "void f(struct S *a) {\n    u32 v;\n    u32 i;\n\n    i = 0;\n    for (;;) {\n        if (g->mode == 0) {\n            v = a->n + a->extra;\n        } else {\n            v = a->n;\n        }\n        if (i >= v) {\n            break;\n        }\n        h(a->list[i]);\n        i += 1;\n    }\n}\n";

    #[test]
    fn writes_the_bound_into_the_loop_test() {
        let out = children(LOOP);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "void f(struct S *a) {\n    u32 i;\n\n    i = 0;\n    for (;;) {\n        if (i >= (g->mode == 0 ? a->n + a->extra : a->n)) {\n            break;\n        }\n        h(a->list[i]);\n        i += 1;\n    }\n}\n"
        );
        assert_eq!(
            out[1],
            "void f(struct S *a) {\n    u32 i;\n\n    i = 0;\n    while (i < (g->mode == 0 ? a->n + a->extra : a->n)) {\n        h(a->list[i]);\n        i += 1;\n    }\n}\n"
        );
    }

    #[test]
    fn reads_the_value_on_either_side_and_bare_arms() {
        let out = children("void f(s32 *p, s32 c) {\n    s32 v;\n    s32 i;\n    i = 0;\n    while (1) {\n        if (c) v = p[0]; else v = p[1];\n        if (v == i) break;\n        i++;\n    }\n}\n");
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("while ((c ? p[0] : p[1]) != i) {"));
    }

    #[test]
    fn passes_over_empty_arms() {
        // A saved source with an empty arm panicked here: the arm's trimmed span ended before it began.
        for arms in ["{\n    } else { v = p[1]; }", "{ v = p[0]; } else {\n    }", "{ } else { }"] {
            let source = format!("void f(s32 *p, s32 c) {{\n    s32 v;\n    if (c) {arms}\n    if (v > 1) {{ g(); }}\n}}\n");
            assert!(children(&source).is_empty());
        }
    }

    #[test]
    fn leaves_values_read_again_or_other_arms() {
        // Read after the test.
        assert!(children("void f(s32 *p, s32 c) {\n    s32 v;\n    s32 i;\n    i = 0;\n    for (;;) {\n        if (c) { v = p[0]; } else { v = p[1]; }\n        if (i >= v) { break; }\n        g(v);\n        i++;\n    }\n}\n").is_empty());
        // The arms set different locals.
        assert!(children("void f(s32 *p, s32 c) {\n    s32 v;\n    s32 w;\n    if (c) { v = p[0]; } else { w = p[1]; }\n    if (v > 1) { g(); }\n}\n").is_empty());
        // Not an endless loop: only the in-place child.
        let out = children("void f(s32 *p, s32 c) {\n    s32 v;\n    if (c) { v = p[0]; } else { v = p[1]; }\n    if (v > 1) { g(); }\n}\n");
        assert_eq!(out, vec!["void f(s32 *p, s32 c) {\n    if ((c ? p[0] : p[1]) > 1) { g(); }\n}\n"]);
    }
}
