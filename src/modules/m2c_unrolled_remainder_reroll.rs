//! Rust-only repair: m2c's drafts of IDO's four-times unrolled counted loops (a `count & 3` remainder loop, then a
//! four-copy loop behind a `goto`) rolled back into one `for` per loop.
//!
//! IDO -O2 unrolls a counted loop with a small body into `n & 3` single steps and then four copies a round. m2c writes
//! both, the four-copy body with dozens of temporaries, and recompiling that unrolls a second time. The loop the source
//! had is one pass of the remainder. Two readings are offered. Indexed: every temporary put back into the statement
//! that uses it, the walking pointers turned into subscripts by the counter, and the variables read elsewhere kept as
//! assignments. Walking: the remainder loop's own body in the `for`, nothing substituted. Both pair layouts m2c writes
//! are read: an if/else, and a `return;` after the `goto` with the four-copy loop ending the function; the label may
//! sit ahead of the four-copy `do` or first inside it.
//!
//! A pair is left alone unless a `N > 0` or `N != 0` test dominates it (a signed N only known to be nonzero keeps
//! `!=` in the `for`), the counter starts at 0, the remainder is `N & 3`, the four-copy loop stops at the same N (by the counter, or by a pointer that reaches element N), and it moves each
//! pointer four times as far, stores four times as often and calls four times as often as the remainder loop.
//!
//! Seen in an N64 flight game's texture scaler (seven such loops, IDO 7.1 -O2, 155612 to 72940 and lower) and a hull
//! walk (a search with an `if` in each copy, and a pointer copy).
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
    /// Every read of a name, by the offset it stands at (declarations and plain writes left out).
    reads: Vec<(usize, String)>,
    /// Names whose address is taken.
    addressed: BTreeSet<String>,
    /// Names assigned, stepped or incremented anywhere.
    assigned: BTreeSet<String>,
    /// Every `goto`'s label.
    gotos: Vec<String>,
    /// Where each bare `return;` starts.
    returns: BTreeSet<usize>,
}

impl Function {
    /// The locals the replaced text used: only these can have lost their last reader. Any other local that is only
    /// written may be a stack slot something reads through an address (`sp2C` before `f(&sp28)`), and `sp..` names are
    /// stack slots wherever they stand.
    fn swept(&self, text: &[char], opening: usize, spans: &[(usize, usize)]) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        for (from, to) in spans {
            let part: String = text[opening + from..opening + to].iter().collect();
            used.extend(words(&part).into_iter().map(str::to_string));
        }
        used.retain(|v| self.locals.contains(v) && !self.addressed.contains(v) && !v.starts_with("sp"));
        used
    }

    fn read_outside(&self, from: usize, to: usize) -> BTreeSet<String> {
        self.reads.iter().filter(|(at, _)| *at < from || *at >= to).map(|(_, v)| v.clone()).collect()
    }
}

/// The offsets the declaration statements span.
fn declaration_spans(stmts: &[Stmt], toks: &[Tok], types: &BTreeSet<String>, out: &mut Vec<(usize, usize)>) {
    for s in stmts {
        match &s.kind {
            Kind::Other(inner) if inner.is_empty() => {
                let first = toks.iter().find(|t| t.start >= s.start).map_or("", |t| t.text.as_str());
                if is_type_word(first) || types.contains(first) {
                    out.push((s.start, s.end));
                }
            }
            Kind::Other(a) | Kind::Block(a) | Kind::Do(a, _) => declaration_spans(a, toks, types, out),
            Kind::If(_, a, b) => {
                declaration_spans(a, toks, types, out);
                if let Some(b) = b {
                    declaration_spans(b, toks, types, out);
                }
            }
            _ => {}
        }
    }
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
    /// Temporaries whose value may no longer be what it was when bound: using one refuses the loop.
    stale: BTreeSet<String>,
    literal: bool,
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
            Ex::Id(v) if self.stale.contains(v) => return None,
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
                        // `p + 1` moves a whole element.
                        let k = number(k)?.checked_mul(element(ty)?)?;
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
        let mut rebound = Vec::new();
        if !matches!(value, Ex::Id(_) | Ex::Num(_) | Ex::Mem { .. }) {
            for (name, bound) in self.values.iter_mut() {
                if *bound == value {
                    *bound = place.clone();
                    rebound.push(name.clone());
                }
            }
        }
        let value = match (&place, value) {
            // `(s8) x` written to a byte, `(s16) x` to a halfword: the store narrows by itself.
            (Ex::Mem { ty, .. }, Ex::Cast(t, a)) if size_of(&t) == size_of(ty) && !t.starts_with('f') => *a,
            (_, v) => v,
        };
        self.written(&place, &rebound);
        self.effects.push(Effect::Set(place, value));
    }

    /// Something was written to `place` (or a call ran, given as the call): a temporary that read memory, or the
    /// variable written, would now be read back changed.
    fn written(&mut self, place: &Ex, rebound: &[String]) {
        let variable = match place {
            Ex::Id(v) => Some(v.clone()),
            _ => None,
        };
        let memory = !matches!(place, Ex::Id(v) if self.function.locals.contains(v) || self.function.params.contains(v));
        let mut stale = Vec::new();
        for (name, value) in &self.values {
            if self.steps.contains_key(name) || rebound.contains(name) {
                continue;
            }
            let mut hit = false;
            visit(value, &mut |x| match x {
                Ex::Id(v) if Some(v) == variable.as_ref() => hit = true,
                Ex::Id(v) if memory && v != INDEX => {
                    hit |= !self.function.locals.contains(v) && !self.function.params.contains(v)
                }
                Ex::Mem { .. } | Ex::Index(..) | Ex::Member(..) if memory => hit = true,
                Ex::Un(o, _) if memory && o == "*" => hit = true,
                Ex::Call(..) if memory => hit = true,
                _ => {}
            });
            if hit {
                stale.push(name.clone());
            }
        }
        self.stale.extend(stale);
    }

    /// A temporary's value as its declared type would have held it.
    fn held(&self, name: &str, value: Ex) -> Ex {
        let Some(declared) = self.function.types.get(name) else {
            return value;
        };
        if declared.ends_with(']') || self.kind_of(&value).is_some_and(|k| fits(&k, declared)) {
            return value;
        }
        if number(&value).is_some_and(|n| (0..=127).contains(&n)) && !declared.starts_with('f') {
            return value;
        }
        Ex::Cast(declared.clone(), Box::new(value))
    }

    /// The type of an evaluated value, where it is plain to see.
    fn kind_of(&self, e: &Ex) -> Option<String> {
        match e {
            Ex::Id(v) if v == INDEX => Some("s32".to_string()),
            Ex::Id(v) => self.function.types.get(v).cloned(),
            Ex::Cast(t, _) | Ex::Mem { ty: t, .. } => Some(t.clone()),
            Ex::Addr { ty, .. } => Some(pointer_type(ty)),
            Ex::Call(f, args) if f == "M2C_FIELD" && args.len() == 3 => match &args[1] {
                Ex::Type(t) => Some(t.strip_suffix('*')?.trim_end().to_string()),
                _ => None,
            },
            Ex::Bin(op, ..) if matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||") => {
                Some("s32".to_string())
            }
            Ex::Bin(op, a, b) => {
                let (a, b) = (self.kind_of(a), self.kind_of(b));
                // Two plain signed words, or a mask by a small number, stay a signed word.
                let word = |k: &Option<String>| k.as_deref().is_some_and(|k| matches!(k, "s32" | "int" | "s16" | "u8" | "s8" | "u16"));
                (word(&a) && (word(&b) || matches!(op.as_str(), "<<" | ">>"))).then(|| "s32".to_string())
            }
            Ex::Num(n) if number(e).is_some() && !n.ends_with(['u', 'U']) => Some("s32".to_string()),
            _ => None,
        }
    }

    fn run(&mut self, stmts: &[Stmt]) -> Option<()> {
        for s in stmts {
            match &s.kind {
                Kind::Expr(Ex::Assign(op, lhs, rhs)) => {
                    if let Ex::Id(v) = lhs.as_ref() {
                        if v == self.counter {
                            if op != "=" {
                                self.stepped = true;
                            }
                            continue;
                        }
                        if op != "=" && self.steps.contains_key(v) {
                            // The walk itself: a step inside the round moves where the next access reads.
                            let size = if self.literal { 1 } else { element(&self.pointee(v))? };
                            let k = number(rhs)?.checked_mul(size)?;
                            let Some(Ex::Addr { off, .. }) = self.values.get_mut(v) else {
                                return None;
                            };
                            if op != "+=" {
                                return None;
                            }
                            *off += k;
                            continue;
                        }
                        let mut value = self.value(rhs)?;
                        if let Some(step) = self.steps.get(v) {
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
                            self.written(&Ex::Id(v.clone()), &[]);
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
                            // A call kept as a value would be made again at each use, or never.
                            let mut calls = false;
                            visit(&value, &mut |x| calls |= matches!(x, Ex::Call(f, _) if f != "M2C_FIELD"));
                            if calls {
                                return None;
                            }
                            let value = self.held(v, value);
                            self.stale.remove(v);
                            self.values.insert(v.clone(), value);
                        }
                    } else {
                        let value = self.value(rhs)?;
                        let place = self.place(lhs)?;
                        if op == "=" {
                            self.stored(place, value);
                        } else {
                            self.written(&place, &[]);
                            self.effects.push(Effect::Op(op.clone(), place, value));
                        }
                    }
                }
                Kind::Expr(Ex::Call(f, args)) if f != "M2C_FIELD" => {
                    let call = self.value(&Ex::Call(f.clone(), args.clone()))?;
                    self.written(&call.clone(), &[]);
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
                    // What a branch bound or left stale is not known after it.
                    for branch in [&yes, &no] {
                        self.stale.extend(branch.stale.iter().cloned());
                        for (name, value) in &branch.values {
                            if self.values.get(name) != Some(value) {
                                self.stale.insert(name.clone());
                            }
                        }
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
    /// Each walking pointer's bytes a round.
    steps: BTreeMap<String, i64>,
    /// What is replaced, the statements kept ahead of the loop, and a condition still wrapped round it.
    start: usize,
    end: usize,
    keep: Vec<&'a Stmt>,
    guard: Option<Ex>,
    /// The remainder loop's set-up and body.
    setup: Vec<&'a Stmt>,
    body: &'a [Stmt],
    /// The four-copy loop and what is set ahead of it.
    four: Vec<&'a Stmt>,
    four_setup: Vec<&'a Stmt>,
    /// Where the unrolled loop stops when it compares a pointer instead of the counter, and how far that moves a round.
    bound: Option<(Ex, i64)>,
    /// The remainder's `+=` on a typed pointer counts bytes (see `advance`).
    literal: bool,
    /// Every walking pointer is set on the way into the pair, so it starts the same each time the pair runs.
    set_ahead: bool,
    /// The `for`'s test: `<` under `n > 0`; `!=` where the draft only says `n != 0` of a signed `n`, which may be
    /// negative and then goes round until the counter wraps to it.
    test: &'static str,
}

/// Bytes per element of a pointee.
fn element(ty: &str) -> Option<i64> {
    match ty {
        "void" | "unsigned char" | "signed char" => Some(1),
        "unsigned short" | "signed short" => Some(2),
        "unsigned int" | "signed int" | "long" | "unsigned long" => Some(4),
        _ => size_of(ty),
    }
}

fn pointee_of(ty: &str) -> Option<&str> {
    ty.strip_suffix('*').map(str::trim_end)
}

/// Whether a value of type `from` needs no cast to sit in a variable of type `to`.
fn fits(from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    match to {
        "s32" | "int" => matches!(from, "int" | "s32" | "s16" | "u16" | "s8" | "u8"),
        "u32" => matches!(from, "u32" | "u16" | "u8"),
        "s16" => matches!(from, "short" | "s8" | "u8"),
        "u16" => from == "u8",
        "f32" => from == "float",
        _ => false,
    }
}

fn each<'a>(stmts: &[&'a Stmt], f: &mut dyn FnMut(&'a Stmt)) {
    fn one<'a>(s: &'a Stmt, f: &mut dyn FnMut(&'a Stmt)) {
        f(s);
        match &s.kind {
            Kind::If(_, a, b) => {
                a.iter().for_each(|s| one(s, f));
                b.iter().flatten().for_each(|s| one(s, f));
            }
            Kind::Do(a, _) | Kind::Block(a) | Kind::Other(a) => a.iter().for_each(|s| one(s, f)),
            _ => {}
        }
    }
    stmts.iter().for_each(|s| one(s, f));
}

fn expressions<'a>(s: &'a Stmt) -> Option<&'a Ex> {
    match &s.kind {
        Kind::Expr(e) | Kind::If(e, ..) | Kind::Do(_, e) => Some(e),
        _ => None,
    }
}

/// The names the statements assign, step or increment.
fn assigned(stmts: &[&Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each(stmts, &mut |s| {
        if let Some(e) = expressions(s) {
            visit(e, &mut |x| match x {
                Ex::Assign(_, l, _) => {
                    if let Ex::Id(v) = l.as_ref() {
                        out.insert(v.clone());
                    }
                }
                Ex::Un(o, a) if o.ends_with("++") || o.ends_with("--") => {
                    if let Ex::Id(v) = a.as_ref() {
                        out.insert(v.clone());
                    }
                }
                _ => {}
            });
        }
    });
    out
}

fn mentions(e: &Ex, name: &str) -> bool {
    let mut found = false;
    visit(e, &mut |x| found |= matches!(x, Ex::Id(v) if v == name));
    found
}

/// Only assignments, `if`s and blocks: nothing that leaves or loops.
fn straight(stmts: &[&Stmt]) -> bool {
    let mut ok = true;
    each(stmts, &mut |s| ok &= matches!(s.kind, Kind::Expr(_) | Kind::If(..) | Kind::Block(_)));
    ok
}

/// How many stores through something and calls the statements make.
fn effects_of(stmts: &[&Stmt]) -> (usize, usize) {
    let (mut stores, mut calls) = (0, 0);
    each(stmts, &mut |s| {
        if let Some(e) = expressions(s) {
            visit(e, &mut |x| match x {
                Ex::Assign(_, l, _) if !matches!(l.as_ref(), Ex::Id(_)) => stores += 1,
                Ex::Call(f, _) if f != "M2C_FIELD" => calls += 1,
                _ => {}
            });
        }
    });
    (stores, calls)
}

/// The width of every store through something, sorted; `None` when one cannot be told.
fn stored_widths(function: &Function, stmts: &[&Stmt]) -> Option<Vec<i64>> {
    let mut out = Vec::new();
    let mut known = true;
    let of = |e: &Ex| -> Option<i64> {
        match e {
            Ex::Call(f, args) if f == "M2C_FIELD" && args.len() == 3 => match &args[1] {
                Ex::Type(t) => pointee_of(t).and_then(size_of),
                _ => None,
            },
            Ex::Un(o, a) if o == "*" => match a.as_ref() {
                Ex::Cast(t, _) => pointee_of(t).and_then(size_of),
                Ex::Id(v) => function.types.get(v).and_then(|t| pointee_of(t)).and_then(size_of),
                _ => None,
            },
            _ => None,
        }
    };
    each(stmts, &mut |s| {
        if let Some(e) = expressions(s) {
            visit(e, &mut |x| {
                if let Ex::Assign(_, l, _) = x {
                    if !matches!(l.as_ref(), Ex::Id(_)) {
                        match of(l) {
                            Some(w) => out.push(w),
                            None => known = false,
                        }
                    }
                }
            });
        }
    });
    out.sort_unstable();
    known.then_some(out)
}

/// How far, in bytes, the statements move each variable from where it stood. `literal`: a `+=` on a typed pointer
/// counts bytes, which is what m2c often writes (`s32 *p; p += 4;` for a step of one word).
fn advance(function: &Function, stmts: &[&Stmt], literal: bool) -> BTreeMap<String, i64> {
    fn size(function: &Function, e: &Ex) -> Option<i64> {
        match e {
            Ex::Cast(t, _) => pointee_of(t).map_or(Some(1), element),
            Ex::Id(v) => function.types.get(v).and_then(|t| pointee_of(t)).map_or(Some(1), element),
            Ex::Bin(_, a, _) => size(function, a),
            _ => Some(1),
        }
    }
    fn reduce(function: &Function, at: &BTreeMap<String, (String, i64)>, e: &Ex) -> Option<(String, i64)> {
        match e {
            Ex::Id(v) => Some(at.get(v).cloned().unwrap_or_else(|| (v.clone(), 0))),
            Ex::Cast(_, a) => reduce(function, at, a),
            Ex::Bin(op, a, b) if op == "+" || op == "-" => {
                let (root, off) = reduce(function, at, a)?;
                let k = number(b)?.checked_mul(size(function, a)?)?;
                Some((root, if op == "+" { off + k } else { off - k }))
            }
            _ => None,
        }
    }
    let mut at: BTreeMap<String, (String, i64)> = BTreeMap::new();
    for s in stmts {
        let Kind::Expr(Ex::Assign(op, lhs, rhs)) = &s.kind else {
            continue;
        };
        let Ex::Id(v) = lhs.as_ref() else {
            continue;
        };
        if op == "=" {
            match reduce(function, &at, rhs) {
                Some(to) => at.insert(v.clone(), to),
                None => at.remove(v),
            };
        } else if let (true, Some(k)) = (op == "+=", number(rhs)) {
            let size = function.types.get(v).and_then(|t| pointee_of(t)).and_then(element).filter(|_| !literal);
            let bytes = k * size.unwrap_or(1);
            at.entry(v.clone()).or_insert_with(|| (v.clone(), 0)).1 += bytes;
        }
    }
    at.into_iter().filter(|(v, (root, off))| v == root && *off != 0).map(|(v, (_, off))| (v, off)).collect()
}

/// The walking pointers of one round: stepped by a constant outside any `if`, and pointers or read through.
fn walk_steps(function: &Function, stmts: &[&Stmt], literal: bool) -> Option<BTreeMap<String, i64>> {
    let mut out: BTreeMap<String, i64> = BTreeMap::new();
    for s in stmts {
        if let Kind::Expr(Ex::Assign(op, lhs, rhs)) = &s.kind {
            if let (true, Ex::Id(v), Some(k)) = (op == "+=", lhs.as_ref(), number(rhs)) {
                *out.entry(v.clone()).or_insert(0) = k;
            }
        }
    }
    let mut addresses = BTreeSet::new();
    let mut nested = Vec::new();
    each(stmts, &mut |s| {
        if let Some(e) = expressions(s) {
            visit(e, &mut |x| {
                let at = match x {
                    Ex::Call(f, args) if f == "M2C_FIELD" => args.first(),
                    Ex::Un(o, a) if o == "*" => Some(a.as_ref()),
                    Ex::Index(a, _) => Some(a.as_ref()),
                    _ => None,
                };
                if let Some(at) = at {
                    visit(at, &mut |y| {
                        if let Ex::Id(v) = y {
                            addresses.insert(v.clone());
                        }
                    });
                }
            });
        }
        if let Kind::If(..) = s.kind {
            nested.push(s);
        }
    });
    let conditional: BTreeSet<String> = assigned(&nested);
    out.retain(|v, _| {
        !conditional.contains(v)
            && (addresses.contains(v) || function.types.get(v).is_some_and(|t| t.ends_with('*')))
    });
    for (v, k) in out.iter_mut() {
        let size = match function.types.get(v).and_then(|t| pointee_of(t)) {
            Some(t) if !literal => element(t)?,
            _ => 1,
        };
        *k = k.checked_mul(size)?;
    }
    Some(out)
}

/// Whether the set-up means the same put back into every round: it reads nothing the loop changes (a walking pointer
/// may be set from another), and no memory where the loop stores or calls.
fn repeatable(function: &Function, found: &Loop<'_>) -> bool {
    let unit: Vec<&Stmt> = found.body.iter().collect();
    let changed = assigned(&unit);
    let writes = effects_of(&unit) != (0, 0);
    found.setup.iter().all(|s| {
        let Kind::Expr(Ex::Assign(_, l, r)) = &s.kind else {
            return false;
        };
        let walker = matches!(l.as_ref(), Ex::Id(v) if found.steps.contains_key(v));
        // How often each name is read for its value: `&name` is an address, the same whatever is stored there.
        let mut valued: BTreeMap<String, i64> = BTreeMap::new();
        visit(r, &mut |x| match x {
            Ex::Id(v) => *valued.entry(v.clone()).or_default() += 1,
            Ex::Un(amp, a) if amp == "&" => {
                if let Ex::Id(v) = a.as_ref() {
                    *valued.entry(v.clone()).or_default() -= 1;
                }
            }
            _ => {}
        });
        // A name of the file's, not the function's, is memory.
        let mut ok = !writes
            || valued.iter().all(|(v, n)| *n == 0 || function.locals.contains(v) || function.params.contains(v));
        visit(r, &mut |x| match x {
            Ex::Id(v) => ok &= *v != found.counter && (walker || !changed.contains(v)),
            Ex::Index(..) | Ex::Member(..) => ok &= !writes,
            Ex::Un(o, _) if o == "*" => ok &= !writes,
            Ex::Call(f, _) if f == "M2C_FIELD" => ok &= !writes,
            _ => {}
        });
        ok
    })
}

/// The names a round reads before it sets them: what one round leaves for the next.
fn carried(round: &[&Stmt]) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    let mut out: BTreeSet<String> = BTreeSet::new();
    fn reads(e: &Ex, set: &BTreeSet<String>, out: &mut BTreeSet<String>) {
        visit(e, &mut |x| {
            if let Ex::Id(v) = x {
                if !set.contains(v) {
                    out.insert(v.clone());
                }
            }
        });
    }
    for s in round {
        match &s.kind {
            Kind::Expr(Ex::Assign(op, lhs, rhs)) if matches!(lhs.as_ref(), Ex::Id(_)) => {
                reads(rhs, &set, &mut out);
                if op != "=" {
                    reads(lhs, &set, &mut out);
                }
                if let Ex::Id(v) = lhs.as_ref() {
                    set.insert(v.clone());
                }
            }
            _ => each(&[*s], &mut |s| {
                if let Some(e) = expressions(s) {
                    reads(e, &set, &mut out);
                }
            }),
        }
    }
    // A name the round never sets is only read; keeping it changes nothing.
    let written = assigned(round);
    out.retain(|v| written.contains(v));
    out
}

fn plain(e: &Ex) -> &Ex {
    match e {
        Ex::Cast(_, a) => plain(a),
        _ => e,
    }
}

/// `if (R != 0) { [set-up] do {..} while (R != C); [..] if (C != N) goto L; } else { L: [set-up] do {..} while (C != N); }`,
/// the label also allowed first inside that `do`; or, ending the function, a `return;` after the `goto` with the same
/// four-copy loop following instead of an `else`.
fn remainder_loop<'a>(function: &Function, block: &'a [Stmt], at: usize, tail: bool) -> Option<Loop<'a>> {
    let s = &block[at];
    let Kind::If(test, then, els) = &s.kind else {
        return None;
    };
    let mut then: &[Stmt] = then;
    let (rest, end): (&[Stmt], usize) = match els {
        Some(els) => (els, s.end),
        None => {
            // `return;` and nothing else, and nothing runs after the loop that follows: the same as an `else`.
            let (last, before) = then.split_last()?;
            if !tail || !matches!(&last.kind, Kind::Other(a) if a.is_empty()) || !function.returns.contains(&last.start) {
                return None;
            }
            then = before;
            let rest = &block[at + 1..];
            (rest, rest.last()?.end)
        }
    };
    let last = then.last()?;
    let Kind::If(exit, jump, None) = &last.kind else {
        return None;
    };
    let ([go], Ex::Bin(ne, a, b)) = (jump.as_slice(), exit) else {
        return None;
    };
    let Kind::Goto(label) = &go.kind else {
        return None;
    };
    if ne != "!=" || function.gotos.iter().filter(|g| *g == label).count() != 1 {
        return None;
    }
    // The four-copy loop, behind the label.
    let (four_loop, before) = rest.split_last()?;
    let Kind::Do(four, more) = &four_loop.kind else {
        return None;
    };
    let is_label = |s: &Stmt| matches!(&s.kind, Kind::Label(l) if l == label);
    let inside = four.first().is_some_and(is_label);
    if before.iter().filter(|s| is_label(s)).count() + usize::from(inside) != 1 {
        return None;
    }
    let four: Vec<&Stmt> = four[usize::from(inside)..].iter().collect();
    let four_setup: Vec<&Stmt> = before.iter().filter(|s| !is_label(s)).collect();
    let quiet = |s: &&Stmt| {
        matches!(&s.kind, Kind::Expr(Ex::Assign(o, l, r)) if o == "=" && matches!(l.as_ref(), Ex::Id(_)) && harmless(r))
    };
    if !four_setup.iter().all(quiet) || !straight(&four) {
        return None;
    }
    // The set-up, then the remainder `do` itself; nothing but the exit test follows it.
    let body = &then[..then.len() - 1];
    let (last_do, before_do) = body.split_last()?;
    let Kind::Do(inner, again) = &last_do.kind else {
        return None;
    };
    let Ex::Bin(op, x, y) = again else {
        return None;
    };
    if op != "!=" {
        return None;
    }
    let setup: Vec<&Stmt> = before_do.iter().collect();
    if !setup.iter().all(quiet) {
        return None;
    }
    let mut round = setup.clone();
    round.extend(inner.iter());
    let unit: Vec<&Stmt> = inner.iter().collect();
    if !straight(&unit) {
        return None;
    }
    // The counter steps by one in the remainder, by four in the unrolled loop, and both exit tests compare it.
    let steps_by = |stmts: &[&Stmt], v: &str, k: i64| {
        let writes = stmts
            .iter()
            .filter(|s| matches!(&s.kind, Kind::Expr(Ex::Assign(o, l, r)) if o == "+=" && **l == Ex::Id(v.to_string()) && number(r) == Some(k)))
            .count();
        let mut all = 0;
        each(stmts, &mut |s| {
            if let Some(e) = expressions(s) {
                visit(e, &mut |x| match x {
                    Ex::Assign(_, l, _) => all += usize::from(**l == Ex::Id(v.to_string())),
                    Ex::Un(o, a) if o.ends_with("++") || o.ends_with("--") => {
                        all += usize::from(**a == Ex::Id(v.to_string()))
                    }
                    _ => {}
                });
            }
        });
        writes == 1 && all == 1
    };
    let (counter, count) = [(a, b), (b, a)].into_iter().find_map(|(c, n)| match plain(c) {
        Ex::Id(v) if steps_by(&unit, v, 1) => Some((v.clone(), (**n).clone())),
        _ => None,
    })?;
    let is_counter = |e: &Ex| matches!(plain(e), Ex::Id(v) if *v == counter);
    // The remainder loop runs to R, the number the test chose the pair by; the unrolled loop to N.
    let r = if is_counter(x) {
        y
    } else if is_counter(y) {
        x
    } else {
        return None;
    };
    let chosen = match test {
        Ex::Bin(op, a, b) if op == "!=" && number(b) == Some(0) => a,
        other => other,
    };
    if plain(chosen) != plain(r) {
        return None;
    }
    let Ex::Bin(ne, p, q) = more else {
        return None;
    };
    if ne != "!=" {
        return None;
    }
    // The same work four times over, and each pointer of the remainder loop (by this name or the unrolled loop's own)
    // moved four times as far.
    let (stores, calls) = effects_of(&unit);
    let widths = |stmts: &[&Stmt]| stored_widths(function, stmts);
    if widths(&unit).zip(widths(&four)).is_some_and(|(one, many)| {
        let mut fourfold: Vec<i64> = one.iter().flat_map(|w| [*w; 4]).collect();
        fourfold.sort_unstable();
        fourfold != many
    }) {
        return None;
    }
    if effects_of(&four) != (stores * 4, calls * 4) {
        return None;
    }
    // Read the pointers' `+=` as C does; where only m2c's byte reading makes the two loops agree, take that.
    let (literal, many) = [(false, false), (true, false), (true, true)].into_iter().find_map(|(first, second)| {
        let mut one = advance(function, &unit, first);
        let mut many = advance(function, &four, second);
        one.remove(&counter);
        many.remove(&counter);
        let mut fourfold: Vec<i64> = one.values().map(|k| k * 4).collect();
        let mut walked: Vec<i64> = many.values().copied().collect();
        fourfold.sort_unstable();
        walked.sort_unstable();
        (fourfold == walked && !one.keys().any(|v| many.get(v).is_some_and(|k| *k != one[v] * 4)))
            .then_some((first, many))
    })?;
    // The unrolled loop stops at the count: by the counter, or by a pointer reaching the element the count names.
    let is_count = |e: &Ex| plain(e) == plain(&count);
    let by_counter = steps_by(&four, &counter, 4);
    let stops = if by_counter {
        is_counter(p) && is_count(q) || is_counter(q) && is_count(p)
    } else {
        !assigned(&four).contains(&counter) && !assigned(&four_setup).contains(&counter)
    };
    if !stops {
        return None;
    }
    let bound = if by_counter {
        None
    } else {
        let walker = |e: &Ex| matches!(plain(e), Ex::Id(v) if many.contains_key(v));
        let (at, to) = if walker(p) { (p, q) } else if walker(q) { (q, p) } else { return None };
        let Ex::Id(w) = plain(at) else {
            return None;
        };
        Some(((**to).clone(), many[w]))
    };
    let mut steps = walk_steps(function, &unit, literal)?;
    steps.remove(&counter);
    Some(Loop {
        counter,
        count,
        round,
        steps,
        start: s.start,
        end,
        keep: Vec::new(),
        guard: None,
        setup,
        body: inner,
        four,
        four_setup,
        bound,
        literal,
        test: "<",
        set_ahead: false,
    })
}

/// No call, store or increment in it.
fn harmless(e: &Ex) -> bool {
    let mut ok = true;
    visit(e, &mut |x| match x {
        Ex::Assign(..) => ok = false,
        Ex::Un(o, _) if o.ends_with("++") || o.ends_with("--") => ok = false,
        Ex::Call(f, _) if f != "M2C_FIELD" => ok = false,
        _ => {}
    });
    ok
}

/// One level of the way down to a statement: the block, where in it, and the `if` or loop the block belongs to.
#[derive(Clone, Copy)]
struct Frame<'a> {
    block: &'a [Stmt],
    at: usize,
    parent: Option<&'a Stmt>,
}

fn parts(e: &Ex) -> Vec<&Ex> {
    match e {
        Ex::Comma(a, b) => {
            let mut out = parts(a);
            out.extend(parts(b));
            out
        }
        _ => vec![e],
    }
}

fn conjuncts(e: &Ex) -> Vec<&Ex> {
    match e {
        Ex::Bin(op, a, b) if op == "&&" => {
            let mut out = conjuncts(a);
            out.extend(conjuncts(b));
            out
        }
        _ => vec![e],
    }
}

/// What `name` was last set to on every way to the statement `path` leads to, when that is plain from the text.
fn last_set<'a>(path: &[Frame<'a>], name: &str) -> Option<&'a Ex> {
    for frame in path.iter().rev() {
        for s in frame.block[..frame.at].iter().rev() {
            if matches!(s.kind, Kind::Label(_)) {
                return None;
            }
            let mut said = false;
            each(&[s], &mut |s| said |= expressions(s).is_some_and(|e| mentions(e, name)));
            if !said {
                continue;
            }
            return match &s.kind {
                Kind::Expr(Ex::Assign(o, l, r)) if o == "=" && **l == Ex::Id(name.to_string()) && !mentions(r, name) => {
                    Some(r)
                }
                _ => None,
            };
        }
        match frame.parent.map(|p| &p.kind) {
            None => return None,
            Some(Kind::If(cond, ..)) => {
                for part in conjuncts(cond).into_iter().rev() {
                    for p in parts(part).into_iter().rev() {
                        if let Ex::Assign(o, l, r) = p {
                            if o == "=" && **l == Ex::Id(name.to_string()) {
                                return Some(r);
                            }
                        }
                        if !harmless(p) && mentions(p, name) {
                            return None;
                        }
                    }
                }
            }
            Some(Kind::Block(_)) => {}
            Some(_) => return None,
        }
    }
    None
}

/// The `for`'s test, from the `if` round the statement that says `count > 0` or `count != 0`, with nothing it is made
/// of set since.
fn positive(function: &Function, path: &[Frame<'_>], count: &Ex) -> Option<&'static str> {
    let mut names = Vec::new();
    visit(count, &mut |x| {
        if let Ex::Id(v) = x {
            names.push(v.clone());
        }
    });
    let unsigned = matches!(plain(count), Ex::Id(v) if function.types.get(v).is_some_and(|t| t.starts_with('u')));
    let nonzero = |e: &Ex| match e {
        Ex::Bin(op, a, b) => op == "!=" && plain(a) == plain(count) && number(b) == Some(0),
        other => plain(other) == plain(count),
    };
    let says = |e: &Ex| match e {
        Ex::Bin(op, a, b) => {
            let n = plain(count);
            op == ">" && plain(a) == n && number(b) == Some(0)
                || op == ">=" && plain(a) == n && number(b) == Some(1)
                || op == "<" && plain(b) == n && number(a) == Some(0)
                || unsigned && op == "!=" && plain(a) == n && number(b) == Some(0)
        }
        _ => false,
    };
    for frame in path.iter().rev() {
        let before: Vec<&Stmt> = frame.block[..frame.at].iter().collect();
        if names.iter().any(|v| assigned(&before).contains(v)) || before.iter().any(|s| matches!(s.kind, Kind::Label(_))) {
            return None;
        }
        match frame.parent.map(|p| &p.kind) {
            Some(Kind::If(cond, then, _)) => {
                let taken = then.as_ptr() == frame.block.as_ptr();
                let tests = |f: &dyn Fn(&Ex) -> bool| conjuncts(cond).into_iter().any(|c| parts(c).last().is_some_and(|p| f(p)));
                if taken && tests(&says) {
                    return Some("<");
                }
                if taken && tests(&nonzero) {
                    return Some("!=");
                }
            }
            Some(Kind::Block(_)) => {}
            _ => return None,
        }
    }
    None
}

/// The pair runs only for a count that is not zero, from a counter at zero, to a count nothing inside changes; the
/// `for`'s test if so.
fn counted(function: &Function, path: &[Frame<'_>], found: &Loop<'_>) -> Option<&'static str> {
    let mut steady = true;
    let mut inside = found.round.clone();
    inside.extend(found.four.iter().chain(&found.four_setup));
    let written = assigned(&inside);
    visit(&found.count, &mut |x| match x {
        Ex::Id(v) => {
            steady &= (function.locals.contains(v) || function.params.contains(v))
                && !function.addressed.contains(v)
                && !written.contains(v)
                && *v != found.counter;
        }
        Ex::Call(..) | Ex::Member(..) | Ex::Index(..) | Ex::Mem { .. } => steady = false,
        Ex::Un(o, _) if o == "*" || o == "&" => steady = false,
        _ => {}
    });
    let fine = steady
        && !function.addressed.contains(&found.counter)
        && (function.locals.contains(&found.counter) || function.params.contains(&found.counter))
        && last_set(path, &found.counter).and_then(number) == Some(0);
    positive(function, path, &found.count).filter(|_| fine)
}

/// Whether the pointer the unrolled loop stops at is the walk's start plus the count, at the walk's own stride.
fn ends_at_count(function: &Function, path: &[Frame<'_>], found: &Loop<'_>) -> bool {
    let Some((end, stride)) = &found.bound else {
        return true;
    };
    let ahead: Vec<&Ex> = found
        .four_setup
        .iter()
        .chain(&found.setup)
        .filter_map(|s| expressions(s))
        .collect();
    let value_of = |name: &str| {
        ahead
            .iter()
            .find_map(|e| match e {
                Ex::Assign(_, l, r) if **l == Ex::Id(name.to_string()) => Some(r.as_ref()),
                _ => None,
            })
            .or_else(|| last_set(path, name))
    };
    let mut end: &Ex = plain(end);
    if let Ex::Id(v) = end {
        if let Some(value) = value_of(v) {
            end = plain(value);
        }
    }
    let size = |e: &Ex| match e {
        Ex::Cast(t, _) => pointee_of(t).map_or(Some(1), element),
        Ex::Id(v) => function.types.get(v).and_then(|t| pointee_of(t)).map_or(Some(1), element),
        _ => Some(1),
    };
    let times = |e: &Ex| -> Option<i64> {
        match plain(e) {
            x if x == plain(&found.count) => Some(1),
            Ex::Bin(op, n, k) if op == "*" && plain(n) == plain(&found.count) => number(k),
            Ex::Bin(op, n, k) if op == "<<" && plain(n) == plain(&found.count) => number(k).map(|k| 1 << k),
            _ => None,
        }
    };
    // The walk starts where a set-up put it: `base`, or `base + 0`.
    let starts = |base: &Ex| {
        let mut inner = found.round.clone();
        inner.extend(found.four.iter());
        let moved = assigned(&inner);
        let mut names = Vec::new();
        visit(base, &mut |x| {
            if let Ex::Id(v) = x {
                names.push(v.clone());
            }
        });
        // (`&name` is the same address wherever it is written, whatever happens to what is there.)
        let address = matches!(plain(base), Ex::Un(amp, a) if amp == "&" && matches!(a.as_ref(), Ex::Id(_)));
        if !address && names.iter().any(|v| moved.contains(v) || function.addressed.contains(v)) {
            return false;
        }
        let zero = |e: &Ex| matches!(e, Ex::Bin(op, a, b) if op == "*" && (number(a) == Some(0) || number(b) == Some(0)) || op == "<<" && number(a) == Some(0)) || number(e) == Some(0);
        // (or a name the set-up put zero in: `t = 0 * 4; p = base + t`)
        let nil = |e: &Ex| zero(e) || matches!(plain(e), Ex::Id(v) if value_of(v).is_some_and(|x| zero(plain(x))));
        advance(function, &found.round, found.literal).keys().any(|w| {
            value_of(w).is_some_and(|at| match plain(at) {
                Ex::Bin(op, a, b) if op == "+" && nil(b) => plain(a) == plain(base),
                Ex::Un(amp, a) if amp == "&" && matches!(a.as_ref(), Ex::Index(..)) => {
                    matches!(a.as_ref(), Ex::Index(x, i) if number(i) == Some(0) && plain(x) == plain(base))
                }
                at => at == plain(base),
            })
        })
    };
    match end {
        Ex::Bin(op, a, b) if op == "+" => [(a, b), (b, a)].into_iter().any(|(n, base)| {
            times(n).zip(size(base)).is_some_and(|(k, s)| k * s == *stride / 4) && starts(base)
        }),
        Ex::Un(amp, a) if amp == "&" => match a.as_ref() {
            Ex::Index(base, n) => {
                times(n).zip(size(base)).is_some_and(|(k, s)| k * s == *stride / 4) && starts(base)
            }
            _ => false,
        },
        _ => false,
    }
}

/// `R = N & 3` where the pair's set-up says which number the remainder runs to.
fn remainder_of(path: &[Frame<'_>], found: &Loop<'_>) -> bool {
    let block = path.last().map(|f| &f.block[f.at].kind);
    let Some(Kind::If(test, then, _)) = block else {
        return false;
    };
    let chosen = match test {
        Ex::Bin(op, a, b) if op == "!=" && number(b) == Some(0) => a.as_ref(),
        other => other,
    };
    // `N`, or what N was just set to (`n = k - 1; r = (k - 1) & 3`).
    let named = match plain(&found.count) {
        Ex::Id(v) => last_set(path, v),
        _ => None,
    };
    let same = |n: &Ex| plain(n) == plain(&found.count) || named.is_some_and(|v| plain(v) == plain(n));
    let masked = |e: &Ex| matches!(plain(e), Ex::Bin(a, n, m) if a == "&" && number(m) == Some(3) && same(n));
    let value = match plain(chosen) {
        Ex::Id(r) => {
            if then.iter().any(|s| matches!(&s.kind, Kind::Expr(Ex::Assign(_, l, _)) if **l == Ex::Id(r.clone()))) {
                return false;
            }
            last_set(path, r)
        }
        other => Some(other),
    };
    value.is_some_and(masked)
}

/// The `if (n > 0)` m2c wrote round the pair, which a `for` says itself.
fn widen<'a>(function: &Function, found: &mut Loop<'a>, parent: &'a Stmt) {
    let Kind::If(cond, then, None) = &parent.kind else {
        return;
    };
    let Some(at) = then.iter().position(|s| s.start == found.start) else {
        return;
    };
    if !matches!(then.last(), Some(s) if s.end == found.end) {
        return;
    }
    let mut keep = Vec::new();
    for s in &then[..at] {
        match &s.kind {
            Kind::Expr(Ex::Assign(op, lhs, rhs)) if op == "=" && matches!(lhs.as_ref(), Ex::Id(_)) && harmless(rhs) => {
                // `r = n & 3` goes with the loop it chose.
                if !matches!(rhs.as_ref(), Ex::Bin(a, _, m) if a == "&" && number(m) == Some(3)) {
                    keep.push(s);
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
    let mut chain = parts(last);
    let test = chain.pop().expect("one part");
    let Ex::Bin(gt, n, zero) = test else {
        return;
    };
    if gt != ">" || number(zero) != Some(0) || plain(n) != plain(&found.count) {
        return;
    }
    let mut count = found.count.clone();
    let mut dropped: Vec<&Ex> = Vec::new();
    for p in &chain {
        match p {
            Ex::Assign(op, lhs, rhs) if op == "=" && plain(lhs) == plain(&count) => {
                count = (**rhs).clone();
                dropped.push(lhs);
            }
            Ex::Assign(op, lhs, rhs) if op == "=" && matches!(rhs.as_ref(), Ex::Bin(a, _, m) if a == "&" && number(m) == Some(3)) => {
                dropped.push(lhs)
            }
            _ => return,
        }
    }
    // The assignments the `for` has no place for (`r = n & 3`, a comma's `n = ..`) go: nothing after may read them.
    for s in &then[..at] {
        if let Kind::Expr(Ex::Assign(_, lhs, _)) = &s.kind {
            if !keep.iter().any(|k| k.start == s.start) {
                dropped.push(lhs);
            }
        }
    }
    let after = function.read_outside(parent.start, parent.end);
    if dropped.iter().any(|e| !matches!(e, Ex::Id(v) if (function.locals.contains(v) || function.params.contains(v)) && !after.contains(v))) {
        return;
    }
    // What moves out of the `if` now runs for a count of zero too: nothing after may read it.
    let mut moved: Vec<&Stmt> = keep.clone();
    moved.extend(found.setup.iter());
    let read = function.read_outside(parent.start, parent.end);
    // A global written there, too.
    let own = |v: &String| function.locals.contains(v) || function.params.contains(v);
    if assigned(&moved).iter().any(|v| *v != found.counter && (read.contains(v) || !own(v))) {
        return;
    }
    found.count = count;
    found.keep = keep;
    found.guard = other.cloned();
    found.start = parent.start;
    found.end = parent.end;
}

fn find_loops<'a>(function: &'a Function, path: &mut Vec<Frame<'a>>, stmts: &'a [Stmt], tail: bool, out: &mut Vec<Loop<'a>>) {
    let parent = path.last().map(|f| &f.block[f.at]);
    let mut k = 0;
    while k < stmts.len() {
        let s = &stmts[k];
        path.push(Frame { block: stmts, at: k, parent });
        if let Some(mut found) = remainder_loop(function, stmts, k, tail) {
            let test = counted(function, path, &found).filter(|_| remainder_of(path, &found) && ends_at_count(function, path, &found));
            if let Some(test) = test {
                found.test = test;
                let took_all = found.end != s.end;
                let here = assigned(&found.setup);
                found.set_ahead = found.steps.keys().all(|w| here.contains(w) || last_set(path, w).is_some());
                if let Some(p) = parent {
                    widen(function, &mut found, p);
                }
                out.push(found);
                path.pop();
                if took_all {
                    break;
                }
                k += 1;
                continue;
            }
        }
        let last = tail && k + 1 == stmts.len();
        match &s.kind {
            Kind::If(_, a, b) => {
                find_loops(function, path, a, last, out);
                if let Some(b) = b {
                    find_loops(function, path, b, last, out);
                }
            }
            Kind::Block(a) => find_loops(function, path, a, last, out),
            Kind::Do(a, _) | Kind::Other(a) => find_loops(function, path, a, false, out),
            _ => {}
        }
        path.pop();
        k += 1;
    }
}

// ---------------------------------------------------------------- the walking form

/// The statement's own text, with its following lines moved to `indent`.
fn moved_text(source: &[char], from: usize, to: usize, indent: &str) -> String {
    let line = source[..from].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
    let was: String = source[line..from].iter().take_while(|c| c.is_whitespace()).collect();
    let text: String = source[from..to].iter().collect();
    text.split('\n')
        .enumerate()
        .map(|(k, l)| match l.strip_prefix(was.as_str()) {
            Some(rest) if k > 0 => format!("{indent}{rest}"),
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether whatever is read after the pair ends as either way through it left it: a name one loop sets and the other
/// does not (the unrolled loop's own pointer, say) is not the same in the `for`.
fn left_alike(function: &Function, found: &Loop<'_>) -> bool {
    let inner: Vec<&Stmt> = found.body.iter().collect();
    let read = function.read_outside(found.start, found.end);
    let (one, many) = (assigned(&inner), assigned(&found.four));
    let (ahead, behind) = (assigned(&found.setup), assigned(&found.four_setup));
    let odd = |v: &String| {
        *v != found.counter
            && read.contains(v)
            && (one.contains(v) != many.contains(v)
                || ahead.contains(v) && !(behind.contains(v) || many.contains(v))
                || behind.contains(v) && !(ahead.contains(v) || one.contains(v)))
    };
    !one.iter().chain(&many).chain(&ahead).chain(&behind).any(odd)
}

/// Each pair as the remainder loop's own body in a `for`: the pointers walk and the temporaries stay.
fn walking(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    function: &Function,
    found: &[Loop<'_>],
) -> Option<Vec<char>> {
    let mut edits = Vec::new();
    let mut spans = Vec::new();
    for found in found {
        let body = found.body;
        let counter = found.counter.as_str();
        if found.bound.is_some() && function.read_outside(found.start, found.end).contains(counter) || !left_alike(function, found) {
            continue;
        }
        let (from, to) = (found.start, found.end);
        let line_start = clean[..opening + from].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
        let indent: String = clean[line_start..opening + from].iter().take_while(|c| c.is_whitespace()).collect();
        let outer = if found.guard.is_some() { format!("{indent}    ") } else { indent.clone() };
        let deeper = format!("{outer}    ");
        let mut new = String::new();
        if let Some(guard) = &found.guard {
            let names = Names { index: counter.to_string(), pointers: BTreeMap::new() };
            new.push_str(&format!("if ({}) {{\n{outer}", print(guard, &names)));
        }
        for s in found.keep.iter().chain(&found.setup) {
            new.push_str(&moved_text(source, opening + s.start, opening + s.end, &outer));
            new.push_str(&format!("\n{outer}"));
        }
        let names = Names { index: counter.to_string(), pointers: BTreeMap::new() };
        let count = wrap(&found.count, 8, &names);
        new.push_str(&format!("for ({counter} = 0; {counter} {} {count}; {counter}++) {{\n", found.test));
        let mut stepped = false;
        let mut whole = true;
        for s in body {
            if matches!(&s.kind, Kind::Expr(Ex::Assign(_, l, _)) if **l == Ex::Id(counter.to_string())) {
                stepped = true;
                continue;
            }
            let mut text = moved_text(source, opening + s.start, opening + s.end, &deeper);
            if found.literal {
                if let Kind::Expr(Ex::Assign(op, l, r)) = &s.kind {
                    if let (true, Ex::Id(v), Some(k)) = (op == "+=", l.as_ref(), number(r)) {
                        let size = function.types.get(v).and_then(|t| pointee_of(t)).and_then(element);
                        if let Some(size) = size.filter(|size| *size > 1 && found.steps.contains_key(v)) {
                            if k % size != 0 {
                                whole = false;
                            }
                            text = format!("{v} += {};", k / size);
                        }
                    }
                }
            }
            if stepped {
                // The counter now steps after the body: what followed the step reads one more.
                let chars: Vec<char> = text.chars().collect();
                let mut edits = Vec::new();
                for t in lex(&chars) {
                    if t.text == counter {
                        edits.push((t.start, t.end, cs(&format!("({counter} + 1)"))));
                    }
                }
                text = edit(&chars, &edits).into_iter().collect();
            }
            new.push_str(&format!("{deeper}{text}\n"));
        }
        new.push_str(&format!("{outer}}}"));
        if found.guard.is_some() {
            new.push_str(&format!("\n{indent}}}"));
        }
        if whole {
            spans.push((from, to));
            edits.push((opening + from, opening + to, cs(&new)));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let child = edit(source, &edits);
    let new_end = (end as isize + child.len() as isize - source.len() as isize) as usize;
    let text: String = child[opening..new_end].iter().collect();
    let mut full: Vec<char> = child[..opening].to_vec();
    full.extend(drop_dead(&text, &function.swept(clean, opening, &spans), &function.params).chars());
    full.extend_from_slice(&child[new_end..]);
    Some(full)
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
            let assigned = |w: &str| {
                lines.iter().any(|l| {
                    let l = l.trim_start().strip_prefix(w).map(str::trim_start);
                    l.is_some_and(|r| r.starts_with("+=") || r.starts_with("-=") || r.starts_with("= "))
                })
            };
            let steady = words(&value)
                .iter()
                .all(|w| (params.contains(*w) && !assigned(w)) || w.starts_with(|c: char| c.is_ascii_digit()));
            if !steady {
                continue;
            }
            for &k in &heads {
                let loose = ['&', '|', '^', '?', '<', '>', '=', ','].iter().any(|c| value.contains(*c));
                let value = if loose { format!("({value})") } else { value.clone() };
                for op in ["<", "!="] {
                    lines[k] = lines[k].replace(&format!("{op} {name};"), &format!("{op} {value};"));
                }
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
            // Only what is stored to: a read's signedness says how it extends.
            Effect::Set(a, _) | Effect::Op(_, a, _) => retype(a, types, names),
            Effect::Call(_) => {}
            Effect::If(_, a, b) => {
                retype_effects(a, types, names);
                retype_effects(b, types, names);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Walk,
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
        reads: Vec::new(),
        addressed: BTreeSet::new(),
        gotos: Vec::new(),
        assigned: assigned(&body.iter().collect::<Vec<_>>()),
        returns: BTreeSet::new(),
    };
    let mut spans = Vec::new();
    declaration_spans(&body, &toks, &types, &mut spans);
    for (i, t) in toks.iter().enumerate() {
        let before = if i > 0 { toks[i - 1].text.as_str() } else { "" };
        if t.text == "return" && toks.get(i + 1).is_some_and(|n| n.text == ";") {
            function.returns.insert(t.start);
        }
        if t.text == "goto" {
            function.gotos.extend(toks.get(i + 1).map(|l| l.text.clone()));
        }
        if !is_ident(&t.text) || before == "goto" || spans.iter().any(|(a, b)| t.start >= *a && t.start < *b) {
            continue;
        }
        // `&v` takes the address; `a & v` reads.
        if before == "&" && (i < 2 || !(is_ident(&toks[i - 2].text) || toks[i - 2].text == ")" || toks[i - 2].text == "]"
            || toks[i - 2].text.starts_with(|c: char| c.is_ascii_digit())))
        {
            function.addressed.insert(t.text.clone());
        }
        let writes = toks.get(i + 1).is_some_and(|n| n.text == "=") && matches!(before, ";" | "{" | "}" | "(" | "," | ":" | "");
        if !writes {
            function.reads.push((t.start, t.text.clone()));
        }
    }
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
    find_loops(&function, &mut Vec::new(), &function.body, true, &mut found);
    if found.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for form in [Form::Locals, Form::Floats, Form::Casts, Form::Walk] {
        let child = match form {
            Form::Walk => walking(source, &part.clean, part.opening, part.end, &function, &found),
            _ => rewrite(source, &part.clean, part.opening, part.end, &function, &found, form),
        };
        let Some(child) = child else {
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
    let fresh_index = fresh("i", &mut taken);
    let mut pointers: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut floats: Vec<String> = Vec::new();
    let mut edits = Vec::new();
    let mut spans = Vec::new();
    let mut rounds = Vec::new();
    for found in found {
        let (from, to) = (found.start, found.end);
        let read = function.read_outside(from, to);
        // The counter and the walking pointers are gone from this form, so nothing else may read them.
        // (A pointer an outer loop carries from pair to pair is not set on the way in: it keeps walking.) A counter
        // read later stays the index, and ends at the count as it did; where the unrolled loop counted by a pointer
        // it ended at the remainder instead.
        let kept = read.contains(&found.counter);
        if !found.set_ahead || kept && found.bound.is_some() || found.steps.keys().any(|v| read.contains(v)) {
            continue;
        }
        // A variable read anywhere outside what goes is an output of the loop, and so is one a round reads before it
        // sets it.
        let mut outputs: BTreeSet<String> = function
            .uses
            .iter()
            .filter(|(at, v)| (*at < from || *at >= to) && *v != found.counter && !found.steps.contains_key(v))
            .map(|(_, v)| v.clone())
            .collect();
        // What the body reads before it writes goes from round to round; set once ahead of the loop, it cannot be
        // put back into the body.
        let unit: Vec<&Stmt> = found.body.iter().collect();
        let mut passed = carried(&unit);
        passed.retain(|v| *v != found.counter && !found.steps.contains_key(v));
        let ahead = assigned(&found.setup);
        if passed.iter().any(|v| ahead.contains(v)) || !repeatable(function, found) || !left_alike(function, found) {
            continue;
        }
        outputs.extend(passed);
        let mut eval = Eval {
            function,
            values: HashMap::new(),
            outputs: &outputs,
            steps: &found.steps,
            counter: &found.counter,
            stepped: false,
            effects: Vec::new(),
            stale: BTreeSet::new(),
            literal: found.literal,
        };
        // A pointer set up ahead of the pair walks from where it stands.
        for (name, step) in &found.steps {
            let ty = eval.pointee(name);
            eval.values.insert(name.clone(), Ex::Addr { base: Box::new(Ex::Id(name.clone())), off: 0, step: *step, ty });
        }
        // The walk's set-up assigns each pointer before the round uses it.
        if found.round.iter().any(|s| eval.run(std::slice::from_ref(*s)).is_none()) || eval.effects.is_empty() {
            continue;
        }
        rounds.push((found, eval.effects, kept));
    }
    let plain_names = Names { index: fresh_index.clone(), pointers: BTreeMap::new() };
    let mut unsigned: BTreeMap<(String, i64), String> = BTreeMap::new();
    for (_, effects, _) in &rounds {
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
    for (found, mut effects, kept) in rounds {
        let index = if kept { found.counter.clone() } else { fresh_index.clone() };
        let span = (opening + found.start, opening + found.end);
        spans.push((found.start, found.end));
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
                    // (A parameter assigned or addressed anywhere may not hold at the top what it holds at the loop.)
                    Ex::Id(v) => {
                        function.params.contains(v) && !function.addressed.contains(v) && !function.assigned.contains(v)
                    }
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
        for s in &found.keep {
            let kept: String = source[opening + s.start..opening + s.end].iter().collect();
            new.push_str(&format!("{kept}\n{inner}"));
        }
        let count = wrap(&found.count, 8, &names);
        new.push_str(&format!("for ({index} = 0; {index} {} {count}; {index}++) {{\n", found.test));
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
    if edits.iter().any(|(_, _, new)| {
        lex(new).iter().any(|t| t.text == fresh_index)
    }) {
        decls.push_str(&format!("\n    s32 {fresh_index};"));
    }
    for f in &floats {
        decls.push_str(&format!("\n    f32 {f};"));
    }
    edits.push((opening + 1, opening + 1, cs(&decls)));
    let child = edit(source, &edits);
    let grown = child.len() as isize - source.len() as isize;
    let new_end = (end as isize + grown) as usize;
    let body: String = child[opening..new_end].iter().collect();
    let body = drop_dead(&body, &function.swept(clean, opening, &spans), &function.params);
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
                M2C_FIELD(var_a0, u8 *, 1) = (u8) (M2C_FIELD(var_a0, u8 *, 1) & 0xF);
                M2C_FIELD(var_a0, u8 *, 2) = (u8) (M2C_FIELD(var_a0, u8 *, 2) & 0xF);
                M2C_FIELD(var_a0, u8 *, 3) = (u8) (M2C_FIELD(var_a0, u8 *, 3) & 0xF);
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
            do {
                temp_fv0 = M2C_FIELD(var_v1, f32 *, 0);
                var_a2 += 4;
                var_v1 += 0x10;
            } while (var_a2 != count);
        }
    }
    *out = var_fs0 + var_fp;
}
";

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    fn child(src: &str) -> String {
        run(src, "f").join("\n---\n")
    }

    /// A copy loop as IDO unrolls it: pointers set up ahead of the pair, the label first inside the `do`.
    const COPY: &str = "void f(s32 count, u8 *to, u8 *from) {
    s32 temp_t0;
    s32 var_v0;
    u8 *var_a0;
    u8 *var_a1;
    u8 temp_t1;

    var_a0 = to;
    var_a1 = from;
    var_v0 = 0;
    if (count > 0) {
        temp_t0 = count & 3;
        if (temp_t0 != 0) {
            do {
                temp_t1 = *var_a1;
                var_v0 += 1;
                var_a1 += 1;
                var_a0 += 1;
                M2C_FIELD(var_a0, u8 *, -1) = temp_t1;
            } while (temp_t0 != var_v0);
            if (var_v0 != count) {
                goto loop_4;
            }
        } else {
            do {
loop_4:
                var_v0 += 4;
                M2C_FIELD(var_a0, u8 *, 0) = (u8) M2C_FIELD(var_a1, u8 *, 0);
                var_a0 += 4;
                M2C_FIELD(var_a0, u8 *, -3) = (u8) M2C_FIELD(var_a1, u8 *, 1);
                M2C_FIELD(var_a0, u8 *, -2) = (u8) M2C_FIELD(var_a1, u8 *, 2);
                var_a1 += 4;
                M2C_FIELD(var_a0, u8 *, -1) = (u8) M2C_FIELD(var_a1, u8 *, -1);
            } while (var_v0 != count);
        }
    }
}
";

    #[test]
    fn keeps_the_walking_pointers_in_one_child_and_indexes_them_in_another() {
        let all = child(COPY);
        let children = run(COPY, "f");
        let walk = children.last().unwrap();
        assert!(walk.contains("for (var_v0 = 0; var_v0 < count; var_v0++) {\n        temp_t1 = *var_a1;\n        var_a1 += 1;\n        var_a0 += 1;\n        M2C_FIELD(var_a0, u8 *, -1) = temp_t1;\n    }"), "{all}");
        assert!(!walk.contains("goto") && !walk.contains("if (count > 0)"), "{all}");
        assert!(children[0].contains("((u8 *) var_a0)[i] = ((u8 *) var_a1)[i];"), "{all}");
    }

    #[test]
    fn a_pointer_read_after_the_loop_keeps_walking() {
        let src = COPY.replace("        }\n    }\n}\n", "        }\n    }\n    *var_a0 = 0;\n}\n");
        let children = run(&src, "f");
        assert_eq!(children.len(), 1, "{children:?}");
        assert!(children[0].contains("var_a0 += 1;") && children[0].contains("*var_a0 = 0;"), "{}", children[0]);
    }

    #[test]
    fn typed_pointers_step_by_elements() {
        let src = COPY.replace("u8 *var_a0;\n    u8 *var_a1;\n    u8 temp_t1;", "f32 *var_a0;\n    f32 *var_a1;\n    f32 temp_t1;")
            .replace("u8 *to, u8 *from", "f32 *to, f32 *from")
            .replace("M2C_FIELD(var_a0, u8 *, -1)", "var_a0[-1]")
            .replace("M2C_FIELD(var_a0, u8 *, 0) = (u8) M2C_FIELD(var_a1, u8 *, 0)", "var_a0[0] = var_a1[0]")
            .replace("M2C_FIELD(var_a0, u8 *, -3) = (u8) M2C_FIELD(var_a1, u8 *, 1)", "var_a0[-3] = var_a1[1]")
            .replace("M2C_FIELD(var_a0, u8 *, -2) = (u8) M2C_FIELD(var_a1, u8 *, 2)", "var_a0[-2] = var_a1[2]")
            .replace("M2C_FIELD(var_a0, u8 *, -1) = (u8) M2C_FIELD(var_a1, u8 *, -1)", "var_a0[-1] = var_a1[-1]");
        let all = child(&src);
        assert!(all.contains("((f32 *) var_a0)[i] = ((f32 *) var_a1)[i];"), "{all}");
        assert!(!all.contains("i * "), "{all}");
    }

    #[test]
    fn a_step_m2c_counted_in_bytes_is_told_by_the_unrolled_loop() {
        // `s32 *p; p += 4;` for one word, the unrolled loop moving a byte pointer by 16.
        let src = "void f(s32 count, s32 to, s32 value) {
    s32 temp_t0;
    s32 var_v0;
    s32 *var_v1;
    u8 *var_v1_2;

    var_v0 = 0;
    if (count > 0) {
        temp_t0 = count & 3;
        if (temp_t0 != 0) {
            var_v1 = to + (0 * 4);
            do {
                var_v0 += 1;
                *var_v1 = value;
                var_v1 += 4;
            } while (temp_t0 != var_v0);
            if (var_v0 != count) {
                goto block_5;
            }
        } else {
block_5:
            var_v1_2 = to + (var_v0 * 4);
            do {
                var_v1_2 += 0x10;
                M2C_FIELD(var_v1_2, s32 *, -0x10) = value;
                M2C_FIELD(var_v1_2, s32 *, -0xC) = value;
                M2C_FIELD(var_v1_2, s32 *, -8) = value;
                M2C_FIELD(var_v1_2, s32 *, -4) = value;
            } while (var_v1_2 != ((count * 4) + to));
        }
    }
}
";
        let children = run(src, "f");
        assert!(children[0].contains("[i] = value;") && !children[0].contains("i * "), "{}", children[0]);
        let walk = children.last().unwrap();
        assert!(walk.contains("*var_v1 = value;\n        var_v1 += 1;"), "{walk}");
    }

    #[test]
    fn a_pointer_an_outer_loop_carries_keeps_walking() {
        let src = COPY
            .replace("    var_v0 = 0;\n    if (count > 0) {", "    do {\n    var_v0 = 0;\n    if (count > 0) {")
            .replace("        }\n    }\n}\n", "        }\n    }\n    rows -= 1;\n    } while (rows != 0);\n}\n")
            .replace("u8 *to, u8 *from", "u8 *to, u8 *from, s32 rows");
        let children = run(&src, "f");
        assert_eq!(children.len(), 1, "{src}\n{children:?}");
        assert!(children[0].contains("var_a0 += 1;"), "{}", children[0]);
    }

    #[test]
    fn nothing_moves_out_of_the_count_test_that_more_than_the_loop_sees() {
        let src = COPY.replace("        temp_t0 = count & 3;\n", "        D_80000000 = 1;\n        temp_t0 = count & 3;\n");
        for child in run(&src, "f") {
            assert!(child.contains("if (count > 0) {"), "{child}");
        }
    }

    #[test]
    fn a_counter_read_later_stays_the_index() {
        let src = COPY.replace("        }\n    }\n}\n", "        }\n    }\n    g(var_v0);\n}\n");
        let first = run(&src, "f").remove(0);
        assert!(first.contains("for (var_v0 = 0; var_v0 < count; var_v0++) {"), "{first}");
        assert!(first.contains("((u8 *) var_a0)[var_v0] = ((u8 *) var_a1)[var_v0];") && !first.contains("s32 i;"), "{first}");
    }

    #[test]
    fn a_value_set_before_the_loop_and_changed_in_it_is_not_put_back_into_the_body() {
        // A shifting word: set up once, shifted at the end of each round.
        let src = COPY
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    u32 var_t6;\n")
            .replace("        if (temp_t0 != 0) {\n", "        if (temp_t0 != 0) {\n            var_t6 = 5;\n")
            .replace("                M2C_FIELD(var_a0, u8 *, -1) = temp_t1;\n", "                M2C_FIELD(var_a0, u8 *, -1) = var_t6;\n                var_t6 = var_t6 >> 1;\n");
        let children = run(&src, "f");
        assert_eq!(children.len(), 1, "{src}\n{children:?}");
        assert!(children[0].contains("var_t6 = 5;\n") && children[0].contains("var_t6 = var_t6 >> 1;"), "{}", children[0]);
    }

    #[test]
    fn a_load_ahead_of_the_loop_stays_ahead_of_it() {
        // The first byte, read once: the loop may write over it.
        let src = COPY
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    u8 var_t6;\n")
            .replace("        if (temp_t0 != 0) {\n", "        if (temp_t0 != 0) {\n            var_t6 = *to;\n")
            .replace("                M2C_FIELD(var_a0, u8 *, -1) = temp_t1;\n", "                M2C_FIELD(var_a0, u8 *, -1) = var_t6;\n");
        let children = run(&src, "f");
        assert_eq!(children.len(), 1, "{src}\n{children:?}");
        assert!(children[0].contains("var_t6 = *to;\n"), "{}", children[0]);
    }

    #[test]
    fn a_stack_slot_that_is_only_written_stays() {
        let src = COPY
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    s8 sp1;\n    s8 buffer;\n")
            .replace("var_a0 = to;\n", "var_a0 = to;\n    sp1 = 3;\n    buffer = 4;\n    g(&sp0);\n");
        for child in run(&src, "f") {
            assert!(child.contains("sp1 = 3;") && child.contains("buffer = 4;"), "{child}");
        }
    }

    #[test]
    fn a_parameter_set_on_the_way_gets_no_pointer_local_at_the_top() {
        let src = COPY
            .replace("u8 *to, u8 *from", "s32 to, u8 *from")
            .replace("var_a0 = to;\n", "to += 8;\n    var_a0 = to;\n")
            .replace("    u8 *var_a0;\n", "    s32 var_a0;\n");
        for child in run(&src, "f") {
            assert!(!child.contains("= (u8 *) to;\n    s32"), "{child}");
        }
    }

    #[test]
    fn a_count_with_a_mask_keeps_its_parentheses() {
        let src = COPY
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    s32 temp_t6;\n")
            .replace("var_v0 = 0;\n", "var_v0 = 0;\n    temp_t6 = count & 0xFF;\n")
            .replace("if (count > 0) {", "if (temp_t6 > 0) {")
            .replace("count & 3", "temp_t6 & 3")
            .replace("var_v0 != count", "var_v0 != temp_t6");
        for child in run(&src, "f") {
            assert!(!child.contains("< count & 0xFF"), "{child}");
        }
        assert!(!run(&src, "f").is_empty(), "{src}");
        // the mask is the count the comma form sets
        let comma = COPY.replace("if (count > 0) {\n        temp_t0 = count & 3;", "if ((count = count & 0xFF, temp_t0 = count & 3, count > 0)) {");
        for child in run(&comma, "f") {
            assert!(child.contains("< (count & 0xFF);"), "{child}");
        }
        assert!(!run(&comma, "f").is_empty(), "{comma}");
    }

    #[test]
    fn four_stores_of_another_width_are_not_the_same_loop() {
        let src = COPY.replace("M2C_FIELD(var_a0, u8 *, 0) =", "M2C_FIELD(var_a0, s32 *, 0) =");
        assert!(run(&src, "f").is_empty(), "{}", child(&src));
    }

    #[test]
    fn a_count_or_remainder_read_later_keeps_the_test_round_the_loop() {
        let src = COPY.replace("        }\n    }\n}\n", "        }\n    }\n    g(temp_t0);\n}\n");
        for child in run(&src, "f") {
            assert!(child.contains("temp_t0 = count & 3;") && child.contains("if (count > 0) {"), "{child}");
        }
    }

    #[test]
    fn a_signed_count_only_known_not_zero_keeps_not_equal() {
        let src = COPY.replace("if (count > 0) {", "if (count != 0) {");
        let all = run(&src, "f");
        assert!(!all.is_empty(), "{src}");
        for child in all {
            assert!(child.contains("!= count;") && !child.contains("< count;"), "{child}");
        }
    }

    #[test]
    fn a_pointer_bound_from_an_address_ends_at_the_count() {
        let src = "void f(s32 count) {
    s32 var_v1;
    s32 temp_a0;
    s8 *var_s0;
    s8 *var_s0_2;

    var_v1 = 0;
    if (count > 0) {
        temp_a0 = count & 3;
        if (temp_a0 != 0) {
            var_s0 = &D_80000000;
            do {
                var_v1 += 1;
                *var_s0 = -1;
                var_s0 += 1;
            } while (temp_a0 != var_v1);
            if (var_v1 != count) {
                goto loop_6;
            }
        } else {
loop_6:
            var_s0_2 = &(&D_80000000)[var_v1];
            do {
                var_s0_2 += 4;
                M2C_FIELD(var_s0_2, s8 *, -1) = -1;
                M2C_FIELD(var_s0_2, s8 *, -2) = -1;
                M2C_FIELD(var_s0_2, s8 *, -3) = -1;
                M2C_FIELD(var_s0_2, s8 *, -4) = -1;
            } while (var_s0_2 != &(&D_80000000)[count]);
        }
    }
}
";
        assert!(!run(src, "f").is_empty());
        let off = src.replace("[count]);", "[count + 1]);");
        assert!(run(&off, "f").is_empty(), "{}", child(&off));
    }

    #[test]
    fn an_address_in_the_set_up_is_not_a_read_of_memory() {
        let src = COPY.replace("var_a0 = to;", "var_a0 = &D_80000000;");
        assert!(run(&src, "f").iter().any(|c| c.contains("for (i = 0; i < count; i++)")), "{}", child(&src));
    }

    #[test]
    fn a_return_after_the_goto_is_an_else_at_the_end_of_the_function() {
        let src = COPY
            .replace("                goto loop_4;\n            }\n        } else {\n            do {", "                goto loop_4;\n            }\n            return;\n        }\n            do {");
        let src = src.replace("} while (var_v0 != count);\n        }\n", "} while (var_v0 != count);\n");
        assert_eq!(run(&src, "f").len(), run(COPY, "f").len(), "{}", child(&src));
        let after = src.replace("!= count);\n    }\n}\n", "!= count);\n    }\n    g();\n}\n");
        assert_ne!(after, src);
        assert!(run(&after, "f").is_empty(), "{}", child(&after));
    }

    #[test]
    fn a_label_ahead_of_the_do_or_of_its_set_up_reads_the_same() {
        let ahead = COPY.replace("            do {\nloop_4:\n", "loop_4:\n            do {\n");
        assert_eq!(run(&ahead, "f"), run(COPY, "f"));
    }

    #[test]
    fn refuses_what_it_cannot_show_to_be_the_same() {
        for (from, to) in [
            // no `count > 0` round the pair
            ("if (count > 0) {", "if (count != 7) {"),
            // the counter does not start at zero
            ("var_v0 = 0;\n", "var_v0 = 1;\n"),
            // not the remainder of the count
            ("count & 3", "count & 7"),
            // the count changes inside
            ("temp_t1 = *var_a1;", "temp_t1 = *var_a1;\n                count -= 1;"),
            // the unrolled loop does not stop at the count
            ("} while (var_v0 != count);", "} while (var_v0 != temp_t0);"),
            // the pointer does not move four times as far
            ("var_a1 += 4;", "var_a1 += 8;"),
            // not four stores a round
            ("                M2C_FIELD(var_a0, u8 *, -2) = (u8) M2C_FIELD(var_a1, u8 *, 2);\n", ""),
            // something else jumps to the label
            ("var_a0 = to;", "var_a0 = to;\n    if (count == 9) {\n        goto loop_4;\n    }"),
            // something runs between the remainder and the exit test
            ("} while (temp_t0 != var_v0);", "} while (temp_t0 != var_v0);\n            count = 0;"),
            // the address of the counter is taken
            ("var_a0 = to;", "var_a0 = to;\n    g(&var_v0);"),
        ] {
            let src = COPY.replace(from, to);
            assert_ne!(src, COPY, "{from}");
            assert!(run(&src, "f").is_empty(), "{to}: {}", child(&src));
        }
    }

    #[test]
    fn an_unrolled_loop_may_stop_at_a_pointer_of_its_own() {
        let src = COPY
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    u8 *var_a2;\n")
            .replace("        } else {\n            do {\nloop_4:\n                var_v0 += 4;\n", "        } else {\nloop_4:\n            var_a2 = to + var_v0;\n            do {\n")
            .replace("                M2C_FIELD(var_a0, u8 *, 0) =", "                M2C_FIELD(var_a2, u8 *, 0) =")
            .replace("                var_a0 += 4;\n", "                var_a2 += 4;\n")
            .replace("M2C_FIELD(var_a0, u8 *, -3)", "M2C_FIELD(var_a2, u8 *, -3)")
            .replace("M2C_FIELD(var_a0, u8 *, -2)", "M2C_FIELD(var_a2, u8 *, -2)")
            .replace("M2C_FIELD(var_a0, u8 *, -1) = (u8) M2C_FIELD(var_a1, u8 *, -1)", "M2C_FIELD(var_a2, u8 *, -1) = (u8) M2C_FIELD(var_a1, u8 *, -1)")
            .replace("} while (var_v0 != count);", "} while (var_a2 != (count + to));");
        assert_eq!(run(&src, "f").len(), 2, "{src}\n{}", child(&src));
        // short of the count, or at another stride
        for end in ["(count - 1 + to)", "((count * 2) + to)", "(count + from2)"] {
            let other = src.replace("(count + to)", end);
            assert!(run(&other, "f").is_empty(), "{end}: {}", child(&other));
        }
    }

    #[test]
    fn a_load_is_not_moved_past_a_store() {
        // Each round swaps two bytes: the value read first is written after the other store.
        let src = COPY
            .replace("temp_t1 = *var_a1;\n", "temp_t1 = *var_a1;\n                *var_a1 = 0;\n")
            .replace("M2C_FIELD(var_a0, u8 *, 0) = (u8) M2C_FIELD(var_a1, u8 *, 0);\n", "M2C_FIELD(var_a0, u8 *, 0) = (u8) M2C_FIELD(var_a1, u8 *, 0);\n                *var_a1 = 0;\n                *var_a1 = 0;\n                *var_a1 = 0;\n                *var_a1 = 0;\n");
        let children = run(&src, "f");
        assert_eq!(children.len(), 1, "{children:?}");
        assert!(children[0].contains("temp_t1 = *var_a1;"), "{}", children[0]);
    }

    #[test]
    fn a_temporary_keeps_its_declared_width() {
        let src = COPY
            .replace("temp_t1 = *var_a1;", "temp_t1 = *var_a1 + 200;\n                var_sum += temp_t1;")
            .replace("    u8 temp_t1;\n", "    u8 temp_t1;\n    s32 var_sum;\n")
            .replace("var_v0 = 0;\n", "var_v0 = 0;\n    var_sum = 0;\n")
            .replace("        }\n    }\n}\n", "        }\n    }\n    g(var_sum);\n}\n")
            .replace("                var_v0 += 4;\n", "                var_v0 += 4;\n                var_sum += M2C_FIELD(var_a1, u8 *, 0);\n");
        let first = run(&src, "f").remove(0);
        assert!(first.contains("var_sum += (u8) (((u8 *) var_a1)[i] + 200);"), "{first}");
    }

    #[test]
    fn nothing_without_the_shape() {
        assert!(run("void f(s32 n) {\nl:\n    if (n--) goto l;\n}\n", "f").is_empty());
    }
}
