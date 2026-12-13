//! Which `&` is C's address-of operator. A bare `&\s*name` also matches the second `&` of `flags && name` and a bitwise
//! `flags & name`: rewriting that `&name` changes the program (`&& D_800025FC` became `&& &__base_D_800025FC`), and
//! reading it as "its address is taken" drops children for nothing. Patterns use `(?&)` (see `pyre`) for this test.

use crate::unicode::{isspace, isword};

/// Words after which a `&` starts an operand.
const KEYWORDS: [&str; 5] = ["return", "else", "case", "do", "goto"];
const TYPE_WORDS: [&str; 13] =
    ["void", "char", "short", "int", "long", "float", "double", "signed", "unsigned", "struct", "union", "enum", "const"];

/// Whether `t[at]` is a unary `&`: not half of `&&` or `&=`, and not preceded by the end of an operand. A `)` ends an
/// operand unless it closes a cast (`(u8 *) &x`) or a statement's condition (`if (a) &x;`). Where the text before is
/// missing (a slice that starts at the `&`), it counts as unary.
pub fn unary_amp(t: &[char], at: usize) -> bool {
    if t.get(at) != Some(&'&') || matches!(t.get(at + 1), Some('&' | '=')) {
        return false;
    }
    let end = trimmed(t, at);
    if end == 0 {
        return true;
    }
    match t[end - 1] {
        '&' => end < at, // `&&name` against `a & &name`
        ']' => false,
        ')' => after_parenthesis(t, end - 1),
        c if isword(c) => KEYWORDS.contains(&word_before(t, end).as_str()),
        _ => true,
    }
}

fn trimmed(t: &[char], mut end: usize) -> usize {
    while end > 0 && isspace(t[end - 1]) {
        end -= 1;
    }
    end
}

fn word_before(t: &[char], end: usize) -> String {
    let start = t[..end].iter().rposition(|&c| !isword(c)).map_or(0, |i| i + 1);
    t[start..end].iter().collect()
}

fn after_parenthesis(t: &[char], close: usize) -> bool {
    let mut depth = 0usize;
    for open in (0..=close).rev() {
        match t[open] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    let word = word_before(t, trimmed(t, open));
                    return match word.as_str() {
                        "if" | "while" | "for" | "switch" => true,
                        "" | "return" | "case" | "else" | "do" => is_type(&t[open + 1..close]),
                        _ => false, // a call's result, or `sizeof(x)`
                    };
                }
            }
            _ => {}
        }
    }
    true // the `(` is outside the slice
}

/// Whether a parenthesised text names a type, so the parentheses are a cast.
fn is_type(inner: &[char]) -> bool {
    let text: String = inner.iter().collect();
    if text.contains("*)") {
        return true; // a pointer to an array or a function
    }
    let named = text.trim().trim_end_matches(|c: char| c == '*' || isspace(c));
    if named.is_empty() || !named.chars().all(|c| isword(c) || isspace(c)) {
        return false;
    }
    text.trim_end().ends_with('*')
        || named.split_whitespace().any(|w| {
            TYPE_WORDS.contains(&w)
                || matches!(w.strip_prefix(['s', 'u', 'f']), Some("8" | "16" | "32" | "64"))
                || w.ends_with("_t")
                || (w.starts_with(|c: char| c.is_ascii_uppercase()) && w.contains(|c: char| c.is_ascii_lowercase()))
        })
}

#[cfg(test)]
mod tests {
    fn found(src: &str) -> bool {
        let t: Vec<char> = src.chars().collect();
        crate::pyre::Regex::new(&r"(?&)\s*G\b".chars().collect::<Vec<_>>(), 0).unwrap().search(&t, 0).is_some()
    }

    #[test]
    fn address_of() {
        for src in ["&G", "x = &G;", "f(a, &G)", "return &G;", "(u8 *) &G", "(s32)&G", "(Vec3f *)&G", "if (a) &G;",
                    "a && &G", "a & &G", "x = y + &G[1]", "!&G"] {
            assert!(found(src), "{src}");
        }
    }

    #[test]
    fn and_operators() {
        for src in ["a && G", "a &&G", "(a == 0) && G", "a & G", "a &G", "a[0] &G", "(a | b) & G", "(x) & G", "f(s32) & G",
                    "sizeof(s32) & G", "a &= G", "0x80 & G", "a &\n  G"] {
            assert!(!found(src), "{src}");
        }
    }
}
