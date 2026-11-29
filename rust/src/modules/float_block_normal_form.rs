//! float_block_normal_form.py: a run of float assignments in m2c's spelling, written the way the game's source had them,
//! as one child.
//!
//! The Python proves the rewrite keeps its meaning by evaluating both runs with `eval` on random operands seeded by
//! `random.Random(f"{seed}:{name}")`; this port reproduces the generator (`py_random`) and evaluates the arithmetic itself
//! (ints and floats, `+ - * /`, unary signs, parentheses, `__builtins__` empty). Outside that grammar the case is handed
//! back (`ni`): a `**` or `//`, a subscript (`[`), `0x`/exponent/imaginary literals or a digit run followed by a letter, a
//! Python keyword used as a name, an identifier or character beyond ASCII, an integer beyond 128 bits, a nesting beyond
//! 100 levels, `()`. A literal such as `01` (a Python SyntaxError) and a name outside the scope (NameError) are answered as
//! the Python does: the run is not provably the same.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, re, re_m};
use super::py_random::Random;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `FAMILY`.
pub const FAMILY: &str = "float_block_normal_form";
const IDENT: &str = r"[A-Za-z_]\w*";
const MAX_STATEMENTS: usize = 160;
const QUALIFIERS: [&str; 7] = ["register", "volatile", "const", "static", "unsigned", "signed", "struct"];
const KEYWORDS: [&str; 14] =
    ["if", "else", "while", "for", "do", "return", "switch", "case", "default", "break", "continue", "goto", "typedef", "sizeof"];
const PY_KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield",
];

/// The case is handed back (the Python's behaviour is outside what the port follows).
#[derive(Debug)]
pub struct Ni;
type R<T> = Result<T, Ni>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    &t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()]
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

fn is_keyword(w: &[char]) -> bool {
    KEYWORDS.contains(&st(w).as_str())
}

fn normal(t: &[char]) -> Text {
    let squashed = super::csource::sub_with(&re(r"\s+"), t, |_, _| vec![' ']);
    strip(&squashed).to_vec()
}

fn find_from(t: &[char], c: char, a: usize, b: usize) -> Option<usize> {
    (a..b.min(t.len())).find(|&k| t[k] == c)
}

// --- statements -------------------------------------------------------------------------------------------------

fn statement(text: &[char], mut at: usize, end: usize) -> Option<usize> {
    while at < end && py_isspace(text[at]) {
        at += 1;
    }
    if at >= end {
        return None;
    }
    let token: String = re(IDENT).match_at(text, at).map(|m| st(&text[m[0].unwrap()..m[1].unwrap()])).unwrap_or_default();
    if text[at] == '{' {
        return close(text, at, '{', '}');
    }
    if token == "do" {
        let opening = find_from(text, '{', at, end);
        let stop = opening.and_then(|o| close(text, o, '{', '}'));
        let tail = stop.and_then(|s| re(r"\s*while\s*\(").match_at(text, s));
        let stop = tail.and_then(|t| close(text, t[1].unwrap() - 1, '(', ')'));
        let semi = stop.and_then(|s| re(r"\s*;").match_at(text, s));
        return semi.map(|m| m[1].unwrap());
    }
    if ["if", "for", "while", "switch"].contains(&token.as_str()) {
        let paren = find_from(text, '(', at, end);
        let stop = paren.and_then(|p| close(text, p, '(', ')'));
        let mut stop = stop.and_then(|s| statement(text, s, end));
        while let Some(s) = stop {
            if token != "if" {
                break;
            }
            let Some(nxt) = re(r"\s*else\b").match_at(text, s) else { break };
            stop = statement(text, nxt[1].unwrap(), end);
        }
        return stop;
    }
    let mut depth = 0i64;
    for pos in at..end.min(text.len()) {
        let c = text[pos];
        if c == '(' || c == '{' || c == '[' {
            depth += 1;
        } else if c == ')' || c == '}' || c == ']' {
            depth -= 1;
        } else if c == ';' && depth <= 0 {
            return Some(pos + 1);
        }
    }
    None
}

fn statements(text: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let (mut out, mut at) = (vec![], start);
    loop {
        while at < end && py_isspace(text[at]) {
            at += 1;
        }
        if at >= end {
            return Some(out);
        }
        let stop = statement(text, at, end)?;
        if stop > end {
            return None;
        }
        out.push((at, stop));
        at = stop;
    }
}

type Guard = (Text, (usize, usize), (usize, usize), usize);

/// `_guard(clean, at)`: for an `if (c) { A } else { B }` that starts at `at`: (condition, A span, B span, end).
fn guard(clean: &[char], at: usize) -> Option<Guard> {
    let paren = find_from(clean, '(', at, clean.len())?;
    let pstop = close(clean, paren, '(', ')')?;
    let arm = re(r"\s*\{").match_at(clean, pstop)?;
    let first_end = close(clean, arm[1].unwrap() - 1, '{', '}')?;
    let other = re(r"\s*else\s*\{").match_at(clean, first_end)?;
    let second_end = close(clean, other[1].unwrap() - 1, '{', '}')?;
    Some((clean[paren + 1..pstop - 1].to_vec(), (arm[1].unwrap(), first_end - 1), (other[1].unwrap(), second_end - 1), second_end))
}

fn simple_condition(t: &[char]) -> bool {
    !t.is_empty() && fm_all(r"[\w\s.!<>=]+", t)
}

fn fm_all(p: &str, t: &[char]) -> bool {
    re(&format!("(?:{p})\\Z")).match_at(t, 0).is_some()
}

/// `_collapse_guards(text)`: `if (c) { S } else { S }` with identical arms written as S.
fn collapse_guards(text: &[char]) -> (Text, bool) {
    let mut text = text.to_vec();
    let (mut changed, mut pos) = (false, 0);
    let if_re = re(r"\bif\s*\(");
    loop {
        let clean = blank(&text);
        let Some(hit) = if_re.search(&clean, pos) else { return (text, changed) };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if let Some(gd) = guard(&clean, hs) {
            if simple_condition(&gd.0) {
                let (one, two) = (sl(&clean, (gd.1).0, (gd.1).1), sl(&clean, (gd.2).0, (gd.2).1));
                if !strip(one).is_empty() && normal(one) == normal(two) && !one.iter().any(|&c| c == '{' || c == '}') {
                    let mut new = text[..hs].to_vec();
                    new.extend_from_slice(strip(one));
                    new.extend_from_slice(&text[gd.3.min(text.len())..]);
                    text = new;
                    changed = true;
                    pos = hs;
                    continue;
                }
            }
        }
        pos = he;
    }
}

type Record = (Text, Text, Text);

fn assign_re() -> Regex {
    rx(&[&cs(&format!(r"^({IDENT})\s*(=|[-+*/]=)(?!=)\s*(.+);$"))], DOTALL)
}

/// `_flatten(clean, a, b, declared)`: the simple assignments the statement stands for, or `None`.
fn flatten(clean: &[char], a: usize, b: usize, declared: &BTreeSet<Text>) -> R<Option<Vec<Record>>> {
    let raw = sl(clean, a, b);
    let text = strip(raw).to_vec();
    let a = a + (raw.len() - super::pattern_repairs::lstrip(raw).len());
    let token: String = re(IDENT).match_at(&text, 0).map(|m| st(&text[m[0].unwrap()..m[1].unwrap()])).unwrap_or_default();
    let mut inner: Option<(usize, usize)> = None;
    if token == "do" {
        if re(r"while\s*\(\s*0\s*\)\s*;$").search(&text, 0).is_none() {
            return Ok(None);
        }
        let Some(opening) = find_from(clean, '{', a, b) else { return Err(Ni) };
        let Some(stop) = close(clean, opening, '{', '}') else { return Err(Ni) };
        inner = Some((opening + 1, stop - 1));
    } else if text.first() == Some(&'{') {
        inner = Some((a + 1, b.wrapping_sub(1)));
    } else if token == "if" {
        let Some(gd) = guard(clean, a) else { return Ok(None) };
        if gd.3 != b || !simple_condition(&gd.0) {
            return Ok(None);
        }
        if normal(sl(clean, (gd.1).0, (gd.1).1)) != normal(sl(clean, (gd.2).0, (gd.2).1)) {
            return Ok(None);
        }
        inner = Some(gd.1);
    }
    if let Some((x0, x1)) = inner {
        let Some(parts) = statements(clean, x0, x1) else { return Ok(None) };
        let mut out = vec![];
        for (x, y) in parts {
            match flatten(clean, x, y, declared)? {
                Some(got) => out.extend(got),
                None => return Ok(None),
            }
        }
        return Ok(Some(out));
    }
    let Some(hit) = assign_re().match_at(&text, 0) else { return Ok(None) };
    let lhs = g(&text, &hit, 1).to_vec();
    if !declared.contains(&lhs) {
        return Ok(None);
    }
    let rhs = g(&text, &hit, 3);
    let pure = fm_all(r"[\w\s.+\-*/()\[\]]+", rhs);
    if !pure || re(&format!(r"{IDENT}\s*\(")).search(rhs, 0).is_some() || has_pair(rhs, '+') || has_pair(rhs, '-') {
        return Ok(None);
    }
    Ok(Some(vec![(lhs, g(&text, &hit, 2).to_vec(), normal(rhs))]))
}

fn has_pair(t: &[char], c: char) -> bool {
    t.windows(2).any(|w| w[0] == c && w[1] == c)
}

fn identifiers(text: &[char]) -> Vec<Text> {
    let hex = re(r"\b0[xX][0-9a-fA-F]+\b");
    let spaced = super::csource::sub_with(&hex, text, |_, _| vec![' ']);
    re(IDENT)
        .find_all(&spaced)
        .iter()
        .map(|m| spaced[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|n| !is_keyword(n))
        .collect()
}

/// `_atoms(text)`: memory reads replaced by symbols and literals unsuffixed: `(text, atoms)`; `None` when a read cannot be
/// delimited.
fn atoms(text: &[char]) -> Option<(Text, Vec<Text>)> {
    let load = rx(
        &[&cs(&format!(r"\*\s*\(\s*(?P<outer>\(\s*)?(?:{IDENT}\s+)*{IDENT}\s*\*+\s*\)\s*"))],
        0,
    );
    let outer = load.names["outer"];
    let mut keys: Vec<Text> = vec![];
    let (mut out, mut pos): (Text, usize) = (vec![], 0);
    loop {
        let Some(hit) = load.search(text, pos) else {
            out.extend_from_slice(&text[pos..]);
            break;
        };
        out.extend_from_slice(&text[pos..hit[0].unwrap()]);
        let at = hit[1].unwrap();
        let mut stop = if at < text.len() && text[at] == '(' {
            close(text, at, '(', ')')
        } else {
            re(r"[\w.]+").match_at(text, at).map(|m| m[1].unwrap())
        };
        if stop.is_some() && hit[2 * outer].is_some() {
            stop = re(r"\s*\)").match_at(text, stop.unwrap()).map(|m| m[1].unwrap());
        }
        let stop = stop?;
        let key = normal(&text[hit[0].unwrap()..stop]);
        let index = match keys.iter().position(|k| *k == key) {
            Some(i) => i,
            None => {
                keys.push(key);
                keys.len() - 1
            }
        };
        out.extend(cs(&format!("__L{index}")));
        pos = stop;
    }
    let lit = re(r"(?<![\w.])(\d+\.\d*|\.\d+|\d+)[fF]\b");
    let joined = super::csource::sub_with(&lit, &out, |t, m| g(t, m, 1).to_vec());
    Some((joined, keys))
}

// --- the evaluator ----------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Value {
    Int(i128),
    Float(f64),
}

impl Value {
    fn truthy(&self) -> bool {
        match self {
            Value::Int(i) => *i != 0,
            Value::Float(f) => *f != 0.0,
        }
    }

    fn float(&self) -> f64 {
        match self {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
        }
    }

    /// Python's `==` between two numbers (exact).
    fn same(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(i), Value::Float(f)) | (Value::Float(f), Value::Int(i)) => {
                f.fract() == 0.0 && f.abs() < 1.7e38 && (*f as i128) == *i
            }
        }
    }
}

fn add(a: Value, b: Value, op: char) -> R<Value> {
    Ok(match (a, b) {
        (Value::Int(x), Value::Int(y)) => Value::Int(
            match op {
                '+' => x.checked_add(y),
                '-' => x.checked_sub(y),
                _ => x.checked_mul(y),
            }
            .ok_or(Ni)?,
        ),
        _ => {
            let (x, y) = (a.float(), b.float());
            Value::Float(match op {
                '+' => x + y,
                '-' => x - y,
                _ => x * y,
            })
        }
    })
}

/// `a / b` for a nonzero `b` (`ZeroDivisionError` is the caller's).
fn divide(a: Value, b: Value) -> R<Value> {
    if let (Value::Int(x), Value::Int(y)) = (a, b) {
        if x.abs() > (1 << 53) || y.abs() > (1 << 53) {
            return Err(Ni);
        }
    }
    Ok(Value::Float(a.float() / b.float()))
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(Text),
    Name(Text),
    Op(char),
}

/// Lex the Python expression; `Ok(None)`: a SyntaxError the Python catches.
fn lex(text: &[char]) -> R<Option<Vec<Tok>>> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if !c.is_ascii() {
            return Err(Ni);
        }
        if c == ' ' || c == '\t' || c == '\x0c' {
            i += 1;
        } else if c == '\n' || c == '\r' || c == '\x0b' || c == '\x1c' || c == '\x1d' || c == '\x1e' || c == '\x1f' {
            return Err(Ni);
        } else if c.is_ascii_alphabetic() || c == '_' {
            let s = i;
            while i < text.len() && (text[i].is_ascii_alphanumeric() || text[i] == '_') {
                i += 1;
            }
            if i < text.len() && !text[i].is_ascii() {
                return Err(Ni);
            }
            let name = text[s..i].to_vec();
            if PY_KEYWORDS.contains(&st(&name).as_str()) {
                return Err(Ni);
            }
            out.push(Tok::Name(name));
        } else if c.is_ascii_digit() || (c == '.' && i + 1 < text.len() && text[i + 1].is_ascii_digit()) {
            let s = i;
            while i < text.len() && text[i].is_ascii_digit() {
                i += 1;
            }
            if i < text.len() && text[i] == '.' {
                i += 1;
                while i < text.len() && text[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < text.len() && (text[i].is_ascii_alphanumeric() || text[i] == '_' || text[i] == '.' || !text[i].is_ascii()) {
                return Err(Ni);
            }
            out.push(Tok::Num(text[s..i].to_vec()));
        } else if "+-()/*".contains(c) {
            if (c == '*' || c == '/') && i + 1 < text.len() && text[i + 1] == c {
                return Err(Ni);
            }
            out.push(Tok::Op(c));
            i += 1;
        } else if c == '[' || c == ']' || c == '.' {
            return Err(Ni);
        } else {
            return Ok(None);
        }
    }
    Ok(Some(out))
}

enum Expr {
    Num(Value),
    Name(Text),
    Neg(Box<Expr>),
    Pos(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
}

struct P {
    t: Vec<Tok>,
    i: usize,
    depth: usize,
}

/// `Ok(Err(()))`: a SyntaxError; `Err(Ni)`: outside the grammar.
type Parsed<T> = R<Result<T, ()>>;

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn expr(&mut self) -> Parsed<Expr> {
        let mut left = match self.term()? {
            Ok(e) => e,
            Err(()) => return Ok(Err(())),
        };
        while let Some(Tok::Op(c)) = self.peek().cloned() {
            if c != '+' && c != '-' {
                break;
            }
            self.i += 1;
            let right = match self.term()? {
                Ok(e) => e,
                Err(()) => return Ok(Err(())),
            };
            left = Expr::Bin(c, Box::new(left), Box::new(right));
        }
        Ok(Ok(left))
    }

    fn term(&mut self) -> Parsed<Expr> {
        let mut left = match self.factor()? {
            Ok(e) => e,
            Err(()) => return Ok(Err(())),
        };
        while let Some(Tok::Op(c)) = self.peek().cloned() {
            if c != '*' && c != '/' {
                break;
            }
            self.i += 1;
            let right = match self.factor()? {
                Ok(e) => e,
                Err(()) => return Ok(Err(())),
            };
            left = Expr::Bin(c, Box::new(left), Box::new(right));
        }
        Ok(Ok(left))
    }

    fn factor(&mut self) -> Parsed<Expr> {
        self.depth += 1;
        if self.depth > 100 {
            return Err(Ni);
        }
        let r = self.factor_inner();
        self.depth -= 1;
        r
    }

    fn factor_inner(&mut self) -> Parsed<Expr> {
        let Some(tok) = self.peek().cloned() else { return Ok(Err(())) };
        self.i += 1;
        match tok {
            Tok::Op('+') | Tok::Op('-') => {
                let inner = match self.factor()? {
                    Ok(e) => e,
                    Err(()) => return Ok(Err(())),
                };
                Ok(Ok(if tok == Tok::Op('-') { Expr::Neg(Box::new(inner)) } else { Expr::Pos(Box::new(inner)) }))
            }
            Tok::Op('(') => {
                if self.peek() == Some(&Tok::Op(')')) {
                    return Err(Ni);
                }
                let inner = match self.expr()? {
                    Ok(e) => e,
                    Err(()) => return Ok(Err(())),
                };
                if self.peek() != Some(&Tok::Op(')')) {
                    return Ok(Err(()));
                }
                self.i += 1;
                Ok(Ok(inner))
            }
            Tok::Num(n) => {
                if n.contains(&'.') {
                    let s = st(&n);
                    let v: f64 = s.parse().map_err(|_| Ni)?;
                    Ok(Ok(Expr::Num(Value::Float(v))))
                } else {
                    if n.len() > 1 && n[0] == '0' && n.iter().any(|&c| c != '0') {
                        return Ok(Err(())); // leading zeros: a SyntaxError
                    }
                    let v: i128 = st(&n).parse().map_err(|_| Ni)?;
                    Ok(Ok(Expr::Num(Value::Int(v))))
                }
            }
            Tok::Name(n) => Ok(Ok(Expr::Name(n))),
            Tok::Op(_) => Ok(Err(())),
        }
    }
}

/// `Ok(None)`: the Python's exception (caught); `Err(Ni)`: not followed.
fn eval_expr(text: &[char], scope: &BTreeMap<Text, Value>) -> R<Option<Value>> {
    let Some(tokens) = lex(text)? else { return Ok(None) };
    let mut p = P { t: tokens, i: 0, depth: 0 };
    let tree = match p.expr()? {
        Ok(t) if p.i == p.t.len() => t,
        _ => return Ok(None),
    };
    fn run(e: &Expr, scope: &BTreeMap<Text, Value>) -> R<Option<Value>> {
        Ok(match e {
            Expr::Num(v) => Some(*v),
            Expr::Name(n) => scope.get(n).copied(),
            Expr::Neg(x) => match run(x, scope)? {
                Some(Value::Int(i)) => Some(Value::Int(i.checked_neg().ok_or(Ni)?)),
                Some(Value::Float(f)) => Some(Value::Float(-f)),
                None => None,
            },
            Expr::Pos(x) => run(x, scope)?,
            Expr::Bin(op, l, r) => {
                let (Some(a), Some(b)) = (run(l, scope)?, run(r, scope)?) else { return Ok(None) };
                if *op == '/' {
                    if !b.truthy() {
                        return Ok(None);
                    }
                    Some(divide(a, b)?)
                } else {
                    Some(add(a, b, *op)?)
                }
            }
        })
    }
    run(&tree, scope)
}

/// `_numeric(records, seed)`: the final value of every local with random operands (`None`: an expression cannot be
/// evaluated).
fn numeric(records: &[Record], seed: i32) -> R<Option<BTreeMap<Text, Value>>> {
    let mut free: BTreeMap<Text, Value> = BTreeMap::new();
    let mut env: BTreeMap<Text, Value> = BTreeMap::new();
    fn value(name: &[char], env: &BTreeMap<Text, Value>, free: &mut BTreeMap<Text, Value>, seed: i32) -> Value {
        if let Some(v) = env.get(name) {
            return *v;
        }
        *free.entry(name.to_vec()).or_insert_with(|| {
            Value::Float(Random::from_str(&format!("{seed}:{}", st(name))).uniform(1.0, 2.0))
        })
    }
    for (lhs, op, rhs) in records {
        let Some((text, keys)) = atoms(rhs) else { return Ok(None) };
        let mut scope: BTreeMap<Text, Value> = BTreeMap::new();
        for (i, key) in keys.iter().enumerate() {
            let v = value(key, &env, &mut free, seed);
            scope.insert(cs(&format!("__L{i}")), v);
        }
        for ident in identifiers(&text) {
            if !scope.contains_key(&ident) {
                let v = value(&ident, &env, &mut free, seed);
                scope.insert(ident, v);
            }
        }
        let Some(got) = eval_expr(&text, &scope)? else { return Ok(None) };
        if op.as_slice() == ['='] {
            env.insert(lhs.clone(), got);
        } else {
            let old = value(lhs, &env, &mut free, seed);
            let sign = op[0];
            let new = match sign {
                '+' | '-' | '*' => add(old, got, sign)?,
                _ => {
                    if !got.truthy() {
                        return Ok(None);
                    }
                    divide(old, got)?
                }
            };
            env.insert(lhs.clone(), new);
        }
    }
    Ok(Some(env))
}

fn same_meaning(before: &[Record], after: &[Record], names: &BTreeSet<Text>) -> R<bool> {
    for seed in [1, 2, 3] {
        let (Some(old), Some(new)) = (numeric(before, seed)?, numeric(after, seed)?) else { return Ok(false) };
        for n in names {
            if let Some(o) = old.get(n) {
                match new.get(n) {
                    Some(v) if o.same(v) => {}
                    _ => return Ok(false),
                }
            }
        }
    }
    Ok(true)
}

fn fresh_name(base: &[char], taken: &mut BTreeSet<Text>) -> Option<Text> {
    for suffix in ["_a", "_b", "_c", "_d", "_e", "_f", "_g"] {
        let mut n = base.to_vec();
        n.extend(cs(suffix));
        if !taken.contains(&n) {
            taken.insert(n.clone());
            return Some(n);
        }
    }
    None
}

struct Web {
    key: (Text, usize),
    name: Text,
    define: usize,
    rmw: Vec<usize>,
    literal: Vec<usize>,
    readers: Vec<usize>,
}

fn is_number_text(t: &[char]) -> bool {
    re(r"^[\s(]*[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?[\s)]*$").match_at(t, 0).is_some()
}

/// `_normal_form(records, floats, taken)`: the split and folded run and its fresh float names, or `None`.
fn normal_form(records: &[Record], floats: &BTreeSet<Text>, taken: &mut BTreeSet<Text>) -> R<Option<(Vec<Record>, BTreeSet<Text>)>> {
    let mut current: BTreeMap<Text, usize> = BTreeMap::new();
    let mut count: BTreeMap<Text, usize> = BTreeMap::new();
    let mut webs: Vec<Web> = vec![];
    let mut readmap: Vec<Vec<(Text, usize)>> = vec![];
    let mut writes: Vec<Option<usize>> = vec![];
    for (index, (lhs, op, rhs)) in records.iter().enumerate() {
        let mut seen: Vec<(Text, usize)> = vec![];
        for ident in identifiers(rhs) {
            if floats.contains(&ident) {
                let Some(&w) = current.get(&ident) else { return Ok(None) };
                match seen.iter_mut().find(|(n, _)| *n == ident) {
                    Some(e) => e.1 = w,
                    None => seen.push((ident, w)),
                }
                webs[w].readers.push(index);
            }
        }
        let mut write = None;
        if floats.contains(lhs) {
            if op.as_slice() == ['='] {
                let c = count.entry(lhs.clone()).or_insert(0);
                *c += 1;
                webs.push(Web { key: (lhs.clone(), *c), name: lhs.clone(), define: index, rmw: vec![], literal: vec![], readers: vec![] });
                write = Some(webs.len() - 1);
                current.insert(lhs.clone(), webs.len() - 1);
            } else {
                let Some(&w) = current.get(lhs) else { return Ok(None) };
                write = Some(w);
                if is_number_text(rhs) {
                    webs[w].literal.push(index);
                } else {
                    webs[w].rmw.push(index);
                }
            }
        }
        readmap.push(seen);
        writes.push(write);
    }
    let mut fresh: BTreeSet<Text> = BTreeSet::new();
    let mut names: Vec<Text> = vec![];
    for w in 0..webs.len() {
        let next = (webs[w].key.0.clone(), webs[w].key.1 + 1);
        if webs.iter().any(|x| x.key == next) {
            let Some(n) = fresh_name(&webs[w].name, taken) else { return Ok(None) };
            fresh.insert(n.clone());
            names.push(n);
        } else {
            names.push(webs[w].name.clone());
        }
    }
    let mut renamed: Vec<Record> = vec![];
    for (index, (lhs, op, rhs)) in records.iter().enumerate() {
        let swap: Vec<(&Text, &Text)> = readmap[index].iter().map(|(i, w)| (i, &names[*w])).collect();
        let new_rhs = super::csource::sub_with(&re(IDENT), rhs, |t, m| {
            let word = &t[m[0].unwrap()..m[1].unwrap()];
            match swap.iter().find(|(k, _)| k.as_slice() == word) {
                Some((_, v)) => (*v).clone(),
                None => word.to_vec(),
            }
        });
        let new_lhs = match writes[index] {
            Some(w) => names[w].clone(),
            None => lhs.clone(),
        };
        renamed.push((new_lhs, op.clone(), new_rhs));
    }
    let mut removed: BTreeSet<usize> = BTreeSet::new();
    let mut placed: BTreeMap<usize, Vec<Record>> = BTreeMap::new();
    for w in 0..webs.len() {
        let web = &webs[w];
        if web.rmw.is_empty() || !web.literal.is_empty() {
            continue;
        }
        let define = web.define;
        let mut rmw = web.rmw.clone();
        rmw.sort();
        let last = *rmw.last().unwrap();
        if web.readers.iter().any(|&r| r < last && r != define && !rmw.contains(&r)) {
            continue;
        }
        let mut moved: BTreeSet<usize> = BTreeSet::new();
        for &i in std::iter::once(&define).chain(rmw[..rmw.len() - 1].iter()) {
            moved.extend(readmap[i].iter().map(|(_, w)| *w));
        }
        if moved.iter().any(|&m| !webs[m].rmw.is_empty() || !webs[m].literal.is_empty()) {
            continue;
        }
        let mut value = renamed[define].2.clone();
        for &r in &rmw[..rmw.len() - 1] {
            value = [cs("("), value, cs(") "), vec![renamed[r].1[0]], cs(" "), renamed[r].2.clone()].concat();
        }
        let name = names[w].clone();
        if rmw.len() == 1 {
            let v = [cs("("), value, cs(") "), vec![renamed[last].1[0]], cs(" "), renamed[last].2.clone()].concat();
            placed.insert(last, vec![(name, cs("="), v)]);
        } else {
            let Some(inter) = fresh_name(&webs[w].name, taken) else { return Ok(None) };
            fresh.insert(inter.clone());
            let second = [inter.clone(), cs(" "), vec![renamed[last].1[0]], cs(" "), renamed[last].2.clone()].concat();
            placed.insert(last, vec![(inter, cs("="), value), (name, cs("="), second)]);
        }
        removed.insert(define);
        removed.extend(rmw[..rmw.len() - 1].iter().copied());
    }
    let mut out: Vec<Record> = vec![];
    for (index, record) in renamed.iter().enumerate() {
        if let Some(p) = placed.get(&index) {
            out.extend(p.iter().cloned());
        } else if !removed.contains(&index) {
            out.push(record.clone());
        }
    }
    if out == records {
        return Ok(None);
    }
    let names_set: BTreeSet<Text> = records.iter().map(|r| r.0.clone()).collect();
    if !same_meaning(records, &out, &names_set)? {
        return Ok(None);
    }
    Ok(Some((out, fresh)))
}

/// `_declarations(clean, parts)`: (declared names, float names, index of the first non-declaration, last declaration).
fn declarations(clean: &[char], parts: &[(usize, usize)]) -> R<(BTreeSet<Text>, BTreeSet<Text>, usize, Option<usize>)> {
    let (mut declared, mut floats, mut last): (BTreeSet<Text>, BTreeSet<Text>, Option<usize>) = (BTreeSet::new(), BTreeSet::new(), None);
    let first_re = re(&format!(r"^((?:{IDENT}\s+)*?)([\s*]*)({IDENT})$"));
    for (index, &(a, b)) in parts.iter().enumerate() {
        let text = strip(sl(clean, a, b)).to_vec();
        let word = re(IDENT).match_at(&text, 0).map(|m| st(&text[m[0].unwrap()..m[1].unwrap()]));
        let stop = match &word {
            None => true,
            Some(w) => KEYWORDS.contains(&w.as_str()) || text.contains(&'=') || text.last() != Some(&';'),
        };
        if stop {
            return Ok((declared, floats, index, last));
        }
        let pieces: Vec<Text> = text[..text.len() - 1].split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        let first = first_re.match_at(&pieces[0], 0);
        let ok = match &first {
            Some(f) => !g(&pieces[0], f, 1).iter().all(|&c| py_isspace(c)) && pieces.iter().all(|p| fm_all(r"[\s*\w]+", p)),
            None => false,
        };
        if !ok {
            return Ok((declared, floats, index, last));
        }
        let f = first.unwrap();
        let kind: Vec<String> = g(&pieces[0], &f, 1)
            .split(|&c| py_isspace(c))
            .filter(|w| !w.is_empty())
            .map(st)
            .filter(|w| !QUALIFIERS.contains(&w.as_str()))
            .collect();
        let mut shape: Vec<(Text, Text)> = vec![(g(&pieces[0], &f, 2).to_vec(), g(&pieces[0], &f, 3).to_vec())];
        for p in &pieces[1..] {
            let stars = re(r"[\s*]*").match_at(p, 0).map(|m| p[..m[1].unwrap()].to_vec()).unwrap_or_default();
            let ident = re(&format!(r"{IDENT}$")).search(p, 0).map(|m| p[m[0].unwrap()..m[1].unwrap()].to_vec()).ok_or(Ni)?;
            shape.push((stars, ident));
        }
        for (stars, ident) in shape {
            declared.insert(ident.clone());
            if kind.len() == 1 && (kind[0] == "f32" || kind[0] == "float") && !stars.contains(&'*') {
                floats.insert(ident);
            }
        }
        last = Some(index);
    }
    Ok((declared, floats, parts.len(), last))
}

/// `variants(source, name)`: the run of float assignments in normal form as one child.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let none: R<Vec<(String, Text)>> = Ok(vec![]);
    let Some(span) = find(source, name) else { return none };
    let clean = blank(source);
    let Some(opening) = find_from(&clean, '{', span.0, span.1) else { return none };
    let Some(end) = close(&clean, opening, '{', '}') else { return none };
    if sl(&clean, opening, end).contains(&'#') {
        return none;
    }
    let Some(parts) = statements(&clean, opening + 1, end - 1) else { return none };
    if parts.is_empty() || parts.len() > MAX_STATEMENTS {
        return none;
    }
    let (declared, floats, first, last) = declarations(&clean, &parts)?;
    if first >= parts.len() {
        return none;
    }
    let (mut run, mut barrier, mut fenced): (Vec<Record>, usize, bool) = (vec![], parts.len(), false);
    let assign = assign_re();
    for index in first..parts.len() {
        match flatten(&clean, parts[index].0, parts[index].1, &declared)? {
            None => {
                barrier = index;
                break;
            }
            Some(got) => {
                run.extend(got);
                fenced = fenced || assign.match_at(strip(sl(&clean, parts[index].0, parts[index].1)), 0).is_none();
            }
        }
    }
    let tail_start = if barrier < parts.len() { parts[barrier].0 } else { end - 1 };
    let (tail, tail_changed) = collapse_guards(sl(source, tail_start, end - 1));
    let records = run;
    let mut taken: BTreeSet<Text> = identifiers(&clean).into_iter().collect();
    let folded = if records.is_empty() { None } else { normal_form(&records, &floats, &mut taken)? };
    if folded.is_none() && !fenced && !tail_changed {
        return none;
    }
    let (new_records, fresh) = match folded {
        Some(f) => f,
        None => (records.clone(), BTreeSet::new()),
    };
    let before = sl(source, 0, parts[first].0);
    let indent: Text = {
        let blanks = re(r"([ \t]*)$").search(before, 0).map(|m| before[m[2].unwrap()..m[3].unwrap()].to_vec()).unwrap_or_default();
        if blanks.is_empty() { cs("  ") } else { blanks }
    };
    let rstrip_blank = |t: &[char]| -> Text {
        let mut e = t.len();
        while e > 0 && (t[e - 1] == ' ' || t[e - 1] == '\t') {
            e -= 1;
        }
        t[..e].to_vec()
    };
    let mut head = rstrip_blank(before);
    if !fresh.is_empty() {
        let stop = match last {
            Some(l) => parts[l].1,
            None => head.len(),
        };
        let mut h = sl(source, 0, stop).to_vec();
        for n in &fresh {
            h.push('\n');
            h.extend_from_slice(&indent);
            h.extend(cs("f32 "));
            h.extend_from_slice(n);
            h.push(';');
        }
        h.extend(rstrip_blank(sl(source, stop, parts[first].0)));
        head = h;
    }
    let mut block: Text = vec![];
    for (k, (lhs, op, rhs)) in new_records.iter().enumerate() {
        if k > 0 {
            block.push('\n');
        }
        block.extend_from_slice(&indent);
        block.extend_from_slice(lhs);
        block.push(' ');
        block.extend_from_slice(op);
        block.push(' ');
        block.extend_from_slice(rhs);
        block.push(';');
    }
    let rest: Text = if !strip(&tail).is_empty() {
        let mut r = vec!['\n'];
        r.extend_from_slice(&indent);
        r.extend_from_slice(super::pattern_repairs::lstrip(&tail));
        r
    } else {
        vec!['\n']
    };
    let mut new_source = head;
    new_source.extend(block);
    new_source.extend(rest);
    new_source.extend_from_slice(&source[end - 1..]);
    if new_source != source { Ok(vec![(FAMILY.to_string(), new_source)]) } else { none }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_block_normal_form.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(Ni) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
