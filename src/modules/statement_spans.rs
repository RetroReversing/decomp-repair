//! statement_spans: where statements, brackets and the uses of a name are in a function's blanked text (no comments, no
//! strings), by byte. Shared by the modules that move whole statements; it proposes nothing itself.

pub fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The places of `name` as a variable: no member of a record, no part of a longer name.
pub fn uses(b: &[u8], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n = name.as_bytes();
    (from..to.saturating_sub(n.len()))
        .filter(|&i| b[i..].starts_with(n) && !word(b[i - 1]) && !word(b[i + n.len()]))
        .filter(|&i| {
            let before = b[..i].iter().rposition(|c| !c.is_ascii_whitespace()).unwrap_or(0);
            b[before] != b'.' && !(b[before] == b'>' && b[before - 1] == b'-')
        })
        .collect()
}

/// A line that declares one name without a value: `(type, name)`.
pub fn declaration(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?.trim_end();
    if t.is_empty() || !t.bytes().all(|c| word(c) || c == b'*' || c.is_ascii_whitespace()) {
        return None;
    }
    let at = t.bytes().rposition(|c| !word(c))? + 1;
    let (kind, name) = (t[..at].trim(), &t[at..]);
    let first = kind.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?;
    let plain = !name.is_empty() && !name.as_bytes()[0].is_ascii_digit();
    (plain && !["return", "goto", "static", "extern", "typedef", "case", "else", "register", ""].contains(&first)).then_some((kind, name))
}

/// The byte after the bracket that closes the one at `at`.
pub fn closed(b: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in b.iter().enumerate().skip(at) {
        match c {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The end of the statement that starts at `at`, with any `else` of it.
pub fn statement_end(b: &[u8], mut at: usize) -> Option<usize> {
    let skip = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        i
    };
    at = skip(at);
    let long = (at..b.len()).take_while(|&i| word(b[i])).count();
    match &b[at..at + long] {
        b"" if b[at] == b'{' => closed(b, at),
        b"if" | b"while" | b"for" | b"switch" => {
            let end = statement_end(b, closed(b, skip(at + long))?)?;
            let next = skip(end);
            if &b[at..at + long] == b"if" && b[next..].starts_with(b"else") && !b.get(next + 4).is_some_and(|&c| word(c)) {
                return statement_end(b, next + 4);
            }
            Some(end)
        }
        b"do" => {
            let end = statement_end(b, at + 2)?;
            Some(end + b[end..].iter().position(|&c| c == b';')? + 1)
        }
        b"else" | b"case" | b"default" => None,
        _ => {
            let mut i = at;
            while i < b.len() {
                match b[i] {
                    b';' => return Some(i + 1),
                    b'(' | b'[' | b'{' => i = closed(b, i)?,
                    b'}' | b':' if b[i] == b'}' || !b[at..i].contains(&b'?') => return None,
                    _ => i += 1,
                }
            }
            None
        }
    }
}

/// The start of the statement `at` is in: what follows the last `;`, `{` or `}` before it, blanks skipped.
pub fn statement_start(b: &[u8], at: usize) -> usize {
    let from = b[..at].iter().rposition(|c| b";{}".contains(c)).map_or(0, |i| i + 1);
    from + b[from..at].iter().take_while(|c| c.is_ascii_whitespace()).count()
}

/// The braces around `at`, inside the body that opens at `open`: `(the byte after the opening one, the closing one)`.
pub fn block_around(b: &[u8], open: usize, at: usize) -> Option<(usize, usize)> {
    let mut stack = vec![];
    for (i, c) in b.iter().enumerate().take(at).skip(open) {
        match c {
            b'{' => stack.push(i),
            b'}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    let from = *stack.last()?;
    Some((from + 1, closed(b, from)? - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_end_where_they_do() {
        let c = "{ if (a) { b; } else if (c) d; do { e; } while (0); f(\n1); }";
        let ends = |at: usize| &c[..statement_end(c.as_bytes(), at).unwrap()];
        assert!(ends(1).ends_with("d;"));
        assert!(ends(c.find("do").unwrap()).ends_with("while (0);"));
        assert!(ends(c.find("f(").unwrap()).ends_with("1);"));
        assert_eq!(block_around(c.as_bytes(), 0, c.find("e;").unwrap()).map(|(a, z)| c[a..z].trim()), Some("e;"));
        assert_eq!(statement_start(c.as_bytes(), c.find("1);").unwrap()), c.find("f(").unwrap());
    }

    #[test]
    fn uses_leave_members_out() {
        let c = " a + p->a + p.a + aa + a;";
        assert_eq!(uses(c.as_bytes(), "a", 1, c.len()), vec![1, c.len() - 2]);
        assert_eq!(declaration(" struct T *p;"), Some(("struct T *", "p")));
        assert_eq!(declaration("return p;"), None);
    }
}
