//! A small JSON reader and writer, std only (the crate takes nothing from crates.io).
//!
//! It reads what Python's `json.loads` reads, and says what it refuses in Python's words, because the sentences a rule
//! author sees when a rule file is broken (`not a valid repair rule: Expecting ',' delimiter: line 3 column 5 (char 41)`)
//! were Python's, and `tests/golden` records them:
//! - objects keep their key order, and a repeated key keeps its first place with its last value (a Python dict);
//! - integers stay exact (`Int`, or `Big` as digits when they do not fit 64 bits); a number with a fraction or an
//!   exponent is a `Float`; `NaN`, `Infinity` and `-Infinity` are read as Python reads them;
//! - strings take every escape, `\uXXXX` included, and a surrogate pair becomes one character. A lone surrogate (which a
//!   Python `str` can hold and a Rust `String` cannot) becomes U+FFFD: the one place the reader differs;
//! - positions are in characters (code points), counted from 0 as `char N`, with 1-based `line` and `column`.
//! `Json::repr` writes a value as Python's `repr` does, for the sentences that quote what they found (`{'op': ['x']}`).

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    /// An integer that fits 64 bits.
    Int(i64),
    /// An integer that does not, as its decimal digits (with a leading `-` when negative).
    Big(String),
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    /// Key order is kept; keys are unique.
    Object(Vec<(String, Json)>),
}

/// A refusal: `msg` is Python's `JSONDecodeError.msg`; `pos` is a character index into the text.
#[derive(Clone, Debug, PartialEq)]
pub struct JsonError {
    pub msg: String,
    pub pos: usize,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for JsonError {
    /// Python's `str(JSONDecodeError)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: line {} column {} (char {})", self.msg, self.line, self.column, self.pos)
    }
}

impl std::error::Error for JsonError {}

const MAX_DEPTH: usize = 900;

struct Parser<'a> {
    t: &'a [char],
}

type Res<T> = Result<T, JsonError>;

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl<'a> Parser<'a> {
    fn err<T>(&self, msg: &str, pos: usize) -> Res<T> {
        let before = &self.t[..pos.min(self.t.len())];
        let line = before.iter().filter(|&&c| c == '\n').count() + 1;
        let column = match before.iter().rposition(|&c| c == '\n') {
            Some(i) => pos - i,
            None => pos + 1,
        };
        Err(JsonError { msg: msg.to_string(), pos, line, column })
    }

    fn skip(&self, mut i: usize) -> usize {
        while i < self.t.len() && is_ws(self.t[i]) {
            i += 1;
        }
        i
    }

    fn starts(&self, i: usize, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        self.t.len() >= i + w.len() && self.t[i..i + w.len()] == w[..]
    }

    /// One value at `i` (no leading whitespace); returns it and the index after it.
    fn value(&self, i: usize, depth: usize) -> Res<(Json, usize)> {
        let Some(&c) = self.t.get(i) else { return self.err("Expecting value", i) };
        match c {
            '"' => {
                let (s, end) = self.string(i + 1)?;
                Ok((Json::Str(s), end))
            }
            '{' => self.object(i + 1, depth + 1),
            '[' => self.array(i + 1, depth + 1),
            'n' if self.starts(i, "null") => Ok((Json::Null, i + 4)),
            't' if self.starts(i, "true") => Ok((Json::Bool(true), i + 4)),
            'f' if self.starts(i, "false") => Ok((Json::Bool(false), i + 5)),
            'N' if self.starts(i, "NaN") => Ok((Json::Float(f64::NAN), i + 3)),
            'I' if self.starts(i, "Infinity") => Ok((Json::Float(f64::INFINITY), i + 8)),
            '-' if self.starts(i, "-Infinity") => Ok((Json::Float(f64::NEG_INFINITY), i + 9)),
            _ => self.number(i),
        }
    }

    fn number(&self, start: usize) -> Res<(Json, usize)> {
        let t = self.t;
        let digit = |k: usize| t.get(k).map_or(false, |c| c.is_ascii_digit());
        let mut i = start;
        if t.get(i) == Some(&'-') {
            i += 1;
        }
        match t.get(i) {
            Some('0') => i += 1,
            Some(c) if c.is_ascii_digit() => {
                while digit(i) {
                    i += 1;
                }
            }
            _ => return self.err("Expecting value", start),
        }
        let mut float = false;
        if t.get(i) == Some(&'.') && digit(i + 1) {
            float = true;
            i += 1;
            while digit(i) {
                i += 1;
            }
        }
        if matches!(t.get(i), Some('e') | Some('E')) {
            let mut k = i + 1;
            if matches!(t.get(k), Some('+') | Some('-')) {
                k += 1;
            }
            if digit(k) {
                float = true;
                while digit(k) {
                    k += 1;
                }
                i = k;
            }
        }
        let text: String = t[start..i].iter().collect();
        if float {
            // why: Rust's parse rounds correctly like Python's float(), and reads 1e999 as infinity as Python does
            Ok((Json::Float(text.parse::<f64>().unwrap_or(f64::NAN)), i))
        } else {
            match text.parse::<i64>() {
                Ok(n) => Ok((Json::Int(n), i)),
                Err(_) => Ok((Json::Big(text), i)),
            }
        }
    }

    /// The string whose opening quote is at `begin - 1`; returns it and the index after the closing quote.
    fn string(&self, begin: usize) -> Res<(String, usize)> {
        let t = self.t;
        let quote = begin - 1;
        let mut out = String::new();
        let mut i = begin;
        loop {
            let Some(&c) = t.get(i) else { return self.err("Unterminated string starting at", quote) };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {
                    let Some(&e) = t.get(i + 1) else { return self.err("Unterminated string starting at", quote) };
                    if e != 'u' {
                        out.push(match e {
                            '"' => '"',
                            '\\' => '\\',
                            '/' => '/',
                            'b' => '\u{8}',
                            'f' => '\u{c}',
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            _ => return self.err("Invalid \\escape", i),
                        });
                        i += 2;
                        continue;
                    }
                    let mut unit = self.hex4(i + 2)?;
                    i += 6;
                    // why: Python looks for a second \u only when more text follows it, and refuses a malformed one
                    if (0xd800..0xdc00).contains(&unit) && i + 6 < t.len() && t[i] == '\\' && t[i + 1] == 'u' {
                        let low = self.hex4(i + 2)?;
                        if (0xdc00..0xe000).contains(&low) {
                            unit = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                            i += 6;
                        }
                    }
                    out.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                }
                c if (c as u32) < 0x20 => return self.err("Invalid control character at", i),
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }

    /// The four hex digits at `at` (just after `\u`); Python's error points at the `u`.
    fn hex4(&self, at: usize) -> Res<u32> {
        let mut n = 0u32;
        if at + 4 >= self.t.len() {
            return self.err("Invalid \\uXXXX escape", at - 1);
        }
        for k in 0..4 {
            match self.t.get(at + k).and_then(|c| c.to_digit(16)) {
                Some(d) => n = n * 16 + d,
                None => return self.err("Invalid \\uXXXX escape", at - 1),
            }
        }
        Ok(n)
    }

    fn object(&self, mut i: usize, depth: usize) -> Res<(Json, usize)> {
        if depth > MAX_DEPTH {
            return self.err("maximum recursion depth exceeded", i);
        }
        let mut members: Vec<(String, Json)> = vec![];
        i = self.skip(i);
        if self.t.get(i) == Some(&'}') {
            return Ok((Json::Object(members), i + 1));
        }
        loop {
            if self.t.get(i) != Some(&'"') {
                return self.err("Expecting property name enclosed in double quotes", i);
            }
            let (key, next) = self.string(i + 1)?;
            i = self.skip(next);
            if self.t.get(i) != Some(&':') {
                return self.err("Expecting ':' delimiter", i);
            }
            i = self.skip(i + 1);
            let (value, next) = self.value(i, depth)?;
            match members.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => members.push((key, value)),
            }
            i = self.skip(next);
            match self.t.get(i) {
                Some('}') => return Ok((Json::Object(members), i + 1)),
                Some(',') => i = self.skip(i + 1),
                _ => return self.err("Expecting ',' delimiter", i),
            }
        }
    }

    fn array(&self, mut i: usize, depth: usize) -> Res<(Json, usize)> {
        if depth > MAX_DEPTH {
            return self.err("maximum recursion depth exceeded", i);
        }
        let mut items = vec![];
        i = self.skip(i);
        if self.t.get(i) == Some(&']') {
            return Ok((Json::Array(items), i + 1));
        }
        loop {
            let (value, next) = self.value(i, depth)?;
            items.push(value);
            i = self.skip(next);
            match self.t.get(i) {
                Some(']') => return Ok((Json::Array(items), i + 1)),
                Some(',') => i = self.skip(i + 1),
                _ => return self.err("Expecting ',' delimiter", i),
            }
        }
    }
}

/// `json.loads(text)`.
pub fn parse(text: &str) -> Result<Json, JsonError> {
    let chars: Vec<char> = text.chars().collect();
    let p = Parser { t: &chars };
    if chars.first() == Some(&'\u{feff}') {
        return p.err("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0);
    }
    let start = p.skip(0);
    let (value, end) = p.value(start, 0)?;
    let end_ws = p.skip(end);
    if end_ws != chars.len() {
        return p.err("Extra data", end_ws);
    }
    Ok(value)
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(o) => Some(o),
            _ => None,
        }
    }

    /// An integer as Python's `isinstance(x, int) and not isinstance(x, bool)`.
    pub fn is_int(&self) -> bool {
        matches!(self, Json::Int(_) | Json::Big(_))
    }

    /// The compact JSON text (`json.dumps` without spaces, non-ASCII kept as is).
    pub fn to_string(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None, 0);
        out
    }

    /// The JSON text with a newline and `indent` spaces per level.
    pub fn to_string_pretty(&self, indent: usize) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(indent), 0);
        out
    }

    fn write(&self, out: &mut String, indent: Option<usize>, level: usize) {
        let newline = |out: &mut String, level: usize| {
            if let Some(n) = indent {
                out.push('\n');
                out.extend(std::iter::repeat(' ').take(n * level));
            }
        };
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Int(n) => out.push_str(&n.to_string()),
            Json::Big(s) => out.push_str(s),
            Json::Float(f) => out.push_str(&if f.is_nan() {
                "NaN".to_string()
            } else if f.is_infinite() {
                (if *f > 0.0 { "Infinity" } else { "-Infinity" }).to_string()
            } else {
                float_repr(*f)
            }),
            Json::Str(s) => write_string(out, s),
            Json::Array(items) => {
                if items.is_empty() {
                    return out.push_str("[]");
                }
                out.push('[');
                for (k, item) in items.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    newline(out, level + 1);
                    item.write(out, indent, level + 1);
                }
                newline(out, level);
                out.push(']');
            }
            Json::Object(members) => {
                if members.is_empty() {
                    return out.push_str("{}");
                }
                out.push('{');
                for (k, (key, value)) in members.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    newline(out, level + 1);
                    write_string(out, key);
                    out.push(':');
                    if indent.is_some() {
                        out.push(' ');
                    }
                    value.write(out, indent, level + 1);
                }
                newline(out, level);
                out.push('}');
            }
        }
    }

    /// Python's `repr` of the value `json.loads` would make of it: `{'op': ['x'], 'argc': 3}`, `None`, `True`, `1.5`.
    pub fn repr(&self) -> String {
        match self {
            Json::Null => "None".into(),
            Json::Bool(b) => (if *b { "True" } else { "False" }).into(),
            Json::Int(n) => n.to_string(),
            Json::Big(s) => s.clone(),
            Json::Float(f) => {
                if f.is_nan() {
                    "nan".into()
                } else if f.is_infinite() {
                    (if *f > 0.0 { "inf" } else { "-inf" }).into()
                } else {
                    float_repr(*f)
                }
            }
            Json::Str(s) => str_repr(s),
            Json::Array(items) => format!("[{}]", items.iter().map(Json::repr).collect::<Vec<_>>().join(", ")),
            Json::Object(members) => format!(
                "{{{}}}",
                members.iter().map(|(k, v)| format!("{}: {}", str_repr(k), v.repr())).collect::<Vec<_>>().join(", ")
            ),
        }
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Python's `repr(float)` (the shortest digits that read back, fixed notation for exponents -4..16, else `1e+16`).
pub fn float_repr(f: f64) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let sci = format!("{:e}", f.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let sign = if f < 0.0 { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let body = if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                format!("{}{}.0", digits, "0".repeat(int_len - digits.len()))
            } else {
                format!("{}.{}", &digits[..int_len], &digits[int_len..])
            }
        } else {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        };
        format!("{sign}{body}")
    } else {
        let frac = if digits.len() > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        format!("{sign}{}{}e{}{:02}", &digits[..1], frac, if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// Whether Python's `str.isprintable` would call `c` printable. Exact for ASCII and Latin-1; for the rest it leaves out the
/// blocks that are all format, separator, private-use or control characters (the sentences only quote what a rule author wrote).
fn printable(c: char) -> bool {
    let u = c as u32;
    if u < 0x7f {
        return u >= 0x20;
    }
    !(u <= 0xa0
        || u == 0xad
        || (0x600..=0x605).contains(&u)
        || u == 0x61c
        || u == 0x6dd
        || u == 0x1680
        || (0x2000..=0x200f).contains(&u)
        || (0x2028..=0x202f).contains(&u)
        || (0x205f..=0x206f).contains(&u)
        || u == 0x3000
        || (0xd800..=0xf8ff).contains(&u)
        || u == 0xfeff
        || (0xfff0..=0xfffb).contains(&u)
        || u >= 0xe0000 && u != 0xe0000 && !(0x10000..0xe0000).contains(&u))
}

/// Python's `repr(str)`.
pub fn str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if printable(c) => out.push(c),
            c if (c as u32) <= 0xff => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) <= 0xffff => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Json {
        parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn refused(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn reads_every_kind_of_value() {
        assert_eq!(ok(" null "), Json::Null);
        assert_eq!(ok("true"), Json::Bool(true));
        assert_eq!(ok("false"), Json::Bool(false));
        assert_eq!(ok("0"), Json::Int(0));
        assert_eq!(ok("-12"), Json::Int(-12));
        assert_eq!(ok("1.5e2"), Json::Float(150.0));
        assert_eq!(ok("\"a\""), Json::Str("a".into()));
        assert_eq!(ok("[1, [2], {}]"), Json::Array(vec![Json::Int(1), Json::Array(vec![Json::Int(2)]), Json::Object(vec![])]));
    }

    #[test]
    fn integers_stay_exact() {
        assert_eq!(ok("9223372036854775807"), Json::Int(i64::MAX));
        assert_eq!(ok("9223372036854775808"), Json::Big("9223372036854775808".into()));
        assert_eq!(ok("-123456789012345678901234567890"), Json::Big("-123456789012345678901234567890".into()));
        assert_eq!(ok("-0"), Json::Int(0));
        assert_eq!(ok("1.0"), Json::Float(1.0));
        assert!(ok("12345678901234567890").is_int());
    }

    #[test]
    fn the_constants_python_accepts() {
        assert!(matches!(ok("NaN"), Json::Float(f) if f.is_nan()));
        assert_eq!(ok("Infinity"), Json::Float(f64::INFINITY));
        assert_eq!(ok("-Infinity"), Json::Float(f64::NEG_INFINITY));
        assert_eq!(ok("1e999"), Json::Float(f64::INFINITY));
    }

    #[test]
    fn strings_take_every_escape() {
        assert_eq!(ok(r#""a\"b\\c\/d\b\f\n\r\t""#), Json::Str("a\"b\\c/d\u{8}\u{c}\n\r\t".into()));
        assert_eq!(ok(r#""\u0041\u00e9\u4e2d""#), Json::Str("Aé中".into()));
        assert_eq!(ok("\"é中\u{1F600}\""), Json::Str("é中\u{1F600}".into()));
    }

    #[test]
    fn surrogate_pairs_join_and_lone_ones_become_the_replacement_character() {
        assert_eq!(ok(r#""\ud83d\ude00""#), Json::Str("\u{1F600}".into()));
        assert_eq!(ok(r#""\ud83dx""#), Json::Str("\u{fffd}x".into()));
        assert_eq!(ok(r#""\ude00""#), Json::Str("\u{fffd}".into()));
        assert_eq!(ok(r#""\ud83d\u0041""#), Json::Str("\u{fffd}A".into()));
    }

    #[test]
    fn objects_keep_their_order_and_a_repeated_key_keeps_its_place_with_the_last_value() {
        let v = ok(r#"{"b": 1, "a": 2, "b": 3}"#);
        assert_eq!(v, Json::Object(vec![("b".into(), Json::Int(3)), ("a".into(), Json::Int(2))]));
        assert_eq!(v.get("a"), Some(&Json::Int(2)));
        assert_eq!(v.get("zz"), None);
    }

    #[test]
    fn refusals_are_worded_and_placed_as_python_does() {
        assert_eq!(refused(""), "Expecting value: line 1 column 1 (char 0)");
        assert_eq!(refused("{not json"), "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)");
        assert_eq!(refused("{\"a\" 1}"), "Expecting ':' delimiter: line 1 column 6 (char 5)");
        assert_eq!(refused("[1 2]"), "Expecting ',' delimiter: line 1 column 4 (char 3)");
        assert_eq!(refused("[1,]"), "Expecting value: line 1 column 4 (char 3)");
        assert_eq!(refused("{\"a\":1,}"), "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)");
        assert_eq!(refused("1 2"), "Extra data: line 1 column 3 (char 2)");
        assert_eq!(refused("01"), "Extra data: line 1 column 2 (char 1)");
        assert_eq!(refused("\"abc"), "Unterminated string starting at: line 1 column 1 (char 0)");
        assert_eq!(refused("\"a\nb\""), "Invalid control character at: line 1 column 3 (char 2)");
        assert_eq!(refused("\"\\x\""), "Invalid \\escape: line 1 column 2 (char 1)");
        assert_eq!(refused("\"\\u12g4\""), "Invalid \\uXXXX escape: line 1 column 3 (char 2)");
        assert_eq!(refused("\n\n  nope"), "Expecting value: line 3 column 3 (char 4)");
        assert_eq!(refused("\u{feff}{}"), "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)");
    }

    #[test]
    fn deep_nesting_is_refused_not_overflowed() {
        let text = "[".repeat(5000);
        assert!(refused(&text).starts_with("maximum recursion depth exceeded"));
    }

    #[test]
    fn writes_what_it_reads() {
        let text = r#"{"a":[1,2.5,"x\n\"y\"",null,true],"b":{},"c":[],"é":"\u0001"}"#;
        let v = ok(text);
        assert_eq!(v.to_string(), "{\"a\":[1,2.5,\"x\\n\\\"y\\\"\",null,true],\"b\":{},\"c\":[],\"é\":\"\\u0001\"}");
        assert_eq!(ok(&v.to_string()), v);
        assert_eq!(ok(&v.to_string_pretty(2)), v);
        assert_eq!(ok("[1,{\"a\":2}]").to_string_pretty(2), "[\n  1,\n  {\n    \"a\": 2\n  }\n]");
    }

    #[test]
    fn repr_is_pythons() {
        assert_eq!(ok(r#"{"op": ["x"], "argc": 3, "n": null, "t": true, "f": 1.5}"#).repr(), "{'op': ['x'], 'argc': 3, 'n': None, 't': True, 'f': 1.5}");
        assert_eq!(str_repr("it's"), "\"it's\"");
        assert_eq!(str_repr("it's \"x\""), "'it\\'s \"x\"'");
        assert_eq!(str_repr("a\\b\n\t\u{1}é"), "'a\\\\b\\n\\t\\x01é'");
        assert_eq!(str_repr("\u{a0}"), "'\\xa0'");
        assert_eq!(float_repr(1e16), "1e+16");
        assert_eq!(float_repr(1.5e-5), "1.5e-05");
        assert_eq!(float_repr(0.0001), "0.0001");
        assert_eq!(float_repr(123456789012345.0), "123456789012345.0");
        assert_eq!(float_repr(-2.5), "-2.5");
        assert_eq!(float_repr(100.0), "100.0");
        assert_eq!(float_repr(0.1), "0.1");
        assert_eq!(Json::Float(f64::NAN).repr(), "nan");
        assert_eq!(Json::Float(f64::NEG_INFINITY).repr(), "-inf");
    }
}
