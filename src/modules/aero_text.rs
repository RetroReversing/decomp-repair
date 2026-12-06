//! Small text helpers the aero-fighters source repairs share: bracket matching and top-level splitting over
//! `&[char]` C text (already comment-blanked by `view`). Not a repair itself.

/// The index of the bracket that closes the one at `open` (`(`, `[` or `{`), or `None`.
pub fn match_close(t: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Spans of `t[from..to]` split at `sep` where no bracket is open (the separators themselves left out).
pub fn split_top(t: &[char], from: usize, to: usize, sep: &str) -> Vec<(usize, usize)> {
    let sep: Vec<char> = sep.chars().collect();
    let (mut depth, mut start, mut out, mut i) = (0i64, from, vec![], from);
    while i < to {
        let c = t[i];
        if matches!(c, '(' | '[' | '{') {
            depth += 1;
        } else if matches!(c, ')' | ']' | '}') {
            depth -= 1;
        } else if depth == 0 && t[i..to.min(i + sep.len())] == sep[..] && i + sep.len() <= to {
            out.push((start, i));
            i += sep.len();
            start = i;
            continue;
        }
        i += 1;
    }
    out.push((start, to));
    out
}

/// `(start, end)` narrowed past the whitespace at both ends.
pub fn trim_span(t: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    while start < end && t[start].is_whitespace() {
        start += 1;
    }
    while end > start && t[end - 1].is_whitespace() {
        end -= 1;
    }
    (start, end)
}

/// The first index at or after `from` that is not whitespace.
pub fn skip_ws(t: &[char], mut from: usize) -> usize {
    while from < t.len() && t[from].is_whitespace() {
        from += 1;
    }
    from
}

/// The text of `t[a..b]`.
pub fn text(t: &[char], a: usize, b: usize) -> String {
    t[a..b].iter().collect()
}

/// True when `word` is a whole identifier-like word (letters, digits, `_`).
pub fn is_ident(word: &str) -> bool {
    let mut cs = word.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The indentation (spaces and tabs) of the line `at` is on.
pub fn indent_of(t: &[char], at: usize) -> String {
    let mut start = at;
    while start > 0 && t[start - 1] != '\n' {
        start -= 1;
    }
    t[start..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}
