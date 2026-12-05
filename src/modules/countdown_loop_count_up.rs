//! Rust-only repair: a counter m2c read back as a countdown (`n = 3; do { ...; n -= 1; } while (n >= 0);`), written as
//! the counting-up `for (n = 0; n < 4; n++)` the game had.
//!
//! When a loop's counter is used only for counting, GCC's loop pass reverses it (`loop.c`, `check_dbra_loop`): the
//! compare becomes a test against zero and the counter's new start value is emitted with `emit_insn_before (...,
//! loop_start)`. That runs in `strength_reduce`, after `move_movables` has already put the loop's hoisted invariants
//! (a constant the body stores, say) before the same `loop_start`, so in the compiled code the invariants come first and
//! the counter's `movs rN, #K` last. Written as the countdown m2c reads back, the counter's start is an ordinary
//! assignment above the loop, and it stays above the hoisted invariants: the two set-up instructions come out swapped.
//!
//! The rewrite applies only where the counter appears nowhere but its declaration, its start value (a literal, at the
//! loop's level), its step (the body's last statement) and the loop's test, so the body cannot see the direction.
//! Children: the `for` loop, and the same count as a `do { } while (n < C)` loop.
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: an 18-instruction leaf clearing four slots, whose
//! only rows were `movs r6, #0` and `movs r5, #3` swapped (saved best 20, no library child improved it, `--combine 8`
//! included), went 20 -> 0 with the `for` child.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "countdown_loop_count_up",
    families: &["countdown_loop_count_up"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "countdown_loop_count_up";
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

/// Every place `name` occurs in `s` as a whole identifier (not a member).
fn occurrences(s: &[char], name: &str) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (0..s.len())
        .filter(|&i| {
            s[i..].starts_with(&n)
                && (i == 0 || (!word(s[i - 1]) && s[i - 1] != '.' && !(s[i - 1] == '>' && i > 1 && s[i - 2] == '-')))
                && !s.get(i + n.len()).is_some_and(|&c| word(c))
        })
        .collect()
}

/// A non-negative integer literal.
fn literal(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse::<i64>().ok()
}

/// The counter's signedness from its one plain declaration in the body: `Some(true)` for a signed type.
fn signed(body: &[char], name: &str) -> Option<bool> {
    let mut found = None;
    for at in occurrences(body, name) {
        let after = skip(body, at + name.chars().count());
        if body.get(after) != Some(&';') && body.get(after) != Some(&',') {
            continue;
        }
        // A declaration has a type word right before the name.
        let end = skip_back(body, at);
        let mut from = end;
        while from > 0 && (word(body[from - 1]) || body[from - 1] == ' ') {
            from -= 1;
        }
        let kind = text(&body[from..end]).split_whitespace().collect::<Vec<_>>().join(" ");
        let sign = match kind.as_str() {
            "s8" | "s16" | "s32" | "int" | "short" | "long" | "signed" | "signed int" | "signed short" | "signed char" => true,
            "u8" | "u16" | "u32" | "unsigned" | "unsigned int" | "unsigned short" | "unsigned char" | "unsigned long" => false,
            _ => continue,
        };
        if found.is_some() {
            return None;
        }
        found = Some(sign);
    }
    found
}

/// The step `name -= 1;` (or `name--`, `--name`, `name = name - 1`, `name += -1`) as written between `from` and `semi`.
fn is_step(statement: &str, name: &str) -> bool {
    let t = tight(statement);
    [format!("{name}-=1"), format!("{name}--"), format!("--{name}"), format!("{name}={name}-1"), format!("{name}+=-1")]
        .contains(&t)
}

/// How many times the loop runs from `start` given its test, or `None` for a test this does not read.
fn count(test: &str, name: &str, start: i64, signed: bool) -> Option<i64> {
    let t = tight(test);
    let t = t.trim_start_matches('(').trim_end_matches(')');
    if signed && (t == format!("{name}>=0") || t == format!("0<={name}") || t == format!("{name}>-1")) {
        return Some(start + 1);
    }
    if start >= 1 && (t == format!("{name}!=0") || t == format!("{name}>0") || t == format!("0!={name}") || t == name) {
        return Some(start);
    }
    None
}

/// The start of the statement whose text ends just before `at` (the previous `;`, `{` or `}`).
fn statement_start(s: &[char], at: usize, floor: usize) -> usize {
    let mut i = at;
    while i > floor && !matches!(s[i - 1], ';' | '{' | '}') {
        i -= 1;
    }
    i
}

/// The span to delete for the statement `from..to` (its `;` included): its whole line when it stands alone on one.
fn removal(source: &[char], from: usize, to: usize) -> (usize, usize) {
    let from = skip(source, from);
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
    let brace = skip(clean, at + 2);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let close = closing(clean, brace)?;
    let w = skip(clean, close + 1);
    if !clean[w..].starts_with(&['w', 'h', 'i', 'l', 'e']) || clean.get(w + 5).is_some_and(|&c| word(c)) {
        return None;
    }
    let paren = skip(clean, w + 5);
    if clean.get(paren) != Some(&'(') {
        return None;
    }
    let paren_end = closing(clean, paren)?;
    let semi = skip(clean, paren_end + 1);
    if clean.get(semi) != Some(&';') {
        return None;
    }
    // The body's last statement is the step.
    let last = skip_back(clean, close);
    if last == 0 || clean[last - 1] != ';' {
        return None;
    }
    let step_from = statement_start(clean, last - 1, brace + 1);
    let step_text = text(&clean[step_from..last - 1]);
    let name = tight(&step_text).trim_start_matches("--").split(['-', '+', '=']).next()?.to_string();
    if !ident(&name) || !is_step(&step_text, &name) {
        return None;
    }
    let body = &clean[opening..end];
    let sign = signed(body, &name)?;
    // The start value: `name = K;` at the loop's level, with nothing between it and the `do` that opens or closes a
    // block or jumps.
    let uses: Vec<usize> = occurrences(clean, &name).into_iter().filter(|&i| i > opening && i < end).collect();
    let before: Vec<usize> = uses.iter().copied().filter(|&i| i < at).collect();
    let init = *before.last()?;
    let init_end = (init..at).find(|&i| clean[i] == ';')?;
    let assigned = text(&clean[init..init_end]);
    let (lhs, rhs) = assigned.split_once('=')?;
    let init_from = statement_start(clean, init, opening + 1);
    if lhs.trim() != name || rhs.starts_with('=') || !text(&clean[init_from..init]).trim().is_empty() {
        return None;
    }
    let start = literal(rhs)?;
    let between = text(&clean[init_end + 1..at]);
    if between.contains(['{', '}', ':']) || between.contains("goto") || between.contains("return") {
        return None;
    }
    // Every other use is the one declaration (before the start), the step or the test.
    let declared: Vec<usize> = before.iter().copied().filter(|&i| i != init).collect();
    let in_step = |i: usize| i >= step_from && i < last;
    let in_test = |i: usize| i > paren && i < paren_end;
    if declared.len() != 1 || uses.iter().filter(|&&i| in_test(i)).count() != 1 {
        return None;
    }
    if uses.iter().any(|&i| i != init && !in_step(i) && !in_test(i) && i != declared[0]) {
        return None;
    }
    let after_decl = skip(clean, declared[0] + name.chars().count());
    if clean.get(after_decl) != Some(&';') && clean.get(after_decl) != Some(&',') {
        return None;
    }
    let times = count(&text(&clean[paren + 1..paren_end]), &name, start, sign)?;
    if times < 1 {
        return None;
    }
    let (step_a, step_b) = removal(source, step_from, last);
    let (init_a, init_b) = removal(source, init_from, init_end + 1);
    let head = format!("for ({name} = 0; {name} < {times}; {name}++) ");
    let as_for: Vec<Edit> = vec![
        (init_a, init_b, String::new()),
        (at, brace, head),
        (step_a, step_b, String::new()),
        (close + 1, semi + 1, String::new()),
    ];
    let as_do: Vec<Edit> = vec![
        (init + name.chars().count(), init_end, " = 0".to_string()),
        (skip(clean, step_from), last - 1, format!("{name}++")),
        (paren + 1, paren_end, format!("{name} < {times}")),
    ];
    Some(vec![as_for, as_do])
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
    occurrences(&clean[opening..end], "do")
        .into_iter()
        .filter_map(|at| rewrite(source, clean, opening, end, opening + at))
        .flatten()
        .map(|edits| (cs(FAMILY), cs(&apply(source, edits))))
        .take(LIMIT)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "countdown_loop_count_up.variants" => {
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

    const SLOTS: &str = "void f(s32 arg0) {\n    s32 *var_r4;\n    s32 var_r5;\n\n    var_r4 = arg0 + 0xC;\n    var_r5 = 3;\n    do {\n        if (*var_r4 != 0) {\n            g();\n            *var_r4 = 0;\n        }\n        (s8 *)var_r4 += 4;\n        var_r5 -= 1;\n    } while (var_r5 >= 0);\n}\n";

    #[test]
    fn writes_the_countdown_as_a_counting_up_loop() {
        let out = children(SLOTS);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "void f(s32 arg0) {\n    s32 *var_r4;\n    s32 var_r5;\n\n    var_r4 = arg0 + 0xC;\n    for (var_r5 = 0; var_r5 < 4; var_r5++) {\n        if (*var_r4 != 0) {\n            g();\n            *var_r4 = 0;\n        }\n        (s8 *)var_r4 += 4;\n    }\n}\n"
        );
        assert_eq!(
            out[1],
            "void f(s32 arg0) {\n    s32 *var_r4;\n    s32 var_r5;\n\n    var_r4 = arg0 + 0xC;\n    var_r5 = 0;\n    do {\n        if (*var_r4 != 0) {\n            g();\n            *var_r4 = 0;\n        }\n        (s8 *)var_r4 += 4;\n        var_r5++;\n    } while (var_r5 < 4);\n}\n"
        );
    }

    #[test]
    fn reads_other_steps_and_tests() {
        let out = children("void f(u8 *p) {\n    u32 n;\n    n = 0x10;\n    do {\n        *p++ = 0;\n        n--;\n    } while (n != 0);\n}\n");
        assert!(out[0].contains("for (n = 0; n < 16; n++) {\n        *p++ = 0;\n    }\n}"));
        let out = children("void f(u8 *p) {\n    int n;\n    n = 7;\n    do { *p++ = 0; n = n - 1; } while (n > 0);\n}\n");
        assert!(tight(&out[0]).contains("for(n=0;n<7;n++){*p++=0;}"));
    }

    #[test]
    fn leaves_counters_the_body_reads() {
        // The body reads the counter.
        assert!(children("void f(u8 *p) {\n    s32 n;\n    n = 3;\n    do {\n        p[n] = 0;\n        n -= 1;\n    } while (n >= 0);\n}\n").is_empty());
        // Read after the loop.
        assert!(children("void f(u8 *p) {\n    s32 n;\n    n = 3;\n    do {\n        *p++ = 0;\n        n -= 1;\n    } while (n >= 0);\n    g(n);\n}\n").is_empty());
        // An unsigned counter tested `>= 0` never ends: not a countdown this reads.
        assert!(children("void f(u8 *p) {\n    u32 n;\n    n = 3;\n    do {\n        *p++ = 0;\n        n -= 1;\n    } while (n >= 0);\n}\n").is_empty());
        // The start is not a literal, or sits in another block.
        assert!(children("void f(u8 *p, s32 k) {\n    s32 n;\n    n = k;\n    do {\n        *p++ = 0;\n        n -= 1;\n    } while (n >= 0);\n}\n").is_empty());
        assert!(children("void f(u8 *p, s32 k) {\n    s32 n;\n    if (k) {\n        n = 3;\n    }\n    do {\n        *p++ = 0;\n        n -= 1;\n    } while (n >= 0);\n}\n").is_empty());
        // The step is not the body's last statement.
        assert!(children("void f(u8 *p) {\n    s32 n;\n    n = 3;\n    do {\n        n -= 1;\n        *p++ = 0;\n    } while (n >= 0);\n}\n").is_empty());
    }
}
