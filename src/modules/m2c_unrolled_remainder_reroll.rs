//! Rust-only repair: m2c's drafts of IDO's four-times unrolled counted loops (a `count & 3` remainder loop, plain or
//! rotated, then a four-copy loop behind a `goto`) rolled back into one `for` per loop.
//!
//! IDO -O2 unrolls a counted loop with a small body into `n & 3` single steps and then four copies a round. m2c writes
//! both, the four-copy body with dozens of temporaries, and recompiling that unrolls a second time. The loop the source
//! had is one pass of the remainder: its set-up statements and then its body (or, for a rotated loop, the statements
//! before and after the `do`), with every temporary put back into the statement that uses it, the walking pointers
//! turned into subscripts by the counter, and the outputs (variables read elsewhere) kept as assignments. Seen in an
//! N64 flight game's texture scaler (seven such loops, IDO 7.1 -O2, 155612 to 72940 and lower) and a hull walk (a
//! search with an `if` in each copy, and a pointer copy).
//!
//! Rule capability considered: a rule is a regex over one site. This needs a statement tree, the temporaries' values
//! followed through the statements (including a float conversion fixed up by an `if`), the walking pointers' strides
//! read from the loop body, and a decision per variable on whether it is read outside the loop: none of that is a
//! rewrite of matched text.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_unrolled_remainder_reroll",
    families: &["m2c_unrolled_remainder_reroll"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_unrolled_remainder_reroll";

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tok {
    pub(super) text: String,
    pub(super) start: usize,
    pub(super) end: usize,
}

const PUNCT: [&str; 25] = [
    "<<=", ">>=", "...", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", "::", "##", "?.",
];

pub(super) fn lex(t: &[char]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if c.is_ascii_alphabetic() || c == '_' {
            while i < t.len() && (t[i].is_ascii_alphanumeric() || t[i] == '_') {
                i += 1;
            }
        } else if c.is_ascii_digit() || (c == '.' && i + 1 < t.len() && t[i + 1].is_ascii_digit()) {
            while i < t.len() && (t[i].is_ascii_alphanumeric() || t[i] == '.') {
                i += 1;
                if i < t.len() && (t[i] == '+' || t[i] == '-') && matches!(t[i - 1], 'e' | 'E') && t[start + 1] != 'x' {
                    i += 1;
                }
            }
        } else {
            let three: String = t[i..(i + 3).min(t.len())].iter().collect();
            let hit = PUNCT.iter().find(|p| three.starts_with(**p));
            i += hit.map_or(1, |p| p.len());
        }
        out.push(Tok { text: t[start..i].iter().collect(), start, end: i });
    }
    out
}

// ---------------------------------------------------------------- expressions

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ex {
    Num(String),
    Id(String),
    /// A walking pointer: `base` plus `off` bytes plus `step` bytes each round; `ty` what it points at.
    Addr { base: Box<Ex>, off: i64, step: i64, ty: String },
    /// A read or write of `ty` through a walking pointer.
    Mem { ty: String, base: Box<Ex>, off: i64, step: i64 },
    Un(String, Box<Ex>),
    Cast(String, Box<Ex>),
    Bin(String, Box<Ex>, Box<Ex>),
    Assign(String, Box<Ex>, Box<Ex>),
    Tern(Box<Ex>, Box<Ex>, Box<Ex>),
    Call(String, Vec<Ex>),
    Index(Box<Ex>, Box<Ex>),
    Member(Box<Ex>, String, String),
    Comma(Box<Ex>, Box<Ex>),
    Type(String),
}

fn is_ident(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

fn is_type_word(s: &str) -> bool {
    matches!(
        s,
        "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "s64" | "u64" | "f32" | "f64" | "void" | "char" | "short" | "int"
            | "long" | "float" | "double" | "unsigned" | "signed" | "struct" | "union" | "const" | "volatile"
    ) || s.starts_with("M2C_UNK")
}

fn precedence(op: &str) -> Option<u8> {
    Some(match op {
        "*" | "/" | "%" => 10,
        "+" | "-" => 9,
        "<<" | ">>" => 8,
        "<" | "<=" | ">" | ">=" => 7,
        "==" | "!=" => 6,
        "&" => 5,
        "^" => 4,
        "|" => 3,
        "&&" => 2,
        "||" => 1,
        _ => return None,
    })
}

struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
    types: &'a BTreeSet<String>,
}

impl Parser<'_> {
    fn peek(&self, k: usize) -> &str {
        self.toks.get(self.pos + k).map_or("", |t| t.text.as_str())
    }
    fn eat(&mut self, s: &str) -> Option<()> {
        (self.peek(0) == s).then(|| self.pos += 1)
    }
    fn next(&mut self) -> Option<String> {
        let t = self.toks.get(self.pos)?.text.clone();
        self.pos += 1;
        Some(t)
    }
    fn type_word(&self, s: &str) -> bool {
        is_type_word(s) || self.types.contains(s)
    }
    /// `TYPE ***` starting at the current token, as far as it goes.
    fn type_name(&mut self) -> Option<String> {
        let mut words = Vec::new();
        while self.type_word(self.peek(0)) || (words.last().is_some_and(|w| w == "struct" || w == "union")) {
            words.push(self.next()?);
        }
        if words.is_empty() {
            return None;
        }
        let mut name = words.join(" ");
        let mut stars = String::new();
        while self.peek(0) == "*" {
            self.pos += 1;
            stars.push('*');
        }
        if !stars.is_empty() {
            name.push(' ');
            name.push_str(&stars);
        }
        Some(name)
    }
    fn expr(&mut self) -> Option<Ex> {
        let mut e = self.assign()?;
        while self.peek(0) == "," {
            self.pos += 1;
            e = Ex::Comma(Box::new(e), Box::new(self.assign()?));
        }
        Some(e)
    }
    fn assign(&mut self) -> Option<Ex> {
        let lhs = self.ternary()?;
        if matches!(self.peek(0), "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=") {
            let op = self.next()?;
            let rhs = self.assign()?;
            return Some(Ex::Assign(op, Box::new(lhs), Box::new(rhs)));
        }
        Some(lhs)
    }
    fn ternary(&mut self) -> Option<Ex> {
        let c = self.binary(1)?;
        if self.eat("?").is_some() {
            let a = self.assign()?;
            self.eat(":")?;
            let b = self.ternary()?;
            return Some(Ex::Tern(Box::new(c), Box::new(a), Box::new(b)));
        }
        Some(c)
    }
    fn binary(&mut self, min: u8) -> Option<Ex> {
        let mut lhs = self.unary()?;
        while let Some(p) = precedence(self.peek(0)).filter(|p| *p >= min) {
            let op = self.next()?;
            let rhs = self.binary(p + 1)?;
            lhs = Ex::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }
    fn unary(&mut self) -> Option<Ex> {
        match self.peek(0) {
            "-" | "!" | "~" | "*" | "&" | "++" | "--" => {
                let op = self.next()?;
                Some(Ex::Un(op, Box::new(self.unary()?)))
            }
            "(" if self.type_word(self.peek(1)) => {
                self.pos += 1;
                let name = self.type_name()?;
                self.eat(")")?;
                Some(Ex::Cast(name, Box::new(self.unary()?)))
            }
            _ => self.postfix(),
        }
    }
    fn postfix(&mut self) -> Option<Ex> {
        let t = self.next()?;
        let mut e = if t == "(" {
            let inner = self.expr()?;
            self.eat(")")?;
            inner
        } else if t.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            Ex::Num(t)
        } else if is_ident(&t) {
            if self.peek(0) == "(" {
                self.pos += 1;
                let mut args = Vec::new();
                while self.peek(0) != ")" {
                    // M2C_FIELD's second argument is a type.
                    if t == "M2C_FIELD" && args.len() == 1 {
                        args.push(Ex::Type(self.type_name()?));
                    } else {
                        args.push(self.assign()?);
                    }
                    if self.eat(",").is_none() {
                        break;
                    }
                }
                self.eat(")")?;
                Ex::Call(t, args)
            } else {
                Ex::Id(t)
            }
        } else {
            return None;
        };
        loop {
            match self.peek(0) {
                "[" => {
                    self.pos += 1;
                    let i = self.expr()?;
                    self.eat("]")?;
                    e = Ex::Index(Box::new(e), Box::new(i));
                }
                "->" | "." => {
                    let op = self.next()?;
                    let field = self.next()?;
                    e = Ex::Member(Box::new(e), op, field);
                }
                "++" | "--" => {
                    let op = self.next()?;
                    e = Ex::Un(format!("post{op}"), Box::new(e));
                }
                _ => return Some(e),
            }
        }
    }
}

fn level(e: &Ex) -> u8 {
    match e {
        Ex::Comma(..) => 0,
        Ex::Assign(..) => 0,
        Ex::Tern(..) => 0,
        Ex::Bin(op, ..) => precedence(op).unwrap_or(0),
        Ex::Cast(..) => 11,
        Ex::Un(op, _) if !op.starts_with("post") => 11,
        _ => 12,
    }
}

fn wrap(e: &Ex, min: u8, names: &Names) -> String {
    let s = print(e, names);
    if level(e) < min {
        format!("({s})")
    } else {
        s
    }
}

/// How walking pointers are written: the counter, and the typed pointer locals by (base, type).
struct Names {
    index: String,
    pointers: BTreeMap<(String, String), String>,
}

fn size_of(ty: &str) -> Option<i64> {
    if ty.ends_with('*') {
        return Some(4);
    }
    Some(match ty {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" => 4,
        _ if ty.starts_with("M2C_UNK") => 4,
        _ => return None,
    })
}

fn subscript(index: &str, k: i64) -> String {
    match k {
        0 => index.to_string(),
        k if k > 0 => format!("{index} + {k}"),
        k => format!("{index} - {}", -k),
    }
}

fn pointer_type(ty: &str) -> String {
    if ty.ends_with('*') {
        format!("{ty}*")
    } else {
        format!("{ty} *")
    }
}

fn print(e: &Ex, n: &Names) -> String {
    match e {
        Ex::Num(s) | Ex::Id(s) | Ex::Type(s) => {
            if s == INDEX {
                n.index.clone()
            } else {
                s.clone()
            }
        }
        Ex::Addr { .. } => "?".to_string(),
        Ex::Mem { ty, base, off, step } => {
            let base_text = print(base, n);
            let size = size_of(ty).unwrap_or(0);
            if size == *step && off % size == 0 {
                let at = subscript(&n.index, off / size);
                match n.pointers.get(&(base_text.clone(), ty.clone())) {
                    Some(p) => format!("{p}[{at}]"),
                    None => format!("(({}) {})[{at}]", pointer_type(ty), wrap(base, 11, n)),
                }
            } else {
                let tail = match *off {
                    0 => String::new(),
                    o if o > 0 => format!(" + {o:#x}"),
                    o => format!(" - {:#x}", -o),
                };
                format!("*({}) ((u8 *) {} + {} * {step}{tail})", pointer_type(ty), wrap(base, 11, n), n.index)
            }
        }
        Ex::Un(op, a) => match op.strip_prefix("post") {
            Some(o) => format!("{}{o}", wrap(a, 12, n)),
            None => format!("{op}{}", wrap(a, 11, n)),
        },
        Ex::Cast(t, a) => format!("({t}) {}", wrap(a, 11, n)),
        Ex::Bin(op, a, b) => {
            let p = precedence(op).unwrap_or(0);
            // Keep m2c's parentheses round mixed bit and shift operators, which read badly without them.
            let mixed = |c: &Ex| matches!(c, Ex::Bin(o, ..) if o != op && (p <= 8 || precedence(o).unwrap_or(0) <= 8));
            let left = if mixed(a) { format!("({})", print(a, n)) } else { wrap(a, p, n) };
            let right = if mixed(b) { format!("({})", print(b, n)) } else { wrap(b, p + 1, n) };
            format!("{left} {op} {right}")
        }
        Ex::Assign(op, a, b) => format!("{} {op} {}", print(a, n), print(b, n)),
        Ex::Tern(c, a, b) => format!("{} ? {} : {}", wrap(c, 1, n), print(a, n), wrap(b, 1, n)),
        Ex::Call(f, args) => format!("{f}({})", args.iter().map(|a| print(a, n)).collect::<Vec<_>>().join(", ")),
        Ex::Index(a, i) => format!("{}[{}]", wrap(a, 12, n), print(i, n)),
        Ex::Member(a, op, f) => format!("{}{op}{f}", wrap(a, 12, n)),
        Ex::Comma(a, b) => format!("{}, {}", print(a, n), print(b, n)),
    }
}

fn visit(e: &Ex, f: &mut dyn FnMut(&Ex)) {
    f(e);
    match e {
        Ex::Addr { base, .. } | Ex::Mem { base, .. } => visit(base, f),
        Ex::Un(_, a) | Ex::Cast(_, a) | Ex::Member(a, ..) => visit(a, f),
        Ex::Bin(_, a, b) | Ex::Assign(_, a, b) | Ex::Index(a, b) | Ex::Comma(a, b) => {
            visit(a, f);
            visit(b, f);
        }
        Ex::Tern(a, b, c) => {
            visit(a, f);
            visit(b, f);
            visit(c, f);
        }
        Ex::Call(_, args) => args.iter().for_each(|a| visit(a, f)),
        Ex::Num(_) | Ex::Id(_) | Ex::Type(_) => {}
    }
}

// ---------------------------------------------------------------- statements

#[derive(Debug)]
pub(super) enum Kind {
    Expr(Ex),
    If(Ex, Vec<Stmt>, Option<Vec<Stmt>>),
    Do(Vec<Stmt>, Ex),
    Block(Vec<Stmt>),
    Label(String),
    Goto(String),
    Other(Vec<Stmt>),
}

#[derive(Debug)]
pub(super) struct Stmt {
    pub(super) kind: Kind,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl Parser<'_> {
    fn skip_to_semicolon(&mut self) -> Option<()> {
        let mut depth = 0i32;
        loop {
            match self.next()?.as_str() {
                "(" | "{" | "[" => depth += 1,
                ")" | "}" | "]" => depth -= 1,
                ";" if depth == 0 => return Some(()),
                _ => {}
            }
        }
    }
    fn block_or_one(&mut self) -> Option<Vec<Stmt>> {
        if self.eat("{").is_some() {
            let mut out = Vec::new();
            while self.peek(0) != "}" {
                out.push(self.stmt()?);
            }
            self.pos += 1;
            Some(out)
        } else {
            Some(vec![self.stmt()?])
        }
    }
    fn stmt(&mut self) -> Option<Stmt> {
        let start = self.toks.get(self.pos)?.start;
        let first = self.peek(0).to_string();
        let kind = match first.as_str() {
            "{" => Kind::Block(self.block_or_one()?),
            "if" => {
                self.pos += 1;
                self.eat("(")?;
                let c = self.expr()?;
                self.eat(")")?;
                let then = self.block_or_one()?;
                let els = if self.eat("else").is_some() { Some(self.block_or_one()?) } else { None };
                Kind::If(c, then, els)
            }
            "do" => {
                self.pos += 1;
                let body = self.block_or_one()?;
                self.eat("while")?;
                self.eat("(")?;
                let c = self.expr()?;
                self.eat(")")?;
                self.eat(";")?;
                Kind::Do(body, c)
            }
            "while" | "for" | "switch" => {
                self.pos += 1;
                self.eat("(")?;
                let mut depth = 1;
                while depth > 0 {
                    match self.next()?.as_str() {
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => {}
                    }
                }
                Kind::Other(self.block_or_one()?)
            }
            "goto" => {
                self.pos += 1;
                let l = self.next()?;
                self.eat(";")?;
                Kind::Goto(l)
            }
            "case" => {
                while self.next()? != ":" {}
                Kind::Other(Vec::new())
            }
            "default" => {
                self.pos += 2;
                Kind::Other(Vec::new())
            }
            "return" | "break" | "continue" => {
                self.skip_to_semicolon()?;
                Kind::Other(Vec::new())
            }
            ";" => {
                self.pos += 1;
                Kind::Other(Vec::new())
            }
            _ if is_ident(&first) && self.peek(1) == ":" => {
                self.pos += 2;
                Kind::Label(first.clone())
            }
            _ => {
                let declaration = self.type_word(&first) || (is_ident(&first) && is_ident(self.peek(1)));
                if declaration {
                    self.skip_to_semicolon()?;
                    Kind::Other(Vec::new())
                } else {
                    let e = self.expr()?;
                    self.eat(";")?;
                    Kind::Expr(e)
                }
            }
        };
        let end = self.toks.get(self.pos.checked_sub(1)?)?.end;
        Some(Stmt { kind, start, end })
    }
}

// ---------------------------------------------------------------- the function

struct Function {
    /// Declared name to its type text (`u16 *`), parameters included.
    types: HashMap<String, String>,
    params: BTreeSet<String>,
    locals: BTreeSet<String>,
    /// Every identifier use in a statement, by the statement's start offset.
    uses: Vec<(usize, String)>,
    body: Vec<Stmt>,
}

fn declarations(toks: &[Tok], types: &BTreeSet<String>) -> Vec<(String, String, bool)> {
    // `TYPE [*]* name [= ...];` or `TYPE name[N];` at the head of the body, and the parameters.
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let mut j = i;
        while j < toks.len() && (is_type_word(&toks[j].text) || types.contains(&toks[j].text)) {
            j += 1;
        }
        let boundary = i == 0 || matches!(toks[i - 1].text.as_str(), ";" | "{" | "}" | "(" | ",");
        if j == i || !boundary {
            i += 1;
            continue;
        }
        let base = toks[i..j].iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ");
        let mut stars = String::new();
        while j < toks.len() && toks[j].text == "*" {
            stars.push('*');
            j += 1;
        }
        if j + 1 < toks.len() && is_ident(&toks[j].text) {
            let after = toks[j + 1].text.as_str();
            if matches!(after, ";" | "=" | "," | ")" | "[") {
                let ty = if stars.is_empty() { base } else { format!("{base} {stars}") };
                out.push((toks[j].text.clone(), ty, after == "["));
            }
        }
        i = j.max(i + 1);
    }
    out
}

fn collect_uses(stmts: &[Stmt], out: &mut Vec<(usize, String)>) {
    for s in stmts {
        let mut add = |e: &Ex| {
            visit(e, &mut |x| {
                if let Ex::Id(v) = x {
                    out.push((s.start, v.clone()));
                }
            })
        };
        match &s.kind {
            Kind::Expr(e) => add(e),
            Kind::If(c, a, b) => {
                add(c);
                collect_uses(a, out);
                if let Some(b) = b {
                    collect_uses(b, out);
                }
            }
            Kind::Do(a, c) => {
                add(c);
                collect_uses(a, out);
            }
            Kind::Block(a) | Kind::Other(a) => collect_uses(a, out),
            Kind::Label(_) | Kind::Goto(_) => {}
        }
    }
}

// ---------------------------------------------------------------- evaluation

const INDEX: &str = "__index";

#[derive(Clone, Debug, PartialEq)]
enum Effect {
    Set(Ex, Ex),
    Op(String, Ex, Ex),
    If(Ex, Vec<Effect>, Vec<Effect>),
    Call(Ex),
}

#[derive(Clone)]
struct Eval<'a> {
    function: &'a Function,
    values: HashMap<String, Ex>,
    outputs: &'a BTreeSet<String>,
    steps: &'a BTreeMap<String, i64>,
    counter: &'a str,
    stepped: bool,
    effects: Vec<Effect>,
}

pub(super) fn number(e: &Ex) -> Option<i64> {
    match e {
        Ex::Num(s) => {
            let t = s.trim_end_matches(['u', 'U', 'l', 'L']);
            match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                Some(h) => i64::from_str_radix(h, 16).ok(),
                None => t.parse().ok(),
            }
        }
        Ex::Un(op, a) if op == "-" => number(a).map(|v| -v),
        _ => None,
    }
}

impl Eval<'_> {
    fn pointee(&self, name: &str) -> String {
        match self.function.types.get(name) {
            Some(t) if t.ends_with('*') => t[..t.len() - 1].trim_end().to_string(),
            _ => "u8".to_string(),
        }
    }

    fn value(&mut self, e: &Ex) -> Option<Ex> {
        Some(match e {
            Ex::Id(v) if v == self.counter && self.stepped => {
                Ex::Bin("+".to_string(), Box::new(Ex::Id(INDEX.to_string())), Box::new(Ex::Num("1".to_string())))
            }
            Ex::Id(v) if v == self.counter => Ex::Id(INDEX.to_string()),
            Ex::Id(v) => self.values.get(v).cloned().unwrap_or_else(|| e.clone()),
            Ex::Num(_) | Ex::Type(_) => e.clone(),
            Ex::Un(op, a) if op == "*" => {
                let a = self.value(a)?;
                match a {
                    Ex::Addr { base, off, step, ty } => Ex::Mem { ty, base, off, step },
                    other => Ex::Un(op.clone(), Box::new(other)),
                }
            }
            Ex::Un(op, a) if op == "&" => {
                let a = self.value(a)?;
                match a {
                    // `&(&x)[0]` is `&x`.
                    Ex::Index(inner, i) if number(&i) == Some(0) => match *inner {
                        Ex::Un(amp, x) if amp == "&" => Ex::Un(amp, x),
                        other => Ex::Un(op.clone(), Box::new(Ex::Index(Box::new(other), i))),
                    },
                    other => Ex::Un(op.clone(), Box::new(other)),
                }
            }
            Ex::Un(op, a) if op == "-" || op == "!" || op == "~" => Ex::Un(op.clone(), Box::new(self.value(a)?)),
            Ex::Un(..) | Ex::Assign(..) | Ex::Comma(..) => return None,
            Ex::Cast(t, a) => match self.value(a)? {
                Ex::Addr { base, off, step, .. } if t.ends_with('*') => {
                    Ex::Addr { base, off, step, ty: t[..t.len() - 1].trim_end().to_string() }
                }
                v => Ex::Cast(t.clone(), Box::new(v)),
            },
            Ex::Bin(op, a, b) => {
                let (a, b) = (self.value(a)?, self.value(b)?);
                match (op.as_str(), &a, &b) {
                    ("+" | "-", Ex::Addr { base, off, step, ty }, k) if number(k).is_some() => {
                        let k = number(k)?;
                        let off = if op == "+" { off + k } else { off - k };
                        Ex::Addr { base: base.clone(), off, step: *step, ty: ty.clone() }
                    }
                    ("*", x, _) if number(x) == Some(0) => Ex::Num("0".to_string()),
                    ("+", x, y) if number(y) == Some(0) => x.clone(),
                    ("+", x, y) if number(x) == Some(0) => y.clone(),
                    _ => Ex::Bin(op.clone(), Box::new(a), Box::new(b)),
                }
            }
            Ex::Tern(c, a, b) => {
                Ex::Tern(Box::new(self.value(c)?), Box::new(self.value(a)?), Box::new(self.value(b)?))
            }
            Ex::Call(f, args) if f == "M2C_FIELD" && args.len() == 3 => {
                let at = self.value(&args[0])?;
                let Ex::Type(t) = &args[1] else {
                    return None;
                };
                let k = number(&args[2])?;
                match at {
                    Ex::Addr { base, off, step, .. } => {
                        let ty = t.strip_suffix('*')?.trim_end().to_string();
                        size_of(&ty)?;
                        Ex::Mem { ty, base, off: off + k, step }
                    }
                    other => Ex::Call(f.clone(), vec![other, args[1].clone(), args[2].clone()]),
                }
            }
            Ex::Call(f, args) => {
                let mut out = Vec::new();
                for a in args {
                    out.push(self.value(a)?);
                }
                Ex::Call(f.clone(), out)
            }
            Ex::Index(a, i) => {
                let (a, i) = (self.value(a)?, self.value(i)?);
                match (a, number(&i)) {
                    (Ex::Addr { base, off, step, ty }, Some(k)) => {
                        let off = off + k * size_of(&ty)?;
                        Ex::Mem { ty, base, off, step }
                    }
                    (Ex::Addr { .. }, None) => return None,
                    (a, _) => Ex::Index(Box::new(a), Box::new(i)),
                }
            }
            Ex::Member(a, op, field) => match self.value(a)? {
                Ex::Addr { .. } => return None,
                a => Ex::Member(Box::new(a), op.clone(), field.clone()),
            },
            Ex::Addr { .. } | Ex::Mem { .. } => e.clone(),
        })
    }

    /// The place a store writes: a walking pointer's element, or the expression as written.
    fn place(&mut self, e: &Ex) -> Option<Ex> {
        let v = self.value(e)?;
        matches!(v, Ex::Mem { .. } | Ex::Call(..) | Ex::Un(..) | Ex::Index(..) | Ex::Member(..)).then_some(v)
    }

    fn stored(&mut self, place: Ex, value: Ex) {
        // A temporary stored and then used again is read back from where it went.
        if !matches!(value, Ex::Id(_) | Ex::Num(_) | Ex::Mem { .. }) {
            for bound in self.values.values_mut() {
                if *bound == value {
                    *bound = place.clone();
                }
            }
        }
        let value = match (&place, value) {
            // `(s8) x` written to a byte, `(s16) x` to a halfword: the store narrows by itself.
            (Ex::Mem { ty, .. }, Ex::Cast(t, a)) if size_of(&t) == size_of(ty) && !t.starts_with('f') => *a,
            (_, v) => v,
        };
        self.effects.push(Effect::Set(place, value));
    }

    fn run(&mut self, stmts: &[Stmt]) -> Option<()> {
        for s in stmts {
            match &s.kind {
                Kind::Expr(Ex::Assign(op, lhs, rhs)) => {
                    if let Ex::Id(v) = lhs.as_ref() {
                        if v == self.counter || self.steps.contains_key(v) && self.values.contains_key(v) {
                            // The walk itself: a step inside the round moves where the next access reads.
                            if op != "=" {
                                if let (Some(k), Some(Ex::Addr { off, .. })) = (number(rhs), self.values.get_mut(v)) {
                                    *off += k;
                                } else if v == self.counter {
                                    self.stepped = true;
                                }
                                continue;
                            }
                            if v == self.counter {
                                continue;
                            }
                        }
                        let mut value = self.value(rhs)?;
                        if let Some(step) = self.steps.get(v) {
                            if op != "=" {
                                continue;
                            }
                            value = Ex::Addr {
                                base: Box::new(value),
                                off: 0,
                                step: *step,
                                ty: self.pointee(v),
                            };
                            if let Ex::Addr { base, step, ty, .. } = &value {
                                // `p = q + 4` where q already walks.
                                if let Ex::Addr { base: b, off: o, .. } = base.as_ref() {
                                    value = Ex::Addr { base: b.clone(), off: *o, step: *step, ty: ty.clone() };
                                }
                            }
                            self.values.insert(v.clone(), value);
                        } else if self.outputs.contains(v) {
                            if op == "=" {
                                self.effects.push(Effect::Set(Ex::Id(v.clone()), value));
                            } else {
                                self.effects.push(Effect::Op(op.clone(), Ex::Id(v.clone()), value));
                            }
                        } else {
                            if op != "=" {
                                let old = self.values.get(v)?.clone();
                                let bare = op.trim_end_matches('=').to_string();
                                value = Ex::Bin(bare, Box::new(old), Box::new(value));
                            }
                            self.values.insert(v.clone(), value);
                        }
                    } else {
                        let value = self.value(rhs)?;
                        let place = self.place(lhs)?;
                        if op == "=" {
                            self.stored(place, value);
                        } else {
                            self.effects.push(Effect::Op(op.clone(), place, value));
                        }
                    }
                }
                Kind::Expr(Ex::Call(f, args)) if f != "M2C_FIELD" => {
                    let call = self.value(&Ex::Call(f.clone(), args.clone()))?;
                    self.effects.push(Effect::Call(call));
                }
                Kind::If(cond, then, els) => {
                    if self.unsigned_to_float(cond, then, els) {
                        continue;
                    }
                    let cond = self.value(cond)?;
                    let mut yes = self.clone();
                    yes.effects.clear();
                    yes.run(then)?;
                    let mut no = self.clone();
                    no.effects.clear();
                    if let Some(els) = els {
                        no.run(els)?;
                    }
                    self.effects.push(Effect::If(cond, yes.effects, no.effects));
                }
                Kind::Block(inner) => self.run(inner)?,
                _ => return None,
            }
        }
        Some(())
    }

    /// `f = (f32) x; if ((s32) x < 0) f += 4294967296.0f;` is `f = (f32) (u32) x`.
    fn unsigned_to_float(&mut self, cond: &Ex, then: &[Stmt], els: &Option<Vec<Stmt>>) -> bool {
        let (Ex::Bin(less, _, zero), [one]) = (cond, then) else {
            return false;
        };
        if less != "<" || number(zero) != Some(0) || els.is_some() {
            return false;
        }
        let Kind::Expr(Ex::Assign(plus, lhs, rhs)) = &one.kind else {
            return false;
        };
        let (Ex::Id(v), Ex::Num(k)) = (lhs.as_ref(), rhs.as_ref()) else {
            return false;
        };
        if plus != "+=" || !k.starts_with("4294967296") {
            return false;
        }
        match self.values.get(v) {
            Some(Ex::Cast(t, x)) if t == "f32" => {
                let wide = Ex::Cast("f32".to_string(), Box::new(Ex::Cast("u32".to_string(), x.clone())));
                self.values.insert(v.clone(), wide);
                true
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------- finding the loops

struct Loop<'a> {
    counter: String,
    count: Ex,
    /// The statements that are one round of the loop.
    round: Vec<&'a Stmt>,
    steps: BTreeMap<String, i64>,
    /// What is replaced, the statements kept ahead of the loop, and a condition still wrapped round it.
    start: usize,
    end: usize,
    keep: Vec<(usize, usize)>,
    guard: Option<Ex>,
}

fn walk_steps(stmts: &[Stmt], out: &mut BTreeMap<String, i64>) {
    for s in stmts {
        match &s.kind {
            Kind::Expr(Ex::Assign(op, lhs, rhs)) if op == "+=" => {
                if let (Ex::Id(v), Some(k)) = (lhs.as_ref(), number(rhs)) {
                    out.insert(v.clone(), k);
                }
            }
            Kind::If(_, a, b) => {
                walk_steps(a, out);
                if let Some(b) = b {
                    walk_steps(b, out);
                }
            }
            Kind::Block(a) => walk_steps(a, out),
            _ => {}
        }
    }
}

fn plain(e: &Ex) -> &Ex {
    match e {
        Ex::Cast(_, a) => plain(a),
        _ => e,
    }
}

/// `if (R != 0) { [set-up] do {..} while (..); [..] if (i != N) goto L; } else { L: .. }`
fn remainder_loop(s: &Stmt) -> Option<Loop<'_>> {
    let Kind::If(_, then, Some(els)) = &s.kind else {
        return None;
    };
    let last = then.last()?;
    let Kind::If(test, jump, None) = &last.kind else {
        return None;
    };
    let ([go], Ex::Bin(ne, a, b)) = (jump.as_slice(), test) else {
        return None;
    };
    let Kind::Goto(label) = &go.kind else {
        return None;
    };
    if ne != "!=" || !matches!(els.first(), Some(Stmt { kind: Kind::Label(l), .. }) if l == label) {
        return None;
    }
    let body = &then[..then.len() - 1];
    let mut at = None;
    for (k, st) in body.iter().enumerate() {
        match &st.kind {
            Kind::Do(inner, c) => at = Some((k, inner, c, false)),
            Kind::If(_, only, None) => {
                if let [Stmt { kind: Kind::Do(inner, c), .. }] = only.as_slice() {
                    at = Some((k, inner, c, true));
                }
            }
            _ => {}
        }
    }
    let (k, inner, again, rotated) = at?;
    let mut steps = BTreeMap::new();
    walk_steps(inner, &mut steps);
    let Ex::Bin(op, x, y) = again else {
        return None;
    };
    if op != "!=" {
        return None;
    }
    // The counter steps by one and is what both tests compare.
    let counter = [plain(a), plain(b), plain(x), plain(y)].into_iter().find_map(|e| match e {
        Ex::Id(v) if steps.get(v) == Some(&1) => Some(v.clone()),
        _ => None,
    })?;
    steps.remove(&counter);
    let count = if matches!(plain(a), Ex::Id(v) if *v == counter) {
        b
    } else if matches!(plain(b), Ex::Id(v) if *v == counter) {
        a
    } else {
        return None;
    };
    let mut round: Vec<&Stmt> = body[..k].iter().collect();
    if rotated {
        round.extend(body[k + 1..].iter());
    } else {
        round.extend(inner.iter());
        // Only the counter's exit value may follow a plain loop.
        let exit = |st: &Stmt| {
            matches!(&st.kind, Kind::Expr(Ex::Assign(o, _, r)) if o == "=" && matches!(plain(r), Ex::Id(v) if *v == counter))
        };
        if !body[k + 1..].iter().all(exit) {
            return None;
        }
    }
    Some(Loop {
        counter,
        count: (**count).clone(),
        round,
        steps,
        start: s.start,
        end: s.end,
        keep: Vec::new(),
        guard: None,
    })
}

/// The `if (n > 0)` m2c wrote round the pair, which a `for` says itself.
fn widen<'a>(found: &mut Loop<'a>, parent: &'a Stmt) {
    let Kind::If(cond, then, None) = &parent.kind else {
        return;
    };
    if !matches!(then.last(), Some(s) if s.start == found.start && s.end == found.end) {
        return;
    }
    let mut keep = Vec::new();
    for s in &then[..then.len() - 1] {
        match &s.kind {
            Kind::Expr(Ex::Assign(op, lhs, rhs)) if op == "=" && matches!(lhs.as_ref(), Ex::Id(_)) => {
                // `r = n & 3` goes with the loop it chose.
                if !matches!(rhs.as_ref(), Ex::Bin(a, _, m) if a == "&" && number(m) == Some(3)) {
                    keep.push((s.start, s.end));
                }
            }
            _ => return,
        }
    }
    // `n > 0`, or `other && (n = ..., r = n & 3, n > 0)`.
    let (other, last) = match cond {
        Ex::Bin(op, a, b) if op == "&&" => (Some(a.as_ref()), b.as_ref()),
        _ => (None, cond),
    };
    let mut parts = Vec::new();
    let mut at = last;
    while let Ex::Comma(a, b) = at {
        parts.push(b.as_ref());
        at = a;
    }
    parts.push(at);
    parts.reverse();
    let test = parts.pop().expect("one part");
    let Ex::Bin(gt, n, zero) = test else {
        return;
    };
    if gt != ">" || number(zero) != Some(0) || plain(n) != plain(&found.count) {
        return;
    }
    let mut count = found.count.clone();
    for p in &parts {
        match p {
            Ex::Assign(op, lhs, rhs) if op == "=" && plain(lhs) == plain(&count) => count = (**rhs).clone(),
            Ex::Assign(op, _, rhs) if op == "=" && matches!(rhs.as_ref(), Ex::Bin(a, _, m) if a == "&" && number(m) == Some(3)) => {}
            _ => return,
        }
    }
    found.count = count;
    found.keep = keep;
    found.guard = other.cloned();
    found.start = parent.start;
    found.end = parent.end;
}

fn find_loops<'a>(stmts: &'a [Stmt], parent: Option<&'a Stmt>, out: &mut Vec<Loop<'a>>) {
    for s in stmts {
        if let Some(mut found) = remainder_loop(s) {
            if let Some(p) = parent {
                widen(&mut found, p);
            }
            out.push(found);
            continue;
        }
        match &s.kind {
            Kind::If(_, a, b) => {
                find_loops(a, Some(s), out);
                if let Some(b) = b {
                    find_loops(b, Some(s), out);
                }
            }
            Kind::Do(a, _) | Kind::Block(a) | Kind::Other(a) => find_loops(a, None, out),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- writing

fn write_effects(effects: &[Effect], names: &Names, indent: &str, out: &mut String) {
    for e in effects {
        match e {
            Effect::Set(p, v) => out.push_str(&format!("{indent}{} = {};\n", print(p, names), print(v, names))),
            Effect::Op(op, p, v) => out.push_str(&format!("{indent}{} {op} {};\n", print(p, names), print(v, names))),
            Effect::Call(c) => out.push_str(&format!("{indent}{};\n", print(c, names))),
            Effect::If(c, a, b) => {
                out.push_str(&format!("{indent}if ({}) {{\n", print(c, names)));
                write_effects(a, names, &format!("{indent}    "), out);
                if !b.is_empty() {
                    out.push_str(&format!("{indent}}} else {{\n"));
                    write_effects(b, names, &format!("{indent}    "), out);
                }
                out.push_str(&format!("{indent}}}\n"));
            }
        }
    }
}

fn effect_exprs<'a>(effects: &'a [Effect], out: &mut Vec<&'a Ex>) {
    for e in effects {
        match e {
            Effect::Set(a, b) | Effect::Op(_, a, b) => out.extend([a, b]),
            Effect::Call(c) => out.push(c),
            Effect::If(c, a, b) => {
                out.push(c);
                effect_exprs(a, out);
                effect_exprs(b, out);
            }
        }
    }
}

/// Every converted field times something, staged in a float local first: `cr = field; ... (s32) (cr * r)`.
fn stage_floats(effects: &mut [Effect], floats: &mut Vec<String>) -> Vec<Effect> {
    fn stage(e: &mut Ex, sets: &mut Vec<Effect>, floats: &mut Vec<String>) {
        if let Ex::Bin(op, a, b) = e {
            if op == "*" {
                for side in [a, b] {
                    if let Ex::Cast(t, x) = side.as_ref() {
                        if t == "f32" && matches!(x.as_ref(), Ex::Bin(..)) {
                            let name = format!("field{}", floats.len());
                            floats.push(name.clone());
                            sets.push(Effect::Set(Ex::Id(name.clone()), (**x).clone()));
                            **side = Ex::Id(name);
                        }
                    }
                }
            }
        }
        match e {
            Ex::Un(_, a) | Ex::Cast(_, a) | Ex::Member(a, ..) => stage(a, sets, floats),
            Ex::Bin(_, a, b) | Ex::Index(a, b) => {
                stage(a, sets, floats);
                stage(b, sets, floats);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for effect in effects.iter_mut() {
        if let Effect::Set(_, v) = effect {
            let mut sets = Vec::new();
            stage(v, &mut sets, floats);
            out.append(&mut sets);
        }
        out.push(effect.clone());
    }
    out
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect()
}

fn fresh(base: &str, taken: &mut BTreeSet<String>) -> String {
    let mut name = base.to_string();
    let mut k = 2;
    while taken.contains(&name) {
        name = format!("{base}{k}");
        k += 1;
    }
    taken.insert(name.clone());
    name
}

/// `name = value;` where the value calls nothing.
fn quiet_assignment<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let value = line.trim().strip_prefix(name)?.trim_start().strip_prefix('=')?.strip_suffix(';')?.trim();
    let chars: Vec<char> = value.chars().collect();
    let calls = chars.windows(2).any(|w| w[1] == '(' && (w[0].is_ascii_alphanumeric() || w[0] == '_'));
    (!value.starts_with('=') && !calls && !value.contains("++") && !value.contains("--")).then_some(value)
}

fn declares(line: &str, name: &str) -> bool {
    let t = line.trim();
    let w = words(t);
    w.len() >= 2 && is_type_word(w[0]) && w[w.len() - 1] == name && t.ends_with(';') && !t.contains('=')
}

/// Drop locals nothing reads any more (the remainder `n & 3`, the walks' exit values), and write a count that only a
/// loop's test reads in the test itself.
fn drop_dead(body: &str, locals: &BTreeSet<String>, params: &BTreeSet<String>) -> String {
    let mut lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    loop {
        let mut changed = false;
        for name in locals {
            let used: Vec<usize> = (0..lines.len()).filter(|&k| words(&lines[k]).contains(&name.as_str())).collect();
            if used.is_empty() {
                continue;
            }
            let written = |line: &str| {
                quiet_assignment(line, name).is_some_and(|v| !words(v).contains(&name.as_str()))
            };
            if used.iter().all(|&k| declares(&lines[k], name) || written(&lines[k])) {
                for &k in used.iter().rev() {
                    lines.remove(k);
                }
                changed = true;
                continue;
            }
            let sets: Vec<usize> = used.iter().copied().filter(|&k| written(&lines[k])).collect();
            let [set] = sets.as_slice() else {
                continue;
            };
            let heads: Vec<usize> = used.iter().copied().filter(|&k| k != *set && !declares(&lines[k], name)).collect();
            if heads.is_empty() || !heads.iter().all(|&k| lines[k].trim_start().starts_with("for (")) {
                continue;
            }
            let value = quiet_assignment(&lines[*set], name).unwrap_or_default().to_string();
            // Only of parameters and numbers, which nothing between changes.
            let steady = words(&value).iter().all(|w| params.contains(*w) || w.starts_with(|c: char| c.is_ascii_digit()));
            if !steady {
                continue;
            }
            for &k in &heads {
                let test = format!("< {name};");
                lines[k] = lines[k].replace(&test, &format!("< {value};"));
            }
            if heads.iter().any(|&k| words(&lines[k]).contains(&name.as_str())) {
                continue;
            }
            for &k in used.iter().rev() {
                if k == *set || declares(&lines[k], name) {
                    lines.remove(k);
                }
            }
            changed = true;
        }
        if !changed {
            return lines.join("\n");
        }
    }
}

/// A store's `s16 *` beside the reads' `u16 *` is one array: every access of a base and width takes the unsigned type.
fn retype(e: &mut Ex, types: &BTreeMap<(String, i64), String>, names: &Names) {
    if let Ex::Mem { ty, base, .. } = e {
        if let Some(size) = size_of(ty).filter(|_| ty.starts_with('s')) {
            if let Some(t) = types.get(&(print(base, names), size)) {
                *ty = t.clone();
            }
        }
    }
    match e {
        Ex::Addr { base, .. } | Ex::Mem { base, .. } => retype(base, types, names),
        Ex::Un(_, a) | Ex::Cast(_, a) | Ex::Member(a, ..) => retype(a, types, names),
        Ex::Bin(_, a, b) | Ex::Assign(_, a, b) | Ex::Index(a, b) | Ex::Comma(a, b) => {
            retype(a, types, names);
            retype(b, types, names);
        }
        Ex::Tern(a, b, c) => {
            retype(a, types, names);
            retype(b, types, names);
            retype(c, types, names);
        }
        Ex::Call(_, args) => args.iter_mut().for_each(|a| retype(a, types, names)),
        Ex::Num(_) | Ex::Id(_) | Ex::Type(_) => {}
    }
}

fn retype_effects(effects: &mut [Effect], types: &BTreeMap<(String, i64), String>, names: &Names) {
    for e in effects {
        match e {
            Effect::Set(a, b) | Effect::Op(_, a, b) => {
                retype(a, types, names);
                retype(b, types, names);
            }
            Effect::Call(c) => retype(c, types, names),
            Effect::If(c, a, b) => {
                retype(c, types, names);
                retype_effects(a, types, names);
                retype_effects(b, types, names);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Locals,
    Casts,
    Floats,
}

/// The type names the file declares, so a cast or a declaration of one reads as such.
fn declared_types(clean: &[char]) -> BTreeSet<String> {
    let mut types = BTreeSet::new();
    let file = lex(clean);
    for (i, t) in file.iter().enumerate() {
        if t.text == ";" && i >= 2 && file[i - 2].text == "}" && is_ident(&file[i - 1].text) {
            types.insert(file[i - 1].text.clone());
        }
        if t.text == "typedef" {
            let mut j = i + 1;
            while j < file.len() && file[j].text != ";" && file[j].text != "{" {
                j += 1;
            }
            if j < file.len() && file[j].text == ";" && is_ident(&file[j - 1].text) {
                types.insert(file[j - 1].text.clone());
            }
        }
    }
    types
}

/// The statements of the body `clean[opening..end]` (offsets from `opening`), and the file's type names.
pub(super) fn parse_body(clean: &[char], opening: usize, end: usize) -> Option<(Vec<Stmt>, BTreeSet<String>)> {
    let types = declared_types(clean);
    let toks = lex(&clean[opening..end]);
    let mut parser = Parser { toks: &toks, pos: 1, types: &types };
    let mut body = Vec::new();
    while parser.peek(0) != "}" {
        body.push(parser.stmt()?);
    }
    Some((body, types))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if part.end <= part.opening + 1 {
        return vec![];
    }
    let clean: &[char] = &part.clean;
    if !clean.windows(4).any(|w| w == ['g', 'o', 't', 'o']) {
        return vec![];
    }
    let Some((body, types)) = parse_body(clean, part.opening, part.end) else {
        return vec![];
    };
    let toks = lex(&clean[part.opening..part.end]);
    let head_start = part.clean[..part.opening].iter().rposition(|&c| c == '}' || c == ';').map_or(0, |k| k + 1);
    let head = lex(&clean[head_start..part.opening]);
    let mut function = Function {
        types: HashMap::new(),
        params: BTreeSet::new(),
        locals: BTreeSet::new(),
        uses: Vec::new(),
        body: Vec::new(),
    };
    for (n, ty, _) in declarations(&head, &types) {
        function.params.insert(n.clone());
        function.types.insert(n, ty);
    }
    for (n, ty, array) in declarations(&toks, &types) {
        function.locals.insert(n.clone());
        function.types.insert(n, if array { format!("{ty} []") } else { ty });
    }
    collect_uses(&body, &mut function.uses);
    function.body = body;
    let mut found = Vec::new();
    find_loops(&function.body, None, &mut found);
    if found.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for form in [Form::Locals, Form::Floats, Form::Casts] {
        let Some(child) = rewrite(source, &part.clean, part.opening, part.end, &function, &found, form) else {
            continue;
        };
        if child != source && !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

fn rewrite(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    function: &Function,
    found: &[Loop<'_>],
    form: Form,
) -> Option<Vec<char>> {
    let mut taken: BTreeSet<String> = words(&clean.iter().collect::<String>()).iter().map(|w| w.to_string()).collect();
    let index = fresh("i", &mut taken);
    let mut pointers: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut floats: Vec<String> = Vec::new();
    let mut edits = Vec::new();
    let mut rounds = Vec::new();
    for found in found {
        let (from, to) = (found.start, found.end);
        // A variable read anywhere outside what goes is an output of the loop.
        let outputs: BTreeSet<String> = function
            .uses
            .iter()
            .filter(|(at, v)| (*at < from || *at >= to) && *v != found.counter && !found.steps.contains_key(v))
            .map(|(_, v)| v.clone())
            .collect();
        let mut eval = Eval {
            function,
            values: HashMap::new(),
            outputs: &outputs,
            steps: &found.steps,
            counter: &found.counter,
            stepped: false,
            effects: Vec::new(),
        };
        // The walk's set-up assigns each pointer before the round uses it.
        if found.round.iter().any(|s| eval.run(std::slice::from_ref(*s)).is_none()) || eval.effects.is_empty() {
            continue;
        }
        rounds.push((found, eval.effects));
    }
    let plain_names = Names { index: index.clone(), pointers: BTreeMap::new() };
    let mut unsigned: BTreeMap<(String, i64), String> = BTreeMap::new();
    for (_, effects) in &rounds {
        let mut exprs = Vec::new();
        effect_exprs(effects, &mut exprs);
        for e in exprs {
            visit(e, &mut |x| {
                if let Ex::Mem { ty, base, .. } = x {
                    if let Some(size) = size_of(ty).filter(|_| ty.starts_with('u')) {
                        unsigned.insert((print(base, &plain_names), size), ty.clone());
                    }
                }
            });
        }
    }
    for (found, mut effects) in rounds {
        let span = (opening + found.start, opening + found.end);
        retype_effects(&mut effects, &unsigned, &plain_names);
        if form == Form::Floats {
            effects = stage_floats(&mut effects, &mut floats);
        }
        let mut exprs = Vec::new();
        effect_exprs(&effects, &mut exprs);
        let mut bad = false;
        let mut mems: Vec<(Ex, String, i64, i64)> = Vec::new();
        for e in exprs {
            visit(e, &mut |x| match x {
                Ex::Addr { .. } => bad = true,
                Ex::Mem { ty, base, step, off } => mems.push(((**base).clone(), ty.clone(), *step, *off)),
                _ => {}
            });
        }
        if bad {
            continue;
        }
        if form != Form::Casts {
            for (base, ty, step, off) in &mems {
                let Some(size) = size_of(ty) else { continue };
                if size != *step || off % size != 0 {
                    continue;
                }
                // Only a parameter or a local's address is the same everywhere in the function.
                let steady = match base {
                    Ex::Id(v) => function.params.contains(v),
                    _ => false,
                };
                let base_text = print(base, &plain_names);
                if !steady || pointers.contains_key(&(base_text.clone(), ty.clone())) {
                    continue;
                }
                let already = matches!(base, Ex::Id(v) if function.types.get(v).is_some_and(|t| *t == pointer_type(ty)));
                let local = if already {
                    base_text.clone()
                } else {
                    let short = if ty.ends_with('*') { "pp".to_string() } else { format!("p{}", size * 8) };
                    fresh(&short, &mut taken)
                };
                pointers.insert((base_text, ty.clone()), local);
            }
        }
        let names = Names { index: index.clone(), pointers: pointers.clone() };
        let line_start = clean[..span.0].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
        let indent: String = clean[line_start..span.0].iter().take_while(|c| c.is_whitespace()).collect();
        let mut new = String::new();
        let inner = if found.guard.is_some() { format!("{indent}    ") } else { indent.clone() };
        if let Some(guard) = &found.guard {
            new.push_str(&format!("if ({}) {{\n{inner}", print(guard, &names)));
        }
        for (a, b) in &found.keep {
            let kept: String = source[opening + a..opening + b].iter().collect();
            new.push_str(&format!("{kept}\n{inner}"));
        }
        let count = print(&found.count, &names);
        new.push_str(&format!("for ({index} = 0; {index} < {count}; {index}++) {{\n"));
        write_effects(&effects, &names, &format!("{inner}    "), &mut new);
        new.push_str(&format!("{inner}}}"));
        if found.guard.is_some() {
            new.push_str(&format!("\n{indent}}}"));
        }
        edits.push((span.0, span.1, cs(&new)));
    }
    if edits.is_empty() {
        return None;
    }
    let mut decls = String::new();
    for ((base, ty), local) in &pointers {
        if base == local {
            continue;
        }
        let pt = pointer_type(ty);
        decls.push_str(&format!("\n    {pt}{local} = ({}) {base};", pt.trim_end()));
    }
    decls.push_str(&format!("\n    s32 {index};"));
    for f in &floats {
        decls.push_str(&format!("\n    f32 {f};"));
    }
    edits.push((opening + 1, opening + 1, cs(&decls)));
    let child = edit(source, &edits);
    let grown = child.len() as isize - source.len() as isize;
    let new_end = (end as isize + grown) as usize;
    let body: String = child[opening..new_end].iter().collect();
    let body = drop_dead(&body, &function.locals, &function.params);
    let mut full: Vec<char> = child[..opening].to_vec();
    full.extend(body.chars());
    full.extend_from_slice(&child[new_end..]);
    Some(full)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_unrolled_remainder_reroll.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALE: &str = "void f(s32 count, u8 *data, f32 k) {
    s32 temp_t0;
    s32 var_v0;
    u8 *var_a0;
    u8 temp_t1;
    u8 temp_t2;

    var_v0 = 0;
    if (count > 0) {
        temp_t0 = count & 3;
        if (temp_t0 != 0) {
            var_a0 = data;
            do {
                temp_t1 = *var_a0;
                var_v0 += 1;
                *var_a0 = (u8) (temp_t1 & 0xF);
                var_a0 += 1;
            } while (temp_t0 != var_v0);
            if (var_v0 != count) {
                goto block_4;
            }
        } else {
block_4:
            var_a0 = data + var_v0;
            do {
                temp_t2 = M2C_FIELD(var_a0, u8 *, 0);
                M2C_FIELD(var_a0, u8 *, 0) = (u8) (temp_t2 & 0xF);
                var_v0 += 4;
                var_a0 += 4;
            } while (var_v0 != count);
        }
    }
}
";

    const SEARCH: &str = "void g(s32 count, f32 *data, f32 *out) {
    f32 var_fs0;
    f32 temp_fv0;
    s32 temp_v0;
    s32 var_fp;
    s32 var_a2;
    u8 *var_v1;

    var_fp = 0;
    var_fs0 = 100.0f;
    var_a2 = 0;
    if (count > 0) {
        temp_v0 = count & 3;
        if (temp_v0 != 0) {
            var_v1 = data + (0 * 4);
            do {
                temp_fv0 = M2C_FIELD(var_v1, f32 *, 0);
                if (temp_fv0 < var_fs0) {
                    var_fs0 = temp_fv0;
                    var_fp = var_a2;
                }
                var_a2 += 1;
                var_v1 += 4;
            } while (temp_v0 != var_a2);
            if (var_a2 != count) {
                goto block_7;
            }
        } else {
block_7:
            var_v1 = data;
        }
    }
    *out = var_fs0 + var_fp;
}
";

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn folds_a_remainder_and_four_copies_into_one_for() {
        let children = run(SCALE, "f");
        let first = &children[0];
        assert!(first.contains("for (i = 0; i < count; i++) {"), "{first}");
        assert!(first.contains("data[i] = data[i] & 0xF;"), "{first}");
        assert!(!first.contains("goto") && !first.contains("temp_t2") && !first.contains("var_v0"), "{first}");
    }

    #[test]
    fn keeps_what_is_read_after_the_loop_and_the_counter_in_the_branch() {
        let children = run(SEARCH, "g");
        let first = &children[0];
        assert!(first.contains("if (data[i] < var_fs0) {"), "{first}");
        assert!(first.contains("var_fp = i;"), "{first}");
    }

    #[test]
    fn nothing_without_the_shape() {
        assert!(run("void f(s32 n) {\nl:\n    if (n--) goto l;\n}\n", "f").is_empty());
    }
}
