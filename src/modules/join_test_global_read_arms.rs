//! A global that the `if` right after an `if`/`else` tests, read into a local at the end of both arms.
//!
//! ```text
//! if (head < 2) { ...; } else { ...; }        s32 t;  ...
//! if (page == D_80092E48 && n < 0x1D) {   ->  if (head < 2) { ...; t = D_80092E48; } else { ...; t = D_80092E48; }
//!                                             if (page == t && n < 0x1D) {
//! ```
//!
//! Both arms then end with the same load into the same pseudo. GCC 2.x's first scheduling pass and the register
//! allocators still see two loads, but the last jump pass (jump2, cross-jumping at -O2) finds the two identical
//! tails after reload and keeps one, so the output has the single load the original test had. The only lasting
//! effect is on allocation: global.c orders pseudos by `floor_log2(refs) * refs / live_length`, and the live length
//! it uses is the one sched1 recounts (sched.c replaces `reg_live_length`), so one more instruction inside a loop
//! lengthens every loop-invariant pseudo hoisted in front of it. An N64 game's quad emitter (SN GCC 2.7.2,
//! `-G0 -mips3 -O2`) had ten hoisted matrix-element addresses tied at priority 28 (30000 / 1070); the target gave
//! `$s2`/`$s7` to the second and third, which needs the first one at 1072 or more (priority 27) and the second at
//! 1071 or less: exactly one more instruction counted by sched1 and gone from the output. Reading the global the
//! loop's tpage test compares (`tpage == D_80092E48`) into an `s32` at the end of both arms of the `if` before it
//! took the function from 905 to 0; an `s16` temporary (2335) and a `u16` one (200) did not. Extra instructions
//! that combine folds (redundant masks, shift pairs) never reach sched1 and do nothing; ones that survive to the
//! output (`(z0 << 1) > 0`, 105) fix the allocation but leave their own instruction.
//!
//! The rewrite also runs inside a function-like macro the function expands (the emitter's loop body was one), when no
//! other function uses that macro: the temporary is declared at the top of the function either way, and every edit
//! stays on its line, so a macro's `\` continuations are kept. Only plain `if`/`else` pairs with braced arms are used
//! (not an `else if` chain), arms that end in a jump are left alone, and the global is replaced only in a test that
//! calls nothing and does not write it.

use super::csource::{blank, find};
use super::cs;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "join_test_global_read_arms",
    families: &["join_test_global_read_arms"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "join_test_global_read_arms";
const LIMIT: usize = 8;
const KEYWORDS: &[&str] = &[
    "if", "else", "for", "while", "do", "switch", "case", "default", "return", "break", "continue", "goto", "sizeof",
    "int", "char", "short", "long", "unsigned", "signed", "float", "double", "void", "struct", "union", "enum",
];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(t: &[char], at: usize, word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    at + w.len() <= t.len()
        && t[at..at + w.len()] == w[..]
        && (at == 0 || !is_ident(t[at - 1]))
        && (at + w.len() == t.len() || !is_ident(t[at + w.len()]))
}

/// Index of the last non-space character before `end` (macro continuations count as space).
fn back(t: &[char], end: usize) -> Option<usize> {
    (0..end).rev().find(|&i| !t[i].is_whitespace())
}

fn forward(t: &[char], from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| !t[i].is_whitespace())
}

/// Index of the bracket opening the one at `close`.
fn open_of(t: &[char], close: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=close).rev() {
        if t[i] == right {
            depth += 1;
        } else if t[i] == left {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Index of the bracket closing the one at `open`.
fn close_of(t: &[char], open: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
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

/// Comments and literals blanked, and each macro continuation (`\` before a newline) made a space.
fn clean(source: &[char]) -> Text {
    let mut c = blank(source);
    for i in 0..c.len().saturating_sub(1) {
        if c[i] == '\\' && c[i + 1] == '\n' {
            c[i] = ' ';
        }
    }
    c
}

/// An arm whose last statement is a jump never reaches the join.
fn ends_in_jump(c: &[char], open: usize, close: usize) -> bool {
    let Some(last) = back(c, close) else { return true };
    if last <= open || c[last] != ';' {
        return false;
    }
    let start = (open + 1..last).rev().find(|&i| matches!(c[i], ';' | '{' | '}')).map_or(open + 1, |i| i + 1);
    let Some(s) = forward(c, start) else { return true };
    ["return", "break", "continue", "goto"].iter().any(|w| word_at(c, s, w))
}

/// Scalar names the source declares `extern` at file scope, with their declared type.
fn externs(c: &[char]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if word_at(c, i, "extern") {
            let Some(semi) = (i..c.len()).find(|&j| c[j] == ';') else { break };
            let decl = &c[i + 6..semi];
            if !decl.iter().any(|&ch| matches!(ch, '(' | '[' | ',' | '*' | '=' | '{')) {
                let words: Vec<Text> = decl
                    .split(|ch| ch.is_whitespace())
                    .filter(|w| !w.is_empty())
                    .map(|w| w.to_vec())
                    .collect();
                if words.len() >= 2 && words.iter().all(|w| w.iter().all(|&ch| is_ident(ch))) {
                    let name = words[words.len() - 1].clone();
                    let ty: Text = words[..words.len() - 1]
                        .iter()
                        .filter(|w| !matches!(w.iter().collect::<String>().as_str(), "volatile" | "const"))
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(&' ');
                    if !ty.is_empty() && !words.iter().any(|w| w.iter().collect::<String>() == "volatile") {
                        out.push((name, ty));
                    }
                }
            }
            i = semi + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Positions of `name` as a whole identifier in `c[from..to]` that are plain reads (not a member, call, index,
/// address, or write); `None` when any use is not.
fn reads(c: &[char], from: usize, to: usize, name: &[char]) -> Option<Vec<usize>> {
    let mut found = vec![];
    let mut i = from;
    while i + name.len() <= to {
        if c[i..i + name.len()] == *name && (i == 0 || !is_ident(c[i - 1])) && (i + name.len() >= c.len() || !is_ident(c[i + name.len()])) {
            let before = back(c, i);
            let after = forward(c, i + name.len());
            let prev = before.map(|b| c[b]);
            let next = after.map(|a| c[a]);
            let next2 = after.and_then(|a| c.get(a + 1).copied());
            if matches!(prev, Some('.') | Some('&')) || before.is_some_and(|b| b >= 1 && c[b] == '>' && c[b - 1] == '-') {
                return None;
            }
            if matches!(next, Some('(') | Some('[') | Some('.')) || (next == Some('-') && matches!(next2, Some('>') | Some('-'))) {
                return None;
            }
            if next == Some('=') && next2 != Some('=') || (next == Some('+') && next2 == Some('+')) {
                return None;
            }
            if before.is_some_and(|b| b >= 1 && ((c[b] == '+' && c[b - 1] == '+') || (c[b] == '-' && c[b - 1] == '-'))) {
                return None;
            }
            found.push(i);
            i += name.len();
        } else {
            i += 1;
        }
    }
    Some(found)
}

/// A test that calls something could see the global change between the arms and the test.
fn calls(c: &[char], from: usize, to: usize) -> bool {
    (from..to).any(|i| {
        if c[i] != '(' {
            return false;
        }
        let Some(b) = back(c, i) else { return false };
        if b < from || !is_ident(c[b]) {
            return false;
        }
        let s = (from..=b).rev().take_while(|&k| is_ident(c[k])).last().unwrap_or(b);
        let w: String = c[s..=b].iter().collect();
        !KEYWORDS.contains(&w.as_str())
    })
}

/// Regions to search: the function body, and the body of each function-like macro the function uses that no other
/// code uses.
fn regions(source: &[char], c: &[char], span: (usize, usize)) -> Vec<(usize, usize)> {
    let mut out = vec![span];
    let mut i = 0;
    while i < c.len() {
        let line_start = i == 0 || c[i - 1] == '\n';
        if line_start && c[i] == '#' {
            let Some(d) = forward(c, i + 1) else { break };
            let end = (i..c.len()).find(|&j| c[j] == '\n' && (j == 0 || source[j - 1] != '\\')).unwrap_or(c.len());
            if word_at(c, d, "define") {
                if let Some(n0) = forward(c, d + 6) {
                    let n1 = (n0..end).find(|&j| !is_ident(c[j])).unwrap_or(end);
                    if n1 < end && c[n1] == '(' && n1 > n0 {
                        let name = &c[n0..n1];
                        let mut inside = false;
                        let mut outside = false;
                        let mut j = 0;
                        while j + name.len() <= c.len() {
                            if c[j..j + name.len()] == *name
                                && (j == 0 || !is_ident(c[j - 1]))
                                && (j + name.len() == c.len() || !is_ident(c[j + name.len()]))
                                && j != n0
                            {
                                if j >= span.0 && j < span.1 {
                                    inside = true;
                                } else {
                                    outside = true;
                                }
                            }
                            j += 1;
                        }
                        if inside && !outside {
                            if let Some(body) = close_of(c, n1, '(', ')') {
                                out.push((body + 1, end));
                            }
                        }
                    }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn fresh(source: &[char]) -> Text {
    let text: String = source.iter().collect();
    for n in 0.. {
        let name = if n == 0 { "join_read".to_string() } else { format!("join_read{n}") };
        if !text.contains(&name) {
            return cs(&name);
        }
    }
    unreachable!()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let c = clean(source);
    let Some(opening) = (span.0..span.1.min(c.len())).find(|&i| c[i] == '{') else { return vec![] };
    let globals = externs(&c[..span.0.min(c.len())]);
    if globals.is_empty() {
        return vec![];
    }
    let temp = fresh(source);
    let wide = if source.iter().collect::<String>().contains("s32") { cs("s32") } else { cs("int") };
    let mut out: Vec<(Text, Text)> = vec![];
    for (lo, hi) in regions(source, &c, (opening, span.1.min(c.len()))) {
        let mut i = lo;
        while i + 2 <= hi && out.len() < LIMIT {
            if !word_at(&c, i, "if") {
                i += 1;
                continue;
            }
            let at = i;
            i += 2;
            let Some(paren) = forward(&c, at + 2) else { continue };
            if c[paren] != '(' {
                continue;
            }
            let Some(paren_end) = close_of(&c, paren, '(', ')') else { continue };
            if paren_end >= hi {
                continue;
            }
            // The statement before this `if` must be an `if (..) { .. } else { .. }`.
            let Some(else_close) = back(&c, at) else { continue };
            if else_close < lo || c[else_close] != '}' {
                continue;
            }
            let Some(else_open) = open_of(&c, else_close, '{', '}') else { continue };
            let Some(e) = back(&c, else_open) else { continue };
            if e < 3 || !word_at(&c, e - 3, "else") {
                continue;
            }
            let Some(then_close) = back(&c, e - 3) else { continue };
            if c[then_close] != '}' {
                continue;
            }
            let Some(then_open) = open_of(&c, then_close, '{', '}') else { continue };
            let Some(cond_close) = back(&c, then_open) else { continue };
            if c[cond_close] != ')' {
                continue;
            }
            let Some(cond_open) = open_of(&c, cond_close, '(', ')') else { continue };
            let Some(kw) = back(&c, cond_open) else { continue };
            if kw < 1 || kw < lo || !word_at(&c, kw - 1, "if") {
                continue;
            }
            if back(&c, kw - 1).is_some_and(|p| p >= 3 && word_at(&c, p - 3, "else")) {
                continue;
            }
            if ends_in_jump(&c, then_open, then_close) || ends_in_jump(&c, else_open, else_close) {
                continue;
            }
            if calls(&c, paren + 1, paren_end) {
                continue;
            }
            for (g, ty) in &globals {
                let Some(uses) = reads(&c, paren + 1, paren_end, g) else { continue };
                if uses.is_empty() {
                    continue;
                }
                let mut types = vec![wide.clone()];
                if *ty != wide {
                    types.push(ty.clone());
                }
                for t in types {
                    if out.len() >= LIMIT {
                        break;
                    }
                    let mut read = temp.clone();
                    read.extend(cs(" = "));
                    read.extend_from_slice(g);
                    read.extend(cs("; "));
                    // Edits from the end backwards so earlier positions stay valid.
                    let mut edits: Vec<(usize, usize, Text)> = uses.iter().map(|&u| (u, u + g.len(), temp.clone())).collect();
                    edits.push((else_close, else_close, read.clone()));
                    edits.push((then_close, then_close, read.clone()));
                    let mut decl = cs("\n    ");
                    decl.extend_from_slice(&t);
                    decl.push(' ');
                    decl.extend_from_slice(&temp);
                    decl.push(';');
                    edits.push((opening + 1, opening + 1, decl));
                    edits.sort_by(|a, b| b.0.cmp(&a.0));
                    let mut text = source.to_vec();
                    for (s, e2, r) in edits {
                        text.splice(s..e2, r);
                    }
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "join_test_global_read_arms.variants" => {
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
    fn global_test_after_if_else_is_read_in_both_arms() {
        let src = "extern s16 D_80092E48;\nvoid f(s16 page, s32 *p) {\n    if (p[0] < 2) {\n        p[1] = 0;\n    } else {\n        p[2] = 1;\n    }\n    if (page == D_80092E48 && p[3] < 0x1D) {\n        p[4] = 5;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("void f(s16 page, s32 *p) {\n    s32 join_read;\n"));
        assert!(out[0].contains("p[1] = 0;\n    join_read = D_80092E48; } else {"));
        assert!(out[0].contains("p[2] = 1;\n    join_read = D_80092E48; }\n    if (page == join_read && p[3] < 0x1D)"));
        assert!(out[1].contains("    s16 join_read;\n"));
    }

    #[test]
    fn macro_body_keeps_its_continuations() {
        let src = "extern s16 G;\n#define EMIT(a) \\\n    if ((a) < 2) { \\\n        x = 1; \\\n    } else { \\\n        x = 2; \\\n    } \\\n    if (t == G) { \\\n        x = 3; \\\n    }\nvoid f(s16 t) {\n    s32 x;\n    EMIT(t)\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("x = 1; \\\n    join_read = G; } else { \\\n"));
        assert!(out[0].contains("x = 2; \\\n    join_read = G; } \\\n    if (t == join_read) { \\\n"));
        assert!(out[0].contains("void f(s16 t) {\n    s32 join_read;\n    s32 x;"));
    }

    #[test]
    fn leaves_jumps_writes_calls_and_else_if_chains() {
        let jump = "extern s32 G;\nvoid f(s32 a) {\n    if (a) {\n        return;\n    } else {\n        a = 1;\n    }\n    if (a == G) {\n        a = 2;\n    }\n}\n";
        assert!(run(jump).is_empty());
        let write = "extern s32 G;\nvoid f(s32 a) {\n    if (a) {\n        a = 0;\n    } else {\n        a = 1;\n    }\n    if ((G = a) != 0) {\n        a = 2;\n    }\n}\n";
        assert!(run(write).is_empty());
        let call = "extern s32 G;\nvoid f(s32 a) {\n    if (a) {\n        a = 0;\n    } else {\n        a = 1;\n    }\n    if (g(a) == G) {\n        a = 2;\n    }\n}\n";
        assert!(run(call).is_empty());
        let chain = "extern s32 G;\nvoid f(s32 a) {\n    if (a) {\n        a = 0;\n    } else if (a > 3) {\n        a = 4;\n    } else {\n        a = 1;\n    }\n    if (a == G) {\n        a = 2;\n    }\n}\n";
        assert!(run(chain).is_empty());
        let macro_elsewhere = "extern s32 G;\n#define M(a) if (a) { a = 0; } else { a = 1; } if (a == G) { a = 2; }\nvoid f(s32 a) {\n    M(a)\n}\nvoid h(s32 b) {\n    M(b)\n}\n";
        assert!(run(macro_elsewhere).is_empty());
    }
}
