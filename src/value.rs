//! A small value type for the wire format: what `registry::run` and `propose` read an answer into, what they write a
//! call's arguments from, and a std-only JSON reader/writer (the crate takes nothing from crates.io).
//!
//! `parse_wire` reads exactly what `ffi::wire_to_json` converts (same escapes, same atoms), so a `Value` and the JSON the
//! command line prints for the same answer agree. A tuple stays a `Tuple` (the wire distinguishes it from a list).
use crate::ffi::{unescape_raw, unhex};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// A JSON integer that does not fit 64 signed bits, as its digits: a negative double's bits (`words`) as a float lost the low ones.
    Big(String),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    /// Only JSON objects: the wire has no maps.
    Map(Vec<(String, Value)>),
}

impl Value {
    pub fn str(text: impl Into<String>) -> Value {
        Value::Str(text.into())
    }
    pub fn strs<S: AsRef<str>>(items: &[S]) -> Value {
        Value::List(items.iter().map(|s| Value::Str(s.as_ref().to_string())).collect())
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// The items of a list or a tuple.
    pub fn items(&self) -> Option<&[Value]> {
        match self {
            Value::List(v) | Value::Tuple(v) => Some(v),
            _ => None,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    // ---- the wire ----------------------------------------------------------------------------------------------

    /// Read a raw-mode answer (`u:` text, `[..]`, `(..)`, `i:`, `b:`, `none`). `None` when it is not in the wire format
    /// (`ni`, for one).
    pub fn parse_wire(raw: &str) -> Option<Value> {
        let mut at = 0usize;
        let value = wire_value(raw, &mut at, true)?;
        (at == raw.len()).then_some(value)
    }

    /// The argument encoding `_rust_core._enc` writes: text `u:<escaped>`, ints decimal, bools `1`/`0`, `none`, lists
    /// `[a,b]` (a tuple the same way). A map is a list of `[key,value]` lists.
    pub fn to_wire(&self) -> String {
        match self {
            Value::Null => "none".into(),
            Value::Bool(b) => (if *b { "1" } else { "0" }).into(),
            Value::Int(n) => n.to_string(),
            Value::Big(digits) => digits.clone(),
            Value::Float(f) => f.to_string(),
            Value::Str(s) => format!("u:{}", escape_raw(s)),
            Value::List(v) | Value::Tuple(v) => format!("[{}]", v.iter().map(Value::to_wire).collect::<Vec<_>>().join(",")),
            Value::Map(pairs) => format!(
                "[{}]",
                pairs.iter().map(|(k, v)| format!("[u:{},{}]", escape_raw(k), v.to_wire())).collect::<Vec<_>>().join(",")
            ),
        }
    }

    // ---- JSON --------------------------------------------------------------------------------------------------

    /// JSON text the way Python's `json.dumps` writes it: ASCII only (`\uXXXX`, surrogate pairs), `indent` `Some(n)` gives
    /// one item per line (`indent=n`), `None` the compact `,` / `:` separators. A tuple is `{"t":[...]}` as `wire_to_json`.
    pub fn to_json(&self, indent: Option<usize>) -> String {
        let mut out = String::new();
        self.write_json(&mut out, indent, 0);
        out
    }

    fn write_json(&self, out: &mut String, indent: Option<usize>, depth: usize) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => out.push_str(&n.to_string()),
            Value::Big(digits) => out.push_str(digits),
            Value::Float(f) => out.push_str(&format!("{f:?}")),
            Value::Str(s) => json_string(s, out),
            Value::List(v) => write_seq(out, indent, depth, '[', ']', v.iter().map(|x| (None, x))),
            Value::Tuple(v) => {
                out.push_str("{\"t\":");
                write_seq(out, indent, depth, '[', ']', v.iter().map(|x| (None, x)));
                out.push('}');
            }
            Value::Map(pairs) => write_seq(out, indent, depth, '{', '}', pairs.iter().map(|(k, v)| (Some(k.as_str()), v))),
        }
    }

    /// Read JSON (objects become `Map`, arrays `List`). `None` on anything malformed.
    pub fn from_json(text: &str) -> Option<Value> {
        let b = text.as_bytes();
        let mut at = 0usize;
        skip_ws(b, &mut at);
        let value = json_value(text, &mut at)?;
        skip_ws(b, &mut at);
        (at == b.len()).then_some(value)
    }
}

fn write_seq<'a>(
    out: &mut String,
    indent: Option<usize>,
    depth: usize,
    open: char,
    close: char,
    items: impl Iterator<Item = (Option<&'a str>, &'a Value)>,
) {
    let items: Vec<_> = items.collect();
    out.push(open);
    if items.is_empty() {
        out.push(close);
        return;
    }
    for (i, (key, value)) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if let Some(n) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(n * (depth + 1)));
        }
        if let Some(key) = key {
            json_string(key, out);
            out.push_str(if indent.is_some() { ": " } else { ":" });
        }
        value.write_json(out, indent, depth + 1);
    }
    if let Some(n) = indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * depth));
    }
    out.push(close);
}

/// Python's `json` string escaping with `ensure_ascii=True`.
pub fn json_string(text: &str, out: &mut String) {
    // Runs of printable ASCII are copied whole: a batch's answers are mostly C source, and pushing it a character at a time was
    // a large share of a pass that returns many children.
    out.reserve(text.len() + 2);
    out.push('"');
    let bytes = text.as_bytes();
    let mut run = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\' {
            i += 1;
            continue;
        }
        out.push_str(&text[run..i]);
        let ch = text[i..].chars().next().unwrap();
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            '\u{7f}' => out.push('\u{7f}'),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
        i += ch.len_utf8();
        run = i;
    }
    out.push_str(&text[run..]);
    out.push('"');
}

/// The inverse of `unescape_raw`: what `fmt` writes for text in raw mode.
fn escape_raw(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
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

fn wire_value(raw: &str, at: &mut usize, top: bool) -> Option<Value> {
    let b = raw.as_bytes();
    match b.get(*at)? {
        open @ (b'[' | b'(') => {
            let close = if *open == b'[' { b']' } else { b')' };
            let is_list = *open == b'[';
            *at += 1;
            let mut items = vec![];
            if b.get(*at) == Some(&close) {
                *at += 1;
            } else {
                loop {
                    items.push(wire_value(raw, at, false)?);
                    match b.get(*at)? {
                        b',' => *at += 1,
                        c if *c == close => {
                            *at += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
            }
            Some(if is_list { Value::List(items) } else { Value::Tuple(items) })
        }
        _ => {
            let start = *at;
            while *at < b.len() && !matches!(b[*at], b',' | b']' | b')') {
                *at += 1;
            }
            wire_atom(&raw[start..*at], top)
        }
    }
}

fn wire_int(text: &str) -> Option<Value> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
        return None;
    }
    text.parse().ok().map(Value::Int)
}

fn wire_atom(atom: &str, top: bool) -> Option<Value> {
    if atom == "none" {
        Some(Value::Null)
    } else if let Some(text) = atom.strip_prefix("u:") {
        Some(Value::Str(unescape_raw(text)))
    } else if let Some(hex) = atom.strip_prefix("s:") {
        Some(Value::Str(unhex(hex)?))
    } else if let Some(flag) = atom.strip_prefix("b:") {
        Some(Value::Bool(flag == "1"))
    } else if let Some(number) = atom.strip_prefix("i:") {
        wire_int(number)
    } else if !top {
        wire_int(atom)
    } else {
        None
    }
}

fn skip_ws(b: &[u8], at: &mut usize) {
    while *at < b.len() && matches!(b[*at], b' ' | b'\t' | b'\n' | b'\r') {
        *at += 1;
    }
}

fn json_value(text: &str, at: &mut usize) -> Option<Value> {
    let b = text.as_bytes();
    skip_ws(b, at);
    match *b.get(*at)? {
        b'{' => {
            *at += 1;
            let mut pairs = vec![];
            skip_ws(b, at);
            if b.get(*at) == Some(&b'}') {
                *at += 1;
                return Some(Value::Map(pairs));
            }
            loop {
                skip_ws(b, at);
                let Value::Str(key) = json_value(text, at)? else { return None };
                skip_ws(b, at);
                if b.get(*at) != Some(&b':') {
                    return None;
                }
                *at += 1;
                pairs.push((key, json_value(text, at)?));
                skip_ws(b, at);
                match b.get(*at)? {
                    b',' => *at += 1,
                    b'}' => {
                        *at += 1;
                        return Some(Value::Map(pairs));
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *at += 1;
            let mut items = vec![];
            skip_ws(b, at);
            if b.get(*at) == Some(&b']') {
                *at += 1;
                return Some(Value::List(items));
            }
            loop {
                items.push(json_value(text, at)?);
                skip_ws(b, at);
                match b.get(*at)? {
                    b',' => *at += 1,
                    b']' => {
                        *at += 1;
                        return Some(Value::List(items));
                    }
                    _ => return None,
                }
            }
        }
        b'"' => {
            *at += 1;
            let mut out = String::new();
            let mut pending: Option<u16> = None;
            loop {
                let rest = &text[*at..];
                let c = rest.chars().next()?;
                *at += c.len_utf8();
                if c == '"' {
                    return if pending.is_some() { None } else { Some(Value::Str(out)) };
                }
                let unit = if c == '\\' {
                    let e = text[*at..].chars().next()?;
                    *at += e.len_utf8();
                    match e {
                        '"' => Some('"'),
                        '\\' => Some('\\'),
                        '/' => Some('/'),
                        'n' => Some('\n'),
                        'r' => Some('\r'),
                        't' => Some('\t'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'u' => {
                            let hex = text.get(*at..*at + 4)?;
                            *at += 4;
                            let code = u16::from_str_radix(hex, 16).ok()?;
                            match (pending.take(), code) {
                                (Some(high), low @ 0xDC00..=0xDFFF) => {
                                    out.push(char::decode_utf16([high, low]).next()?.ok()?);
                                    continue;
                                }
                                (Some(_), _) => return None,
                                (None, high @ 0xD800..=0xDBFF) => {
                                    pending = Some(high);
                                    continue;
                                }
                                (None, other) => {
                                    out.push(char::from_u32(other as u32)?);
                                    continue;
                                }
                            }
                        }
                        _ => return None,
                    }
                } else {
                    Some(c)
                };
                if pending.is_some() {
                    return None;
                }
                out.push(unit?);
            }
        }
        b't' if text[*at..].starts_with("true") => {
            *at += 4;
            Some(Value::Bool(true))
        }
        b'f' if text[*at..].starts_with("false") => {
            *at += 5;
            Some(Value::Bool(false))
        }
        b'n' if text[*at..].starts_with("null") => {
            *at += 4;
            Some(Value::Null)
        }
        _ => {
            let start = *at;
            while *at < b.len() && matches!(b[*at], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *at += 1;
            }
            let number = &text[start..*at];
            if let Ok(n) = number.parse::<i64>() {
                Some(Value::Int(n))
            } else if number.strip_prefix('-').unwrap_or(number).bytes().all(|c| c.is_ascii_digit()) && number.len() > 1 {
                Some(Value::Big(number.to_string()))
            } else {
                number.parse::<f64>().ok().map(Value::Float)
            }
        }
    }
}
