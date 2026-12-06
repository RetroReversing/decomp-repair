//! Line-level helpers shared by the block-boundary repairs (`statement_into_next_block`, `reused_temp_own_local`,
//! `scoped_pointer_capture`, `array_store_pointer_fence`): the function body as source lines, brace depth per line,
//! whole-word identifier search and replacement, and the declared type of a local or global.
use super::integer_repair_support::view;

/// The source split into lines (without their `\n`) and the half-open range of line indices inside the function's
/// body (the lines after the one holding the opening `{`, up to the one holding the closing `}`).
#[derive(Clone)]
pub struct Body {
    pub lines: Vec<String>,
    pub first: usize,
    pub last: usize,
}

impl Body {
    pub fn join(lines: &[String]) -> Vec<char> {
        lines.join("\n").chars().collect()
    }
}

/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn body(source: &[char], name: &[char]) -> Option<Body> {
    let key: String = "body_line_support.body".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || body_uncached(source, name))
}

fn body_uncached(source: &[char], name: &[char]) -> Option<Body> {
    let part = view(source, name)?;
    let text: String = source.iter().collect();
    let line_of = |k: usize| source[..k.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let first = line_of(part.opening) + 1;
    let last = line_of(part.end.saturating_sub(1));
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if first > last || last > lines.len() {
        return None;
    }
    Some(Body { lines, first, last })
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn is_ident(t: &str) -> bool {
    !t.is_empty() && t.chars().all(word) && !t.chars().next().unwrap().is_ascii_digit()
}

/// Byte offsets of whole-word occurrences of `v` in `line`.
pub fn find_ident(line: &str, v: &str) -> Vec<usize> {
    let mut out = vec![];
    let b = line.as_bytes();
    let mut from = 0;
    // an empty name (a declaration line ending in `*`) is nowhere: it matches at every offset, past the end too
    if v.is_empty() {
        return out;
    }
    while let Some(k) = line[from..].find(v) {
        let at = from + k;
        let before = at == 0 || !word(b[at - 1] as char);
        let end = at + v.len();
        let after = end >= b.len() || !word(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = at + v.len();
    }
    out
}

pub fn has_ident(line: &str, v: &str) -> bool {
    !find_ident(line, v).is_empty()
}

pub fn replace_ident(line: &str, v: &str, new: &str) -> String {
    let hits = find_ident(line, v);
    let mut out = String::new();
    let mut last = 0;
    for at in hits {
        out.push_str(&line[last..at]);
        out.push_str(new);
        last = at + v.len();
    }
    out.push_str(&line[last..]);
    out
}

/// Net change of brace depth over a line (string and character literals are not expected in these spans).
pub fn delta(line: &str) -> i32 {
    line.chars().map(|c| if c == '{' { 1 } else if c == '}' { -1 } else { 0 }).sum()
}

/// The line assigns `v` as a whole statement: `v = E;` (not `==`), or a compound `v += E;`, `v++;`, `v--;`.
pub fn assigns(line: &str, v: &str) -> bool {
    for at in find_ident(line, v) {
        let rest = line[at + v.len()..].trim_start();
        if (rest.starts_with('=') && !rest.starts_with("=="))
            || rest.starts_with("++")
            || rest.starts_with("--")
            || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "%="].iter().any(|o| rest.starts_with(o))
        {
            return true;
        }
        let before = line[..at].trim_end();
        if before.ends_with("++") || before.ends_with("--") || before.ends_with('&') && !before.ends_with("&&") {
            return true;
        }
    }
    false
}

/// `v = E;` as the whole line: the value text.
pub fn plain_assignment<'a>(line: &'a str, v: &str) -> Option<&'a str> {
    let t = line.trim();
    let rest = t.strip_prefix(v)?.trim_start();
    let rest = rest.strip_prefix('=')?;
    if rest.starts_with('=') || !t.ends_with(';') || t.contains('{') || t.contains('}') {
        return None;
    }
    Some(rest.trim().trim_end_matches(';').trim())
}

/// The declared type of `name` in a `T name;` / `T *name;` / `extern T name;` line of the source, and whether the
/// declaration is an array (`T name[N];`, the type then being the element type).
pub fn declared(lines: &[String], name: &str) -> Option<(String, bool)> {
    for line in lines {
        let mut l = line.trim();
        if let Some(r) = l.strip_prefix("extern ") {
            l = r.trim();
        }
        let Some(decl) = l.strip_suffix(';') else { continue };
        if decl.contains('=') || decl.contains('(') || decl.contains(',') || decl.contains('{') {
            continue;
        }
        let hits = find_ident(decl, name);
        if hits.len() != 1 {
            continue;
        }
        let at = hits[0];
        let ty = decl[..at].trim_end();
        let tail = decl[at + name.len()..].trim();
        if ty.is_empty() || ty.starts_with("return") || ty.starts_with("goto") || !ty.chars().all(|c| word(c) || c == ' ' || c == '*') {
            continue;
        }
        if !ty.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
            continue;
        }
        if tail.is_empty() {
            return Some((ty.to_string(), false));
        }
        if tail.starts_with('[') && tail.ends_with(']') && tail.matches('[').count() == 1 {
            return Some((ty.to_string(), true));
        }
    }
    None
}

/// A fresh identifier with `stem`, absent from the whole source.
pub fn fresh(lines: &[String], stem: &str) -> String {
    (0..)
        .map(|n| if n == 0 { stem.to_string() } else { format!("{stem}{n}") })
        .find(|w| !lines.iter().any(|l| has_ident(l, w)))
        .unwrap()
}

pub fn indent(line: &str) -> String {
    line.chars().take_while(|c| c.is_whitespace()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_name_is_nowhere() {
        assert!(find_ident("    s32 value *;", "").is_empty());
        assert!(declared(&["    s32 value *;".to_string()], "").is_none());
        assert_eq!(find_ident("a = ab + a;", "a"), [0, 9]);
    }
}
