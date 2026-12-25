//! The wire format of `moddiff` (rust/src/bin/moddiff.rs), `tests/module_diff.py`, and the in-process FFI.
//! Arguments in: text and strings are either `u:<escaped utf-8>` (in-process FFI) or code points in hex joined by `.`
//! (`-` empty, CLI `moddiff`); ints decimal; bools `0`/`1`; lists `[x,y,...]`; `none` is `none`.
//! Answers out: `ni`, `none`, `i:N`, `b:0|1`, `s:<hex>` (or `u:<escaped utf-8>` in raw mode), `[a,b,...]`, `(a,b,...)`.
use std::cell::Cell;

thread_local! {
    static RAW_UTF8: Cell<bool> = const { Cell::new(false) };
    static TAGGED: Cell<bool> = const { Cell::new(false) };
}

/// The tagged answer mode (`decomprepair_dispatch_json2`): an arm that answers a set writes it as `{a,b}` (`{~}` when empty) instead of
/// a list, so the JSON can say `{"s":[...]}`. Per thread, like the raw-text mode; returns the previous setting.
pub fn set_tagged(enabled: bool) -> bool {
    TAGGED.with(|c| c.replace(enabled))
}

/// A set answer: `{a,b}` in the tagged mode (`{~}` for the empty set), a plain list otherwise (what every caller read before).
pub fn wire_set<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
    if !TAGGED.with(|c| c.get()) {
        return list(v, f);
    }
    if v.is_empty() {
        return "{~}".into();
    }
    format!("{{{}}}", v.iter().map(f).collect::<Vec<_>>().join(","))
}

/// A string argument as the in-process FFI sends it (`u:` and the escapes `_RAW_ENC` makes), for tests of `dispatch` (also
/// those of the library's modules, another crate).
pub fn wire(text: &str) -> String {
    let mut out = String::from("u:");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\T"),
            '\n' => out.push_str("\\N"),
            ',' => out.push_str("\\C"),
            '[' => out.push_str("\\L"),
            ']' => out.push_str("\\R"),
            '(' => out.push_str("\\P"),
            ')' => out.push_str("\\Q"),
            '=' => out.push_str("\\E"),
            '{' => out.push_str("\\B"),
            '}' => out.push_str("\\D"),
            c => out.push(c),
        }
    }
    out
}

pub fn set_raw_utf8(enabled: bool) -> bool {
    RAW_UTF8.with(|c| c.replace(enabled))
}

thread_local! {
    static DECODED: std::cell::RefCell<Vec<(String, std::rc::Rc<Vec<char>>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `unescape_utf8(raw)`, kept for the last few long texts this thread decoded (most recent first).
fn decoded(raw: &str) -> Vec<char> {
    DECODED.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(at) = list.iter().position(|(k, _)| k.len() == raw.len() && k == raw) {
            let hit = list.remove(at);
            let out = (*hit.1).clone();
            list.insert(0, hit);
            return out;
        }
        let made = std::rc::Rc::new(unescape_utf8(raw));
        list.insert(0, (raw.to_string(), std::rc::Rc::clone(&made)));
        list.truncate(8);
        (*made).clone()
    })
}

fn unescape_utf8(raw: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('T') => out.push('\t'),
                Some('N') => out.push('\n'),
                Some('C') => out.push(','),
                Some('L') => out.push('['),
                Some('R') => out.push(']'),
                Some('P') => out.push('('),
                Some('Q') => out.push(')'),
                Some('E') => out.push('='),
                Some('B') => out.push('{'),
                Some('D') => out.push('}'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape_utf8(v: &[char]) -> String {
    // C source escapes often (`,`, `(`, `)`, `=`, braces): room for that up front instead of growing the string repeatedly.
    let mut out = String::with_capacity(v.len() + v.len() / 4 + 8);
    out.push_str("u:");
    for &c in v {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\T"),
            '\n' => out.push_str("\\N"),
            ',' => out.push_str("\\C"),
            '[' => out.push_str("\\L"),
            ']' => out.push_str("\\R"),
            '(' => out.push_str("\\P"),
            ')' => out.push_str("\\Q"),
            '=' => out.push_str("\\E"),
            '{' => out.push_str("\\B"),
            '}' => out.push_str("\\D"),
            _ => out.push(c),
        }
    }
    out
}

pub fn text(a: &str) -> Vec<char> {
    if let Some(raw) = a.strip_prefix("u:") {
        // A batch hands every repair the same source and header: decode each long one once per thread.
        if raw.len() >= 1024 {
            return decoded(raw);
        }
        return unescape_utf8(raw);
    }
    if a == "-" || a == "none" || a.is_empty() {
        return vec![];
    }
    a.split('.')
        .map(|h| u32::from_str_radix(h, 16).ok().and_then(char::from_u32))
        .collect::<Option<Vec<char>>>()
        .unwrap_or_default()
}
/// A malformed int (`none`, empty) reads as 0, as `text` reads a malformed string as empty: no rewrite, never a panic.
pub fn int(a: &str) -> isize { a.parse().unwrap_or_default() }
pub fn boolean(a: &str) -> bool { a == "1" }

/// Decode `[x,y,z]` into its top-level items (not decoded further).
pub fn items(a: &str) -> Vec<&str> {
    // A list slot holding `none`, `-` or a bare value is no list: no items, so the repair finds nothing to rewrite.
    let Some(inner) = a.strip_prefix('[').and_then(|x| x.strip_suffix(']')) else { return vec![] };
    if inner.is_empty() { return vec![]; }
    let (mut depth, mut start, mut out) = (0, 0, vec![]);
    for (i, c) in inner.char_indices() {
        match c { '[' | '(' => depth += 1, ']' | ')' => depth -= 1, ',' if depth == 0 => { out.push(&inner[start..i]); start = i + 1; } _ => {} }
    }
    out.push(&inner[start..]);
    out
}

pub fn s(v: &[char]) -> String {
    if RAW_UTF8.with(|c| c.get()) {
        return escape_utf8(v);
    }
    if v.is_empty() { return "s:-".into(); }
    format!("s:{}", v.iter().map(|c| format!("{:x}", *c as u32)).collect::<Vec<_>>().join("."))
}
pub fn b(v: bool) -> String { format!("b:{}", v as u8) }
pub fn i<T: std::fmt::Display>(v: T) -> String { format!("i:{v}") }
pub fn opt<T>(v: Option<T>, f: impl Fn(T) -> String) -> String { v.map_or("none".into(), f) }
pub fn list<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
    format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(","))
}
/// A record (a Python dict of fixed string keys): `{k=v,...}` in the tagged mode, where the JSON says `{"d":[[k,v],...]}`; otherwise the
/// tuple of its values in field order, which is all the untagged wire could say (the caller rebuilt the keys from a recorded shape).
pub fn wire_record(fields: &[(&str, String)]) -> String {
    if !TAGGED.with(|c| c.get()) {
        return tuple(&fields.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>());
    }
    format!("{{{}}}", fields.iter().map(|(k, v)| format!("{}={}", escape_key(k), v)).collect::<Vec<_>>().join(","))
}

fn escape_key(key: &str) -> String {
    s(&key.chars().collect::<Vec<_>>())
}

pub fn tuple(parts: &[String]) -> String { format!("({})", parts.join(",")) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_decodes_raw_utf8_and_hex() {
        assert_eq!(text("u:abc\\N\\T\\C"), "abc\n\t,".chars().collect::<Vec<_>>());
        assert_eq!(text("-"), Vec::<char>::new());
        assert_eq!(text("61.62.63"), vec!['a', 'b', 'c']);
    }

    #[test]
    fn text_handles_none_empty_and_invalid_digits_without_panicking() {
        assert_eq!(text("none"), Vec::<char>::new());
        assert_eq!(text(""), Vec::<char>::new());
        assert_eq!(text("not-hex"), Vec::<char>::new());
        assert_eq!(text("61.zz"), Vec::<char>::new());
        assert_eq!(text("s:61"), Vec::<char>::new());
        assert_eq!(text("[u:a]"), Vec::<char>::new());
        assert_eq!(text("d800"), Vec::<char>::new());
        assert_eq!(text("110000"), Vec::<char>::new());
    }

    #[test]
    fn items_and_int_of_malformed_wire_values_do_not_panic() {
        assert_eq!(items("none"), Vec::<&str>::new());
        assert_eq!(items("-"), Vec::<&str>::new());
        assert_eq!(items(""), Vec::<&str>::new());
        assert_eq!(items("[a"), Vec::<&str>::new());
        assert_eq!(items("[a,[b,c]]"), vec!["a", "[b,c]"]);
        assert_eq!(int("none"), 0);
        assert_eq!(int(""), 0);
        assert_eq!(int("-3"), -3);
    }
}
