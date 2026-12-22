//! expression_terms.py: a small C expression reader with types (`parse`, `Types`, `sites`, `chain`, `regroupings`,
//! `render`, `exact_regrouping`). The Python is an object model, so the Rust exposes the same pieces as `Node`, `Ty`,
//! `Types` and `Site` for other Rust ports, and the wire (`dispatch`) answers composed questions the differential test can
//! compare: `parse`, `key`, `names`, `pure`, `chain`, `types_dump`, `type_of`, `interval`, `exact_regrouping`, `sites`,
//! `regroupings`, `render`, `literal_value`.
//! Left to the Python (`ni`): where Python raises other than `ParseError` (an octal literal with an 8 or 9, a RecursionError
//! on expressions nested more than 100 deep, an IndexError in `regroupings` for 2 operands or in `render`), and integer
//! values beyond 128 bits.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE, VERBOSE};
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

pub const IDENT: &str = r"[A-Za-z_]\w*";
const QUALIFIERS: &[&str] = &["const", "volatile", "register", "static", "extern", "auto", "inline"];
const KEYWORD_TYPES: &[&str] = &["unsigned", "signed", "int", "char", "short", "long", "float", "double", "void", "struct", "union", "enum"];
const STATEMENT_KEYWORDS: &[&str] = &["return", "if", "else", "while", "for", "do", "switch", "goto", "break", "continue", "case", "default", "typedef", "sizeof"];
const ASSIGN_OPS: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
const ASSOCIATIVE: &[&str] = &["+", "*", "|", "&", "^"];

fn precedence(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" => 7,
        "<<" | ">>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => return None,
    })
}

/// Python raised something other than `ParseError`, or a value is beyond 128 bits: keep the Python.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Raise;

fn re(p: &str) -> Regex {
    rx(&[&cs(&p.replace("@ID@", IDENT))], 0)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn strip(t: &str) -> String {
    let v: Vec<char> = t.chars().collect();
    super::csource::strip(&v).iter().collect()
}
fn words_of(t: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in t.chars() {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
fn groups(r: &Regex, c: &[Option<usize>], t: &[char], n: usize) -> Option<String> {
    let _ = r;
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(st(&t[a..b])),
        _ => None,
    }
}
/// `re.findall(IDENT|\*, text)`.
fn ident_words(text: &str) -> Vec<String> {
    let r = re(r"@ID@|\*");
    let t = cs(text);
    r.find_all(&t).iter().map(|m| st(&t[m[0].unwrap()..m[1].unwrap()])).collect()
}
fn full_ident(s: &str) -> bool {
    let r = re(r"(?:@ID@)\Z");
    r.match_at(&cs(s), 0).is_some()
}

// ------------------------------------------------------------------------------------------------ types

#[derive(Clone, Debug, PartialEq)]
pub struct Ty {
    pub kind: &'static str, // "int", "float", "ptr", "void" or "opaque"
    pub bits: u32,
    pub signed: bool,
    pub spelling: String,
    pub target: Option<Box<Ty>>,
}

fn ty(kind: &'static str, bits: u32, signed: bool, spelling: &str) -> Ty {
    Ty { kind, bits, signed, spelling: spelling.to_string(), target: None }
}
pub fn t_int() -> Ty {
    ty("int", 32, true, "int")
}
fn t_uint() -> Ty {
    ty("int", 32, false, "unsigned int")
}
fn t_llong() -> Ty {
    ty("int", 64, true, "long long")
}
fn t_ullong() -> Ty {
    ty("int", 64, false, "unsigned long long")
}
fn t_float() -> Ty {
    ty("float", 32, true, "float")
}
fn t_double() -> Ty {
    ty("float", 64, true, "double")
}
fn pointer_to(t: Ty) -> Ty {
    let sp = format!("{}{}", t.spelling, if t.spelling.ends_with('*') { "*" } else { " *" });
    Ty { kind: "ptr", bits: 32, signed: false, spelling: sp, target: Some(Box::new(t)) }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Info {
    Words(Vec<String>),
    Name(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: String,
    pub op: String,
    pub kids: Vec<Node>,
    pub start: usize,
    pub end: usize,
    pub info: Option<Info>,
}

impl Node {
    fn new(kind: &str, op: &str, kids: Vec<Node>, start: usize, end: usize, info: Option<Info>) -> Node {
        Node { kind: kind.to_string(), op: op.to_string(), kids, start, end, info }
    }
    pub fn walk<'a>(&'a self, out: &mut Vec<&'a Node>) {
        out.push(self);
        for k in &self.kids {
            k.walk(out);
        }
    }
}

// ------------------------------------------------------------------------------------------------ tokens

#[derive(Clone, Debug)]
struct Tok {
    kind: &'static str,
    value: String,
    start: usize,
    end: usize,
}

enum PErr {
    Parse,
    Raise,
}

fn token_re() -> Regex {
    let p = r#"\s*(?:
    (?P<num>0[xX][0-9a-fA-F]+[uUlL]*|\d+\.\d*(?:[eE][-+]?\d+)?[fFlL]?|\.\d+(?:[eE][-+]?\d+)?[fFlL]?
        |\d+[eE][-+]?\d+[fFlL]?|\d+[uUlL]*)
    |(?P<id>[A-Za-z_]\w*)
    |(?P<str>"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*')
    |(?P<op><<=|>>=|\+\+|--|->|<<|>>|<=|>=|==|!=|&&|\|\||[-+*/%&|^]=|[-+*/%&|^~!<>=?:.,()\[\]])
)"#;
    rx(&[&cs(p)], VERBOSE)
}

fn tokenize(text: &[char], base: usize) -> Result<Vec<Tok>, PErr> {
    let r = token_re();
    let (mut tokens, mut at) = (vec![], 0usize);
    while at < text.len() {
        match r.match_at(text, at) {
            None => {
                if !super::csource::strip(&text[at..]).is_empty() {
                    return Err(PErr::Parse);
                }
                break;
            }
            Some(c) => {
                let (kind, g) = if c[2 * r.names["num"]].is_some() {
                    ("num", r.names["num"])
                } else if c[2 * r.names["id"]].is_some() {
                    ("id", r.names["id"])
                } else if c[2 * r.names["str"]].is_some() {
                    ("str", r.names["str"])
                } else {
                    ("op", r.names["op"])
                };
                let (a, b) = (c[2 * g].unwrap(), c[2 * g + 1].unwrap());
                tokens.push(Tok { kind, value: st(&text[a..b]), start: base + a, end: base + b });
                at = c[1].unwrap();
            }
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Tok>,
    at: usize,
    typenames: BTreeSet<String>,
    depth: usize,
}

type P<T> = Result<T, PErr>;
const NONE_TOK: Tok = Tok { kind: "", value: String::new(), start: 0, end: 0 };

impl Parser {
    fn peek(&self, offset: usize) -> Tok {
        self.tokens.get(self.at + offset).cloned().unwrap_or(NONE_TOK)
    }
    fn pv(&self, offset: usize) -> Option<String> {
        self.tokens.get(self.at + offset).map(|t| t.value.clone())
    }
    fn is_op(&self, v: &str) -> bool {
        self.tokens.get(self.at).map_or(false, |t| t.kind == "op" && t.value == v)
    }
    fn take(&mut self, value: Option<&str>) -> P<Tok> {
        let t = self.peek(0);
        if t.kind.is_empty() || value.map_or(false, |v| t.value != v) {
            return Err(PErr::Parse);
        }
        self.at += 1;
        Ok(t)
    }
    fn enter(&mut self) -> P<()> {
        self.depth += 1;
        if self.depth > 100 {
            return Err(PErr::Raise);
        }
        Ok(())
    }
    fn parse(&mut self) -> P<Node> {
        let node = self.comma()?;
        if self.at != self.tokens.len() {
            return Err(PErr::Parse);
        }
        Ok(node)
    }
    fn comma(&mut self) -> P<Node> {
        self.enter()?;
        let mut node = self.assignment()?;
        while self.is_op(",") {
            self.take(None)?;
            let right = self.assignment()?;
            let (s, e) = (node.start, right.end);
            node = Node::new("comma", ",", vec![node, right], s, e, None);
        }
        self.depth -= 1;
        Ok(node)
    }
    fn assignment(&mut self) -> P<Node> {
        self.enter()?;
        let left = self.conditional()?;
        let t = self.peek(0);
        let r = if t.kind == "op" && ASSIGN_OPS.contains(&t.value.as_str()) {
            self.take(None)?;
            let right = self.assignment()?;
            let (s, e) = (left.start, right.end);
            Node::new("assign", &t.value, vec![left, right], s, e, None)
        } else {
            left
        };
        self.depth -= 1;
        Ok(r)
    }
    fn conditional(&mut self) -> P<Node> {
        let condition = self.binary(1)?;
        if self.is_op("?") {
            self.take(None)?;
            let yes = self.comma()?;
            self.take(Some(":"))?;
            let no = self.conditional()?;
            let (s, e) = (condition.start, no.end);
            return Ok(Node::new("cond", "?", vec![condition, yes, no], s, e, None));
        }
        Ok(condition)
    }
    fn binary(&mut self, minimum: u8) -> P<Node> {
        self.enter()?;
        let mut left = self.unary()?;
        loop {
            let t = self.peek(0);
            let level = if t.kind == "op" { precedence(&t.value) } else { None };
            match level {
                Some(l) if l >= minimum => {
                    self.take(None)?;
                    let right = self.binary(l + 1)?;
                    let (s, e) = (left.start, right.end);
                    left = Node::new("binary", &t.value, vec![left, right], s, e, None);
                }
                _ => {
                    self.depth -= 1;
                    return Ok(left);
                }
            }
        }
    }
    fn cast_end(&self) -> Option<usize> {
        let mut i = self.at + 1;
        let mut seen = false;
        loop {
            let t = self.tokens.get(i)?; // the loop ended without a `)`: not a cast
            if t.kind == "op" && t.value == ")" {
                break;
            }
            if t.kind == "op" && t.value == "*" {
                i += 1;
                continue;
            }
            let known = t.kind == "id"
                && (KEYWORD_TYPES.contains(&t.value.as_str())
                    || QUALIFIERS.contains(&t.value.as_str())
                    || self.typenames.contains(&t.value)
                    || (i > self.at + 1 && ["struct", "union", "enum"].contains(&self.tokens[i - 1].value.as_str())));
            if !known {
                return None;
            }
            seen = seen || !QUALIFIERS.contains(&t.value.as_str());
            i += 1;
        }
        let after = self.tokens.get(i + 1)?;
        if !seen {
            return None;
        }
        if ["num", "id", "str"].contains(&after.kind) || ["(", "-", "+", "!", "~", "*", "&", "++", "--"].contains(&after.value.as_str()) {
            return Some(i);
        }
        None
    }
    fn unary(&mut self) -> P<Node> {
        self.enter()?;
        let r = self.unary_inner();
        self.depth -= 1;
        r
    }
    fn unary_inner(&mut self) -> P<Node> {
        let t = self.peek(0);
        if t.kind == "op" && ["-", "+", "!", "~", "*", "&", "++", "--"].contains(&t.value.as_str()) {
            self.take(None)?;
            let kid = self.unary()?;
            let e = kid.end;
            return Ok(Node::new("unary", &t.value, vec![kid], t.start, e, None));
        }
        if t.kind == "id" && t.value == "sizeof" {
            self.take(None)?;
            if self.pv(0).as_deref() == Some("(") {
                let mut depth = 0i64;
                loop {
                    let token = self.take(None)?;
                    depth += (token.value == "(") as i64 - (token.value == ")") as i64;
                    if depth == 0 {
                        return Ok(Node::new("sizeof", "sizeof", vec![], t.start, token.end, None));
                    }
                }
            }
            let kid = self.unary()?;
            return Ok(Node::new("sizeof", "sizeof", vec![], t.start, kid.end, None));
        }
        if t.kind == "op" && t.value == "(" {
            if let Some(close) = self.cast_end() {
                let words: Vec<String> = self.tokens[self.at + 1..close].iter().map(|x| x.value.clone()).collect();
                self.at = close + 1;
                let kid = self.unary()?;
                let e = kid.end;
                return Ok(Node::new("cast", "cast", vec![kid], t.start, e, Some(Info::Words(words))));
            }
        }
        self.postfix()
    }
    fn postfix(&mut self) -> P<Node> {
        let mut node = self.primary()?;
        loop {
            let t = self.peek(0);
            if t.kind != "op" {
                return Ok(node);
            }
            match t.value.as_str() {
                "[" => {
                    self.take(None)?;
                    let index = self.comma()?;
                    let end = self.take(Some("]"))?.end;
                    let s = node.start;
                    node = Node::new("index", "[]", vec![node, index], s, end, None);
                }
                "(" => {
                    self.take(None)?;
                    let mut args = vec![];
                    if self.pv(0).as_deref() != Some(")") {
                        args.push(self.assignment()?);
                        while self.pv(0).as_deref() == Some(",") {
                            self.take(None)?;
                            args.push(self.assignment()?);
                        }
                    }
                    let end = self.take(Some(")"))?.end;
                    let s = node.start;
                    let mut kids = vec![node];
                    kids.extend(args);
                    node = Node::new("call", "()", kids, s, end, None);
                }
                "." | "->" => {
                    self.take(None)?;
                    let field = self.take(None)?;
                    if field.kind != "id" {
                        return Err(PErr::Parse);
                    }
                    let s = node.start;
                    node = Node::new("member", &t.value, vec![node], s, field.end, Some(Info::Name(field.value)));
                }
                "++" | "--" => {
                    self.take(None)?;
                    let s = node.start;
                    let e = self.tokens[self.at - 1].end;
                    node = Node::new("postfix", &t.value, vec![node], s, e, None);
                }
                _ => return Ok(node),
            }
        }
    }
    fn field(&mut self) -> P<Node> {
        let start = self.take(None)?.start;
        self.take(Some("("))?;
        let base = self.assignment()?;
        self.take(Some(","))?;
        let mut words: Vec<String> = vec![];
        while self.peek(0).kind == "id" || self.pv(0).as_deref() == Some("*") {
            words.push(self.take(None)?.value);
        }
        if words.last().map(|s| s.as_str()) != Some("*") {
            return Err(PErr::Parse);
        }
        self.take(Some(","))?;
        let offset = self.assignment()?;
        let end = self.take(Some(")"))?.end;
        Ok(Node::new("field", "M2C_FIELD", vec![base, offset], start, end, Some(Info::Words(words))))
    }
    fn primary(&mut self) -> P<Node> {
        let t = self.peek(0);
        if t.kind == "id" && t.value == "M2C_FIELD" && self.pv(1).as_deref() == Some("(") {
            return self.field();
        }
        if ["num", "id", "str"].contains(&t.kind) {
            self.take(None)?;
            return Ok(Node::new(t.kind, &t.value, vec![], t.start, t.end, None));
        }
        if t.kind == "op" && t.value == "(" {
            self.take(None)?;
            let inner = self.comma()?;
            let close = self.take(Some(")"))?;
            return Ok(Node::new("paren", "()", vec![inner], t.start, close.end, None));
        }
        Err(PErr::Parse)
    }
}

/// `parse(text, start, end, typenames)`: the expression `text[start:end]` as a tree, `Ok(None)` when it is not one this
/// reader understands.
pub fn parse(text: &[char], start: usize, end: usize, typenames: &BTreeSet<String>) -> Result<Option<Node>, Raise> {
    let end = end.min(text.len());
    let sl: &[char] = if start >= end { &[] } else { &text[start..end] };
    let tokens = match tokenize(sl, start) {
        Ok(t) => t,
        Err(PErr::Parse) => return Ok(None),
        Err(PErr::Raise) => return Err(Raise),
    };
    let mut p = Parser { tokens, at: 0, typenames: typenames.clone(), depth: 0 };
    match p.parse() {
        Ok(n) => Ok(Some(n)),
        Err(PErr::Parse) => Ok(None),
        Err(PErr::Raise) => Err(Raise),
    }
}

pub fn bare(node: &Node) -> &Node {
    let mut n = node;
    while n.kind == "paren" {
        n = &n.kids[0];
    }
    n
}

/// `key(node)` as text: equal for two spellings of one expression.
pub fn key(node: &Node) -> String {
    let n = bare(node);
    format!("({},{},{:?},[{}])", n.kind, n.op, n.info, n.kids.iter().map(key).collect::<Vec<_>>().join(","))
}

pub fn names(node: &Node) -> BTreeSet<String> {
    let mut all = vec![];
    node.walk(&mut all);
    all.into_iter().filter(|n| n.kind == "id").map(|n| n.op.clone()).collect()
}

pub fn pure(node: &Node) -> bool {
    let mut all = vec![];
    node.walk(&mut all);
    !all.iter().any(|n| {
        ["call", "assign", "postfix", "comma", "str", "sizeof", "cond"].contains(&n.kind.as_str()) || (n.kind == "unary" && (n.op == "++" || n.op == "--"))
    })
}

// ------------------------------------------------------------------------------------------------ type rules

fn spell(bits: u32, signed: bool, hints: &[&Ty]) -> Option<String> {
    for h in hints {
        if h.kind == "int" && h.bits == bits && h.signed == signed {
            return Some(h.spelling.clone());
        }
    }
    Some(
        match (bits, signed) {
            (32, true) => "int",
            (32, false) => "unsigned int",
            (64, true) => "long long",
            (64, false) => "unsigned long long",
            _ => return None,
        }
        .to_string(),
    )
}

pub fn promote(t: &Ty) -> Ty {
    if t.bits >= 32 {
        t.clone()
    } else {
        t_int()
    }
}

/// `arithmetic(a, b)`; `None` where Python's `_spell` raises KeyError (which `Types.of` turns into no type).
pub fn arithmetic(a: &Ty, b: &Ty) -> Option<Ty> {
    if a.kind == "float" || b.kind == "float" {
        if a.kind == "float" && b.kind == "float" {
            return Some(if a.bits >= b.bits { a.clone() } else { b.clone() });
        }
        return Some(if a.kind == "float" { a.clone() } else { b.clone() });
    }
    let (a, b) = (promote(a), promote(b));
    if a.bits != b.bits {
        let wide = if a.bits > b.bits { &a } else { &b };
        return Some(ty("int", wide.bits, wide.signed, &spell(wide.bits, wide.signed, &[&a, &b])?));
    }
    let signed = a.signed && b.signed;
    Some(ty("int", a.bits, signed, &spell(a.bits, signed, &[&a, &b])?))
}

/// `literal_value(text)` (`int(text, 0)`-like for C literals). `Err`: Python raises (an 8 or 9 in an octal literal) or the value is huge.
pub fn literal_value(text: &str) -> Result<i128, Raise> {
    if !text.is_ascii() {
        return Err(Raise);
    }
    let lowered = text.to_lowercase();
    let t = lowered.trim_end_matches(|c| c == 'u' || c == 'l');
    if let Some(h) = t.strip_prefix("0x") {
        return i128::from_str_radix(h, 16).map_err(|_| Raise);
    }
    let radix = if t.len() > 1 && t.starts_with('0') { 8 } else { 10 };
    i128::from_str_radix(t, radix).map_err(|_| Raise)
}

pub fn int_range(t: &Ty) -> (i128, i128) {
    if t.bits >= 64 && !t.signed {
        return (0, (1i128 << 64) - 1);
    }
    if t.signed {
        (-(1i128 << (t.bits - 1)), (1i128 << (t.bits - 1)) - 1)
    } else {
        (0, (1i128 << t.bits) - 1)
    }
}

fn directives_blanked(text: &[char]) -> Vec<char> {
    let r = rx(&[&cs(r"^[ \t]*#(?:[^\n]*\\\n)*[^\n]*$")], MULTILINE);
    let mut out = text.to_vec();
    for m in r.find_all(text) {
        for i in m[0].unwrap()..m[1].unwrap() {
            if out[i] != '\n' {
                out[i] = ' ';
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ Types

pub struct Types {
    pub volatile: BTreeSet<String>,
    pub unknown: BTreeSet<String>,
    pub aggregates: BTreeSet<String>,
    pub table: HashMap<String, Option<Ty>>,
    pub typedefs: HashMap<String, Ty>,
    pub members: HashMap<String, Option<Ty>>,
    /// Each named struct's own fields, and the struct a field or variable is declared with: a member whose name two
    /// structs give different types (`s16 w` and `u16 w`) is still typed through its base.
    fields: HashMap<String, HashMap<String, Option<Ty>>>,
    field_structs: HashMap<String, HashMap<String, String>>,
    struct_names: BTreeSet<String>,
    var_structs: HashMap<String, String>,
    pub ok: bool,
    pub body_start: usize,
    pub body_end: usize,
    pub locals: BTreeSet<String>,
}

fn split_top(text: &[char], sep: char) -> Vec<String> {
    let (mut parts, mut depth, mut begin) = (vec![], 0i64, 0usize);
    for (i, &ch) in text.iter().enumerate() {
        depth += "([{".contains(ch) as i64 - ")]}".contains(ch) as i64;
        if ch == sep && depth == 0 {
            parts.push(st(&text[begin..i]));
            begin = i + 1;
        }
    }
    parts.push(st(&text[begin..]));
    parts
}

impl Types {
    pub fn new(source: &[char], name: &[char], header: &[char]) -> Types {
        let mut t = Types {
            volatile: BTreeSet::new(),
            unknown: BTreeSet::new(),
            aggregates: BTreeSet::new(),
            table: HashMap::new(),
            typedefs: HashMap::new(),
            members: HashMap::new(),
            fields: HashMap::new(),
            field_structs: HashMap::new(),
            struct_names: BTreeSet::new(),
            var_structs: HashMap::new(),
            ok: false,
            body_start: 0,
            body_end: 0,
            locals: BTreeSet::new(),
        };
        for (n, bits, signed) in [("s8", 8, true), ("u8", 8, false), ("s16", 16, true), ("u16", 16, false), ("s32", 32, true), ("u32", 32, false), ("s64", 64, true), ("u64", 64, false)] {
            t.typedefs.insert(n.to_string(), ty("int", bits, signed, n));
        }
        t.typedefs.insert("f32".into(), ty("float", 32, true, "f32"));
        t.typedefs.insert("f64".into(), ty("float", 64, true, "f64"));
        let mut joined: Vec<char> = header.to_vec();
        joined.push('\n');
        joined.extend_from_slice(source);
        let text = directives_blanked(&blank(&joined));
        t.typedef_pass(&text);
        t.members_pass(&text);
        let span = match find(source, name) {
            Some(s) => s,
            None => return t,
        };
        let cleaned = blank(source);
        let body = &cleaned[span.0..span.1];
        let opening = match body.iter().position(|&c| c == '{') {
            Some(o) => o,
            None => return t,
        };
        t.body_start = span.0 + opening;
        t.body_end = span.1;
        t.ok = true;
        let offset = header.len() + 1;
        let mut outside: Vec<char> = text[..(offset + span.0).min(text.len())].to_vec();
        outside.extend(std::iter::repeat(' ').take(span.1 - span.0));
        if offset + span.1 < text.len() {
            outside.extend_from_slice(&text[offset + span.1..]);
        }
        t.declarations(&outside, false);
        let signature = &body[..opening];
        if let Some(paren) = signature.iter().position(|&c| c == '(') {
            let (mut depth, mut close) = (0i64, None);
            for i in paren..signature.len() {
                depth += (signature[i] == '(') as i64 - (signature[i] == ')') as i64;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
            if let Some(close) = close {
                for part in split_top(&signature[paren + 1..close], ',') {
                    t.declare(&part, false, true);
                }
                let mut rest: Vec<char> = signature[close + 1..].to_vec();
                rest.push(';');
                t.declarations(&rest, true);
            }
        }
        t.declarations(&body[opening..], true);
        let unknown: Vec<String> = t.unknown.iter().cloned().collect();
        for a in unknown {
            t.table.remove(&a);
        }
        t
    }

    fn typedef_pass(&mut self, text: &[char]) {
        let r = re(r"\btypedef\s+([^;{}]+?)\s*;");
        for m in r.find_all(text) {
            let inner = groups(&r, &m, text, 1).unwrap().replace('*', " * ");
            let words = words_of(&inner);
            if words.len() >= 2 && full_ident(&words[words.len() - 1]) && !words.contains(&"*".to_string()) {
                if let Some(base) = self.base_type(&words[..words.len() - 1]) {
                    let n = words[words.len() - 1].clone();
                    self.typedefs.insert(n.clone(), Ty { kind: base.kind, bits: base.bits, signed: base.signed, spelling: n, target: base.target });
                }
            }
        }
    }

    fn members_pass(&mut self, text: &[char]) {
        let r = re(r"\b(?:struct|union)\s*(?:@ID@)?\s*\{");
        for m in r.find_all(text) {
            let mend = m[1].unwrap();
            let (mut depth, mut i) = (0i64, mend - 1);
            while i < text.len() {
                depth += (text[i] == '{') as i64 - (text[i] == '}') as i64;
                if depth == 0 {
                    break;
                }
                i += 1;
            }
            let inner = &text[mend..i.min(text.len()).max(mend)];
            if inner.contains(&'{') {
                continue;
            }
            for member in inner.split(|&c| c == ';') {
                self.declare(&st(member), true, false);
            }
            // the tag, and the name a `typedef` gives after the closing brace
            let tag = words_of(&st(&text[m[0].unwrap()..mend - 1])).into_iter().skip(1);
            let after = st(&text[(i + 1).min(text.len())..text.len().min(i + 200)]);
            let alias = words_of(after.split(';').next().unwrap_or("")).into_iter().take(1);
            let names: Vec<String> = tag.chain(alias).filter(|w| full_ident(w)).collect();
            if names.is_empty() {
                continue;
            }
            self.struct_names.extend(names.iter().cloned());
            let every = std::mem::take(&mut self.members);
            let mut structs = HashMap::new();
            for member in inner.split(|&c| c == ';') {
                let piece = st(member);
                self.declare(&piece, true, false);
                if let Some((of, name)) = self.struct_declaration(&piece) {
                    structs.insert(name, of);
                }
            }
            let own = std::mem::replace(&mut self.members, every);
            for name in names {
                self.fields.insert(name.clone(), own.clone());
                self.field_structs.insert(name, structs.clone());
            }
        }
    }

    /// `(struct, name)` for a declaration of one variable or field of a known struct, a pointer to it or an array of it.
    fn struct_declaration(&self, piece: &str) -> Option<(String, String)> {
        let head = piece.split(['=', '[']).next().unwrap_or("");
        let words: Vec<String> = ident_words(head).into_iter().filter(|w| w != "*" && w != "struct" && !QUALIFIERS.contains(&w.as_str())).collect();
        match words.as_slice() {
            [of, name] if self.struct_names.contains(of) => Some((of.clone(), name.clone())),
            _ => None,
        }
    }

    /// The struct the value of `node` is (or points to), as far as the declarations say.
    fn struct_of(&self, node: &Node) -> Option<String> {
        match node.kind.as_str() {
            "id" => self.var_structs.get(&node.op).cloned(),
            "paren" | "index" => self.struct_of(&node.kids[0]),
            "unary" if node.op == "*" || node.op == "&" => self.struct_of(&node.kids[0]),
            "member" => match &node.info {
                Some(Info::Name(n)) => self.field_structs.get(&self.struct_of(&node.kids[0])?)?.get(n).cloned(),
                _ => None,
            },
            _ => None,
        }
    }

    fn declarations(&mut self, text: &[char], local: bool) {
        let (mut depth, mut braces, mut begin) = (0i64, 0i64, 0usize);
        for (i, &ch) in text.iter().enumerate() {
            depth += (ch == '(') as i64 - (ch == ')') as i64;
            if depth != 0 {
                continue;
            }
            if ";{}".contains(ch) {
                let piece = strip(&st(&text[begin..i]));
                if ch == ';' && !piece.is_empty() && (local || braces == 0) && self.is_declaration(&piece) {
                    self.declare(&piece, false, local);
                }
                begin = i + 1;
                braces += (ch == '{') as i64 - (ch == '}') as i64;
            }
        }
    }

    pub fn is_declaration(&self, piece: &str) -> bool {
        let words = ident_words(piece);
        if words.is_empty() {
            return false;
        }
        let first = words[0].as_str();
        if STATEMENT_KEYWORDS.contains(&first) {
            return false;
        }
        if KEYWORD_TYPES.contains(&first) || QUALIFIERS.contains(&first) || self.typedefs.contains_key(first) {
            return true;
        }
        words.len() >= 2 && re(r"@ID@\s+\**\s*@ID@\s*(?:[\[=,;]|$)").match_at(&cs(piece), 0).is_some()
    }

    pub fn base_type(&self, words: &[String]) -> Option<Ty> {
        let words: Vec<&String> = words.iter().filter(|w| !QUALIFIERS.contains(&w.as_str())).collect();
        if words.is_empty() {
            return None;
        }
        let w0 = words[0].as_str();
        if ["struct", "union", "enum"].contains(&w0) {
            return Some(if w0 != "enum" { ty("opaque", 32, true, &words.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")) } else { t_int() });
        }
        if words.len() == 1 {
            if let Some(t) = self.typedefs.get(w0) {
                return Some(t.clone());
            }
        }
        if words.iter().any(|w| !KEYWORD_TYPES.contains(&w.as_str())) {
            return None;
        }
        let has = |x: &str| words.iter().any(|w| w.as_str() == x);
        let unsigned = has("unsigned");
        if has("void") {
            return Some(ty("void", 32, true, "void"));
        }
        if has("float") {
            return Some(t_float());
        }
        if has("double") {
            return Some(t_double());
        }
        let spelling = words.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
        if has("char") {
            return if unsigned { Some(ty("int", 8, false, &spelling)) } else if has("signed") { Some(ty("int", 8, true, &spelling)) } else { None };
        }
        if has("short") {
            return Some(ty("int", 16, !unsigned, &spelling));
        }
        if words.iter().filter(|w| w.as_str() == "long").count() >= 2 {
            return Some(ty("int", 64, !unsigned, &spelling));
        }
        Some(ty("int", 32, !unsigned, &spelling))
    }

    fn declare(&mut self, piece: &str, members: bool, local: bool) {
        let piece = strip(piece);
        let before_eq = |s: &str| s.split('=').next().unwrap().to_string();
        if piece.is_empty() || before_eq(&piece).contains('(') {
            return;
        }
        let declarators = split_top(&cs(&piece), ',');
        let first = before_eq(&declarators[0]);
        let first = first.split('[').next().unwrap();
        let words = ident_words(first);
        if words.len() < 2 || words.last().unwrap() == "*" {
            return;
        }
        if !members {
            if let Some((of, name)) = self.struct_declaration(&piece) {
                self.var_structs.insert(name, of);
            }
        }
        let mut name_ = words.last().unwrap().clone();
        let mut stars = 0usize;
        let mut base_words: Vec<String> = vec![];
        for w in &words[..words.len() - 1] {
            if w == "*" {
                stars += 1;
            } else {
                base_words.push(w.clone());
            }
        }
        let base = self.base_type(&base_words);
        let is_volatile = base_words.iter().any(|w| w == "volatile");
        for (n, declarator) in declarators.iter().enumerate() {
            if n > 0 {
                let left = before_eq(declarator);
                let left = left.split('[').next().unwrap();
                let found = ident_words(left);
                if found.is_empty() || found.last().unwrap() == "*" {
                    continue;
                }
                name_ = found.last().unwrap().clone();
                stars = found.iter().filter(|w| *w == "*").count();
            }
            let array = before_eq(declarator).contains('[');
            if declarator.contains(':') {
                continue;
            }
            let mut t = base.clone();
            if t.is_none() && (stars > 0 || array) && base_words.iter().filter(|w| !QUALIFIERS.contains(&w.as_str())).collect::<Vec<_>>() == [&"char".to_string()] {
                t = Some(ty("opaque", 32, true, "char"));
            }
            if let Some(mut cur) = t.take() {
                for _ in 0..stars + array as usize {
                    cur = pointer_to(cur);
                }
                t = Some(cur);
            }
            let table = if members { &mut self.members } else { &mut self.table };
            if table.contains_key(&name_) && table[&name_] != t {
                table.insert(name_.clone(), None);
                if !members {
                    self.unknown.insert(name_.clone());
                }
            } else {
                table.insert(name_.clone(), t.clone());
            }
            if is_volatile {
                self.volatile.insert(name_.clone());
            }
            if local && !members {
                self.locals.insert(name_.clone());
                if array || (t.as_ref().map_or(false, |x| x.kind == "opaque") && stars == 0) {
                    self.aggregates.insert(name_.clone());
                }
            }
        }
    }

    /// `of(node)`: the node's C type; `Ok(None)` when anything in it is unknown.
    pub fn of(&self, node: &Node) -> Result<Option<Ty>, Raise> {
        self.of_inner(node)
    }

    fn cast_ty(&self, node: &Node) -> Option<Ty> {
        let words: Vec<String> = match &node.info {
            Some(Info::Words(w)) => w.clone(),
            _ => return None, // TypeError in Python: `of` answers None
        };
        let stars = words.iter().filter(|w| *w == "*").count();
        let rest: Vec<String> = words.into_iter().filter(|w| w != "*").collect();
        let mut base = self.base_type(&rest)?;
        for _ in 0..stars {
            base = pointer_to(base);
        }
        Some(base)
    }

    fn literal(text: &str) -> Result<Ty, Raise> {
        let lowered = text.to_lowercase();
        let is_hex = lowered.starts_with("0x");
        let all_digits_suffix = {
            let t = lowered.trim_end_matches(|c| c == 'u' || c == 'l');
            !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) && lowered[t.len()..].chars().all(|c| c == 'u' || c == 'l')
        };
        let (value, hexadecimal);
        if is_hex || all_digits_suffix {
            value = literal_value(text)?;
            hexadecimal = is_hex || (lowered.len() > 1 && lowered.starts_with('0'));
        } else {
            return Ok(if lowered.ends_with('f') { t_float() } else { t_double() });
        }
        let t = lowered.trim_end_matches(|c| c == 'u' || c == 'l');
        let suffix = &lowered[t.len()..];
        let unsigned = suffix.contains('u');
        if suffix.matches('l').count() >= 2 || value > 0xFFFF_FFFF {
            return Ok(if unsigned || value > 0x7FFF_FFFF_FFFF_FFFF { t_ullong() } else { t_llong() });
        }
        if value <= 0x7FFF_FFFF && !unsigned {
            return Ok(t_int());
        }
        Ok(if unsigned || hexadecimal || value > 0x7FFF_FFFF { t_uint() } else { t_int() })
    }

    fn of_inner(&self, node: &Node) -> Result<Option<Ty>, Raise> {
        let kind = node.kind.as_str();
        Ok(match kind {
            "paren" => return self.of_inner(&node.kids[0]),
            "num" => Some(Types::literal(&node.op)?),
            "id" => self.table.get(&node.op).cloned().flatten(),
            "cast" => self.cast_ty(node),
            "field" => match self.cast_ty(node) {
                Some(p) if p.kind == "ptr" => p.target.map(|b| *b),
                _ => None,
            },
            "member" => match &node.info {
                Some(Info::Name(n)) => match self.members.get(n) {
                    Some(Some(t)) => Some(t.clone()),
                    _ => self.struct_of(&node.kids[0]).and_then(|s| self.fields.get(&s)?.get(n).cloned().flatten()),
                },
                _ => None,
            },
            "index" => {
                let base = self.of_inner(&node.kids[0])?;
                let index = self.of_inner(&node.kids[1])?;
                match (base, index) {
                    (Some(b), Some(i)) if b.kind == "ptr" && i.kind == "int" => b.target.map(|x| *x),
                    _ => None,
                }
            }
            "unary" => {
                let inner = match self.of_inner(&node.kids[0])? {
                    Some(i) => i,
                    None => return Ok(None),
                };
                match node.op.as_str() {
                    "-" | "+" | "~" => {
                        if inner.kind == "int" {
                            Some(promote(&inner))
                        } else if inner.kind == "float" && node.op != "~" {
                            Some(inner)
                        } else {
                            None
                        }
                    }
                    "!" => Some(t_int()),
                    "*" => {
                        if inner.kind == "ptr" {
                            inner.target.map(|b| *b)
                        } else {
                            None
                        }
                    }
                    "&" => Some(pointer_to(inner)),
                    _ => None,
                }
            }
            "binary" => return self.binary_ty(node),
            _ => None,
        })
    }

    fn binary_ty(&self, node: &Node) -> Result<Option<Ty>, Raise> {
        let left = self.of_inner(&node.kids[0])?;
        let right = self.of_inner(&node.kids[1])?;
        let (left, right) = match (left, right) {
            (Some(l), Some(r)) => (l, r),
            _ => return Ok(None),
        };
        let op = node.op.as_str();
        if ["==", "!=", "<", ">", "<=", ">=", "&&", "||"].contains(&op) {
            return Ok(Some(t_int()));
        }
        if op == "<<" || op == ">>" {
            return Ok(if left.kind == "int" && right.kind == "int" { Some(promote(&left)) } else { None });
        }
        if left.kind == "ptr" || right.kind == "ptr" {
            if op == "+" && left.kind == "ptr" && right.kind == "int" {
                return Ok(Some(left));
            }
            if op == "+" && right.kind == "ptr" && left.kind == "int" {
                return Ok(Some(right));
            }
            if op == "-" && left.kind == "ptr" && right.kind == "int" {
                return Ok(Some(left));
            }
            if op == "-" && left.kind == "ptr" && right.kind == "ptr" {
                return Ok(Some(t_int()));
            }
            return Ok(None);
        }
        if !["int", "float"].contains(&left.kind) || !["int", "float"].contains(&right.kind) {
            return Ok(None);
        }
        if ["%", "&", "|", "^"].contains(&op) && (left.kind == "float" || right.kind == "float") {
            return Ok(None);
        }
        Ok(arithmetic(&left, &right))
    }

    /// `interval(node)`: (low, high) of an integer expression's value.
    pub fn interval(&self, node: &Node) -> Result<Option<(i128, i128)>, Raise> {
        let t = match self.of(node)? {
            Some(t) if t.kind == "int" => t,
            _ => return Ok(None),
        };
        let full = int_range(&t);
        let node = bare(node);
        if node.kind == "num" {
            let v = literal_value(&node.op)?;
            return Ok(Some((v, v)));
        }
        if node.kind == "cast" {
            let inner = self.interval(&node.kids[0])?;
            let (low, high) = int_range(&t);
            return Ok(match inner {
                Some(i) if low <= i.0 && i.1 <= high => Some(i),
                _ => Some((low, high)),
            });
        }
        if node.kind == "binary" {
            let a = self.interval(&node.kids[0])?;
            let b = self.interval(&node.kids[1])?;
            let (a, b) = match (a, b) {
                (Some(a), Some(b)) => (a, b),
                _ => return Ok(Some(full)),
            };
            let mut result: Option<(i128, i128)> = None;
            let op = node.op.as_str();
            let sat = |x: Option<i128>| x.ok_or(Raise);
            if op == "+" {
                result = Some((sat(a.0.checked_add(b.0))?, sat(a.1.checked_add(b.1))?));
            } else if op == "-" {
                result = Some((sat(a.0.checked_sub(b.1))?, sat(a.1.checked_sub(b.0))?));
            } else if op == "*" {
                let mut corners = vec![];
                for x in [a.0, a.1] {
                    for y in [b.0, b.1] {
                        corners.push(sat(x.checked_mul(y))?);
                    }
                }
                result = Some((*corners.iter().min().unwrap(), *corners.iter().max().unwrap()));
            } else if op == "&" && (a.0 >= 0 || b.0 >= 0) {
                let highs: Vec<i128> = [a, b].iter().filter(|x| x.0 >= 0).map(|x| x.1).collect();
                result = Some((0, *highs.iter().min().unwrap()));
            } else if op == "<<" && b.0 == b.1 && 0 <= b.0 && b.0 < 32 && a.0 >= 0 {
                result = Some((sat(a.0.checked_shl(b.0 as u32))?, sat(a.1.checked_shl(b.0 as u32))?));
            } else if op == ">>" && b.0 == b.1 && 0 <= b.0 && b.0 < 32 && a.0 >= 0 {
                result = Some((a.0 >> b.0, a.1 >> b.0));
            } else if op == "%" && b.0 == b.1 && b.0 > 0 {
                result = Some((if a.0 >= 0 { 0 } else { -(b.0 - 1) }, b.0 - 1));
            }
            if let Some(r) = result {
                if full.0 <= r.0 && r.1 <= full.1 {
                    return Ok(Some(r));
                }
            }
        }
        Ok(Some(full))
    }
}

// ------------------------------------------------------------------------------------------------ statements

#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub kind: String,
    pub start: usize,
    pub end: usize,
    pub statement: Option<usize>,
    pub block: usize,
    pub index: usize,
    pub declaration: bool,
    pub labeled: bool,
}

fn match_paren(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

fn top_split(text: &[char], begin: usize, end: usize, sep: char) -> Vec<usize> {
    let (mut depth, mut found) = (0i64, vec![]);
    for i in begin..end.min(text.len()) {
        depth += "([{".contains(text[i]) as i64 - ")]}".contains(text[i]) as i64;
        if depth == 0 && text[i] == sep {
            found.push(i);
        }
    }
    found
}

fn declarators(clean: &[char], begin: usize, end: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut cuts: Vec<isize> = vec![begin as isize - 1];
    cuts.extend(top_split(clean, begin, end, ',').into_iter().map(|x| x as isize));
    cuts.push(end as isize);
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut eq = None;
        let mut depth = 0i64;
        for i in (a + 1) as usize..b as usize {
            depth += "([{".contains(clean[i]) as i64 - ")]}".contains(clean[i]) as i64;
            if depth == 0 && clean[i] == '=' {
                eq = Some(i);
                break;
            }
        }
        if let Some(eq) = eq {
            let rest = &clean[eq + 1..b as usize];
            if !super::csource::strip(rest).is_empty() && !super::csource::strip(rest).starts_with(&['{']) && {
                let l = rest.iter().position(|&c| !py_isspace(c));
                l.map_or(false, |l| rest[l] != '{')
            } {
                spans.push((eq + 1, b as usize));
            }
        }
    }
    spans
}

fn statement(clean: &[char], begin: usize, end: usize, block: usize, result: &mut Vec<Site>, types: &Types) {
    let label_re = re(r"(?:case\b[^:?;]*:(?!:)|default\s*:|@ID@\s*:(?!:))\s*");
    let header_re = re(r"(if|while|for|switch)\s*\(");
    let else_re = re(r"else\b");
    let do_re = re(r"do\b");
    let kw_re = re(r"(?:if|while|for|switch|return|else|do)\b");
    let sub = &clean[..end.min(clean.len())];
    let mut at = begin;
    let (mut reachable, mut has_else, mut labeled) = (true, false, false);
    loop {
        while at < end && py_isspace(clean[at]) {
            at += 1;
        }
        let tail = &clean[at.min(end)..end];
        if let Some(w) = else_re.match_at(tail, 0) {
            at += w[1].unwrap();
            has_else = true;
            reachable = false;
            continue;
        }
        if let Some(l) = label_re.match_at(sub, at) {
            if kw_re.match_at(tail, 0).is_none() {
                at = l[1].unwrap();
                labeled = true;
                continue;
            }
        }
        if do_re.match_at(tail, 0).is_some() {
            at += 2;
            reachable = false;
            continue;
        }
        if let Some(h) = header_re.match_at(sub, at) {
            let hend = h[1].unwrap();
            let close = match match_paren(clean, hend - 1) {
                Some(c) if c < end => c,
                _ => return,
            };
            let keyword = groups(&header_re, &h, sub, 1).unwrap();
            let stmt = if reachable && keyword == "if" { Some(at) } else { None };
            let (inner_begin, inner_end) = (hend, close);
            if keyword == "for" {
                let mut cuts: Vec<isize> = vec![inner_begin as isize - 1];
                cuts.extend(top_split(clean, inner_begin, inner_end, ';').into_iter().map(|x| x as isize));
                cuts.push(inner_end as isize);
                for w in cuts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if !super::csource::strip(&clean[(a + 1) as usize..(b as usize).max((a + 1) as usize)]).is_empty() {
                        let idx = result.len();
                        result.push(Site { kind: "for".into(), start: (a + 1) as usize, end: b as usize, statement: None, block, index: idx, declaration: false, labeled: false });
                    }
                }
            } else if !super::csource::strip(&clean[inner_begin..inner_end]).is_empty() {
                let idx = result.len();
                result.push(Site { kind: keyword, start: inner_begin, end: inner_end, statement: stmt, block, index: idx, declaration: false, labeled });
            }
            at = close + 1;
            reachable = false;
            continue;
        }
        break;
    }
    let text = &clean[at.min(end)..end];
    if super::csource::strip(text).is_empty() {
        return;
    }
    let stmt = if reachable && !has_else { Some(at) } else { None };
    if let Some(r) = re(r"return\b").match_at(text, 0) {
        let rend = r[1].unwrap();
        if !super::csource::strip(&text[rend..]).is_empty() {
            let idx = result.len();
            result.push(Site { kind: "return".into(), start: at + rend, end, statement: stmt, block, index: idx, declaration: false, labeled });
        }
        return;
    }
    let first = re(r"\s*(@ID@)");
    if let Some(f) = first.match_at(text, 0) {
        let w = groups(&first, &f, text, 1).unwrap();
        if STATEMENT_KEYWORDS.contains(&w.as_str()) && w != "sizeof" {
            return;
        }
    }
    if types.is_declaration(&strip(&st(text))) {
        let idx = result.len();
        result.push(Site { kind: "declaration".into(), start: at, end, statement: None, block, index: idx, declaration: true, labeled: false });
        for (cb, ce) in declarators(clean, at, end) {
            let idx = result.len();
            result.push(Site { kind: "init".into(), start: cb, end: ce, statement: None, block, index: idx, declaration: true, labeled: false });
        }
        return;
    }
    let idx = result.len();
    result.push(Site { kind: "expr".into(), start: at, end, statement: stmt, block, index: idx, declaration: false, labeled });
}

/// `sites(source, types)`: every statement and header expression of the function, in order.
pub fn sites(source: &[char], types: &Types) -> Vec<Site> {
    let clean = blank(source);
    let (opening, end) = (types.body_start, types.body_end);
    let (mut result, mut blocks) = (vec![], vec![opening]);
    let mut begin = opening + 1;
    let mut depth = 0i64;
    for i in opening + 1..end.min(clean.len()) {
        let ch = clean[i];
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        if depth > 0 || !";{}".contains(ch) {
            continue;
        }
        if i > begin && !super::csource::strip(&clean[begin..i]).is_empty() {
            statement(&clean, begin, i, *blocks.last().unwrap(), &mut result, types);
        }
        begin = i + 1;
        if ch == '{' {
            blocks.push(i);
        } else if ch == '}' && blocks.len() > 1 {
            blocks.pop();
        }
    }
    result
}

// ------------------------------------------------------------------------------------------------ chains

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Leaf(usize),
    Pair(Box<Shape>, Box<Shape>),
}

/// `chain(node)`: (op, operands, shape) of the maximal associative chain `node` roots.
pub fn chain(node: &Node) -> Option<(String, Vec<&Node>, Shape)> {
    let node = bare(node);
    if node.kind != "binary" || !ASSOCIATIVE.contains(&node.op.as_str()) {
        return None;
    }
    fn flatten<'a>(n: &'a Node, op: &str, operands: &mut Vec<&'a Node>) -> Shape {
        let inner = bare(n);
        if inner.kind == "binary" && inner.op == op {
            let l = flatten(&inner.kids[0], op, operands);
            let r = flatten(&inner.kids[1], op, operands);
            return Shape::Pair(Box::new(l), Box::new(r));
        }
        operands.push(n);
        Shape::Leaf(operands.len() - 1)
    }
    let mut operands = vec![];
    let shape = flatten(node, &node.op, &mut operands);
    Some((node.op.clone(), operands, shape))
}

fn pair(a: Shape, b: Shape) -> Shape {
    Shape::Pair(Box::new(a), Box::new(b))
}

/// `regroupings(count, shape)`; `None` where Python raises IndexError (no operands, or exactly two).
pub fn regroupings(count: usize, shape: &Shape) -> Option<Vec<Shape>> {
    if count == 0 || count == 2 {
        return None;
    }
    let mut found: Vec<Shape> = vec![];
    let mut add = |c: Shape, found: &mut Vec<Shape>| {
        if c != *shape && !found.contains(&c) {
            found.push(c);
        }
    };
    let indices: Vec<usize> = (0..count).collect();
    let mut nest = Shape::Leaf(count - 1);
    for &i in indices[..count - 1].iter().rev() {
        nest = pair(Shape::Leaf(i), nest);
    }
    add(nest, &mut found);
    if count == 4 {
        let l = Shape::Leaf;
        add(pair(pair(l(0), l(1)), pair(l(2), l(3))), &mut found);
        add(pair(pair(l(0), l(2)), pair(l(1), l(3))), &mut found);
        add(pair(pair(l(0), l(3)), pair(l(1), l(2))), &mut found);
    }
    for a in 0..count {
        for b in a + 1..count {
            let rest: Vec<usize> = indices.iter().copied().filter(|&i| i != a && i != b).collect();
            let p = pair(Shape::Leaf(a), Shape::Leaf(b));
            let mut front = p.clone();
            for &i in &rest {
                front = pair(front, Shape::Leaf(i));
            }
            let mut back = Shape::Leaf(rest[0]);
            for &i in &rest[1..] {
                back = pair(back, Shape::Leaf(i));
            }
            add(front, &mut found);
            add(pair(back, p), &mut found);
        }
    }
    Some(found)
}

/// `render(shape, texts, op, top)`; `None` where Python raises IndexError.
pub fn render(shape: &Shape, texts: &[String], op: &str, top: bool) -> Option<String> {
    match shape {
        Shape::Leaf(i) => texts.get(*i).cloned(),
        Shape::Pair(a, b) => {
            let l = render(a, texts, op, false)?;
            let r = render(b, texts, op, false)?;
            let text = format!("{l} {op} {r}");
            Some(if top { text } else { format!("({text})") })
        }
    }
}

/// `exact_regrouping(types, op, operands)`.
pub fn exact_regrouping(types: &Types, op: &str, operands: &[&Node]) -> Result<bool, Raise> {
    if operands.len() < 3 || !operands.iter().all(|o| pure(o)) {
        return Ok(false);
    }
    let mut tys = vec![];
    for o in operands {
        tys.push(types.of(o)?);
    }
    if tys.iter().any(|t| t.as_ref().map_or(true, |t| t.kind != "int" && t.kind != "ptr")) {
        return Ok(false);
    }
    let tys: Vec<Ty> = tys.into_iter().map(|t| t.unwrap()).collect();
    let pointers = tys.iter().filter(|t| t.kind == "ptr").count();
    if pointers > 0 && (op != "+" || pointers > 1) {
        return Ok(false);
    }
    let mut shared: BTreeSet<(u32, bool)> = BTreeSet::new();
    for (o, t) in operands.iter().zip(&tys) {
        if t.kind == "int" && bare(o).kind != "num" {
            let p = promote(t);
            shared.insert((p.bits, p.signed));
        }
    }
    if shared.len() > 1 {
        return Ok(false);
    }
    let (bits, signed) = shared.iter().next().copied().unwrap_or((32, true));
    for (o, t) in operands.iter().zip(&tys) {
        if bare(o).kind == "num" && t.kind == "int" && (t.bits, t.signed) != (bits, signed) && (*t != t_int() || bits < 32) {
            return Ok(false);
        }
    }
    if ["|", "&", "^"].contains(&op) {
        return Ok(true);
    }
    if !signed || pointers > 0 {
        return Ok(true);
    }
    let mut ranges = vec![];
    for o in operands {
        ranges.push(types.interval(o)?);
    }
    if ranges.iter().any(|r| r.is_none()) {
        return Ok(false);
    }
    let ranges: Vec<(i128, i128)> = ranges.into_iter().map(|r| r.unwrap()).collect();
    let (low, high) = int_range(&ty("int", bits, signed, ""));
    if op == "+" {
        let lo: i128 = ranges.iter().fold(0i128, |s, r| s.saturating_add(r.0.min(0)));
        let hi: i128 = ranges.iter().fold(0i128, |s, r| s.saturating_add(r.1.max(0)));
        return Ok(lo >= low && hi <= high);
    }
    let mut biggest: u128 = 1;
    for r in &ranges {
        let m = 1u128.max(r.0.unsigned_abs()).max(r.1.unsigned_abs());
        biggest = biggest.saturating_mul(m);
    }
    Ok(biggest <= high as u128)
}

// ------------------------------------------------------------------------------------------------ wire

use super::fmt;

fn info_wire(i: &Option<Info>) -> String {
    match i {
        None => "none".into(),
        Some(Info::Name(n)) => fmt::s(&cs(n)),
        Some(Info::Words(w)) => fmt::tuple(&w.iter().map(|x| fmt::s(&cs(x))).collect::<Vec<_>>()),
    }
}

fn node_wire(n: &Node) -> String {
    fmt::tuple(&[
        fmt::s(&cs(&n.kind)),
        fmt::s(&cs(&n.op)),
        info_wire(&n.info),
        n.start.to_string(),
        n.end.to_string(),
        fmt::list(&n.kids, node_wire),
    ])
}

fn key_wire(n: &Node) -> String {
    let n = bare(n);
    fmt::tuple(&[fmt::s(&cs(&n.kind)), fmt::s(&cs(&n.op)), info_wire(&n.info), fmt::list(&n.kids, key_wire)])
}

fn ty_wire(t: &Ty) -> String {
    fmt::tuple(&[
        fmt::s(&cs(t.kind)),
        t.bits.to_string(),
        fmt::b(t.signed),
        fmt::s(&cs(&t.spelling)),
        match &t.target {
            None => "none".into(),
            Some(x) => ty_wire(x),
        },
    ])
}

fn shape_wire(s: &Shape) -> String {
    match s {
        Shape::Leaf(i) => i.to_string(),
        Shape::Pair(a, b) => format!("[{},{}]", shape_wire(a), shape_wire(b)),
    }
}

fn parse_shape(a: &str) -> Option<Shape> {
    if a.starts_with('[') {
        let it = fmt::items(a);
        if it.len() != 2 {
            return None;
        }
        Some(pair(parse_shape(it[0])?, parse_shape(it[1])?))
    } else {
        Some(Shape::Leaf(a.parse().ok()?))
    }
}

fn typenames(a: &str) -> BTreeSet<String> {
    fmt::items(a).into_iter().map(|x| st(&fmt::text(x))).collect()
}

fn opt_ty<T>(r: Result<Option<T>, Raise>, f: impl Fn(T) -> String) -> Option<String> {
    match r {
        Err(_) => None,
        Ok(None) => Some("none".into()),
        Ok(Some(v)) => Some(f(v)),
    }
}

fn types_dump(t: &Types) -> String {
    let mut table: Vec<_> = t.table.iter().collect();
    table.sort_by(|a, b| a.0.cmp(b.0));
    let mut members: Vec<_> = t.members.iter().collect();
    members.sort_by(|a, b| a.0.cmp(b.0));
    let mut typedefs: Vec<_> = t.typedefs.iter().collect();
    typedefs.sort_by(|a, b| a.0.cmp(b.0));
    let ent = |(k, v): &(&String, &Option<Ty>)| fmt::tuple(&[fmt::s(&cs(k)), v.as_ref().map_or("none".into(), ty_wire)]);
    let set = |s: &BTreeSet<String>| fmt::list(&s.iter().cloned().collect::<Vec<_>>(), |x| fmt::s(&cs(x)));
    fmt::tuple(&[
        fmt::b(t.ok),
        t.body_start.to_string(),
        t.body_end.to_string(),
        fmt::list(&table, ent),
        fmt::list(&members, ent),
        fmt::list(&typedefs, |(k, v)| fmt::tuple(&[fmt::s(&cs(k)), ty_wire(v)])),
        set(&t.volatile),
        set(&t.unknown),
        set(&t.aggregates),
        set(&t.locals),
    ])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use fmt::*;
    let parsed = |a: &[&str]| -> Result<Option<Node>, Raise> { parse(&text(a[0]), int(a[1]) as usize, int(a[2]) as usize, &typenames(a[3])) };
    match name {
        "expression_terms.parse" => opt_ty(parsed(a), |n| node_wire(&n)),
        "expression_terms.key" => opt_ty(parsed(a), |n| key_wire(&n)),
        "expression_terms.names" => opt_ty(parsed(a), |n| list(&names(&n).into_iter().collect::<Vec<_>>(), |x| s(&cs(x)))),
        "expression_terms.pure" => opt_ty(parsed(a), |n| b(pure(&n))),
        "expression_terms.chain" => opt_ty(parsed(a), |n| match chain(&n) {
            None => "none".into(),
            Some((op, operands, shape)) => tuple(&[s(&cs(&op)), list(&operands, |o| tuple(&[o.start.to_string(), o.end.to_string()])), shape_wire(&shape)]),
        }),
        "expression_terms.types_dump" => Some(types_dump(&Types::new(&text(a[0]), &text(a[1]), &text(a[2])))),
        "expression_terms.type_of" | "expression_terms.interval" | "expression_terms.exact_regrouping" => {
            let (src, nm, hd) = (text(a[0]), text(a[1]), text(a[2]));
            let types = Types::new(&src, &nm, &hd);
            let names: BTreeSet<String> = types.typedefs.keys().cloned().collect();
            let node = match parse(&src, int(a[3]) as usize, int(a[4]) as usize, &names) {
                Err(_) => return None,
                Ok(None) => return Some("none".into()),
                Ok(Some(n)) => n,
            };
            match name {
                "expression_terms.type_of" => opt_ty(types.of(&node), |t| ty_wire(&t)),
                "expression_terms.interval" => opt_ty(types.interval(&node), |(lo, hi)| tuple(&[lo.to_string(), hi.to_string()])),
                _ => match chain(&node) {
                    None => Some("none".into()),
                    Some((op, operands, _)) => types.exact_regrouping_wire(&op, &operands),
                },
            }
        }
        "expression_terms.sites" => {
            let (src, nm, hd) = (text(a[0]), text(a[1]), text(a[2]));
            let types = Types::new(&src, &nm, &hd);
            Some(list(&sites(&src, &types), |x| {
                tuple(&[
                    s(&cs(&x.kind)),
                    x.start.to_string(),
                    x.end.to_string(),
                    x.statement.map_or("none".into(), |v| v.to_string()),
                    x.block.to_string(),
                    x.index.to_string(),
                    b(x.declaration),
                    b(x.labeled),
                ])
            }))
        }
        "expression_terms.regroupings" => {
            let shape = parse_shape(a[1])?;
            let r = regroupings(int(a[0]) as usize, &shape)?;
            Some(list(&r, shape_wire))
        }
        "expression_terms.render" => {
            let shape = parse_shape(a[0])?;
            let texts: Vec<String> = items(a[1]).into_iter().map(|x| st(&text(x))).collect();
            render(&shape, &texts, &st(&text(a[2])), true).map(|x| s(&cs(&x)))
        }
        "expression_terms.literal_value" => literal_value(&st(&text(a[0]))).ok().map(|v| v.to_string()).map(|v| format!("i:{v}")),
        _ => None,
    }
}

impl Types {
    fn exact_regrouping_wire(&self, op: &str, operands: &[&Node]) -> Option<String> {
        exact_regrouping(self, op, operands).ok().map(super::fmt::b)
    }
}

#[cfg(test)]
mod member_type_tests {
    use super::*;

    /// Two structs give `w` different types; a member is typed through its base's own struct.
    #[test]
    fn a_member_named_in_two_structs_is_typed_through_its_base() {
        let src = "typedef struct {\n    s16 w;\n} A;\ntypedef struct {\n    u16 w;\n    A *a;\n} B;\nvoid f(B *b) {\n    A *a;\n    s32 x;\n    x += a->w - b->w + b->a->w;\n}\n";
        let types = Types::new(&cs(src), &cs("f"), &[]);
        let spelled = |text: &str| {
            let node = parse(&cs(text), 0, text.len(), &BTreeSet::new()).unwrap().unwrap();
            types.of(&node).unwrap().map(|t| t.spelling)
        };
        assert_eq!(spelled("a->w").as_deref(), Some("s16"));
        assert_eq!(spelled("b->w").as_deref(), Some("u16"));
        assert_eq!(spelled("b->a->w").as_deref(), Some("s16"));
    }
}
