//! value_range_repairs.py: prove bounded straight-line integer locals before proposing narrower storage.
//!
//! `bounds` replaces Python's `ast.parse(mode='eval')` with a parser for exactly the grammar `visit` accepts: integer
//! literals, names and the binary operators `+ - * & << >>` with Python's precedence and parentheses. Any other
//! token or tree shape makes `visit` answer `None` in Python as well (a syntax error, an unsupported node, an operator
//! `visit` refuses), so they are all `None` here. Only ASCII identifiers are read (a non-ASCII name answers `None`), and
//! parentheses nested 200 deep or more answer `None` as the tokenizer's own limit does.
use super::integer_repair_support::{edit, locals_for, view};
use super::pattern_repairs::{group, re, re_m};
use crate::pyre::DOTALL;
use std::collections::HashMap;

type Text = Vec<char>;
const FAMILY: &str = "proven_local_width";
const LIMIT: i64 = 2147483647;

type Interval = (i64, i64);

const KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(i64),
    Name(String),
    Op(&'static str),
    Open,
    Close,
}

/// A Python integer literal at the start of `t`: (value saturated at `i64::MAX`, length), `None` if it is no int literal.
fn int_literal(t: &[char]) -> Option<(i64, usize)> {
    let digits_of = |from: usize, ok: &dyn Fn(char) -> bool| -> Option<usize> {
        // (_?digit)+ starting at `from`
        let mut i = from;
        let mut any = false;
        loop {
            let j = if i < t.len() && t[i] == '_' { i + 1 } else { i };
            if j < t.len() && ok(t[j]) {
                i = j + 1;
                any = true;
            } else {
                break;
            }
        }
        any.then_some(i)
    };
    let radix_end = |base: u32, ok: &dyn Fn(char) -> bool| -> Option<(i64, usize)> {
        let end = digits_of(2, ok)?;
        let mut v: i64 = 0;
        for &c in &t[2..end] {
            if c != '_' {
                v = v.saturating_mul(base as i64).saturating_add(c.to_digit(base).unwrap() as i64);
            }
        }
        Some((v, end))
    };
    if t.len() >= 2 && t[0] == '0' {
        match t[1] {
            'x' | 'X' => return radix_end(16, &|c| c.is_ascii_hexdigit()),
            'o' | 'O' => return radix_end(8, &|c| ('0'..='7').contains(&c)),
            'b' | 'B' => return radix_end(2, &|c| c == '0' || c == '1'),
            _ => {}
        }
    }
    if t.is_empty() || !t[0].is_ascii_digit() {
        return None;
    }
    let mut i = 1;
    while i < t.len() && (t[i].is_ascii_digit() || (t[i] == '_' && i + 1 < t.len() && t[i + 1].is_ascii_digit())) {
        i += 1;
    }
    let lit = &t[..i];
    let value = |lit: &[char]| lit.iter().filter(|&&c| c != '_').fold(0i64, |v, &c| v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap() as i64));
    if lit[0] == '0' {
        // `0` followed by zeros only (with underscores between) is valid; any other leading zero is a syntax error.
        if lit.iter().all(|&c| c == '0' || c == '_') {
            return Some((0, i));
        }
        return None;
    }
    Some((value(lit), i))
}

fn tokens(text: &[char]) -> Option<Vec<Tok>> {
    let mut out = vec![];
    let (mut i, mut depth) = (0, 0i32);
    while i < text.len() {
        let c = text[i];
        match c {
            ' ' | '\t' | '\x0c' => i += 1,
            '\n' | '\r' => {
                if depth == 0 {
                    return None;
                }
                i += 1;
            }
            '\\' if text.get(i + 1) == Some(&'\n') => i += 2,
            '(' => {
                depth += 1;
                if depth >= 200 {
                    return None;
                }
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                out.push(Tok::Close);
                i += 1;
            }
            '+' => {
                out.push(Tok::Op("+"));
                i += 1;
            }
            '-' => {
                out.push(Tok::Op("-"));
                i += 1;
            }
            '&' => {
                out.push(Tok::Op("&"));
                i += 1;
            }
            '*' => {
                if text.get(i + 1) == Some(&'*') {
                    return None;
                }
                out.push(Tok::Op("*"));
                i += 1;
            }
            '<' | '>' => {
                if text.get(i + 1) != Some(&c) {
                    return None;
                }
                out.push(Tok::Op(if c == '<' { "<<" } else { ">>" }));
                i += 2;
            }
            c if c.is_ascii_digit() => {
                let (v, len) = int_literal(&text[i..])?;
                let after = text.get(i + len).copied();
                if after.is_some_and(|a| a.is_alphanumeric() || a == '_' || a == '.') {
                    return None;
                }
                out.push(Tok::Num(v));
                i += len;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut j = i;
                while j < text.len() && (text[j].is_ascii_alphanumeric() || text[j] == '_') {
                    j += 1;
                }
                if text.get(j).is_some_and(|c| !c.is_ascii()) {
                    return None;
                }
                let name: String = text[i..j].iter().collect();
                if KEYWORDS.contains(&name.as_str()) {
                    return None;
                }
                out.push(Tok::Name(name));
                i = j;
            }
            _ => return None,
        }
    }
    (depth == 0).then_some(out)
}

struct Parser<'a> {
    toks: &'a [Tok],
    at: usize,
    known: &'a HashMap<String, Interval>,
    nodes: usize,
}

fn binop(op: &str, left: Interval, right: Interval) -> Option<Interval> {
    let ((lo, hi), (low, high)) = (left, right);
    let result = match op {
        "+" => (lo + low, hi + high),
        "-" => (lo - high, hi - low),
        "*" => {
            let p = [lo * low, lo * high, hi * low, hi * high];
            (*p.iter().min().unwrap(), *p.iter().max().unwrap())
        }
        "&" if low == high && low >= 0 => (0, low),
        "<<" | ">>" if lo >= 0 && low == high && (0..31).contains(&low) => {
            if op == "<<" {
                (lo << low, hi << low)
            } else {
                (lo >> low, hi >> low)
            }
        }
        _ => return None,
    };
    (-LIMIT - 1 <= result.0 && result.0 <= result.1 && result.1 <= LIMIT).then_some(result)
}

impl Parser<'_> {
    /// One precedence level: `ops` are this level's operators, `next` parses the tighter level.
    fn level(&mut self, depth: usize, ops: &[&str]) -> Option<Option<Interval>> {
        let mut left = if depth + 1 < LEVELS.len() { self.level(depth + 1, LEVELS[depth + 1])? } else { self.atom()? };
        while let Some(Tok::Op(op)) = self.toks.get(self.at) {
            if !ops.contains(op) {
                break;
            }
            let op = *op;
            self.at += 1;
            let right = if depth + 1 < LEVELS.len() { self.level(depth + 1, LEVELS[depth + 1])? } else { self.atom()? };
            self.nodes += 2;
            left = match (left, right) {
                (Some(l), Some(r)) => binop(op, l, r),
                _ => None,
            };
        }
        Some(left)
    }

    /// An atom: `Some(None)` is a parsed tree whose value `visit` would refuse, the outer `None` a syntax error.
    fn atom(&mut self) -> Option<Option<Interval>> {
        let tok = self.toks.get(self.at)?.clone();
        self.at += 1;
        match tok {
            Tok::Num(v) => {
                self.nodes += 1;
                Some((0..=LIMIT).contains(&v).then_some((v, v)))
            }
            Tok::Name(n) => {
                self.nodes += 2;
                Some(self.known.get(&n).copied())
            }
            Tok::Open => {
                let inner = self.level(0, LEVELS[0])?;
                if self.toks.get(self.at) != Some(&Tok::Close) {
                    return None;
                }
                self.at += 1;
                Some(inner)
            }
            _ => None,
        }
    }
}

/// Python's precedence, loosest first: `&`, shifts, `+ -`, `*`.
const LEVELS: &[&[&str]] = &[&["&"], &["<<", ">>"], &["+", "-"], &["*"]];

/// `bounds(expression, known)`.
pub fn bounds(expression: &[char], known: &HashMap<String, Interval>) -> Option<Interval> {
    let expression = super::csource::strip(expression);
    if expression.len() > 1024 {
        return None;
    }
    let toks = tokens(expression)?;
    let mut p = Parser { toks: &toks, at: 0, known, nodes: 0 };
    let value = p.level(0, LEVELS[0])?;
    if p.at != toks.len() || p.nodes > 128 {
        return None;
    }
    value
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"[{}?:]|\b(?:goto|if|for|while|switch|sizeof|typeof|__typeof__|_Generic|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    if re_m(r"^\s*#\s*define").search(&both, 0).is_some() {
        return vec![];
    }
    let locals = locals_for(&part);
    let mut declarations: HashMap<Text, usize> = HashMap::new();
    for (i, d) in locals.iter().enumerate() {
        let t: String = d.type_(&part).iter().collect();
        if t == "int" || t == "signed int" {
            declarations.insert(d.name(&part).to_vec(), i);
        }
    }
    let mut body: Text = part.body().to_vec();
    for decl in locals.iter().rev() {
        let (a, b) = (decl.start - part.opening - 1, decl.end - part.opening - 1);
        let stop = b.min(body.len());
        for c in &mut body[a..stop] {
            *c = ' ';
        }
    }
    let mut known: HashMap<String, Interval> = HashMap::new();
    let mut observed: Vec<(Text, Interval)> = vec![];
    let mut blocked: Vec<Text> = vec![];
    let esc: String = super::escape(name).iter().collect();
    let sig = re(&format!(r"\b{esc}\s*\(([^()]*)\)\s*$")).search(&part.clean[..part.opening], 0);
    if let Some(sig) = sig {
        let head = &part.clean[..part.opening];
        let params = group(head, &sig, 1);
        let one = re(r"\s*(int|signed\s+int|unsigned\s+short|short)\s+([A-Za-z_]\w*)\s*\Z");
        for parameter in params.split(|&c| c == ',') {
            if let Some(hit) = one.match_at(parameter, 0) {
                let kind: String = group(parameter, &hit, 1).iter().collect();
                let iv = if kind.starts_with("unsigned") {
                    (0, 65535)
                } else if kind == "short" {
                    (-32768, 32767)
                } else {
                    (-LIMIT - 1, LIMIT)
                };
                known.insert(group(parameter, &hit, 2).iter().collect(), iv);
            }
        }
    }
    let assign = super::rx(&[&super::cs(r"([A-Za-z_]\w*)\s*=(?!=)\s*(.+)\Z")], DOTALL);
    let ret = super::rx(&[&super::cs(r"return\s+.+\Z")], DOTALL);
    for statement in body.split(|&c| c == ';') {
        let statement = super::csource::strip(statement);
        if statement.is_empty() {
            continue;
        }
        let hit = assign.match_at(statement, 0);
        if let Some(h) = hit.as_ref().filter(|h| declarations.contains_key(group(statement, h, 1))) {
            let n = group(statement, h, 1).to_vec();
            let key: String = n.iter().collect();
            match bounds(group(statement, h, 2), &known) {
                None => {
                    if !blocked.contains(&n) {
                        blocked.push(n);
                    }
                    known.remove(&key);
                }
                Some(result) => {
                    known.insert(key, result);
                    match observed.iter_mut().find(|o| o.0 == n) {
                        Some(o) => o.1 = (o.1 .0.min(result.0), o.1 .1.max(result.1)),
                        None => observed.push((n, result)),
                    }
                }
            }
        } else if ret.match_at(statement, 0).is_some() && bounds(&statement[7.min(statement.len())..], &known).is_some() {
            continue;
        } else {
            return vec![];
        }
    }
    let mut result = vec![];
    let contract = "typedef char __repair_range_abi[(sizeof(int)==4 && sizeof(short)==2 && (short)0x8000u == -32768 && (int)0xffffffffu == -1)?1:-1];";
    for (n, (lo, hi)) in &observed {
        if blocked.contains(n) || !(-32768 <= *lo && lo <= hi && *hi <= 32767) {
            continue;
        }
        let decl = &locals[declarations[n]];
        if super::pattern_repairs::contains(source, "__repair_range_abi") {
            continue;
        }
        let mut r: Text = "short ".chars().collect();
        r.extend_from_slice(n);
        r.push(';');
        let candidate = edit(source, &[(decl.start, decl.end, r), (part.opening + 1, part.opening + 1, contract.chars().collect())]);
        result.push((FAMILY.to_string(), candidate));
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "value_range_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
