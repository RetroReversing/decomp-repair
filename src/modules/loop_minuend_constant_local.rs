//! Rust-only repair: a literal that a loop subtracts from (`3 - a`), held in a fresh local set before the copies that
//! lead into the loop (`k = 3; a = sel; do { ... k - a ... }`).
//!
//! A literal minuend is no MIPS immediate, so loop.c hoists it into a pseudo of its own and emits the load at the
//! loop's start, after the preheader's copies: the copy's source (`a = sel`) dies before the constant is set, and the
//! constant takes the source's register. A 1064-instruction N64 HUD routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) has
//! `li $s6, 3` before `move $s0, $s1`, the constant in the register the badge loop's slot left free and `sel` still in
//! `$s1`: the constant was set before the copy, which a literal never is. Held in a local set above the copy it
//! conflicts with `sel`, and the routine went from 205 to 135 (four rows: the move's place and three registers).
//!
//! The child is the same program: a new local, set once to the literal before the loop and only read in it. Two
//! children per loop and literal: the local set before the run of plain assignments that precedes the loop (the case),
//! and set just before the loop.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_minuend_constant_local",
    families: &["loop_minuend_constant_local"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_minuend_constant_local";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn words(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if word_char(t[i]) && (i == 0 || !word_char(t[i - 1])) {
            let mut j = i;
            while j < t.len() && word_char(t[j]) {
                j += 1;
            }
            out.push(s(&t[i..j]));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn prev_non_space(t: &[char], pos: usize, lo: usize) -> Option<(usize, char)> {
    let mut i = pos;
    while i > lo {
        i -= 1;
        if !t[i].is_whitespace() {
            return Some((i, t[i]));
        }
    }
    None
}

fn next_non_space(t: &[char], pos: usize, hi: usize) -> usize {
    let mut i = pos;
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// A loop at `at` (the keyword): (body's opening brace, body's closing brace).
fn loop_at(clean: &[char], at: usize, hi: usize) -> Option<(usize, usize)> {
    let w: String = clean[at..].iter().take_while(|&&c| word_char(c)).collect();
    let after = at + w.len();
    let brace = match w.as_str() {
        "do" => next_non_space(clean, after, hi),
        "for" | "while" => {
            let open = next_non_space(clean, after, hi);
            if clean.get(open) != Some(&'(') {
                return None;
            }
            let shut = close_paren(clean, open)?;
            next_non_space(clean, shut, hi)
        }
        _ => return None,
    };
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let stop = close(clean, brace, '{', '}')?;
    (stop <= hi).then_some((brace, stop - 1))
}

/// Positions of literal minuends in `[a, b)`: a whole number operand right of `(`, `,`, `=`, `?` or `:` and left of a
/// binary `-`.
fn minuends(clean: &[char], a: usize, b: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let mut i = a;
    while i < b {
        if clean[i].is_ascii_digit() && (i == 0 || !word_char(clean[i - 1])) {
            let mut j = i;
            while j < b && word_char(clean[j]) {
                j += 1;
            }
            let lit = s(&clean[i..j]);
            let number = lit.chars().all(|c| c.is_ascii_digit())
                || (lit.len() > 2 && (lit.starts_with("0x") || lit.starts_with("0X")) && lit[2..].chars().all(|c| c.is_ascii_hexdigit()));
            let n = next_non_space(clean, j, b);
            let minus = clean.get(n) == Some(&'-') && !matches!(clean.get(n + 1), Some('-' | '=' | '>'));
            let left = matches!(prev_non_space(clean, i, a), Some((_, '(' | ',' | '=' | '?' | ':')));
            let zero = lit.trim_start_matches("0x").trim_start_matches("0X").chars().all(|c| c == '0');
            if number && minus && left && !zero {
                out.push((i, j, lit));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Where the statement before `pos` starts, when it is a plain `name = value;` with no call and no block.
fn plain_assignment_before(clean: &[char], pos: usize, lo: usize) -> Option<usize> {
    let (end, c) = prev_non_space(clean, pos, lo)?;
    if c != ';' {
        return None;
    }
    let mut i = end;
    let mut depth = 0i64;
    while i > lo {
        i -= 1;
        match clean[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => depth -= 1,
            ';' | '{' | '}' if depth == 0 => break,
            _ => {}
        }
    }
    let start = next_non_space(clean, i + 1, end);
    let text = &clean[start..end];
    let mut k = 0;
    while k < text.len() && word_char(text[k]) {
        k += 1;
    }
    if k == 0 || text[0].is_ascii_digit() || matches!(s(&text[..k]).as_str(), "return" | "break" | "continue" | "goto") {
        return None;
    }
    let e = next_non_space(text, k, text.len());
    if text.get(e) != Some(&'=') || text.get(e + 1) == Some(&'=') {
        return None;
    }
    let value = &text[e + 1..];
    // a word right before `(` is a call (or a macro); `sizeof` is the one keyword that may be
    let call = (1..value.len()).any(|q| {
        value[q] == '(' && {
            let mut p = q;
            while p > 0 && value[p - 1] == ' ' {
                p -= 1;
            }
            p > 0 && word_char(value[p - 1]) && words(&value[..p]).last().map_or(false, |w| w != "sizeof")
        }
    });
    (!call && !value.contains(&'{')).then_some(start)
}

/// The innermost brace enclosing `pos`.
fn enclosing_open(clean: &[char], pos: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = pos;
    while i > lo {
        i -= 1;
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => return Some(i),
            '{' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn line_indent(source: &[char], pos: usize) -> Text {
    let mut ls = pos;
    while ls > 0 && source[ls - 1] != '\n' {
        ls -= 1;
    }
    source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.min(clean.len()));
    let used = words(&clean[lo..hi]);
    let Some(local) = ["k", "kc", "lit", "c3", "kk"].iter().find(|n| !used.iter().any(|w| w == *n)) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut i = lo + 1;
    while i < hi {
        let starts = word_char(clean[i]) && !word_char(clean[i - 1]);
        if !starts {
            i += 1;
            continue;
        }
        let w: String = clean[i..hi].iter().take_while(|&&c| word_char(c)).collect();
        if !matches!(w.as_str(), "do" | "for" | "while") || (w == "while" && matches!(prev_non_space(clean, i, lo), Some((_, '}')))) {
            i += w.len();
            continue;
        }
        let Some((brace, stop)) = loop_at(clean, i, hi) else {
            i += w.len();
            continue;
        };
        let found = minuends(clean, brace + 1, stop);
        let mut literals: Vec<String> = vec![];
        for (_, _, lit) in &found {
            if !literals.contains(lit) {
                literals.push(lit.clone());
            }
        }
        // the statement starts: just before the loop, and before the plain assignments that lead into it
        let mut run = i;
        while let Some(p) = plain_assignment_before(clean, run, lo) {
            run = p;
        }
        let places: Vec<usize> = if run < i { vec![run, i] } else { vec![i] };
        let Some(block) = enclosing_open(clean, i, lo) else {
            i += w.len();
            continue;
        };
        for lit in &literals {
            for &at in &places {
                let indent = line_indent(source, at);
                let first = next_non_space(clean, block + 1, hi);
                let decl_indent = line_indent(source, first);
                let mut edits: Vec<(usize, usize, Text)> = vec![];
                edits.push((block + 1, block + 1, cs(&format!("\n{}s32 {local};", s(&decl_indent)))));
                edits.push((at, at, cs(&format!("{local} = {lit};\n{}", s(&indent)))));
                for (a, b, l) in &found {
                    if l == lit {
                        edits.push((*a, *b, cs(local)));
                    }
                }
                edits.sort_by_key(|e| (e.0, e.1));
                let candidate = edit(source, &edits);
                if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
                    out.push((cs(FAMILY), candidate));
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
        i += w.len();
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_minuend_constant_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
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
    fn holds_the_minuend_in_a_local_set_before_the_copy() {
        let src = "void f(s32 sel) {\n    s32 a;\n    s32 i;\n\n    if (sel >= 0) {\n        i = 0;\n        if (i < 5) {\n            a = sel;\n            do {\n                g(0x75, 3 - a);\n                a -= 3;\n                i++;\n            } while (i < 5);\n        }\n    }\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 2, "{got:#?}");
        assert!(
            got[0].contains("        if (i < 5) {\n            s32 k;\n            k = 3;\n            a = sel;\n            do {\n                g(0x75, k - a);\n                a -= 3;\n"),
            "{}",
            got[0]
        );
        assert!(got[1].contains("            a = sel;\n            k = 3;\n            do {\n"), "{}", got[1]);
    }

    #[test]
    fn leaves_subtrahends_zero_and_loops_without_one() {
        assert!(run("void f(s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        g(i - 3);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        g(0 - i);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        g(x + 3 - i);\n    }\n}\n").is_empty());
        // the name is taken: the next free one
        let got = run("void f(s32 k) {\n    s32 i;\n    for (i = 0; i < k; i++) {\n        g(7 - i);\n    }\n}\n");
        assert!(got[0].contains("s32 kc;") && got[0].contains("g(kc - i)"), "{got:#?}");
    }
}
