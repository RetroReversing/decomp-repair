//! What a candidate must still be after a repair rewrote it: C with balanced brackets, nothing executable outside a
//! function, and no statement ahead of a declaration the source kept in order.
//!
//! The library never compiles, so a repair that writes broken C is only found by its callers' compilers, one wasted
//! trial at a time: five families did so on nearly every candidate for weeks (a declaration rewritten into
//! `char *(s16 *)temp;`, `return x;` after the function's closing brace, an assignment moved above the declarations),
//! about 96,000 failed compiles on one caller's games, and each had a unit test that passed because it only looked for
//! the new text. These checks are cheap enough to run on every candidate in a test (`tests/candidate_shape.rs` runs
//! every declared repair over a few made-up functions); they are not a parser and pass plenty of wrong C.
use super::csource::{blank, find};

const STARTS_DECLARATION: [&str; 20] = [
    "auto", "char", "const", "double", "enum", "extern", "float", "int", "long", "register", "short", "signed", "static",
    "struct", "typedef", "union", "unsigned", "void", "volatile", "inline",
];
const STARTS_STATEMENT: [&str; 13] = [
    "break", "case", "continue", "default", "do", "else", "for", "goto", "if", "return", "sizeof", "switch", "while",
];

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifier starting at `at`, if one does.
fn ident(text: &[char], at: usize) -> Option<&[char]> {
    let first = *text.get(at)?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let end = (at..text.len()).find(|&k| !word(text[k])).unwrap_or(text.len());
    Some(&text[at..end])
}

fn is(name: &[char], words: &[&str]) -> bool {
    words.iter().any(|w| w.chars().eq(name.iter().copied()))
}

/// Whether one statement of blanked C reads as a declaration: it starts with a type keyword, or with two names in a
/// row (`Mesh *mesh = ...`, `s32 a, b;`, `Fn (*call)(void *);`). `a * b;` reads as one too, which no repair writes.
pub fn declaration(statement: &[char]) -> bool {
    let start = statement.iter().position(|c| !c.is_whitespace()).unwrap_or(statement.len());
    let Some(first) = ident(statement, start) else { return false };
    if is(first, &STARTS_DECLARATION) {
        return true;
    }
    if is(first, &STARTS_STATEMENT) {
        return false;
    }
    let mut at = start + first.len();
    let (mut spaced, mut starred) = (false, false);
    while let Some(&c) = statement.get(at) {
        match c {
            c if c.is_whitespace() => spaced = true,
            '*' => starred = true,
            '(' if spaced || starred => {
                // `Fn (*call)(...)`: a parenthesised pointer declarator
                let inner = (at + 1..statement.len()).find(|&k| !statement[k].is_whitespace());
                return inner.is_some_and(|k| statement[k] == '*');
            }
            _ => break,
        }
        at += 1;
    }
    (spaced || starred) && ident(statement, at).is_some_and(|second| !is(second, &STARTS_STATEMENT))
}

/// `(start, end)` of each statement directly inside the block opened at `opening` (a `{` of blanked C): up to its `;`,
/// or to the `}` of a block it ends with.
pub fn statements(clean: &[char], opening: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut start, mut round, mut curly) = (vec![], opening + 1, 0i64, 0i64);
    for at in opening + 1..clean.len() {
        match clean[at] {
            '(' => round += 1,
            ')' => round -= 1,
            '{' => curly += 1,
            '}' if curly == 0 => break,
            '}' => {
                curly -= 1;
                if curly == 0 && round == 0 {
                    spans.push((start, at + 1));
                    start = at + 1;
                }
            }
            ';' if curly == 0 && round == 0 => {
                spans.push((start, at + 1));
                start = at + 1;
            }
            _ => {}
        }
    }
    spans.into_iter().filter(|&(a, b)| clean[a..b].iter().any(|c| !c.is_whitespace() && *c != ';')).collect()
}

fn balanced(clean: &[char]) -> bool {
    let mut open: Vec<char> = vec![];
    for &c in clean {
        match c {
            '(' | '[' | '{' => open.push(c),
            ')' | ']' | '}' => {
                let want = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if open.pop() != Some(want) {
                    return false;
                }
            }
            _ => {}
        }
    }
    open.is_empty()
}

/// How many `return`s and `goto`s stand outside every brace.
fn loose_jumps(clean: &[char]) -> usize {
    let (mut depth, mut count, mut at) = (0i64, 0, 0);
    while at < clean.len() {
        match clean[at] {
            '{' => depth += 1,
            '}' => depth -= 1,
            c if word(c) && (at == 0 || !word(clean[at - 1])) => {
                let name = ident(clean, at).unwrap_or(&clean[at..at + 1]);
                if depth == 0 && is(name, &["return", "goto"]) {
                    count += 1;
                }
                at += name.len().max(1);
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    count
}

/// How many declarations of `name`'s outermost block come after one of its statements (C89 refuses each).
fn late_declarations(text: &[char], clean: &[char], name: &[char]) -> Option<usize> {
    let (from, to) = find(text, name)?;
    let opening = (from..to.min(clean.len())).find(|&k| clean[k] == '{')?;
    let (mut code, mut late) = (false, 0);
    for (a, b) in statements(clean, opening) {
        if declaration(&clean[a..b]) {
            late += code as usize;
        } else {
            code = true;
        }
    }
    Some(late)
}

/// What is wrong with `candidate` that was not already wrong with `source`, in words; empty when nothing is.
pub fn problems(source: &[char], candidate: &[char], name: &[char]) -> Vec<&'static str> {
    let (before, after) = (blank(source), blank(candidate));
    let mut found = vec![];
    if balanced(&before) && !balanced(&after) {
        found.push("unbalanced brackets");
        return found; // the other checks count braces
    }
    if loose_jumps(&after) > loose_jumps(&before) {
        found.push("a return or goto outside every function");
    }
    match (late_declarations(source, &before, name), late_declarations(candidate, &after, name)) {
        (Some(had), Some(has)) if has > had => found.push("a statement ahead of a declaration"),
        (Some(_), None) => found.push("the function is gone"),
        _ => {}
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    #[test]
    fn tells_declarations_from_statements() {
        for text in ["s32 a;", "  u8 *p = q;", "s32 a, b;", "unsigned x;", "struct { s32 a; } pair;", "Fn (*call)(void *);",
                     "Mesh *mesh = a->mesh;", "register s32 i;", "f32 m[4][4];"] {
            assert!(declaration(&cs(text)), "{text}");
        }
        for text in ["a = b;", "*p = 3;", "return x;", "f(a, b);", "goto done;", "p->x = 1;", "(void) x;", "i++;", "else x = 1;",
                     "if (a) { s32 b; }", "a[1] = 2;", "x = y * z;"] {
            assert!(!declaration(&cs(text)), "{text}");
        }
    }

    #[test]
    fn names_what_a_rewrite_broke() {
        let source = cs("void f(s32 a) {\n    char *t;\n    s32 x = 1;\n    t = g(a);\n    x = *t;\n}\n");
        let name = cs("f");
        assert!(problems(&source, &source, &name).is_empty());
        let cases = [
            ("void f(s32 a) {\n    char *(s16 *)t;\n    s32 x = 1;\n    t = g(a);\n    x = *t;\n}\n", vec![]), // not seen here: brackets balance
            ("void f(s32 a) {\n    char *t;\n    s32 x = 1;\n    t = g(a);\n    x = *t;\n}    return t;\n", vec!["a return or goto outside every function"]),
            ("void f(s32 a) {\n    t = g(a);\n    char *t;\n    s32 x = 1;\n    x = *t;\n}\n", vec!["a statement ahead of a declaration"]),
            ("void f(s32 a) {\n    char *t;\n    s32 x = 1;\n    t = f32) (a + 1;\n    x = *t;\n}\n", vec!["unbalanced brackets"]),
            ("void f(s32 a) {\n    char *t;\n    s32 x = 1;\n    t = g)(a;\n    x = *t;\n}\n", vec!["unbalanced brackets"]),
        ];
        for (text, want) in cases {
            assert_eq!(problems(&source, &cs(text), &name), want, "{text}");
        }
    }

    #[test]
    fn a_source_that_already_mixes_them_is_not_blamed_on_the_repair() {
        let source = cs("void f(void) {\n    g();\n    s32 x;\n    x = 1;\n}\n");
        let moved = cs("void f(void) {\n    g();\n    s32 x;\n    x = 2;\n}\n");
        assert!(problems(&source, &moved, &cs("f")).is_empty());
    }
}
