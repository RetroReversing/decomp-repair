//! pure_inline_literal.py: a pure one-line inline helper called on a literal, written as the literal it computes.
//! `_evaluate` replaces Python's `eval` of the helper's expression with a parser of the same grammar over `i128`; an
//! intermediate that leaves `i128`, a `**`, or a character the Python tokenizer treats specially answers `None` from
//! `variants` (keep the Python).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// `WIDTH.get(spelling, (32, True))`.
fn width(spelling: &str) -> (u32, bool) {
    match spelling {
        "u8" | "unsigned char" => (8, false),
        "s8" | "char" | "signed char" => (8, true),
        "u16" | "unsigned short" => (16, false),
        "s16" | "short" | "signed short" => (16, true),
        "u32" | "unsigned int" => (32, false),
        "s32" | "int" | "signed int" => (32, true),
        _ => (32, true),
    }
}

/// `_wrap(value, spelling)`.
pub fn wrap(value: i128, spelling: &[char]) -> i128 {
    let words: Vec<String> = {
        let mut out = vec![];
        let mut cur = String::new();
        for &c in spelling {
            if py_isspace(c) {
                if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() { out.push(cur); }
        out
    };
    let (bits, signed) = width(&words.join(" "));
    let v = value & ((1i128 << bits) - 1);
    if signed && (v >> (bits - 1)) != 0 { v - (1i128 << bits) } else { v }
}

/// Outcome of the Python `eval`: a value, `None` (it raised), or `Ni` (outside this port's domain).
enum Eval {
    Value(i128),
    Raised,
    Ni,
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

#[derive(Clone, PartialEq)]
enum Tok {
    Num(i128),
    Op(&'static str),
}

/// Tokenise Python source made only of digits, hex numbers, operators and whitespace. `Err(true)`: unsupported (ni);
/// `Err(false)`: a SyntaxError.
fn tokenize(t: &[char]) -> Result<Vec<Tok>, bool> {
    let mut out = vec![];
    let (mut i, mut depth, mut newline) = (0, 0i32, false);
    // eval strips leading spaces and tabs
    while i < t.len() && (t[i] == ' ' || t[i] == '\t') { i += 1; }
    while i < t.len() {
        let c = t[i];
        match c {
            ' ' | '\t' | '\x0c' => { i += 1; }
            '\n' | '\r' => { if depth == 0 { newline = true; } i += 1; }
            _ if c.is_ascii_digit() => {
                if newline { return Err(false); }
                let st = i;
                let value;
                if c == '0' && i + 1 < t.len() && (t[i + 1] == 'x' || t[i + 1] == 'X') {
                    i += 2;
                    let d = i;
                    while i < t.len() && t[i].is_ascii_hexdigit() { i += 1; }
                    if i == d { return Err(false); }
                    let s: String = t[d..i].iter().collect();
                    value = i128::from_str_radix(&s, 16).map_err(|_| true)?;
                } else {
                    while i < t.len() && t[i].is_ascii_digit() { i += 1; }
                    let s: String = t[st..i].iter().collect();
                    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return Err(false); }
                    value = s.parse::<i128>().map_err(|_| true)?;
                }
                // a letter or underscore glued to a number is a different token in Python
                if i < t.len() && (t[i].is_alphanumeric() || t[i] == '_') { return Err(true); }
                out.push(Tok::Num(value));
            }
            '(' => { if newline { return Err(false); } depth += 1; out.push(Tok::Op("(")); i += 1; }
            ')' => { if newline { return Err(false); } depth -= 1; out.push(Tok::Op(")")); i += 1; }
            '<' | '>' => {
                if newline { return Err(false); }
                if i + 1 < t.len() && t[i + 1] == c { out.push(Tok::Op(if c == '<' { "<<" } else { ">>" })); i += 2; } else { return Err(true); }
            }
            '*' => {
                if newline { return Err(false); }
                if i + 1 < t.len() && t[i + 1] == '*' { return Err(true); }
                out.push(Tok::Op("*")); i += 1;
            }
            '+' | '-' | '~' | '&' | '|' | '^' => {
                if newline { return Err(false); }
                out.push(Tok::Op(match c { '+' => "+", '-' => "-", '~' => "~", '&' => "&", '|' => "|", _ => "^" }));
                i += 1;
            }
            _ => return Err(true),
        }
    }
    Ok(out)
}

impl Parser {
    fn peek(&self) -> Option<&Tok> { self.toks.get(self.at) }
    fn op(&mut self, names: &[&str]) -> Option<&'static str> {
        if let Some(Tok::Op(o)) = self.peek() {
            if names.contains(o) { let o = *o; self.at += 1; return Some(o); }
        }
        None
    }
    // Err(true): ni; Err(false): raised
    fn or_(&mut self) -> Result<i128, bool> {
        let mut v = self.xor()?;
        while self.op(&["|"]).is_some() { v |= self.xor()?; }
        Ok(v)
    }
    fn xor(&mut self) -> Result<i128, bool> {
        let mut v = self.and()?;
        while self.op(&["^"]).is_some() { v ^= self.and()?; }
        Ok(v)
    }
    fn and(&mut self) -> Result<i128, bool> {
        let mut v = self.shift()?;
        while self.op(&["&"]).is_some() { v &= self.shift()?; }
        Ok(v)
    }
    fn shift(&mut self) -> Result<i128, bool> {
        let mut v = self.arith()?;
        while let Some(o) = self.op(&["<<", ">>"]) {
            let n = self.arith()?;
            if n < 0 { return Err(false); }
            if o == "<<" {
                if v == 0 { continue; }
                if n > 120 { return Err(true); }
                let r = v.checked_mul(1i128 << n).ok_or(true)?;
                v = r;
            } else {
                v = if n >= 127 { if v < 0 { -1 } else { 0 } } else { v >> n };
            }
        }
        Ok(v)
    }
    fn arith(&mut self) -> Result<i128, bool> {
        let mut v = self.term()?;
        while let Some(o) = self.op(&["+", "-"]) {
            let n = self.term()?;
            v = if o == "+" { v.checked_add(n) } else { v.checked_sub(n) }.ok_or(true)?;
        }
        Ok(v)
    }
    fn term(&mut self) -> Result<i128, bool> {
        let mut v = self.factor()?;
        while self.op(&["*"]).is_some() {
            let n = self.factor()?;
            v = v.checked_mul(n).ok_or(true)?;
        }
        Ok(v)
    }
    fn factor(&mut self) -> Result<i128, bool> {
        if let Some(o) = self.op(&["+", "-", "~"]) {
            let v = self.factor()?;
            return Ok(match o { "+" => v, "-" => v.checked_neg().ok_or(true)?, _ => !v });
        }
        match self.peek().cloned() {
            Some(Tok::Num(n)) => { self.at += 1; self.trailer(n) }
            Some(Tok::Op("(")) => {
                self.at += 1;
                let v = self.or_()?;
                if self.op(&[")"]).is_none() { return Err(false); }
                self.trailer(v)
            }
            _ => Err(false),
        }
    }
    /// A call on an int raises (TypeError), a stray token is a SyntaxError: both leave Python with `None`.
    fn trailer(&mut self, v: i128) -> Result<i128, bool> {
        if let Some(Tok::Op("(")) = self.peek() { return Err(false); }
        Ok(v)
    }
}

fn is_ident(t: &[char]) -> bool {
    !t.is_empty() && (t[0].is_ascii_alphabetic() || t[0] == '_') && t.iter().all(|&c| c.is_alphanumeric() || c == '_')
}

fn number_token(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    let body = s.trim_end_matches(|c| "uUlL".contains(c));
    if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) { return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()); }
    !body.is_empty() && body.chars().all(|c| c.is_ascii_digit())
}

/// `_evaluate(expr, param, value, ptype)`: `Ok(None)` when Python answers `None`.
fn evaluate(expr: &[char], param: &[char], value: i128, ptype: &[char]) -> Result<Option<i128>, ()> {
    let cast = re(r"\(\s*(?:unsigned\s+)?(?:u|s)?(?:8|16|32|char|short|int)\s*\)");
    for m in cast.find_all(expr) {
        let (a, b) = span(&m, 0);
        let spelled: Text = expr[a..b].iter().map(|&c| if c == '(' || c == ')' || py_isspace(c) { ' ' } else { c }).collect();
        let spelled: String = spelled.iter().collect::<String>().trim_matches(|c: char| py_isspace(c)).to_string();
        let known = ["u8", "s8", "u16", "s16", "u32", "s32", "char", "short", "int", "unsigned char", "unsigned short", "unsigned int", "signed char", "signed short", "signed int"];
        if !known.contains(&spelled.as_str()) { return Ok(None); }
    }
    let mut stripped: Text = vec![];
    let mut last = 0;
    for m in cast.find_all(expr) {
        let (a, b) = span(&m, 0);
        stripped.extend_from_slice(&expr[last..a]);
        stripped.push(' ');
        last = b;
    }
    stripped.extend_from_slice(&expr[last..]);
    let tokens = re(&format!(r"{IDENT}|0[xX][0-9a-fA-F]+[uUlL]*|[0-9]+[uUlL]*|<<|>>|[-+*~&|^()]|\S")).find_all(&stripped);
    for m in tokens {
        let (a, b) = span(&m, 0);
        let token = &stripped[a..b];
        if is_ident(token) {
            if token != param { return Ok(None); }
        } else if !(number_token(token) || (token.len() == 1 && "+-*~&|^()".contains(token[0])) || token == ['<', '<'] || token == ['>', '>']) {
            return Ok(None);
        }
    }
    // the suffixes go, then the parameter becomes its value
    let numbers = re(r"(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*");
    let mut python: Text = vec![];
    let mut last = 0;
    for m in numbers.find_all(&stripped) {
        let (a, _) = span(&m, 0);
        let (ga, gb) = span(&m, 1);
        python.extend_from_slice(&stripped[last..a]);
        python.extend_from_slice(&stripped[ga..gb]);
        last = span(&m, 0).1;
    }
    python.extend_from_slice(&stripped[last..]);
    let word = re(&format!(r"\b{}\b", escape(param).iter().collect::<String>()));
    let (mut sub, mut last) = (vec![], 0);
    for m in word.find_all(&python) {
        let (a, b) = span(&m, 0);
        sub.extend_from_slice(&python[last..a]);
        sub.extend(value.to_string().chars());
        last = b;
    }
    sub.extend_from_slice(&python[last..]);
    let toks = match tokenize(&sub) {
        Ok(t) => t,
        Err(true) => return Err(()),
        Err(false) => return Ok(None),
    };
    let mut p = Parser { toks, at: 0 };
    let result = match p.or_() {
        Ok(v) => v,
        Err(true) => return Err(()),
        Err(false) => return Ok(None),
    };
    if p.at != p.toks.len() { return Ok(None); }
    Ok(Some(wrap(result, ptype)))
}

fn helper_regex() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*(?:(?:static|inline|__inline__|__inline)[ \t]+)+([A-Za-z_][\w \t\*]*?)[ \t]+({IDENT})\(\s*([A-Za-z_][\w \t]*?)\s+({IDENT})\s*\)\s*\{{\s*return\s+([^;{{}}]+);\s*\}}[ \t]*\n?"
    ))
}

/// `helpers(clean)`: name -> match, the last definition of a name winning, in first-seen order.
fn helpers(clean: &[char]) -> Vec<(Text, Vec<Option<usize>>)> {
    let mut found: Vec<(Text, Vec<Option<usize>>)> = vec![];
    for m in finditer(&helper_regex(), clean, 0, clean.len()) {
        let name = group(clean, &m, 2).to_vec();
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = m,
            None => found.push((name, m)),
        }
    }
    found
}

/// `variants(source, name)`. `None`: an integer or operator the port cannot answer exactly (`**`, 128-bit overflow,
/// `int()` raising on a leading-zero literal, unusual whitespace) -- keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let table = helpers(&part.clean);
    if table.is_empty() { return Some(vec![]); }
    let body = slice(&part.clean, part.opening, part.end);
    let mut edits: Vec<Edit> = vec![];
    let mut used: Vec<Text> = vec![];
    let literal = re(r"\s*([-+]?)\s*(0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*");
    for (helper, m) in &table {
        let call = re(&format!(
            r"(?<![\w.]){}\s*\(\s*([-+]?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*\)",
            escape(helper).iter().collect::<String>()
        ));
        for hit in finditer(&call, body, 0, body.len()) {
            let arg = group(body, &hit, 1);
            let Some(lit) = literal.match_at(arg, 0).filter(|l| l[1] == Some(arg.len())) else { continue };
            let num = group(arg, &lit, 2);
            let digits: Text = num.to_vec();
            let n = match int0(&digits) {
                Err(()) => return None,
                Ok(None) => return None,
                Ok(Some(n)) if n > (1u128 << 100) => return None,
                Ok(Some(n)) => n as i128,
            };
            let negative = lit[2] != lit[3] && arg[lit[2].unwrap()] == '-';
            let number = if negative { -n } else { n };
            let result = match evaluate(group(&part.clean, m, 5), group(&part.clean, m, 4), number, group(&part.clean, m, 3)) {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(()) => return None,
            };
            let (hs, he) = span(&hit, 0);
            let before = rstrip(slice(body, 0, hs));
            let mut text = result.to_string();
            if result < 0 && matches!(before.last(), Some('-' | '+' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>')) {
                text = format!("({result})");
            }
            edits.push((part.opening + hs, part.opening + he, cs(&text)));
            if !used.contains(helper) { used.push(helper.clone()); }
        }
    }
    if edits.is_empty() { return Some(vec![]); }
    let mut out = edit(source, &edits);
    for helper in &used {
        let text = blank(&out);
        let Some((_, m)) = helpers(&text).into_iter().find(|(n, _)| n == helper) else { continue };
        let (ms, me) = span(&m, 0);
        let mut rest = text[..ms].to_vec();
        rest.extend_from_slice(&text[me..]);
        let call = re(&format!(r"(?<![\w.]){}\s*\(", escape(helper).iter().collect::<String>()));
        if call.search(&rest, 0).is_none() {
            let mut next = out[..ms].to_vec();
            next.extend_from_slice(&out[me..]);
            out = next;
        }
    }
    Some(vec![(cs("pure_inline_literal"), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pure_inline_literal.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
