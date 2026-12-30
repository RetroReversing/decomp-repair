//! A syntax tree for the C that m2c and agents write: one function's body with the declarations around it, read from
//! tokens and printed back. `typed_record_loops` rewrites loops and memory accesses on it. What isn't in the subset
//! (statement macros, K&R definitions, bit-fields) ends the reading with `None`, so a caller leaves that function alone.
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Eq, Debug, PartialOrd, Ord, Hash, Default)]
pub struct Ty {
    /// The base type as written: `s32`, `unsigned char`, `struct Foo`, with its qualifiers in `quals`.
    pub base: String,
    pub quals: String,
    pub ptr: usize,
    /// Array lengths, -1 when unknown.
    pub dims: Vec<i64>,
    /// The parameter list of a function or, with `ptr`, of a function pointer.
    pub func: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum E {
    /// The value and its spelling.
    Num(i64, String),
    Flt(String),
    Str(String),
    Id(String),
    Un(&'static str, Box<E>),
    Post(&'static str, Box<E>),
    Bin(&'static str, Box<E>, Box<E>),
    /// `=`, `+=`, ...
    Asg(&'static str, Box<E>, Box<E>),
    Tern(Box<E>, Box<E>, Box<E>),
    Call(Box<E>, Vec<E>),
    Index(Box<E>, Box<E>),
    /// `.member` or, when true, `->member`.
    Mem(Box<E>, String, bool),
    Cast(Ty, Box<E>),
    SizeOf(Ty),
    Comma(Box<E>, Box<E>),
    Init(Vec<E>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Var {
    pub ty: Ty,
    pub name: String,
    pub init: Option<E>,
    /// `static`, `register`, or nothing.
    pub storage: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum S {
    Expr(E),
    Decl(Vec<Var>),
    If(E, Vec<S>, Vec<S>),
    /// `while (1)`: what every loop is while it is analysed.
    Loop(Vec<S>),
    While(E, Vec<S>),
    Do(Vec<S>, E),
    For(Option<E>, Option<E>, Option<E>, Vec<S>),
    Switch(E, Vec<S>),
    Case(E),
    Default,
    Label(String),
    Goto(String),
    Break,
    Continue,
    Return(Option<E>),
    Block(Vec<S>),
    /// A record declared inside the function.
    Raw(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Member {
    pub name: String,
    pub ty: Ty,
    pub at: i64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Record {
    pub members: Vec<Member>,
    pub size: i64,
    pub align: i64,
}

/// One declaration above the function: the span of its text and what it declares.
#[derive(Clone, Debug)]
pub struct Top {
    pub start: usize,
    pub end: usize,
    pub vars: Vec<Var>,
    pub is_extern: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub records: BTreeMap<String, Record>,
    pub typedefs: BTreeMap<String, Ty>,
    /// What the header declares.
    pub given: BTreeMap<String, Ty>,
    /// Every name declared above, with its type.
    pub globals: BTreeMap<String, Ty>,
    pub tops: Vec<Top>,
    /// Records declared inside the function.
    pub local: Vec<String>,
    /// Records without a tag, by the name they get here, declared with it.
    pub unnamed: BTreeMap<String, String>,
    /// The file's macros that read a place (`#define S32(p, k) (*(s32 *)((u8 *)(p) + (k)))`): parameters and body.
    pub places: BTreeMap<String, (Vec<String>, String)>,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub start: usize,
    pub end: usize,
    pub ret: Ty,
    pub storage: String,
    pub name: String,
    pub params: Vec<Var>,
    pub void_params: bool,
    pub body: Vec<S>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum T {
    Id(String),
    Num(String),
    Str(String),
    P(&'static str),
}

const PUNCT: &[&str] = &[
    "<<=", ">>=", "...", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "{", "}",
    "(", ")", "[", "]", ";", ",", ":", "?", "~", "!", "+", "-", "*", "/", "%", "<", ">", "&", "|", "^", "=", ".",
];

/// Tokens with their position. Comments and preprocessor lines are skipped.
pub fn lex(text: &[char]) -> Option<Vec<(T, usize, usize)>> {
    crate::pyre::charge(text.len() as u64);
    let mut out = vec![];
    let n = text.len();
    let mut i = 0;
    let mut fresh = true;
    while i < n {
        let c = text[i];
        if c == '\n' {
            fresh = true;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '#' && fresh {
            while i < n && text[i] != '\n' {
                i += if text[i] == '\\' { 2 } else { 1 };
            }
        } else if c == '/' && text.get(i + 1) == Some(&'/') {
            while i < n && text[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && text.get(i + 1) == Some(&'*') {
            i += 2;
            while i < n && !(text[i] == '*' && text.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < n && (text[i].is_ascii_alphanumeric() || text[i] == '_') {
                i += 1;
            }
            out.push((T::Id(text[start..i].iter().collect()), start, i));
            fresh = false;
        } else if c.is_ascii_digit() || (c == '.' && text.get(i + 1).map_or(false, |d| d.is_ascii_digit())) {
            let start = i;
            let hex = c == '0' && matches!(text.get(i + 1), Some('x' | 'X'));
            while i < n && (text[i].is_ascii_alphanumeric() || text[i] == '.' || (!hex && matches!(text[i], '+' | '-') && matches!(text[i - 1], 'e' | 'E'))) {
                i += 1;
            }
            out.push((T::Num(text[start..i].iter().collect()), start, i));
            fresh = false;
        } else if c == '"' || c == '\'' {
            let start = i;
            i += 1;
            while i < n && text[i] != c {
                i += if text[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
            out.push((T::Str(text.get(start..i)?.iter().collect()), start, i));
            fresh = false;
        } else {
            let p = PUNCT.iter().find(|p| p.chars().enumerate().all(|(k, x)| text.get(i + k) == Some(&x)))?;
            out.push((T::P(p), i, i + p.len()));
            i += p.len();
            fresh = false;
        }
    }
    Some(out)
}

pub fn number(t: &str) -> Option<i64> {
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(h, 16).ok();
    }
    if t.len() > 1 && t.starts_with('0') {
        return i64::from_str_radix(t, 8).ok();
    }
    t.parse().ok()
}

const BASIC: &[(&str, i64)] = &[
    ("s8", 1), ("u8", 1), ("char", 1), ("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("int", 4), ("long", 4), ("f32", 4), ("float", 4),
    ("f64", 8), ("double", 8), ("s64", 8), ("u64", 8), ("void", 1), ("unsigned", 4), ("signed", 4), ("M2C_UNK", 4), ("M2C_UNK8", 1), ("M2C_UNK16", 2),
    ("M2C_UNK32", 4), ("vu8", 1), ("vs8", 1), ("vu16", 2), ("vs16", 2), ("vu32", 4), ("vs32", 4), ("size_t", 4), ("uintptr_t", 4),
    ("unsigned char", 1), ("signed char", 1), ("unsigned short", 2), ("signed short", 2), ("unsigned int", 4), ("signed int", 4), ("unsigned long", 4),
    ("signed long", 4), ("short int", 2), ("long int", 4), ("unsigned short int", 2), ("unsigned long int", 4), ("long long", 8), ("unsigned long long", 8),
    ("signed long long", 8),
];

impl Ty {
    pub fn of(base: &str) -> Ty {
        Ty { base: base.into(), ..Ty::default() }
    }
    pub fn to(base: &str) -> Ty {
        Ty { base: base.into(), ptr: 1, ..Ty::default() }
    }
    pub fn is_ptr(&self) -> bool {
        self.dims.is_empty() && self.ptr > 0
    }
    /// What an array of this or a pointer to this holds.
    pub fn inner(&self) -> Option<Ty> {
        let mut t = self.clone();
        if !t.dims.is_empty() {
            t.dims.remove(0);
        } else if t.ptr > 0 {
            t.ptr -= 1;
        } else {
            return None;
        }
        Some(t)
    }
    pub fn pointer(&self) -> Ty {
        let mut t = self.clone();
        t.ptr += 1;
        t.dims.clear();
        t
    }
    pub fn is_float(&self) -> bool {
        self.ptr == 0 && self.dims.is_empty() && matches!(self.base.as_str(), "f32" | "f64" | "float" | "double")
    }
    /// The declaration of `name` with this type.
    pub fn declare(&self, name: &str) -> String {
        let q = if self.quals.is_empty() { String::new() } else { format!("{} ", self.quals) };
        let stars = "*".repeat(self.ptr);
        let dims: String = self.dims.iter().map(|d| if *d < 0 { "[]".to_string() } else { format!("[{d}]") }).collect();
        match &self.func {
            Some(p) if self.ptr > 0 => format!("{q}{} ({stars}{name}{dims}){p}", self.base),
            Some(p) => format!("{q}{} {name}{p}", self.base),
            None if name.is_empty() && self.ptr == 0 => format!("{q}{}{dims}", self.base),
            None => format!("{q}{} {stars}{name}{dims}", self.base),
        }
    }
}

impl Unit {
    pub fn is_type(&self, w: &str) -> bool {
        matches!(w, "struct" | "union" | "enum" | "const" | "volatile" | "__typeof__") || BASIC.iter().any(|b| b.0 == w) || self.typedefs.contains_key(w)
    }
    /// The type with typedefs of plain types taken away.
    pub fn plain(&self, t: &Ty) -> Ty {
        let mut t = t.clone();
        for _ in 0..8 {
            if BASIC.iter().any(|b| b.0 == t.base) {
                break;
            }
            let Some(d) = self.typedefs.get(&t.base) else { break };
            if d.base == t.base {
                break;
            }
            if t.func.is_some() && d.func.is_some() {
                break;
            }
            let mut dims = t.dims.clone();
            dims.extend(&d.dims);
            t = Ty { base: d.base.clone(), quals: t.quals.clone(), ptr: t.ptr + d.ptr, dims, func: t.func.clone().or(d.func.clone()) };
        }
        let short = match t.base.as_str() {
            "unsigned char" | "vu8" => "u8",
            "signed char" | "char" | "vs8" | "M2C_UNK8" => "s8",
            "unsigned short" | "unsigned short int" | "vu16" => "u16",
            "short" | "signed short" | "short int" | "vs16" | "M2C_UNK16" => "s16",
            "unsigned" | "unsigned int" | "unsigned long" | "unsigned long int" | "vu32" | "size_t" | "uintptr_t" => "u32",
            "int" | "long" | "signed" | "signed int" | "signed long" | "long int" | "vs32" | "M2C_UNK" | "M2C_UNK32" => "s32",
            "float" => "f32",
            "double" => "f64",
            _ => return t,
        };
        if t.base.starts_with('v') && t.quals.is_empty() {
            t.quals = "volatile".into();
        }
        t.base = short.into();
        t
    }
    pub fn size(&self, t: &Ty) -> Option<i64> {
        let t = self.plain(t);
        let mut one = if t.ptr > 0 {
            4
        } else if t.func.is_some() {
            1
        } else if let Some(b) = BASIC.iter().find(|b| b.0 == t.base) {
            b.1
        } else {
            self.records.get(&t.base).map(|r| r.size).filter(|s| *s > 0)?
        };
        for d in &t.dims {
            one *= (*d).max(0);
        }
        Some(one)
    }
    fn align(&self, t: &Ty) -> i64 {
        let t = self.plain(t);
        if t.ptr > 0 {
            return 4;
        }
        if let Some(r) = self.records.get(&t.base) {
            return r.align;
        }
        BASIC.iter().find(|b| b.0 == t.base).map_or(4, |b| b.1)
    }
    pub fn record(&self, t: &Ty) -> Option<&Record> {
        let t = self.plain(t);
        (t.ptr == 0 && t.dims.is_empty()).then(|| self.records.get(&t.base)).flatten()
    }
}

pub struct Parser<'a> {
    pub t: &'a [(T, usize, usize)],
    pub i: usize,
    pub unit: Unit,
    /// Statements left to read: a function this long isn't worth the time.
    pub left: usize,
}

fn unop(p: &str) -> Option<&'static str> {
    ["-", "+", "!", "~", "*", "&", "++", "--"].into_iter().find(|x| *x == p)
}

fn level(op: &str) -> usize {
    match op {
        "*" | "/" | "%" => 10,
        "+" | "-" => 9,
        "<<" | ">>" => 8,
        "<" | ">" | "<=" | ">=" => 7,
        "==" | "!=" => 6,
        "&" => 5,
        "^" => 4,
        "|" => 3,
        "&&" => 2,
        "||" => 1,
        _ => 0,
    }
}

impl<'a> Parser<'a> {
    pub fn new(t: &'a [(T, usize, usize)], unit: Unit) -> Self {
        Parser { t, i: 0, unit, left: 6000 }
    }
    fn peek(&self) -> Option<&T> {
        self.t.get(self.i).map(|x| &x.0)
    }
    fn at(&self, k: usize) -> Option<&T> {
        self.t.get(self.i + k).map(|x| &x.0)
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Some(T::P(x)) if *x == p)
    }
    fn is_at(&self, k: usize, p: &str) -> bool {
        matches!(self.at(k), Some(T::P(x)) if *x == p)
    }
    fn eat(&mut self, p: &str) -> bool {
        let y = self.is(p);
        self.i += y as usize;
        y
    }
    fn need(&mut self, p: &str) -> Option<()> {
        self.eat(p).then_some(())
    }
    fn word(&self) -> Option<&str> {
        match self.peek() {
            Some(T::Id(w)) => Some(w),
            _ => None,
        }
    }
    fn eat_word(&mut self, w: &str) -> bool {
        let y = self.word() == Some(w);
        self.i += y as usize;
        y
    }
    fn ident(&mut self) -> Option<String> {
        let w = self.word()?.to_string();
        self.i += 1;
        Some(w)
    }
    /// The index of the token that closes the bracket at `at`.
    fn closing(&self, at: usize) -> Option<usize> {
        let mut depth = 0;
        for (k, t) in self.t.iter().enumerate().skip(at) {
            match &t.0 {
                T::P("(" | "[" | "{") => depth += 1,
                T::P(")" | "]" | "}") => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
        None
    }
    fn raw(&self, a: usize, b: usize) -> String {
        let mut out = String::new();
        for t in &self.t[a..b] {
            let w = match &t.0 {
                T::Id(w) | T::Num(w) | T::Str(w) => w.as_str(),
                T::P(p) => p,
            };
            let glue = out.is_empty() || matches!(w, ")" | "," | "]" | "[" | ";") || out.ends_with(['(', '[', '*']);
            if !glue {
                out.push(' ');
            }
            out.push_str(w);
        }
        out
    }

    /// The type before the declarators. A record written out in place is recorded under its tag or a made-up name.
    fn base_type(&mut self) -> Option<Ty> {
        let (mut quals, mut words) = (vec![], vec![]);
        loop {
            let Some(w) = self.word().map(str::to_string) else { break };
            match w.as_str() {
                "const" | "volatile" => quals.push(w),
                "unsigned" | "signed" | "short" | "long" | "int" | "char" | "float" | "double" | "void" => words.push(w),
                "struct" | "union" if words.is_empty() => {
                    self.i += 1;
                    let unnamed = !matches!(self.peek(), Some(T::Id(_)));
                    let from = self.i;
                    let tag = if unnamed { format!("anon{}", self.i) } else { self.ident()? };
                    let name = format!("{w} {tag}");
                    if self.is("{") {
                        let r = self.members(w == "union")?;
                        self.unit.records.insert(name.clone(), r);
                        if unnamed {
                            let text = format!("{name} {};", self.raw(from, self.i));
                            self.unit.unnamed.insert(name.clone(), text);
                        }
                    }
                    words.push(name);
                    continue;
                }
                "enum" if words.is_empty() => {
                    self.i += 1;
                    if matches!(self.peek(), Some(T::Id(_))) {
                        self.i += 1;
                    }
                    if self.is("{") {
                        self.i = self.closing(self.i)? + 1;
                    }
                    words.push("s32".into());
                    continue;
                }
                "__attribute__" => {
                    self.i += 1;
                    self.i = self.closing(self.i)? + 1;
                    continue;
                }
                "__typeof__" if words.is_empty() && self.is_at(1, "(") => {
                    let end = self.closing(self.i + 1)? + 1;
                    let text = self.raw(self.i, end);
                    self.i += 2;
                    let e = self.expr()?;
                    if self.i + 1 != end {
                        return None;
                    }
                    self.i = end;
                    // the type of a read through a cast, `*(T *) p + 0`, is T promoted; any other stays as written
                    if let E::Bin("+", a, zero) = &e {
                        if let (E::Un("*", c), E::Num(0, _)) = (&**a, &**zero) {
                            if let E::Cast(t, _) = &**c {
                                if t.ptr == 1 && t.dims.is_empty() && t.func.is_none() {
                                    let plain = self.unit.plain(&Ty { ptr: 0, quals: String::new(), ..t.clone() });
                                    if self.unit.record(&plain).is_none() {
                                        let small = self.unit.size(&plain).is_some_and(|s| s < 4);
                                        words.push(if small { "s32".into() } else { t.base.clone() });
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    words.push(text);
                    continue;
                }
                _ if words.is_empty() && self.unit.is_type(&w) => words.push(w),
                _ => break,
            }
            self.i += 1;
        }
        (!words.is_empty()).then(|| Ty { base: words.join(" "), quals: quals.join(" "), ..Ty::default() })
    }

    fn members(&mut self, union: bool) -> Option<Record> {
        self.need("{")?;
        let mut r = Record { align: 1, ..Record::default() };
        let mut at = 0;
        while !self.eat("}") {
            let base = self.base_type()?;
            loop {
                if self.is(";") {
                    break; // an unnamed member: its names aren't known here
                }
                let (ty, name) = self.declarator(base.clone())?;
                if self.is(":") {
                    return None;
                }
                let (size, align) = (self.unit.size(&ty)?, self.unit.align(&ty));
                at = if union { 0 } else { (at + align - 1) / align * align };
                r.align = r.align.max(align);
                r.members.push(Member { name, ty, at });
                at += size;
                r.size = r.size.max(at);
                if !self.eat(",") {
                    break;
                }
            }
            self.need(";")?;
        }
        let a = r.align;
        r.size = (r.size + a - 1) / a * a;
        Some(r)
    }

    /// `*name[3]`, `(*name)(args)`, `name(args)` or the same without a name.
    fn declarator(&mut self, mut ty: Ty) -> Option<(Ty, String)> {
        while self.eat("*") {
            ty.ptr += 1;
            while matches!(self.word(), Some("const" | "volatile")) {
                self.i += 1;
            }
        }
        let mut name = String::new();
        if self.is("(") && self.is_at(1, "*") {
            self.i += 1;
            let mut stars = 0;
            while self.eat("*") {
                stars += 1;
            }
            if let Some(w) = self.word() {
                name = w.to_string();
                self.i += 1;
            }
            let mut dims = vec![];
            while self.eat("[") {
                dims.push(self.length()?);
            }
            self.need(")")?;
            // a function's parameters, or the sides of the array a pointer is to: `f32 (*m)[3]`
            let from = self.i;
            self.i = self.closing(self.i)? + 1;
            while self.is("[") && matches!(self.t[from].0, T::P("[")) {
                self.i = self.closing(self.i)? + 1;
            }
            let args = self.raw(from, self.i);
            let base = if ty.ptr > 0 { format!("{} {}", ty.base, "*".repeat(ty.ptr)) } else { ty.base };
            return Some((Ty { base, quals: ty.quals, ptr: stars, dims, func: Some(args) }, name));
        }
        if let Some(w) = self.word() {
            name = w.to_string();
            self.i += 1;
        }
        while self.eat("[") {
            let n = self.length()?;
            ty.dims.push(n);
        }
        if self.is("(") && !name.is_empty() {
            let end = self.closing(self.i)?;
            ty.func = Some(self.raw(self.i, end + 1));
            if ty.ptr > 0 {
                ty.base = format!("{} {}", ty.base, "*".repeat(ty.ptr));
                ty.ptr = 0;
            }
            self.i = end + 1;
        }
        while self.eat_word("__attribute__") {
            self.i = self.closing(self.i)? + 1;
        }
        Some((ty, name))
    }

    fn length(&mut self) -> Option<i64> {
        if self.eat("]") {
            return Some(-1);
        }
        let e = self.expr()?;
        self.need("]")?;
        fold(&e, &self.unit)
    }

    fn type_name(&mut self) -> Option<Ty> {
        let base = self.base_type()?;
        let (ty, name) = self.declarator(base)?;
        name.is_empty().then_some(ty)
    }

    pub fn expr(&mut self) -> Option<E> {
        let mut e = self.assign()?;
        while self.eat(",") {
            e = E::Comma(Box::new(e), Box::new(self.assign()?));
        }
        Some(e)
    }

    pub fn assign(&mut self) -> Option<E> {
        let left = self.ternary()?;
        if let Some(T::P(p)) = self.peek() {
            let p = *p;
            if matches!(p, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=") {
                self.i += 1;
                let right = if self.is("{") { self.initial()? } else { self.assign()? };
                return Some(E::Asg(p, Box::new(left), Box::new(right)));
            }
        }
        Some(left)
    }

    fn initial(&mut self) -> Option<E> {
        if !self.eat("{") {
            return self.assign();
        }
        let mut out = vec![];
        while !self.eat("}") {
            out.push(self.initial()?);
            if !self.eat(",") {
                self.need("}")?;
                break;
            }
        }
        Some(E::Init(out))
    }

    fn ternary(&mut self) -> Option<E> {
        let c = self.binary(1)?;
        if self.eat("?") {
            let a = self.expr()?;
            self.need(":")?;
            let b = self.ternary()?;
            return Some(E::Tern(Box::new(c), Box::new(a), Box::new(b)));
        }
        Some(c)
    }

    fn binary(&mut self, min: usize) -> Option<E> {
        let mut left = self.unary()?;
        while let Some(T::P(p)) = self.peek() {
            let p = *p;
            let l = level(p);
            if l < min || l == 0 {
                break;
            }
            self.i += 1;
            let right = self.binary(l + 1)?;
            left = E::Bin(p, Box::new(left), Box::new(right));
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<E> {
        self.left = self.left.checked_sub(1).or(Some(0))?;
        if let Some(T::P(p)) = self.peek() {
            if let Some(op) = unop(p) {
                self.i += 1;
                let e = self.unary()?;
                return Some(match (op, e) {
                    ("+", e) => e,
                    ("-", E::Num(v, s)) if !s.starts_with('-') => E::Num(v.wrapping_neg(), format!("-{s}")),
                    ("-", E::Flt(s)) if !s.starts_with('-') => E::Flt(format!("-{s}")),
                    (op, e) => E::Un(op, Box::new(e)),
                });
            }
            if *p == "(" {
                if let Some(T::Id(w)) = self.at(1) {
                    if self.unit.is_type(w) {
                        self.i += 1;
                        let ty = self.type_name()?;
                        self.need(")")?;
                        let e = self.unary()?;
                        return Some(E::Cast(ty, Box::new(e)));
                    }
                }
            }
        }
        if self.word() == Some("sizeof") {
            self.i += 1;
            if self.is("(") && matches!(self.at(1), Some(T::Id(w)) if self.unit.is_type(w)) {
                self.i += 1;
                let ty = self.type_name()?;
                self.need(")")?;
                return Some(E::SizeOf(ty));
            }
            // `sizeof(t[0])`: whoever knows the types writes the number
            return Some(E::Un("sizeof", Box::new(self.unary()?)));
        }
        self.postfix()
    }

    /// A use of one of the file's place macros, at its `(`, as what it stands for.
    fn place(&mut self, name: &str) -> Option<E> {
        let (params, body) = self.unit.places.get(name)?.clone();
        let close = self.closing(self.i)?;
        let mut args: Vec<String> = vec![];
        let (mut depth, mut from) = (0, self.i + 1);
        for k in self.i + 1..=close {
            match self.t[k].0 {
                T::P("(" | "[" | "{") => depth += 1,
                T::P(")" | "]" | "}") if k < close => depth -= 1,
                T::P(",") if depth == 0 => {
                    args.push(self.raw(from, k));
                    from = k + 1;
                }
                _ => {}
            }
        }
        args.push(self.raw(from, close));
        if args.len() != params.len() {
            return None;
        }
        // as the preprocessor does it: the arguments' text in the body's
        let mut text = String::new();
        let mut word = String::new();
        for c in body.chars().chain([' ']) {
            if c.is_ascii_alphanumeric() || c == '_' {
                word.push(c);
                continue;
            }
            match params.iter().position(|p| *p == word) {
                Some(k) => text.push_str(&args[k]),
                None => text.push_str(&word),
            }
            word.clear();
            text.push(c);
        }
        let text: Vec<char> = text.chars().collect();
        let t = lex(&text)?;
        let mut inner = Parser { t: &t, i: 0, unit: std::mem::take(&mut self.unit), left: self.left };
        let e = inner.expr().filter(|_| inner.i == t.len());
        self.unit = inner.unit;
        self.i = close + 1;
        e
    }

    fn postfix(&mut self) -> Option<E> {
        let mut e = match self.peek()?.clone() {
            T::Num(n) => {
                self.i += 1;
                let hex = n.starts_with("0x") || n.starts_with("0X");
                if !hex && n.contains(['.', 'e', 'f', 'F']) {
                    E::Flt(n)
                } else {
                    E::Num(number(&n)?, n)
                }
            }
            T::Str(s) => {
                self.i += 1;
                if s.starts_with('\'') && s.chars().count() == 3 {
                    E::Num(s.chars().nth(1)? as i64, s)
                } else {
                    E::Str(s)
                }
            }
            T::Id(w) => {
                self.i += 1;
                if self.is("(") && self.unit.places.contains_key(&w) {
                    self.place(&w)?
                } else if w == "M2C_FIELD" && self.is("(") {
                    self.i += 1;
                    let base = self.assign()?;
                    self.need(",")?;
                    let ty = self.type_name()?;
                    self.need(",")?;
                    let k = self.assign()?;
                    self.need(")")?;
                    let address = E::Bin("+", Box::new(E::Cast(Ty::to("s8"), Box::new(base))), Box::new(k));
                    E::Un("*", Box::new(E::Cast(ty, Box::new(address))))
                } else if let Some(kind) = builtin(&w).filter(|_| self.is("(")) {
                    self.unit.globals.insert(w.clone(), Ty { func: Some(String::new()), ..Ty::of(kind) });
                    E::Id(w)
                } else if w == "M2C_BITWISE" || w.starts_with("__builtin") && w != "__builtin_memcpy" || w == "asm" || w == "__asm__" || w == "M2C_ERROR" {
                    return None;
                } else {
                    E::Id(w)
                }
            }
            T::P("(") => {
                self.i += 1;
                if self.is("{") {
                    return None;
                }
                let e = self.expr()?;
                self.need(")")?;
                e
            }
            T::P(_) => return None,
        };
        loop {
            if self.eat("(") {
                let mut args = vec![];
                while !self.eat(")") {
                    args.push(self.assign()?);
                    if !self.eat(",") {
                        self.need(")")?;
                        break;
                    }
                }
                e = E::Call(Box::new(e), args);
            } else if self.eat("[") {
                let k = self.expr()?;
                self.need("]")?;
                e = E::Index(Box::new(e), Box::new(k));
            } else if self.eat(".") {
                e = E::Mem(Box::new(e), self.ident()?, false);
            } else if self.eat("->") {
                e = E::Mem(Box::new(e), self.ident()?, true);
            } else if self.eat("++") {
                e = E::Post("++", Box::new(e));
            } else if self.eat("--") {
                e = E::Post("--", Box::new(e));
            } else {
                return Some(e);
            }
        }
    }

    fn variables(&mut self, storage: String) -> Option<Vec<Var>> {
        let mut base = self.base_type()?;
        // a local of a record without a tag is written with the record, `struct { f32 m[9]; } m;`: the made-up name means
        // nothing in C
        if let Some(text) = self.unit.unnamed.get(&base.base) {
            let kind = base.base.split(' ').next().unwrap_or_default();
            let spelled = format!("{kind} {}", text[base.base.len()..].trim_matches([' ', ';']));
            let record = self.unit.records.get(&base.base)?.clone();
            self.unit.records.insert(spelled.clone(), record);
            base.base = spelled;
        }
        let mut out = vec![];
        while !self.eat(";") {
            let (ty, name) = self.declarator(base.clone())?;
            if name.is_empty() {
                return None;
            }
            let init = if self.eat("=") { Some(self.initial()?) } else { None };
            out.push(Var { ty, name, init, storage: storage.clone() });
            if !self.eat(",") {
                self.need(";")?;
                break;
            }
        }
        Some(out)
    }

    fn block(&mut self) -> Option<Vec<S>> {
        self.need("{")?;
        let mut out = vec![];
        while !self.eat("}") {
            out.extend(self.statement()?);
        }
        Some(out)
    }

    fn arm(&mut self) -> Option<Vec<S>> {
        if self.is("{") {
            self.block()
        } else {
            self.statement()
        }
    }

    fn statement(&mut self) -> Option<Vec<S>> {
        self.left = self.left.checked_sub(1)?;
        if self.eat(";") {
            return Some(vec![]);
        }
        if self.is("{") {
            return Some(vec![S::Block(self.block()?)]);
        }
        if let Some(w) = self.word().map(str::to_string) {
            match w.as_str() {
                "if" => {
                    self.i += 1;
                    self.need("(")?;
                    let c = self.expr()?;
                    self.need(")")?;
                    let a = self.arm()?;
                    let b = if self.eat_word("else") { self.arm()? } else { vec![] };
                    return Some(vec![S::If(c, a, b)]);
                }
                "while" => {
                    self.i += 1;
                    self.need("(")?;
                    let c = self.expr()?;
                    self.need(")")?;
                    return Some(vec![S::While(c, self.arm()?)]);
                }
                "do" => {
                    self.i += 1;
                    let b = self.arm()?;
                    self.eat_word("while").then_some(())?;
                    self.need("(")?;
                    let c = self.expr()?;
                    self.need(")")?;
                    self.need(";")?;
                    return Some(vec![S::Do(b, c)]);
                }
                "for" => {
                    self.i += 1;
                    self.need("(")?;
                    let a = if self.is(";") { None } else { Some(self.expr()?) };
                    self.need(";")?;
                    let b = if self.is(";") { None } else { Some(self.expr()?) };
                    self.need(";")?;
                    let c = if self.is(")") { None } else { Some(self.expr()?) };
                    self.need(")")?;
                    return Some(vec![S::For(a, b, c, self.arm()?)]);
                }
                "switch" => {
                    self.i += 1;
                    self.need("(")?;
                    let c = self.expr()?;
                    self.need(")")?;
                    return Some(vec![S::Switch(c, self.block()?)]);
                }
                "case" => {
                    self.i += 1;
                    let mut e = self.ternary()?;
                    if self.eat("...") {
                        e = E::Bin("...", Box::new(e), Box::new(self.ternary()?));
                    }
                    self.need(":")?;
                    return Some(vec![S::Case(e)]);
                }
                "default" => {
                    self.i += 1;
                    self.need(":")?;
                    return Some(vec![S::Default]);
                }
                "goto" => {
                    self.i += 1;
                    let l = self.ident()?;
                    self.need(";")?;
                    return Some(vec![S::Goto(l)]);
                }
                "break" | "continue" => {
                    self.i += 1;
                    self.need(";")?;
                    return Some(vec![if w == "break" { S::Break } else { S::Continue }]);
                }
                "return" => {
                    self.i += 1;
                    let e = if self.is(";") { None } else { Some(self.expr()?) };
                    self.need(";")?;
                    return Some(vec![S::Return(e)]);
                }
                "else" | "asm" | "__asm__" => return None,
                "static" | "register" | "extern" => {
                    self.i += 1;
                    return Some(vec![S::Decl(self.variables(w)?)]);
                }
                _ if self.is_at(1, ":") => {
                    self.i += 2;
                    return Some(vec![S::Label(w)]);
                }
                _ if self.unit.is_type(&w) => {
                    let from = self.i;
                    if matches!(w.as_str(), "struct" | "union") && self.is_at(2, "{") {
                        // a record of a block's own, alone or with a local of it: declared above the function, when no
                        // other has its name
                        self.base_type()?;
                        let text = format!("{};", self.raw(from, self.i));
                        let tag = |t: &str| t.split_whitespace().take(2).map(|x| x.to_string()).collect::<Vec<_>>();
                        if self.unit.local.iter().any(|t| tag(t) == tag(&text) && *t != text) {
                            return None;
                        }
                        if !self.unit.local.contains(&text) {
                            self.unit.local.push(text);
                        }
                        if self.eat(";") {
                            return Some(vec![]);
                        }
                        self.i = from;
                    }
                    return Some(vec![S::Decl(self.variables(String::new())?)]);
                }
                _ => {}
            }
        }
        let e = self.expr()?;
        self.need(";")?;
        Some(vec![S::Expr(e)])
    }

    /// Everything before `name`'s definition, then the definition. A declaration outside the subset is skipped.
    pub fn file(&mut self, name: Option<&str>) -> Option<Func> {
        while self.i < self.t.len() {
            let from = self.i;
            if let Some(f) = self.top(name) {
                return Some(f);
            }
            if self.i <= from || self.t.get(self.i - 1).map_or(false, |t| !matches!(t.0, T::P(";" | "}"))) {
                // skip to the end of the declaration or definition
                self.i = from;
                while self.i < self.t.len() && !self.is(";") && !self.is("{") {
                    self.i += 1;
                }
                if self.is("{") {
                    self.i = self.closing(self.i).unwrap_or(self.t.len());
                }
                self.i += 1;
            }
        }
        None
    }

    fn top(&mut self, name: Option<&str>) -> Option<Func> {
        let start = self.t[self.i].1;
        if self.eat_word("typedef") {
            let base = self.base_type()?;
            loop {
                let (ty, n) = self.declarator(base.clone())?;
                if let Some(r) = self.unit.records.get(&ty.base).cloned().filter(|_| ty.ptr == 0 && ty.dims.is_empty()) {
                    self.unit.records.insert(n.clone(), r);
                    self.unit.typedefs.insert(n.clone(), Ty::of(&n));
                } else {
                    self.unit.typedefs.insert(n, ty);
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.need(";")?;
            return None;
        }
        let mut storage = vec![];
        while matches!(self.word(), Some("extern" | "static" | "inline" | "__inline" | "__inline__" | "register")) {
            storage.push(self.ident()?);
            if let Some(T::Str(s)) = self.peek() {
                let linkage = s.clone(); // extern "C"
                self.i += 1;
                storage.push(linkage);
            }
        }
        let base = self.base_type()?;
        if self.eat(";") {
            return None;
        }
        let mark = self.i;
        let (ty, n) = self.declarator(base.clone())?;
        if self.is("{") {
            let end = self.closing(self.i)?;
            if name != Some(n.as_str()) {
                self.unit.globals.insert(n, ty);
                self.i = end + 1;
                return None;
            }
            // the parameters
            let mut p = mark;
            while !matches!(self.t.get(p)?.0, T::P("(")) {
                p += 1;
            }
            let close = self.closing(p)?;
            self.i = p + 1;
            let (mut params, mut void_params) = (vec![], false);
            if self.word() == Some("void") && self.i + 1 == close {
                void_params = true;
                self.i += 1;
            }
            while self.i < close {
                let b = self.base_type()?;
                let (mut t, pn) = self.declarator(b)?;
                if pn.is_empty() {
                    return None;
                }
                if !t.dims.is_empty() {
                    t.dims.remove(0);
                    if t.dims.iter().any(|d| *d < 0) {
                        return None;
                    }
                    if !t.dims.is_empty() {
                        // `f32 m[4][4]` is `f32 (*m)[4]`, spelled as `declarator` reads that
                        let sides = t.dims.iter().map(|d| format!("[{d}]")).collect();
                        let base = if t.ptr > 0 { format!("{} {}", t.base, "*".repeat(t.ptr)) } else { t.base };
                        t = Ty { base, quals: t.quals, ptr: 0, dims: vec![], func: Some(sides) };
                    }
                    t.ptr += 1;
                }
                params.push(Var { ty: t, name: pn, init: None, storage: String::new() });
                if !self.eat(",") {
                    break;
                }
            }
            if self.i != close {
                return None;
            }
            self.i = close + 1;
            let mut ret = ty;
            ret.func = None;
            let body = self.block()?;
            let end = self.t[self.i - 1].2;
            return Some(Func { start, end, ret, storage: storage.join(" "), name: n, params, void_params, body });
        }
        self.i = mark;
        let mut vars = vec![];
        while !self.eat(";") {
            let (ty, n) = self.declarator(base.clone())?;
            if self.eat("=") {
                self.initial()?;
            }
            self.unit.globals.insert(n.clone(), ty.clone());
            vars.push(Var { ty, name: n, init: None, storage: String::new() });
            if !self.eat(",") {
                self.need(";")?;
                break;
            }
        }
        let end = self.t[self.i - 1].2;
        self.unit.tops.push(Top { start, end, vars, is_extern: storage.iter().any(|s| s == "extern") });
        None
    }
}

/// The value of a constant expression.
pub fn fold(e: &E, u: &Unit) -> Option<i64> {
    Some(match e {
        E::Num(v, _) => *v,
        E::SizeOf(t) => u.size(t)?,
        E::Un("-", a) => fold(a, u)?.wrapping_neg(),
        E::Un("~", a) => !fold(a, u)?,
        E::Cast(t, a) if t.ptr == 0 && u.size(t) == Some(4) && !t.is_float() => fold(a, u)?,
        E::Bin(op, a, b) => {
            let (a, b) = (fold(a, u)?, fold(b, u)?);
            match *op {
                "+" => a.wrapping_add(b),
                "-" => a.wrapping_sub(b),
                "*" => a.wrapping_mul(b),
                "/" if b != 0 => a / b,
                "<<" if (0..32).contains(&b) => a << b,
                ">>" if (0..32).contains(&b) => a >> b,
                "&" => a & b,
                "|" => a | b,
                _ => return None,
            }
        }
        _ => return None,
    })
}

impl Ty {
    /// The decayed form of an array of this: for a row type its element stands in, since only the address is used.
    pub fn pointer_to_row(&self) -> Ty {
        let mut t = self.clone();
        t.dims.clear();
        t.ptr += 1;
        t
    }
}

pub fn num(v: i64) -> E {
    E::Num(v, if v.abs() < 10 { v.to_string() } else if v < 0 { format!("-0x{:X}", -v) } else { format!("0x{v:X}") })
}
pub fn id(n: &str) -> E {
    E::Id(n.into())
}
pub fn bin(op: &'static str, a: E, b: E) -> E {
    E::Bin(op, Box::new(a), Box::new(b))
}
pub fn un(op: &'static str, a: E) -> E {
    E::Un(op, Box::new(a))
}
pub fn asg(a: E, b: E) -> S {
    S::Expr(E::Asg("=", Box::new(a), Box::new(b)))
}
pub fn cast(t: Ty, a: E) -> E {
    match a {
        // the same cast twice is one
        E::Cast(u, x) if u == t => E::Cast(t, x),
        a => E::Cast(t, Box::new(a)),
    }
}

/// The names the last source read declares with a float type: values and, apart, what a pointer or array holds.
#[derive(Default)]
struct Floats {
    values: std::collections::BTreeSet<String>,
    pointees: std::collections::BTreeSet<String>,
}

thread_local! {
    static FLOATS: std::cell::RefCell<Floats> = std::cell::RefCell::new(Floats::default());
}

fn float_word(w: &str) -> bool {
    matches!(w, "f32" | "f64" | "float" | "double")
}

/// Notes what `tokens` declare as floating point (`f32 a, *p;`, a member, a parameter, a function's result).
fn note_floats(tokens: &[(T, usize, usize)], into: &mut Floats) {
    let at = |i: usize| tokens.get(i).map(|t| &t.0);
    for i in 0..tokens.len() {
        if !matches!(at(i), Some(T::Id(w)) if float_word(w)) {
            continue;
        }
        let mut j = i + 1;
        loop {
            let mut pointer = false;
            while matches!(at(j), Some(T::P("*"))) {
                pointer = true;
                j += 1;
            }
            let Some(T::Id(name)) = at(j) else { break };
            let array = matches!(at(j + 1), Some(T::P("[")));
            if pointer || array { into.pointees.insert(name.clone()) } else { into.values.insert(name.clone()) };
            // the next name of the same declaration: skip a length or a starting value
            let mut depth = 0;
            j += 1;
            while let Some(t) = at(j) {
                match t {
                    T::P("(") | T::P("[") | T::P("{") => depth += 1,
                    T::P(")") | T::P("]") | T::P("}") if depth > 0 => depth -= 1,
                    T::P(",") if depth == 0 => break,
                    T::P(")") | T::P("}") | T::P(";") if depth == 0 => break,
                    _ => {}
                }
                j += 1;
            }
            if !matches!(at(j), Some(T::P(","))) {
                break;
            }
            j += 1;
        }
    }
}

/// Whether `e` may be a float: a constant, a cast or a name declared one. A name nothing declares is taken as not.
fn may_be_float(e: &E, f: &Floats) -> bool {
    match e {
        E::Flt(_) => true,
        E::Id(n) => f.values.contains(n),
        E::Cast(t, _) => t.ptr == 0 && float_word(&t.base),
        E::Un("*", a) => holds_float(a, f),
        E::Index(a, _) => holds_float(a, f),
        E::Mem(_, n, _) => f.values.contains(n),
        E::Call(g, _) => matches!(&**g, E::Id(n) if f.values.contains(n)),
        E::Un("-" | "+" | "++" | "--", a) | E::Post(_, a) => may_be_float(a, f),
        E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||", ..) => false,
        E::Bin(_, a, b) => may_be_float(a, f) || may_be_float(b, f),
        E::Asg(_, a, _) => may_be_float(a, f),
        E::Tern(_, a, b) => may_be_float(a, f) || may_be_float(b, f),
        E::Comma(_, a) => may_be_float(a, f),
        _ => false,
    }
}

/// Whether what `p` points at may be a float.
fn holds_float(p: &E, f: &Floats) -> bool {
    match p {
        E::Cast(t, _) => float_word(&t.base),
        E::Id(n) | E::Mem(_, n, _) => f.pointees.contains(n),
        E::Un("&", a) => may_be_float(a, f),
        E::Un(_, a) | E::Post(_, a) | E::Index(a, _) | E::Asg(_, a, _) => holds_float(a, f),
        E::Bin(_, a, b) => holds_float(a, f) || holds_float(b, f),
        _ => false,
    }
}

/// `!e`, by turning the comparison round where that is one. An ordering of floats is left as `!(...)`: of a NaN,
/// `!(a < b)` is true where `a >= b` is not, and the compilers branch differently for the two.
pub fn not(e: &E) -> E {
    FLOATS.with(|f| negated(e, Some(&f.borrow())))
}

/// `!e` with every comparison turned round, floats too: for recognising a test, never for writing it.
pub fn opposite(e: &E) -> E {
    negated(e, None)
}

fn negated(e: &E, floats: Option<&Floats>) -> E {
    match e {
        E::Un("!", a) => (**a).clone(),
        E::Bin("&&", a, b) => bin("||", negated(a, floats), negated(b, floats)),
        E::Bin("||", a, b) => bin("&&", negated(a, floats), negated(b, floats)),
        E::Bin(op, a, b) => {
            let ordering = !matches!(*op, "==" | "!=");
            let op = match *op {
                "==" => "!=",
                "!=" => "==",
                "<" => ">=",
                ">=" => "<",
                ">" => "<=",
                "<=" => ">",
                _ => return un("!", e.clone()),
            };
            if ordering && floats.is_some_and(|f| may_be_float(a, f) || may_be_float(b, f)) {
                return un("!", e.clone());
            }
            E::Bin(op, a.clone(), b.clone())
        }
        _ => un("!", e.clone()),
    }
}

/// Precedence of an expression as printed: 0 comma .. 14 primary.
fn prec(e: &E) -> usize {
    match e {
        E::Comma(..) => 0,
        E::Asg(..) => 1,
        E::Tern(..) => 2,
        E::Bin(op, ..) => 2 + level(op),
        E::Un(..) | E::Cast(..) => 13,
        E::Num(_, s) | E::Flt(s) if s.starts_with('-') => 13,
        _ => 14,
    }
}

fn wrapped(e: &E, least: usize) -> String {
    let s = show(e);
    if prec(e) < least {
        format!("({s})")
    } else {
        s
    }
}

pub fn show(e: &E) -> String {
    match e {
        E::Num(_, s) | E::Flt(s) | E::Str(s) | E::Id(s) => s.clone(),
        E::Un("sizeof", a) => format!("sizeof({})", show(a)),
        E::Un(op, a) => {
            let inner = wrapped(a, 13);
            let gap = if inner.starts_with(*op) || (op.starts_with(['-', '&', '+']) && inner.starts_with(op.chars().next().unwrap())) { " " } else { "" };
            format!("{op}{gap}{inner}")
        }
        E::Post(op, a) => format!("{}{op}", wrapped(a, 14)),
        E::Bin(op, a, b) => {
            let l = 2 + level(op);
            // GCC warns, and readers trip, on mixed & | ^ << with + and comparisons
            let side = |x: &E, least: usize| match x {
                E::Bin(q, ..) if *q != *op && (matches!(*op, "&" | "|" | "^" | "<<" | ">>") || matches!(*q, "&" | "|" | "^") || (*op == "||" && *q == "&&")) => format!("({})", show(x)),
                _ => wrapped(x, least),
            };
            format!("{} {op} {}", side(a, l), side(b, l + 1))
        }
        E::Asg(op, a, b) => format!("{} {op} {}", wrapped(a, 13), wrapped(b, 1)),
        E::Tern(c, a, b) => format!("{} ? {} : {}", wrapped(c, 3), wrapped(a, 1), wrapped(b, 2)),
        E::Call(f, args) => {
            let f = if matches!(**f, E::Un(..)) { format!("({})", show(f)) } else { wrapped(f, 14) };
            format!("{f}({})", args.iter().map(|a| wrapped(a, 1)).collect::<Vec<_>>().join(", "))
        }
        E::Index(a, b) => format!("{}[{}]", wrapped(a, 14), show(b)),
        E::Mem(a, m, arrow) => format!("{}{}{m}", wrapped(a, 14), if *arrow { "->" } else { "." }),
        E::Cast(t, a) => format!("({}) {}", t.declare("").trim_end(), wrapped(a, 13)),
        E::SizeOf(t) => format!("sizeof({})", t.declare("").trim_end()),
        E::Comma(a, b) => format!("{}, {}", show(a), wrapped(b, 1)),
        E::Init(v) => format!("{{ {} }}", v.iter().map(show).collect::<Vec<_>>().join(", ")),
    }
}

pub fn print(body: &[S], indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    let block = |b: &[S], out: &mut String| print(b, indent + 1, out);
    for (at, s) in body.iter().enumerate() {
        match s {
            S::Expr(e) => out.push_str(&format!("{pad}{};\n", show(e))),
            S::Decl(vars) => {
                for v in vars {
                    let st = if v.storage.is_empty() { String::new() } else { format!("{} ", v.storage) };
                    let init = v.init.as_ref().map_or(String::new(), |e| format!(" = {}", show(e)));
                    out.push_str(&format!("{pad}{st}{}{init};\n", v.ty.declare(&v.name)));
                }
            }
            S::If(c, a, b) => {
                out.push_str(&format!("{pad}if ({}) {{\n", show(c)));
                block(a, out);
                let mut rest = b;
                while let [S::If(c, a, b)] = rest.as_slice() {
                    out.push_str(&format!("{pad}}} else if ({}) {{\n", show(c)));
                    block(a, out);
                    rest = b;
                }
                if !rest.is_empty() {
                    out.push_str(&format!("{pad}}} else {{\n"));
                    block(rest, out);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
            S::Loop(b) => {
                out.push_str(&format!("{pad}while (1) {{\n"));
                block(b, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            S::While(c, b) => {
                out.push_str(&format!("{pad}while ({}) {{\n", show(c)));
                block(b, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            S::Do(b, c) => {
                out.push_str(&format!("{pad}do {{\n"));
                block(b, out);
                out.push_str(&format!("{pad}}} while ({});\n", show(c)));
            }
            S::For(a, c, n, b) => {
                let part = |e: &Option<E>| e.as_ref().map_or(String::new(), show);
                out.push_str(&format!("{pad}for ({}; {}; {}) {{\n", part(a), part(c), part(n)));
                block(b, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            S::Switch(e, b) => {
                out.push_str(&format!("{pad}switch ({}) {{\n", show(e)));
                print(b, indent + 1, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            S::Case(e) => out.push_str(&format!("{}case {}:\n", "    ".repeat(indent.saturating_sub(1)), show(e))),
            S::Default => out.push_str(&format!("{}default:\n", "    ".repeat(indent.saturating_sub(1)))),
            S::Label(l) => {
                let end = body[at + 1..].iter().all(|x| matches!(x, S::Label(_)));
                out.push_str(&format!("{l}:{}\n", if end { ";" } else { "" }));
            }
            S::Goto(l) => out.push_str(&format!("{pad}goto {l};\n")),
            S::Break => out.push_str(&format!("{pad}break;\n")),
            S::Continue => out.push_str(&format!("{pad}continue;\n")),
            S::Return(None) => out.push_str(&format!("{pad}return;\n")),
            S::Return(Some(e)) => out.push_str(&format!("{pad}return {};\n", show(e))),
            S::Raw(t) => out.push_str(&format!("{pad}{t}\n")),
            S::Block(b) => {
                out.push_str(&format!("{pad}{{\n"));
                block(b, out);
                out.push_str(&format!("{pad}}}\n"));
            }
        }
    }
}

/// Every direct child expression.
pub fn kids(e: &E) -> Vec<&E> {
    match e {
        E::Num(..) | E::Flt(_) | E::Str(_) | E::Id(_) | E::SizeOf(_) => vec![],
        E::Un(_, a) | E::Post(_, a) | E::Mem(a, ..) | E::Cast(_, a) => vec![a],
        E::Bin(_, a, b) | E::Asg(_, a, b) | E::Index(a, b) | E::Comma(a, b) => vec![a, b],
        E::Tern(a, b, c) => vec![a, b, c],
        E::Call(f, args) => std::iter::once(&**f).chain(args.iter()).collect(),
        E::Init(v) => v.iter().collect(),
    }
}

/// The expression with `f` applied to every direct child.
pub fn map_kids(e: E, f: &mut dyn FnMut(E) -> E) -> E {
    let mut b = |x: Box<E>, f: &mut dyn FnMut(E) -> E| Box::new(f(*x));
    match e {
        E::Un(o, a) => E::Un(o, b(a, f)),
        E::Post(o, a) => E::Post(o, b(a, f)),
        E::Mem(a, m, w) => E::Mem(b(a, f), m, w),
        E::Cast(t, a) => E::Cast(t, b(a, f)),
        E::Bin(o, x, y) => E::Bin(o, b(x, f), b(y, f)),
        E::Asg(o, x, y) => E::Asg(o, b(x, f), b(y, f)),
        E::Index(x, y) => E::Index(b(x, f), b(y, f)),
        E::Comma(x, y) => E::Comma(b(x, f), b(y, f)),
        E::Tern(x, y, z) => E::Tern(b(x, f), b(y, f), b(z, f)),
        E::Call(g, args) => E::Call(b(g, f), args.into_iter().map(|a| f(a)).collect()),
        E::Init(v) => E::Init(v.into_iter().map(|a| f(a)).collect()),
        e => e,
    }
}

pub fn walk<'a>(e: &'a E, f: &mut dyn FnMut(&'a E)) {
    f(e);
    for k in kids(e) {
        walk(k, f);
    }
}

pub fn uses(e: &E, name: &str) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= matches!(x, E::Id(n) if n == name));
    y
}

/// The expressions a statement holds itself, not those of the statements in it.
pub fn own(s: &S) -> Vec<&E> {
    match s {
        S::Expr(e) | S::If(e, ..) | S::While(e, _) | S::Do(_, e) | S::Switch(e, _) | S::Return(Some(e)) => vec![e],
        S::For(a, b, c, _) => a.iter().chain(b).chain(c).collect(),
        S::Decl(v) => v.iter().filter_map(|v| v.init.as_ref()).collect(),
        _ => vec![],
    }
}

pub fn bodies(s: &S) -> Vec<&Vec<S>> {
    match s {
        S::If(_, a, b) => vec![a, b],
        S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) | S::Switch(_, b) | S::Block(b) => vec![b],
        _ => vec![],
    }
}

pub fn bodies_mut(s: &mut S) -> Vec<&mut Vec<S>> {
    match s {
        S::If(_, a, b) => vec![a, b],
        S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) | S::Switch(_, b) | S::Block(b) => vec![b],
        _ => vec![],
    }
}

/// Every statement under `body`, outer ones first.
pub fn each<'a>(body: &'a [S], f: &mut dyn FnMut(&'a S)) {
    for s in body {
        f(s);
        for b in bodies(s) {
            each(b, f);
        }
    }
}

pub fn each_expr<'a>(body: &'a [S], f: &mut dyn FnMut(&'a E)) {
    each(body, &mut |s| {
        for e in own(s) {
            walk(e, f);
        }
    });
}

/// Rewrites every expression a statement tree holds, whole expressions at a time.
pub fn map_body(body: &mut Vec<S>, f: &mut dyn FnMut(E) -> E) {
    for s in body.iter_mut() {
        let hole = || E::Num(0, String::new());
        match s {
            S::Expr(e) | S::If(e, ..) | S::While(e, _) | S::Do(_, e) | S::Switch(e, _) | S::Return(Some(e)) => *e = f(std::mem::replace(e, hole())),
            S::For(a, b, c, _) => {
                for e in [a, b, c].into_iter().flatten() {
                    *e = f(std::mem::replace(e, hole()));
                }
            }
            S::Decl(v) => {
                for e in v.iter_mut().filter_map(|v| v.init.as_mut()) {
                    *e = f(std::mem::replace(e, hole()));
                }
            }
            _ => {}
        }
        for b in bodies_mut(s) {
            map_body(b, f);
        }
    }
}

/// `e` with every `Id(name)` replaced.
pub fn subst(e: E, name: &str, by: &E) -> E {
    match e {
        E::Id(n) if n == name => by.clone(),
        e => map_kids(e, &mut |k| subst(k, name, by)),
    }
}

/// Reads the header's and the source's declarations and the function `name`.
/// What the compiler's own functions a source calls by name return.
fn builtin(name: &str) -> Option<&'static str> {
    Some(match name {
        "__builtin_fabsf" | "__builtin_sqrtf" => "f32",
        "__builtin_fabs" | "__builtin_sqrt" => "f64",
        "__builtin_abs" => "s32",
        _ => return None,
    })
}

/// `body` with its field accesses as the draft spells them: `M2C_FIELD(p, u16 *, 4)`, which the reader opens to
/// `*(u16 *) ((s8 *) p + 4)`. 700 rules and most text modules look for m2c's own spelling, so a rewrite that printed every access
/// opened hid the rest of the function from them. Only for a source that has the macro and uses it in this function.
pub fn field_spelling(source: &[char], func: &Func, body: &[S]) -> Vec<S> {
    let mut body = body.to_vec();
    let has = |t: &[char], w: &str| {
        let w: Vec<char> = w.chars().collect();
        t.windows(w.len()).any(|x| x == &w[..])
    };
    if has(&source[..func.start], "#define M2C_FIELD(") && has(&source[func.start..func.end], "M2C_FIELD(") {
        map_body(&mut body, &mut spelled_field);
    }
    body
}

fn spelled_field(e: E) -> E {
    let e = map_kids(e, &mut spelled_field);
    let E::Un("*", place) = &e else { return e };
    let E::Cast(ty, address) = &**place else { return e };
    let bytes = |a: &E| match a {
        E::Cast(t, p) if t.ptr == 1 && t.base == "s8" && t.quals.is_empty() && t.dims.is_empty() => Some((**p).clone()),
        _ => None,
    };
    // a function's or an array's address has no name the macro takes
    if ty.ptr == 0 || ty.func.is_some() || !ty.dims.is_empty() {
        return e;
    }
    let field = match &**address {
        E::Bin("+", a, k) if matches!(**k, E::Num(..)) => bytes(a).map(|p| (p, (**k).clone())),
        a => bytes(a).map(|p| (p, num(0))),
    };
    match field {
        Some((p, k)) => E::Call(Box::new(id("M2C_FIELD")), vec![p, E::Id(ty.declare("").trim_end().to_string()), k]),
        None => e,
    }
}

/// The source with the function's body written as `body`. A record the function declares inside itself, with a tag, goes
/// above the definition: the tree has no place for it.
pub fn rewritten(source: &[char], unit: &Unit, func: &Func, body: &[S]) -> Vec<char> {
    let mut text = String::new();
    print(&field_spelling(source, func, body), 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    let mut out = source[..func.start].to_vec();
    for record in &unit.local {
        out.extend(record.chars());
        out.push('\n');
    }
    out.extend_from_slice(&source[func.start..=opening]);
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

pub fn read(source: &[char], header: &[char], name: &str) -> Option<(Unit, Func)> {
    read_up_to(source, header, name, 6000)
}

/// The macros of a source that stand for a place in memory: a dereferenced cast, each parameter in it once.
fn places(source: &[char]) -> BTreeMap<String, (Vec<String>, String)> {
    let mut out = BTreeMap::new();
    let text: String = source.iter().collect();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("#define ") else { continue };
        let Some((head, body)) = rest.split_once(')') else { continue };
        let Some((name, params)) = head.split_once('(') else { continue };
        let (name, body) = (name.trim(), body.trim());
        let params: Vec<String> = params.split(',').map(|p| p.trim().to_string()).collect();
        let ident = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !w.starts_with(|c: char| c.is_ascii_digit());
        let words: Vec<&str> = body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).collect();
        let once = params.iter().all(|p| ident(p) && words.iter().filter(|w| *w == p).count() == 1);
        let start: String = body.chars().filter(|c| !c.is_whitespace()).take(3).collect();
        let place = start == "(*(" && body.ends_with(')') || start.starts_with("*(");
        if ident(name) && name != "M2C_FIELD" && once && place && !body.contains(['#', '\\', '"']) && !words.contains(&name) {
            out.insert(name.to_string(), (params, body.to_string()));
        }
    }
    out
}

/// `read`, for a function of up to `most` statements and expressions: a module that does little with each can take more.
pub fn read_up_to(source: &[char], header: &[char], name: &str, most: usize) -> Option<(Unit, Func)> {
    let mut unit = Unit::default();
    let mut floats = Floats::default();
    if let Some(t) = lex(header) {
        note_floats(&t, &mut floats);
        let mut p = Parser::new(&t, unit);
        p.left = usize::MAX;
        p.file(None);
        unit = p.unit;
        unit.tops.clear();
        unit.given = unit.globals.clone();
    }
    let t = lex(source)?;
    note_floats(&t, &mut floats);
    FLOATS.with(|f| *f.borrow_mut() = floats);
    let mut p = Parser::new(&t, unit);
    p.left = most;
    p.unit.places = places(source);
    let f = p.file(Some(name));
    Some((p.unit, f?))
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    #[test]
    fn an_ordering_of_floats_is_not_turned_round() {
        let source = cs("extern f32 D_1;\ntypedef struct { s32 n; f32 w; } Box;\nvoid f(Box *b, f32 *p, s32 i, s32 n) {\n    f32 x, y;\n    x = 0;\n}\n");
        read(&source, &[], "f").unwrap();
        let test = |a: E| show(&not(&bin("<", a, id("n"))));
        assert_eq!(test(id("i")), "i >= n");
        assert_eq!(test(E::Un("*", Box::new(id("i")))), "*i >= n");
        for float in [id("x"), id("y"), id("D_1"), E::Un("*", Box::new(id("p"))), E::Mem(Box::new(id("b")), "w".to_string(), true)] {
            assert!(test(float).starts_with("!("));
        }
        // a float pointer's end is still an address
        assert_eq!(test(id("p")), "p >= n");
        assert_eq!(show(&not(&bin("==", id("x"), id("y")))), "x != y");
        assert_eq!(show(&opposite(&bin("<", id("x"), id("y")))), "x >= y");
    }

    #[test]
    fn a_draft_keeps_its_field_spelling() {
        let body = "void f(void *p, s32 i) {\n    M2C_FIELD(p, u16 *, 4) = M2C_FIELD(M2C_FIELD(p, s16 **, 0xC), s16 *, 0) + 1;\n    *(s32 *) ((s8 *) p + i) = 2;\n    *(u8 *) p = 3;\n}\n";
        let source = cs(&format!("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n{body}"));
        let (unit, func) = read(&source, &[], "f").unwrap();
        let out: String = rewritten(&source, &unit, &func, &func.body).into_iter().collect();
        assert!(out.contains("    M2C_FIELD(p, u16 *, 4) = M2C_FIELD(M2C_FIELD(p, s16 **, 0xC), s16 *, 0) + 1;"), "{out}");
        assert!(out.contains("*(s32 *) ((s8 *) p + i) = 2;") && out.contains("*(u8 *) p = 3;"), "{out}");
        // a source without the macro has nothing to name it by
        let plain = cs("void f(void *p) {\n    *(u16 *) ((s8 *) p + 4) = 1;\n}\n");
        let (unit, func) = read(&plain, &[], "f").unwrap();
        let out: String = rewritten(&plain, &unit, &func, &func.body).into_iter().collect();
        assert!(out.contains("*(u16 *) ((s8 *) p + 4) = 1;") && !out.contains("M2C_FIELD"), "{out}");
    }

    #[test]
    fn the_files_own_place_macros_are_read() {
        let source = cs("#define S32(p, k) (*(s32 *)((u8 *)(p) + (k)))\n#define AT(T, p) (*(T *)(p))\n#define SQ(x) ((x) * (x))\nvoid f(void *q) {\n    struct C { s32 pad; s32 *next; } *c;\n\n    c = (struct C *) q;\n    S32(S32(q, 4), 8 + 4) = SQ(3);\n    AT(f32, c->next) = 1.0f;\n}\n");
        let (unit, func) = read(&source, &[], "f").unwrap();
        let out: String = rewritten(&source, &unit, &func, &func.body).into_iter().collect();
        assert!(out.contains("struct C { s32 pad; s32 *next; };\nvoid f(") && out.contains("    struct C *c;\n"), "{out}");
        assert!(out.contains("    *(s32 *) ((u8 *) *(s32 *) ((u8 *) q + 4) + (8 + 4)) = SQ(3);"), "{out}");
        assert!(out.contains("    *(f32 *) c->next = 1.0f;"), "{out}");
    }

    #[test]
    fn a_matrix_parameter_is_a_pointer_to_its_rows() {
        let source = cs("void f(f32 m[4][4], u8 *rows[][2], s32 n[3]) {\n    m[0][n[1]] = 1.0f;\n}\n");
        let (unit, func) = read(&source, &[], "f").unwrap();
        let types: Vec<String> = func.params.iter().map(|p| p.ty.declare(&p.name)).collect();
        assert_eq!(types, ["f32 (*m)[4]", "u8 * (*rows)[2]", "s32 *n"]);
        assert_eq!(rewritten(&source, &unit, &func, &func.body), source);
        assert!(read(&cs("void f(f32 m[4][]) {\n}\n"), &[], "f").is_none());
    }

    #[test]
    fn a_local_typed_by_an_expression_is_read() {
        let source = cs("s32 A[4];\nvoid f(s32 *p, s32 i) {\n    __typeof__((*(u16 *)((u8 *)A + i)) + 0) a = *(u16 *)((u8 *)A + i);\n    __typeof__((*p) + 0) b = *p;\n\n    g(a, b);\n}\n");
        let (_, func) = read(&source, &[], "f").unwrap();
        let mut out = String::new();
        print(&func.body, 1, &mut out);
        assert!(out.contains("    s32 a = ") && out.contains("    __typeof__") && out.contains(" b = *p;"), "{out}");
    }

    #[test]
    fn a_local_of_a_record_without_a_tag_keeps_its_record() {
        let source = cs("void f(void) {\n    struct { f32 m[9]; s32 n; } a, *p;\n\n    p = &a;\n    g(p->m, a.n);\n}\n");
        let (unit, func) = read(&source, &[], "f").unwrap();
        let mut out = String::new();
        print(&func.body, 1, &mut out);
        assert!(!out.contains("anon") && out.contains("struct { f32 m[9]; s32 n; } "), "{out}");
        let S::Decl(vars) = &func.body[0] else { panic!() };
        assert!(unit.records.contains_key(&vars[0].ty.base));
    }

    #[test]
    fn a_body_with_its_own_record_and_a_builtin_is_written_again() {
        let source = cs("s32 k;\nvoid f(f32 x) {\n    struct P { f32 a; };\n    struct P p;\n\n    p.a = __builtin_fabsf(x);\n    g(&p);\n}\ns32 z;\n");
        let (unit, func) = read(&source, &[], "f").unwrap();
        let out: String = rewritten(&source, &unit, &func, &func.body).into_iter().collect();
        assert!(out.starts_with("s32 k;\nstruct P") && out.contains(";\nvoid f(f32 x) {\n    struct P p;"), "{out}");
        assert!(out.contains("p.a = __builtin_fabsf(x);") && out.ends_with("}\ns32 z;\n"), "{out}");
        assert!(read(&cs("void f(void) {\n    __builtin_trap();\n}\n"), &[], "f").is_none());
    }
}
