//! Text helpers shared by four Rust-only repairs taught by one SN64 GCC 2.7.2 renderer loop (1,083 instructions):
//! `loop_store_literal_local`, `division_operand_inline`, `table_index_add_in_place` and `induction_copy_barrier`.
//! Byte offsets into an ASCII source; scans read `csource::blank`'s copy (comments and literals as spaces, the same
//! length) so a brace or a name inside a comment never counts, and edits apply to the source itself.
use super::csource::{blank, find};

/// The C words that start a declaration (`s32 x;`, `void *p;`).
pub const TYPES: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned",
    "signed", "float", "double", "void", "struct", "union", "const", "volatile", "register",
];

/// The integer types a value local or a counter may have for the integer rewrites.
pub const INT_TYPES: &[&str] = &["s32", "int", "u32", "signed int", "unsigned int", "s16", "u16", "s8", "u8"];

/// One function of the source: the text, its blanked copy, the body's `{` and the index just past its `}`.
pub struct Function {
    pub text: String,
    pub clean: String,
    pub open: usize,
    pub end: usize,
}

pub fn function(source: &[char], name: &[char]) -> Option<Function> {
    if !source.iter().all(char::is_ascii) {
        return None;
    }
    let (start, stop) = find(source, name)?;
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let open = clean[start..stop].find('{')? + start;
    let end = close(clean.as_bytes(), open)?;
    Some(Function { text, clean, open, end })
}

pub fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// A C identifier (not a number).
pub fn identifier(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(is_ident) && !t.as_bytes()[0].is_ascii_digit()
}

/// The index just past the bracket matching `b[at]` (`(`, `[` or `{`) in blanked text.
pub fn close(b: &[u8], at: usize) -> Option<usize> {
    let (open, shut) = match b.get(at)? {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

pub fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

pub fn word_at(b: &[u8], at: usize, w: &str) -> bool {
    let wb = w.as_bytes();
    b.len() >= at + wb.len()
        && &b[at..at + wb.len()] == wb
        && (at == 0 || !is_ident(b[at - 1]))
        && !b.get(at + wb.len()).is_some_and(|&c| is_ident(c))
}

/// Every whole-word occurrence of `w` in `b[from..to]`.
pub fn occurrences(b: &[u8], from: usize, to: usize, w: &str) -> Vec<usize> {
    (from..to.min(b.len())).filter(|&i| word_at(b, i, w)).collect()
}

/// An integer literal (`0x1000`, `4096`, `0xF0U`), with its value.
pub fn literal(t: &str) -> Option<i64> {
    let d = t.trim().trim_end_matches(['u', 'U']);
    if d.is_empty() || d.len() > 18 {
        return None;
    }
    if let Some(h) = d.strip_prefix("0x").or_else(|| d.strip_prefix("0X")) {
        if h.is_empty() || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        return i64::from_str_radix(h, 16).ok();
    }
    if !d.bytes().all(|c| c.is_ascii_digit()) || (d.len() > 1 && d.starts_with('0')) {
        return None;
    }
    d.parse().ok()
}

/// The end (exclusive) of the literal or identifier token starting at `at`.
pub fn token_end(b: &[u8], at: usize) -> usize {
    let mut i = at;
    while i < b.len() && is_ident(b[i]) {
        i += 1;
    }
    i
}

/// The start of the identifier ending just before `at` (`at` itself when there is none).
pub fn token_start(b: &[u8], at: usize) -> usize {
    let mut i = at;
    while i > 0 && is_ident(b[i - 1]) {
        i -= 1;
    }
    i
}

pub fn indent_of(text: &str, at: usize) -> String {
    let a = text[..at].rfind('\n').map_or(0, |p| p + 1);
    text[a..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// `base`, or `base1`, `base2`.. when the text already holds the name.
pub fn fresh(text: &str, base: &str) -> String {
    let b = text.as_bytes();
    (0..)
        .map(|n| if n == 0 { base.to_string() } else { format!("{base}{n}") })
        .find(|name| occurrences(b, 0, b.len(), name).is_empty())
        .unwrap()
}

/// The `;` that ends the statement starting at `at` (brackets skipped), in blanked text.
pub fn statement_end(b: &[u8], from: usize, to: usize) -> Option<usize> {
    let mut i = from;
    while i < to {
        match b[i] {
            b'(' | b'[' | b'{' => i = close(b, i)?,
            b';' => return Some(i),
            b'}' => return None,
            _ => i += 1,
        }
    }
    None
}

/// The start of the statement holding `at`: just past the previous `;`, `{`, `}` or `case ..:`/label colon (skipping
/// whitespace).
pub fn statement_start(b: &[u8], at: usize) -> usize {
    let mut i = at;
    let mut depth = 0i32;
    while i > 0 {
        match b[i - 1] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => {
                if depth == 0 {
                    break;
                }
                depth -= 1
            }
            b';' | b'{' | b'}' if depth == 0 => break,
            // a `case 0:` or label ends the statement before (not C++'s `::`)
            b':' if depth == 0 && (i < 2 || b[i - 2] != b':') && b.get(i) != Some(&b':') => break,
            _ => {}
        }
        i -= 1;
    }
    skip_ws(b, i)
}

/// The text of the declaration of local `ident` in the body (`s32 x;`, `void *p = q;`, one declarator per statement),
/// as (type text with its `*`s, the statement's start, the index just past its `;`).
pub fn declaration(f: &Function, ident: &str) -> Option<(String, usize, usize)> {
    let b = f.clean.as_bytes();
    for at in occurrences(b, f.open, f.end, ident) {
        let start = statement_start(b, at);
        let first_end = token_end(b, start);
        if start >= at || !TYPES.contains(&&f.clean[start..first_end]) {
            continue;
        }
        let head = f.clean[start..at].trim_end();
        if head.contains([',', '(', '=', '[']) {
            continue;
        }
        let after = skip_ws(b, at + ident.len());
        if !matches!(b.get(after), Some(b';') | Some(b'=')) {
            continue;
        }
        let stop = statement_end(b, at, f.end)?;
        let ty = head.split_whitespace().collect::<Vec<_>>().join(" ");
        return Some((ty, start, stop + 1));
    }
    None
}

/// The index just past the function's leading declarations (where a new local may be declared).
pub fn declarations_end(f: &Function) -> usize {
    let b = f.clean.as_bytes();
    let mut at = skip_ws(b, f.open + 1);
    loop {
        let word = &f.clean[at..token_end(b, at)];
        if !TYPES.contains(&word) && !(identifier(word) && looks_like_typedef_decl(b, at)) {
            return at;
        }
        match statement_end(b, at, f.end) {
            Some(semi) if !f.clean[at..semi].contains('{') => at = skip_ws(b, semi + 1),
            _ => return at,
        }
    }
}

/// `Type name;` or `Type *name = ..;` with a typedef name: two identifiers in a row (or one and a `*`) before `;`/`=`.
fn looks_like_typedef_decl(b: &[u8], at: usize) -> bool {
    let first = token_end(b, at);
    let mut i = skip_ws(b, first);
    while b.get(i) == Some(&b'*') {
        i = skip_ws(b, i + 1);
    }
    let second = token_end(b, i);
    second > i && matches!(b.get(skip_ws(b, second)), Some(b';') | Some(b'=') | Some(b'['))
}

/// Whether the occurrence of a name at `at` is the target of a plain assignment (`x = ..`, not `x == ..`).
pub fn assigned_at(b: &[u8], at: usize, len: usize) -> bool {
    let i = skip_ws(b, at + len);
    b.get(i) == Some(&b'=') && b.get(i + 1) != Some(&b'=')
        && (at == 0 || !matches!(b[skip_back(b, at)], b'.' | b'>' | b'*' | b'&' | b'['))
}

fn skip_back(b: &[u8], at: usize) -> usize {
    let mut i = at;
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i.saturating_sub(1)
}

/// The loops of `b[from..to]`: (statement start, body `{`, body end just past `}`, statement end).
pub fn loops(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    for i in from..to {
        if word_at(b, i, "do") {
            let open = skip_ws(b, i + 2);
            if b.get(open) != Some(&b'{') {
                continue;
            }
            let Some(end) = close(b, open) else { continue };
            let w = skip_ws(b, end);
            if !word_at(b, w, "while") {
                continue;
            }
            let p = skip_ws(b, w + 5);
            let Some(q) = close(b, p) else { continue };
            let semi = skip_ws(b, q);
            if b.get(semi) == Some(&b';') {
                out.push((i, open, end, semi + 1));
            }
        } else if word_at(b, i, "while") || word_at(b, i, "for") {
            let before = b[from..i].iter().rposition(|c| !c.is_ascii_whitespace()).map(|x| b[from + x]);
            let p = skip_ws(b, i + if b[i] == b'w' { 5 } else { 3 });
            if b.get(p) != Some(&b'(') || before == Some(b'}') {
                continue;
            }
            let Some(q) = close(b, p) else { continue };
            let open = skip_ws(b, q);
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open) {
                    out.push((i, open, end, end));
                }
            }
        }
    }
    out
}

/// The innermost loop whose body holds `at`.
pub fn innermost_loop(b: &[u8], from: usize, to: usize, at: usize) -> Option<(usize, usize, usize, usize)> {
    loops(b, from, to).into_iter().filter(|l| l.1 < at && at < l.2).min_by_key(|l| l.2 - l.1)
}

/// The whole line(s) of the statement `b[start..stop]` when it stands alone on them: (line start, index past the `\n`).
pub fn own_lines(text: &str, start: usize, stop: usize) -> Option<(usize, usize)> {
    let a = text[..start].rfind('\n').map_or(0, |p| p + 1);
    if !text[a..start].trim().is_empty() {
        return None;
    }
    let rest = &text[stop..];
    let nl = rest.find('\n')?;
    if !rest[..nl].trim().is_empty() {
        return None;
    }
    Some((a, stop + nl + 1))
}

/// Applies `(start, end, replacement)` edits (non-overlapping) to `text`, last first.
pub fn apply(text: &str, mut edits: Vec<(usize, usize, String)>) -> Option<String> {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    for pair in edits.windows(2) {
        if pair[1].1 > pair[0].0 {
            return None;
        }
    }
    let mut out = text.to_string();
    for (s, e, r) in edits {
        out.replace_range(s..e, &r);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::cs;

    #[test]
    fn finds_declarations_and_their_end() {
        let src = "void f(void) {\n    void *p;\n    s32 x = 3;\n    Foo *q;\n    x = 1;\n}\n";
        let f = function(&cs(src), &cs("f")).unwrap();
        assert_eq!(declaration(&f, "p").map(|d| d.0), Some("void *".to_string()));
        assert_eq!(declaration(&f, "x").map(|d| d.0), Some("s32".to_string()));
        assert_eq!(&f.text[declarations_end(&f)..declarations_end(&f) + 6], "x = 1;");
    }
}
