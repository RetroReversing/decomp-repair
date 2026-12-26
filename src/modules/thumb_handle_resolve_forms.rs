//! thumb_handle_resolve_forms: a relocated-handle resolve, however it is spelled, in the other spellings of the same
//! value, at one site, at every site, and mixed over the sites.
//!
//! ```text
//! h = table[i];                                 { u32 __h, __b; u32 *__a;
//! base = gBase;                          ->       __a = &gBase; __h = (u32)table[i]; __b = *__a;
//! if (h) h = (u16 *)(*h + base);                  if (__h) { __h = *(u16 *)__h; if (__h & 0x10000) __h = 0; __h += __b; }
//! obj = (Obj *)h;                                 obj = (Obj *)__h; }
//! ```
//!
//! Why (GBA, old_agbcc `-mthumb-interwork -O2`): a game that keeps its objects in a movable heap turns a handle into a
//! pointer (`h ? *(u16 *)h + base : 0`) in every other function. Which address is loaded first, whether the halfword lands in
//! the handle's register, and how many copies follow the join all come from the spelling, and the target's registers
//! after it from those. Matched functions of one such game used more than a dozen spellings, often a different one at
//! each site, and one site changed alone may score far worse than all of them (a four-site function: 2035 -> 1620 only
//! together, 6652 with one).
//!
//! How: `Machine` runs the statements (a macro expanded, an inline helper entered) once for a null handle and once for
//! another, on symbolic values. A site is taken only when the two runs end in `0` (or the handle) and
//! `*(u16 *)handle + base` and nothing else it sets is read afterwards, so what the draft calls things does not matter and a
//! statement the machine can't follow is never rewritten. `x & 0x10000` of a loaded halfword is known to be 0.
//!
//! No JSON rule can carry this: a regex reads one spelling, and this has to prove that two spellings, one of them split over a
//! macro or a helper, give the same value; and `children` has no choice of a template per site.
use std::collections::HashMap;

use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "thumb_handle_resolve_forms";
const EACH: &str = "thumb_handle_resolve_forms_one";
const MIXED: &str = "thumb_handle_resolve_forms_mixed";
const SHARED: &str = "__repair_bank";
const MAX_SITES: usize = 10;
const MAX_STEPS: usize = 400;
const MAX_ONE: usize = 96;
const MAX_MIXED: usize = 128;
const MAX_INSIDE: usize = 64;
const MAX_SUBSETS: usize = 64;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, EACH, MIXED],
    needs: &["source", "name", "header"],
    order: 640,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

// ---- tokens and expressions ----------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Tok {
    text: String,
    from: usize,
    to: usize,
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn tokens(text: &str) -> Vec<Tok> {
    let b = text.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i].is_ascii_whitespace() || b[i] == b'\\' {
            i += 1;
            continue;
        }
        let from = i;
        if word(b[i]) {
            while i < b.len() && word(b[i]) {
                i += 1;
            }
        } else {
            let three = text.get(i..i + 3).unwrap_or("");
            let two = text.get(i..i + 2).unwrap_or("");
            i += if ["<<=", ">>="].contains(&three) {
                3
            } else if ["->", "==", "!=", "&&", "||", "<<", ">>", "<=", ">=", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^="].contains(&two) {
                2
            } else {
                1
            };
            while i < b.len() && !text.is_char_boundary(i) {
                i += 1;
            }
        }
        out.push(Tok { text: text[from..i].to_string(), from, to: i });
    }
    out
}

/// The index after the bracket that closes the one at `at`.
fn after_close(t: &[Tok], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, tok) in t.iter().enumerate().skip(at) {
        match tok.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn is_ident(s: &str) -> bool {
    s.as_bytes().first().is_some_and(|&c| word(c) && !c.is_ascii_digit())
}

const WORDS: [&str; 16] = ["if", "else", "do", "while", "for", "switch", "case", "default", "return", "goto", "break", "continue", "sizeof", "static", "extern", "typedef"];

/// Joined with single spaces only where two words would meet: a comparable spelling of a run of tokens.
fn spelled(t: &[Tok]) -> String {
    let mut out = String::new();
    for tok in t {
        let next = tok.text.as_bytes()[0];
        let glue = out.as_bytes().last().is_some_and(|&c| word(c) && word(next) || c == next && b"&+-".contains(&c));
        if glue {
            out.push(' ');
        }
        out.push_str(&tok.text);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(i64),
    /// The address of an object of the program, by its spelling.
    Address(String),
    /// What an expression the machine does not look into gives; `true` when working it out may call or store.
    Opaque(String, bool),
    /// A load of 2 (zero-extended) or 4 bytes.
    Load(u8, Box<Value>),
    Sum(Box<Value>, Box<Value>),
}

/// A C type as the machine needs it: its base word without qualifiers, and its stars.
#[derive(Clone, Debug, PartialEq, Default)]
struct Type {
    base: String,
    stars: usize,
}

impl Type {
    fn new(base: &str, stars: usize) -> Type {
        Type { base: base.to_string(), stars }
    }
    fn width(&self) -> Option<u8> {
        if self.stars > 0 {
            return Some(4);
        }
        match self.base.as_str() {
            "u8" | "unsigned char" | "s8" | "char" | "signed char" => Some(1),
            "u16" | "unsigned short" | "vu16" => Some(2),
            "u32" | "s32" | "int" | "unsigned" | "unsigned int" | "long" | "unsigned long" | "vu32" | "vs32" | "uintptr_t" => Some(4),
            _ => None,
        }
    }
    /// Adding to it adds bytes.
    fn byte_steps(&self) -> bool {
        match self.stars {
            0 => self.width() == Some(4),
            1 => Type::new(&self.base, 0).width() == Some(1) || self.base == "void",
            _ => false,
        }
    }
    fn spelled(&self) -> String {
        if self.stars == 0 { self.base.clone() } else { format!("{} {}", self.base, "*".repeat(self.stars)) }
    }
}

/// Every name the machine looks up outside the statements it runs.
struct World<'a> {
    source: &'a str,
    header: &'a str,
    helpers: &'a HashMap<String, Helper>,
    macros: &'a HashMap<String, Macro>,
    /// The enclosing function's own names, with their types.
    locals: &'a HashMap<String, Type>,
}

#[derive(Clone, Debug)]
struct Helper {
    result: Type,
    params: Vec<(String, Type)>,
    body: Vec<Tok>,
}

#[derive(Clone, Debug)]
struct Macro {
    params: Vec<String>,
    body: Vec<Tok>,
}

const QUALIFIERS: [&str; 5] = ["volatile", "const", "register", "struct", "union"];

/// A type at the start of `t`: `(type, tokens it took)`. `known` says which plain words may be type names.
fn type_at(t: &[Tok]) -> Option<(Type, usize)> {
    let mut k = 0;
    let mut base: Vec<&str> = vec![];
    while k < t.len() {
        let w = t[k].text.as_str();
        if ["volatile", "const", "register"].contains(&w) {
            k += 1;
        } else if ["unsigned", "signed", "long", "short", "int", "char", "struct", "union"].contains(&w) {
            base.push(w);
            k += 1;
            if ["struct", "union"].contains(&w) {
                base.push(t.get(k).filter(|n| is_ident(&n.text))?.text.as_str());
                k += 1;
                break;
            }
        } else if base.is_empty() && is_ident(w) && !WORDS.contains(&w) {
            base.push(w);
            k += 1;
            break;
        } else {
            break;
        }
    }
    while k < t.len() && ["volatile", "const"].contains(&t[k].text.as_str()) {
        k += 1;
    }
    if base.is_empty() {
        return None;
    }
    let mut stars = 0;
    while k < t.len() && ["*", "volatile", "const"].contains(&t[k].text.as_str()) {
        stars += (t[k].text == "*") as usize;
        k += 1;
    }
    Some((Type::new(&base.join(" "), stars), k))
}

/// The words that can only be a type in front of `)`: what tells a cast from a parenthesised name.
fn is_cast(t: &[Tok], world: &World, env: &HashMap<String, Var>) -> Option<(Type, usize)> {
    if t.first()?.text != "(" {
        return None;
    }
    let (kind, took) = type_at(&t[1..])?;
    if t.get(1 + took)?.text != ")" {
        return None;
    }
    let plain = took == 1;
    let name = &t[1].text;
    if plain && (env.contains_key(name) || world.locals.contains_key(name) || kind.width().is_none() && !typedef_named(world, name)) {
        return None;
    }
    Some((kind, took + 2))
}

fn typedef_named(world: &World, name: &str) -> bool {
    [world.source, world.header].iter().any(|text| {
        places(text, name).iter().any(|&at| {
            let after = text[at + name.len()..].trim_start();
            after.starts_with(';') && (text[..at].trim_end().ends_with('}') || text[..at].rsplit([';', '\n']).next().is_some_and(|l| l.trim_start().starts_with("typedef")))
        })
    })
}

fn places(text: &str, name: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(name)
        .map(|(at, _)| at)
        .filter(|&at| !(at > 0 && word(b[at - 1])) && !b.get(at + name.len()).is_some_and(|&c| word(c)))
        .collect()
}

// ---- the machine ---------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Var {
    kind: Type,
    value: Option<Value>,
}

#[derive(Clone)]
struct Machine<'a> {
    world: &'a World<'a>,
    env: HashMap<String, Var>,
    /// The value the first unknown test asked about, and what this run takes it for.
    asked: Option<Value>,
    null: bool,
    steps: usize,
    depth: usize,
    /// How often an opaque value with an effect was worked out, and whether memory was read before one was.
    effects: Vec<String>,
    base_read: bool,
    late_effect: bool,
    /// The variables the block being run declares again.
    hidden: Vec<(String, Var)>,
}

enum Flow {
    On,
    Return(Option<(Value, Type)>),
}

type Run<T> = Option<T>;

impl<'a> Machine<'a> {
    fn new(world: &'a World<'a>, env: HashMap<String, Var>, null: bool) -> Machine<'a> {
        Machine { world, env, asked: None, null, steps: 0, depth: 0, effects: vec![], base_read: false, late_effect: false, hidden: vec![] }
    }

    fn statements(&mut self, t: &[Tok]) -> Run<Flow> {
        let mut k = 0;
        while k < t.len() {
            let end = statement_end(t, k)?;
            if let Flow::Return(v) = self.statement(&t[k..end])? {
                return Some(Flow::Return(v));
            }
            k = end;
        }
        Some(Flow::On)
    }

    fn statement(&mut self, t: &[Tok]) -> Run<Flow> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return None;
        }
        match t[0].text.as_str() {
            ";" | "extern" => return Some(Flow::On),
            "{" => {
                // names of the block end with it, and one it declares again hides another until then
                let hidden = std::mem::take(&mut self.hidden);
                let own: Vec<String> = self.env.keys().cloned().collect();
                let flow = self.statements(&t[1..t.len() - 1])?;
                self.env.retain(|n, _| own.contains(n));
                for (name, var) in std::mem::replace(&mut self.hidden, hidden) {
                    self.env.insert(name, var);
                }
                return Some(flow);
            }
            "do" => {
                let end = statement_end(t, 1)?;
                if spelled(&t[end..]) != "while(0);" || t[1..end].iter().any(|x| x.text == "break" || x.text == "continue") {
                    return None;
                }
                return self.statement(&t[1..end]);
            }
            "if" => {
                let open = after_close(t, 1)?;
                let end = statement_end_simple(t, open)?;
                let yes = self.test(&t[2..open - 1])?;
                if yes {
                    return self.statement(&t[open..end]);
                }
                if t.get(end).is_some_and(|x| x.text == "else") {
                    return self.statement(&t[end + 1..]);
                }
                return Some(Flow::On);
            }
            "return" => {
                let value = if t.len() == 2 { None } else { Some(self.expression(&t[1..t.len() - 1])?) };
                return Some(Flow::Return(value));
            }
            w if WORDS.contains(&w) => return None,
            _ => {}
        }
        let t = &t[..t.len() - 1];
        // a macro of the file used as a statement
        if let Some(m) = self.world.macros.get(&t[0].text).filter(|_| t.len() > 2 && t[1].text == "(" && after_close(t, 1) == Some(t.len())) {
            if self.depth > 3 {
                return None;
            }
            let args = arguments(&t[2..t.len() - 1]);
            let body = expanded(m, &args)?;
            self.depth += 1;
            let body = if body.last().is_some_and(|x| x.text == ";" || x.text == "}") { body } else { with_semicolon(body) };
            let flow = self.statements(&body)?;
            self.depth -= 1;
            return Some(flow);
        }
        if let Some((kind, took)) = self.declaration(t) {
            for (n, piece) in split_commas(&t[took..]).into_iter().enumerate() {
                let mut k = 0;
                let mut stars = if n == 0 { kind.stars } else { 0 };
                while piece.get(k).is_some_and(|x| x.text == "*") {
                    stars += 1;
                    k += 1;
                }
                let name = piece.get(k).filter(|x| is_ident(&x.text))?.text.clone();
                let own = Type::new(&kind.base, stars);
                let value = match piece.get(k + 1).map(|x| x.text.as_str()) {
                    None => None,
                    Some("=") => Some(self.expression(&piece[k + 2..])?.0),
                    _ => return None,
                };
                let value = value.map(|v| narrowed(v, &own)).transpose_none()?;
                if let Some(old) = self.env.insert(name.clone(), Var { kind: own, value }) {
                    self.hidden.push((name, old));
                }
            }
            return Some(Flow::On);
        }
        self.expression(t)?;
        Some(Flow::On)
    }

    fn declaration(&self, t: &[Tok]) -> Option<(Type, usize)> {
        let (kind, took) = type_at(t)?;
        let name = t.get(took).filter(|x| is_ident(&x.text))?;
        if WORDS.contains(&name.text.as_str()) || self.env.contains_key(&t[0].text) {
            return None;
        }
        Some((kind, took))
    }

    fn test(&mut self, t: &[Tok]) -> Run<bool> {
        let (v, _) = self.expression(t)?;
        self.truth(v)
    }

    fn truth(&mut self, v: Value) -> Run<bool> {
        match v {
            Value::Number(n) => Some(n != 0),
            Value::Address(_) => Some(true),
            Value::Sum(..) => None,
            v => {
                if *self.asked.get_or_insert_with(|| v.clone()) != v {
                    return None;
                }
                Some(!self.null)
            }
        }
    }

    /// The expression's value and type. Assignments to the machine's own variables are made.
    fn expression(&mut self, t: &[Tok]) -> Run<(Value, Type)> {
        self.steps += 1;
        if self.steps > MAX_STEPS || t.is_empty() {
            return None;
        }
        let int = Type::new("s32", 0);
        // assignment
        if let Some(k) = top_level(t, &["=", "+=", "&=", "|=", "-=", "*=", "^=", "<<=", ">>=", "/=", "%="], false) {
            let op = t[k].text.clone();
            let name = match left_name(&t[..k]).filter(|n| self.env.contains_key(n)) {
                Some(name) => name,
                // an object of the program's own set on the way: the assignment's value is what was assigned
                None if op == "=" => return self.effect(t),
                None => return None,
            };
            if op != "=" && op != "+=" {
                return None;
            }
            let (value, _) = self.expression(&t[k + 1..])?;
            let kind = self.env.get(&name)?.kind.clone();
            let value = if op == "+=" {
                if !kind.byte_steps() {
                    return None;
                }
                sum(self.env.get(&name)?.value.clone()?, value)
            } else {
                value
            };
            let value = narrowed(value, &kind)?;
            self.env.get_mut(&name)?.value = Some(value.clone());
            return Some((value, kind));
        }
        if let Some(k) = top_level(t, &["?"], false) {
            let colon = top_level(&t[k..], &[":"], true)? + k;
            return if self.test(&t[..k])? { self.expression(&t[k + 1..colon]) } else { self.expression(&t[colon + 1..]) };
        }
        for (op, and) in [("||", false), ("&&", true)] {
            if let Some(k) = top_level(t, &[op], true) {
                let left = self.test(&t[..k])?;
                if left != and {
                    return Some((Value::Number(left as i64), int));
                }
                let right = self.test(&t[k + 1..])?;
                return Some((Value::Number(right as i64), int));
            }
        }
        if top_level(t, &["|", "^"], true).is_some() {
            return None;
        }
        if let Some(k) = top_level(t, &["&"], true) {
            let (left, _) = self.expression(&t[..k])?;
            let (right, _) = self.expression(&t[k + 1..])?;
            let ((Value::Number(mask), other) | (other, Value::Number(mask))) = (left, right) else { return None };
            return match other {
                Value::Load(2, _) if mask & 0xFFFF == 0 => Some((Value::Number(0), int)),
                Value::Opaque(s, false) if s.starts_with("(u16)") && mask & 0xFFFF == 0 => Some((Value::Number(0), int)),
                Value::Number(n) => Some((Value::Number(n & mask), int)),
                _ => None,
            };
        }
        if let Some(k) = top_level(t, &["==", "!="], true) {
            let (left, _) = self.expression(&t[..k])?;
            let (right, _) = self.expression(&t[k + 1..])?;
            let same = match (left, right) {
                (Value::Number(a), Value::Number(b)) => a == b,
                (v, Value::Number(0)) | (Value::Number(0), v) => !self.truth(v)?,
                _ => return None,
            };
            return Some((Value::Number((same == (t[k].text == "==")) as i64), int));
        }
        if top_level(t, &["<", ">", "<=", ">=", "<<", ">>"], true).is_some() {
            return None;
        }
        if let Some(k) = top_level(t, &["+", "-"], true) {
            if t[k].text == "-" {
                return None;
            }
            let (left, lk) = self.expression(&t[..k])?;
            let (right, rk) = self.expression(&t[k + 1..])?;
            // an integer added to a pointer counts its elements
            let bytes = |a: &Type, b: &Type| a.byte_steps() && b.stars == 0;
            let small = |k: &Type| k.stars == 0;
            if !(bytes(&lk, &rk) || bytes(&rk, &lk) || small(&lk) && small(&rk)) {
                return None;
            }
            return Some((sum(left, right), if lk.stars > 0 { lk } else { rk }));
        }
        if top_level(t, &["*", "/", "%"], true).is_some() {
            return None;
        }
        self.unary(t)
    }

    fn unary(&mut self, t: &[Tok]) -> Run<(Value, Type)> {
        let int = Type::new("s32", 0);
        if let Some((kind, took)) = is_cast(t, self.world, &self.env) {
            let (value, _) = self.unary(&t[took..])?;
            return Some((narrowed(value, &kind)?, kind));
        }
        match t[0].text.as_str() {
            "!" => {
                let (v, _) = self.unary(&t[1..])?;
                return Some((Value::Number(!self.truth(v)? as i64), int));
            }
            "&" => {
                let inner = unwrapped(&t[1..]);
                if inner.len() == 1 && self.env.contains_key(&inner[0].text) {
                    return None;
                }
                // `&*p`, and an object by its spelling
                if inner[0].text == "*" {
                    return self.unary(&inner[1..]);
                }
                let (text, kind) = self.object(inner)?;
                return Some((Value::Address(text), Type::new(&kind.base, kind.stars + 1)));
            }
            "*" => {
                let (value, kind) = self.unary(&t[1..])?;
                if kind.stars == 0 {
                    return None;
                }
                let to = Type::new(&kind.base, kind.stars - 1);
                // `*&t[i]` is the object itself, whose type is not looked up
                let width = if matches!(value, Value::Address(_)) && kind.base.is_empty() { 4 } else { to.width().filter(|&w| w != 1)? };
                return Some((self.load(width, value), to));
            }
            "-" | "~" | "++" | "--" | "sizeof" => return None,
            _ => {}
        }
        if t[0].text == "(" && after_close(t, 0) == Some(t.len()) {
            return self.expression(&t[1..t.len() - 1]);
        }
        if t.len() == 1 {
            let w = t[0].text.as_str();
            if w == "NULL" {
                return Some((Value::Number(0), int));
            }
            if let Some(n) = number(w) {
                return Some((Value::Number(n), int));
            }
            if let Some(var) = self.env.get(w) {
                return Some((var.value.clone()?, var.kind.clone()));
            }
        }
        // the entry read through a record a typed draft made for it (`typed_draft`): `struct { u16 unk0; } *r; r->unk0`
        if t.len() > 2 && t[t.len() - 2].text == "->" {
            let of = &t[..t.len() - 2];
            if of.len() == 1 || of[0].text == "(" && after_close(of, 0) == Some(of.len()) {
                let was = (self.effects.clone(), self.base_read, self.late_effect);
                let read = self.unary(of).filter(|(_, kind)| kind.stars == 1 && first_halfword(self.world.source, &kind.base).is_some_and(|m| m == t[t.len() - 1].text));
                if let Some((value, _)) = read {
                    return Some((self.load(2, value), Type::new("u16", 0)));
                }
                (self.effects, self.base_read, self.late_effect) = was;
            }
        }
        // a call of a helper of the file
        if t.len() > 2 && t[1].text == "(" && after_close(t, 1) == Some(t.len()) {
            if let Some(helper) = self.world.helpers.get(&t[0].text) {
                let args = arguments(&t[2..t.len() - 1]);
                if args.len() != helper.params.len() || self.depth > 3 {
                    return None;
                }
                let mut env = HashMap::new();
                for (arg, (name, kind)) in args.iter().zip(&helper.params) {
                    let (value, _) = self.expression(arg)?;
                    env.insert(name.clone(), Var { kind: kind.clone(), value: Some(narrowed(value, kind)?) });
                }
                let ours = std::mem::replace(&mut self.env, env);
                self.depth += 1;
                let flow = self.statements(&helper.body);
                self.depth -= 1;
                self.env = ours;
                let Flow::Return(Some((value, _))) = flow? else { return None };
                return Some((narrowed(value, &helper.result)?, helper.result.clone()));
            }
        }
        self.opaque(t)
    }

    fn load(&mut self, width: u8, from: Value) -> Value {
        self.base_read = true;
        Value::Load(width, Box::new(from))
    }

    /// An object the machine knows by its spelling only: `name`, `a->b`, `t[i]`, with none of its own variables in it.
    fn object(&mut self, t: &[Tok]) -> Run<(String, Type)> {
        if t.iter().any(|x| self.env.contains_key(&x.text)) || !is_ident(&t[0].text) && t[0].text != "(" && t[0].text != "*" {
            return None;
        }
        if t.iter().any(|x| x.text == "=" || x.text == "++" || x.text == "--" || x.text.ends_with('=') && !["==", "!=", "<=", ">="].contains(&x.text.as_str())) {
            return None;
        }
        // a call is no object
        if (1..t.len()).any(|k| t[k].text == "(" && is_ident(&t[k - 1].text)) {
            return None;
        }
        let kind = if t.len() == 1 { self.global_type(&t[0].text).unwrap_or_default() } else { Type::default() };
        Some((spelled(t), kind))
    }

    fn global_type(&self, name: &str) -> Option<Type> {
        if let Some(kind) = self.world.locals.get(name) {
            return Some(kind.clone());
        }
        for text in [self.world.source, self.world.header] {
            for at in places(text, name) {
                let from = text[..at].rfind([';', '}', '\n']).map_or(0, |p| p + 1);
                let t = tokens(&text[from..at]);
                let Some(skip) = t.iter().position(|x| x.text != "extern" && x.text != "static") else { continue };
                if skip == 0 {
                    continue;
                }
                if text[at + name.len()..].trim_start().starts_with(';') {
                    if let Some((kind, _)) = type_at(&t[skip..]).filter(|&(_, took)| took == t.len() - skip) {
                        return Some(kind);
                    }
                }
            }
        }
        None
    }

    fn opaque(&mut self, t: &[Tok]) -> Run<(Value, Type)> {
        if let Some((text, kind)) = self.object(t) {
            // only pointers and words are handles; an unknown type is taken as the program's own cast will read it
            return Some((self.load(4, Value::Address(text)), kind));
        }
        self.effect(t)
    }

    fn effect(&mut self, t: &[Tok]) -> Run<(Value, Type)> {
        if t.iter().any(|x| self.env.contains_key(&x.text)) {
            return None;
        }
        // anything else: a call, an assignment of the program's own, worked out once
        let text = spelled(t);
        self.effects.push(text.clone());
        self.late_effect |= self.base_read;
        Some((Value::Opaque(text, true), Type::default()))
    }
}

/// The first member of the record type `name` when that is a `u16`: `typedef struct { u16 unk0; } name;`.
fn first_halfword(source: &str, name: &str) -> Option<String> {
    places(source, name).into_iter().find_map(|at| {
        let head = source[..at].trim_end().strip_suffix('}')?;
        if !source[at + name.len()..].trim_start().starts_with(';') {
            return None;
        }
        let open = head.rfind('{')?;
        let words = head[..open].trim_end();
        if words.contains("union") && words.rfind("union") > words.rfind("struct") || !head[..open].contains("typedef") {
            return None;
        }
        let t = tokens(&head[open + 1..]);
        (t.len() >= 3 && t[0].text == "u16" && is_ident(&t[1].text) && t[2].text == ";").then(|| t[1].text.clone())
    })
}

trait TransposeNone<T> {
    fn transpose_none(self) -> Option<Option<T>>;
}

impl<T> TransposeNone<T> for Option<Option<T>> {
    /// `None` when there was a value and it could not be kept; `Some(None)` when there was none.
    fn transpose_none(self) -> Option<Option<T>> {
        match self {
            None => Some(None),
            Some(None) => None,
            Some(Some(v)) => Some(Some(v)),
        }
    }
}

fn number(w: &str) -> Option<i64> {
    let w = w.trim_end_matches(['u', 'U', 'l', 'L']);
    match w.strip_prefix("0x").or(w.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => w.parse().ok(),
    }
}

/// `value` held as `kind`, or `None` when that may change it.
fn narrowed(value: Value, kind: &Type) -> Option<Value> {
    if kind.stars > 0 {
        return Some(value);
    }
    match (kind.width(), &value) {
        (Some(4), _) => Some(value),
        (Some(2), Value::Load(2, _)) => Some(value),
        (Some(2), Value::Number(n)) if (0..0x10000).contains(n) => Some(value),
        // the low half of anything: only a mask above it can be answered
        (Some(2), v) => Some(Value::Opaque(format!("(u16){v:?}"), false)),
        (Some(1), Value::Number(n)) if (0..0x80).contains(n) => Some(value),
        _ => None,
    }
}

fn sum(a: Value, b: Value) -> Value {
    // the halfword first, however the program orders them
    if matches!(b, Value::Load(2, _)) { Value::Sum(Box::new(b), Box::new(a)) } else { Value::Sum(Box::new(a), Box::new(b)) }
}

/// The parentheses around all of it, off.
fn unwrapped(mut t: &[Tok]) -> &[Tok] {
    while t.len() > 2 && t[0].text == "(" && after_close(t, 0) == Some(t.len()) {
        t = &t[1..t.len() - 1];
    }
    t
}

fn left_name(t: &[Tok]) -> Option<String> {
    let t = unwrapped(t);
    (t.len() == 1 && is_ident(&t[0].text)).then(|| t[0].text.clone())
}

/// A binary operator of `ops` outside every bracket: the last one, or the first for the right-binding ones.
fn top_level(t: &[Tok], ops: &[&str], last: bool) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    for (k, tok) in t.iter().enumerate() {
        match tok.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            w if depth == 0 && k > 0 && ops.contains(&w) => {
                // `* & + -` after an operator, or after a cast's `)`, is unary
                let before = &t[k - 1].text;
                let unary = ["*", "&", "+", "-"].contains(&w) && (!word(*before.as_bytes().last().unwrap()) && before != ")" && before != "]" || before == ")" && cast_before(t, k));
                if !unary {
                    found = Some(k);
                    if !last {
                        return found;
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// The bracket that ends before `k` reads as a cast: a type's words and stars alone.
fn cast_before(t: &[Tok], k: usize) -> bool {
    let mut depth = 0i32;
    for j in (0..k).rev() {
        match t[j].text.as_str() {
            ")" => depth += 1,
            "(" => {
                depth -= 1;
                if depth == 0 {
                    let inner = &t[j + 1..k - 1];
                    let Some((kind, took)) = type_at(inner) else { return false };
                    return took == inner.len() && (kind.stars > 0 || kind.width().is_some()) && !(j > 0 && is_ident(&t[j - 1].text));
                }
            }
            _ => {}
        }
    }
    false
}

fn split_commas(t: &[Tok]) -> Vec<Vec<Tok>> {
    let (mut out, mut depth) = (vec![vec![]], 0i32);
    for tok in t {
        match tok.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => {
                out.push(vec![]);
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(tok.clone());
    }
    out
}

fn arguments(t: &[Tok]) -> Vec<Vec<Tok>> {
    if t.is_empty() { vec![] } else { split_commas(t) }
}

fn with_semicolon(mut t: Vec<Tok>) -> Vec<Tok> {
    let at = t.last().map_or(0, |x| x.to);
    t.push(Tok { text: ";".into(), from: at, to: at });
    t
}

fn expanded(m: &Macro, args: &[Vec<Tok>]) -> Option<Vec<Tok>> {
    if args.len() != m.params.len() || m.body.iter().any(|t| t.text == "#") {
        return None;
    }
    let mut out = vec![];
    for tok in &m.body {
        match m.params.iter().position(|p| *p == tok.text) {
            Some(n) => out.extend(args[n].iter().cloned()),
            None => out.push(tok.clone()),
        }
    }
    Some(out)
}

/// The end of the statement at `k`, an `else` that follows an `if` included.
fn statement_end(t: &[Tok], k: usize) -> Option<usize> {
    statement_end_simple(t, k)
}

fn statement_end_simple(t: &[Tok], k: usize) -> Option<usize> {
    match t.get(k)?.text.as_str() {
        "{" => after_close(t, k),
        "do" => {
            let mut j = statement_end_simple(t, k + 1)?;
            while t.get(j)?.text != ";" {
                j += 1;
            }
            Some(j + 1)
        }
        "if" => {
            let body = statement_end_simple(t, after_close(t, k + 1)?)?;
            if t.get(body).is_some_and(|x| x.text == "else") { statement_end_simple(t, body + 1) } else { Some(body) }
        }
        "for" | "while" | "switch" => statement_end_simple(t, after_close(t, k + 1)?),
        "}" | "else" => None,
        _ => {
            let (mut j, mut depth) = (k, 0i32);
            loop {
                match t.get(j)?.text.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth < 0 {
                            return None;
                        }
                    }
                    ";" if depth == 0 => return Some(j + 1),
                    _ => {}
                }
                j += 1;
            }
        }
    }
}

// ---- the file ------------------------------------------------------------------------------------------------------

fn parameters(t: &[Tok]) -> Option<Vec<(String, Type)>> {
    if t.is_empty() || t.len() == 1 && t[0].text == "void" {
        return Some(vec![]);
    }
    split_commas(t)
        .iter()
        .map(|p| {
            let (kind, took) = type_at(p)?;
            (took + 1 == p.len() && is_ident(&p[took].text)).then(|| (p[took].text.clone(), kind))
        })
        .collect()
}

/// The `static` and `inline` functions of the file, by name.
fn helpers(clean: &str, skip: &str) -> HashMap<String, Helper> {
    let t = tokens(clean);
    let mut out = HashMap::new();
    let mut k = 0;
    while k < t.len() {
        if t[k].text == "{" {
            k = match after_close(&t, k) { Some(j) => j, None => break };
            continue;
        }
        let mut j = k;
        while j < t.len() && ["static", "inline", "__inline__", "__inline"].contains(&t[j].text.as_str()) {
            j += 1;
        }
        if j == k {
            k += 1;
            continue;
        }
        let found = type_at(&t[j..]).and_then(|(result, took)| {
            let name = t.get(j + took).filter(|x| is_ident(&x.text))?;
            (t.get(j + took + 1)?.text == "(").then_some(())?;
            let close = after_close(&t, j + took + 1)?;
            (t.get(close)?.text == "{").then_some(())?;
            let end = after_close(&t, close)?;
            let params = parameters(&t[j + took + 2..close - 1])?;
            (name.text != skip).then(|| (name.text.clone(), Helper { result, params, body: t[close + 1..end - 1].to_vec() }))
        });
        if let Some((name, helper)) = found {
            out.insert(name, helper);
        }
        k = j;
    }
    out
}

fn macros(source: &str) -> HashMap<String, Macro> {
    let joined = source.replace("\\\n", "  ");
    let mut out = HashMap::new();
    for line in joined.lines() {
        let Some(rest) = line.trim_start().strip_prefix("#define ") else { continue };
        let rest = rest.trim_start();
        let Some(open) = rest.find('(').filter(|&k| rest[..k].bytes().all(word) && k > 0) else { continue };
        let Some(close) = rest[open..].find(')') else { continue };
        let params = rest[open + 1..open + close].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        out.insert(rest[..open].to_string(), Macro { params, body: tokens(&rest[open + close + 1..]) });
    }
    out
}

/// The function's parameters and every local its blocks declare, by name; `None` for a name declared with two types.
fn local_types(t: &[Tok], open: usize) -> HashMap<String, Type> {
    let mut out: HashMap<String, Type> = HashMap::new();
    if let Some(from) = t[..open].iter().position(|x| x.text == "(") {
        if let Some(params) = parameters(&t[from + 1..open - 1]) {
            out.extend(params);
        }
    }
    let mut k = open + 1;
    while k < t.len() {
        let starts = [";", "{", "}"].contains(&t[k - 1].text.as_str());
        if starts && !WORDS.contains(&t[k].text.as_str()) {
            if let Some((kind, took)) = type_at(&t[k..]) {
                let named = t.get(k + took).is_some_and(|x| is_ident(&x.text)) && t.get(k + took + 1).is_some_and(|x| ["=", ";", ",", "["].contains(&x.text.as_str()));
                if let Some(end) = named.then(|| statement_end_simple(t, k)).flatten() {
                    for (n, piece) in split_commas(&t[k + took..end - 1]).iter().enumerate() {
                        let stars = piece.iter().take_while(|x| x.text == "*").count();
                        if let Some(name) = piece.get(stars) {
                            let own = Type::new(&kind.base, stars + if n == 0 { kind.stars } else { 0 });
                            // two blocks' locals of one name and two types: neither is known by the name alone
                            let own = match out.get(&name.text) {
                                Some(old) if *old != own => Type::new("?", 0),
                                _ => own,
                            };
                            out.insert(name.text.clone(), own);
                        }
                    }
                    k = end;
                    continue;
                }
            }
        }
        k += 1;
    }
    out
}

// ---- sites ---------------------------------------------------------------------------------------------------------

/// Where the handle comes from and what the resolve leaves.
#[derive(Clone, Debug)]
struct Site {
    /// The characters the site takes, in the source.
    from: usize,
    to: usize,
    /// The handle's value as C, whether its address can be taken, and whether working it out does something.
    handle: String,
    addressable: bool,
    effect: bool,
    /// The bank base as C: an object whose address can be taken.
    base: String,
    /// The local that receives the pointer, or none for a call inside an expression.
    into: Option<String>,
    kind: Type,
    /// The site is a declaration's initialiser: `T *into;` has to stay.
    declares: bool,
    /// Another declaration follows: no statement may stand here.
    before_declaration: bool,
    /// Declarations and statements of the run whose variables are read after it: they stay.
    kept: (String, String),
}

/// What two runs of the same statements left in one variable: the handle resolved?
fn resolved(some: &Value, null: &Value, asked: &Value) -> Option<Value> {
    let Value::Sum(half, base) = some else { return None };
    let Value::Load(2, handle) = &**half else { return None };
    if **handle != *asked || !(*null == Value::Number(0) || null == asked) {
        return None;
    }
    matches!(&**base, Value::Load(4, at) if matches!(**at, Value::Address(_) | Value::Number(_))).then(|| (**base).clone())
}

fn handle_text(asked: &Value) -> Option<(String, bool, bool)> {
    match asked {
        Value::Load(4, at) => match &**at {
            Value::Address(text) => Some((text.clone(), true, false)),
            Value::Number(n) => Some((format!("*(u32 *)0x{n:08X}"), true, false)),
            _ => None,
        },
        Value::Opaque(text, effect) if !text.starts_with("(u16)") => {
            let loose = tokens(text).iter().any(|x| x.text == "=" || x.text == "?");
            Some((if loose { format!("({text})") } else { text.clone() }, false, *effect))
        }
        _ => None,
    }
}

fn base_text(base: &Value) -> Option<String> {
    let Value::Load(4, at) = base else { return None };
    match &**at {
        Value::Address(text) => Some(text.clone()),
        Value::Number(n) => Some(format!("*(s32 *)0x{n:08X}")),
        _ => None,
    }
}

/// Run `t` for both kinds of handle. The final variables of each, with the handle that was asked about.
fn both<'a>(world: &'a World<'a>, env: &HashMap<String, Var>, t: &[Tok]) -> Option<(Machine<'a>, Machine<'a>, Value)> {
    let mut some = Machine::new(world, env.clone(), false);
    let mut null = Machine::new(world, env.clone(), true);
    if !matches!(some.statements(t)?, Flow::On) || !matches!(null.statements(t)?, Flow::On) {
        return None;
    }
    let asked = some.asked.clone()?;
    (null.asked.as_ref() == Some(&asked) && some.effects.len() <= 1 && null.effects == some.effects && !some.late_effect).then_some((some, null, asked))
}

#[derive(Clone)]
struct File {
    source: String,
    clean: String,
    top: usize,
    open: usize,
    end: usize,
}

fn sites(file: &File, world: &World, t: &[Tok]) -> Vec<Site> {
    let mut found: Vec<Site> = vec![];
    let open = match t.iter().position(|x| x.text == "{") { Some(k) => k, None => return vec![] };
    blocks(file, world, t, open + 1, after_close(t, open).map_or(t.len(), |e| e - 1), &mut found);
    // calls inside an expression
    for k in open + 1..t.len() {
        let Some(helper) = world.helpers.get(&t[k].text).filter(|_| t.get(k + 1).is_some_and(|x| x.text == "(")) else { continue };
        let Some(close) = after_close(t, k + 1) else { continue };
        if found.iter().any(|s| s.from < t[close - 1].to && t[k].from < s.to) {
            continue;
        }
        let args = &t[k..close];
        let mut call = |null: bool| -> Option<(Value, Machine)> {
            let mut m = Machine::new(world, HashMap::new(), null);
            let (value, _) = m.unary(args)?;
            Some((value, m))
        };
        let (Some((some, m)), Some((null, n))) = (call(false), call(true)) else { continue };
        let Some(asked) = m.asked.clone().filter(|a| n.asked.as_ref() == Some(a) && m.effects.len() <= 1 && m.effects == n.effects && !m.late_effect) else { continue };
        let site = resolved(&some, &null, &asked).and_then(|base| Some((handle_text(&asked)?, base_text(&base)?)));
        let Some(((handle, addressable, effect), base)) = site else { continue };
        found.push(Site {
            from: t[k].from,
            to: t[close - 1].to,
            addressable: addressable && !world.locals.contains_key(&handle),
            handle,
            effect,
            base,
            into: None,
            kind: helper.result.clone(),
            declares: false,
            before_declaration: false,
            kept: Default::default(),
        });
    }
    found.sort_by_key(|s| s.from);
    found
}

/// The statements of one block, longest run first, then the blocks inside what was not taken.
fn blocks(file: &File, world: &World, t: &[Tok], from: usize, to: usize, found: &mut Vec<Site>) {
    let mut starts = vec![];
    let mut k = from;
    while k < to {
        // a label or a case in front of a statement
        if t[k].text == "case" || t.get(k + 1).is_some_and(|x| x.text == ":") && is_ident(&t[k].text) {
            while k < to && t[k].text != ":" {
                k += 1;
            }
            k += 1;
            starts.push((usize::MAX, k));
            continue;
        }
        let Some(end) = statement_end(t, k).filter(|&e| e <= to) else { return };
        starts.push((k, end));
        k = end;
    }
    let mut n = 0;
    while n < starts.len() {
        if starts[n].0 == usize::MAX {
            n += 1;
            continue;
        }
        // the longest run from here that is one resolve
        let longest = |n: usize| {
            let run = (n..starts.len().min(n + 8)).take_while(|&j| starts[j].0 != usize::MAX).collect::<Vec<_>>();
            run.iter().rev().find_map(|&j| Some((site_of(file, world, t, &starts[n..=j], to, starts.get(j + 1))?, j)))
        };
        if let Some((mut site, mut j)) = longest(n) {
            // one that starts later may reach further: the copy after the join is part of it, a declaration before it is not
            for (other, end) in (n + 1..=j).filter(|&m| starts[m].0 != usize::MAX).filter_map(longest) {
                if end > j {
                    (site, j) = (other, end);
                }
            }
            found.push(site);
            n = j + 1;
            continue;
        }
        inner(file, world, t, starts[n].0, starts[n].1, found);
        n += 1;
    }
}

/// The blocks of a statement that is no site itself.
fn inner(file: &File, world: &World, t: &[Tok], from: usize, to: usize, found: &mut Vec<Site>) {
    match t[from].text.as_str() {
        "{" => blocks(file, world, t, from + 1, to - 1, found),
        "do" => {
            if let Some(end) = statement_end_simple(t, from + 1) {
                inner(file, world, t, from + 1, end, found);
            }
        }
        "if" | "for" | "while" | "switch" => {
            let Some(body) = after_close(t, from + 1) else { return };
            let Some(end) = statement_end_simple(t, body) else { return };
            inner(file, world, t, body, end, found);
            if t.get(end).is_some_and(|x| x.text == "else") && end < to {
                inner(file, world, t, end + 1, to, found);
            }
        }
        _ => {}
    }
}

fn site_of(file: &File, world: &World, t: &[Tok], run: &[(usize, usize)], block: usize, next: Option<&(usize, usize)>) -> Option<Site> {
    let (from, to) = (run.first()?.0, run.last()?.1);
    let all = &t[from..to];
    let text = |k: usize| t[k].text.as_str();
    // cheap refusals: a run has to test, or enter something of the file that may
    if !all.iter().any(|x| x.text == "if" || x.text == "?" || world.helpers.contains_key(&x.text) || world.macros.contains_key(&x.text)) {
        return None;
    }
    if WORDS.contains(&text(from)) && !["if", "do"].contains(&text(from)) || all.len() > 260 {
        return None;
    }
    // Every local the run writes is the machine's, and holds what it held before until then; the others keep their names
    // and are opaque.
    let declared: Vec<Vec<String>> = run.iter().map(|&(a, b)| declared_by(&t[a..b])).collect();
    let writes: Vec<String> = written(world, all, 0);
    let mut env: HashMap<String, Var> = HashMap::new();
    for name in &writes {
        if let Some(kind) = world.locals.get(name).filter(|_| !declared.iter().flatten().any(|d| d == name)) {
            let value = (kind.width() == Some(4)).then(|| Value::Opaque(name.clone(), false));
            env.insert(name.clone(), Var { kind: kind.clone(), value });
        }
    }
    let (some, null, asked) = both(world, &env, all)?;
    let mut into = None;
    let mut base = None;
    for (name, var) in &some.env {
        let (Some(a), Some(b)) = (&var.value, null.env.get(name).and_then(|v| v.value.as_ref())) else { continue };
        if let Some(found) = resolved(a, b, &asked) {
            // the last one written is what the run is for; another must be dead
            let later = writes.iter().rposition(|w| w == name);
            if into.as_ref().is_none_or(|(_, at)| later > *at) {
                into = Some((name.clone(), later));
                base = Some(found);
            }
        }
    }
    let (into, _) = into?;
    let (handle, addressable, effect) = handle_text(&asked)?;
    let base = base_text(&base?)?;
    if world.locals.contains_key(&base) {
        return None;
    }
    // what is read after the run stays, with what it is made of
    let body: Vec<char> = file.clean.chars().collect();
    let own = |name: &str| declared.iter().flatten().any(|d| d == name);
    let mut wanted: Vec<String> = vec![];
    for (name, var) in some.env.iter().filter(|(n, _)| **n != into) {
        if var.value.is_none() || var.value == Some(Value::Opaque(name.clone(), false)) {
            continue;
        }
        let read = if own(name) { t[to..block].iter().any(|x| x.text == *name) } else { !super::rules::never_read_after(&body, file.open, file.end, t[to - 1].to, &cs(name)) };
        if read {
            wanted.push(name.clone());
        }
    }
    let mut stays = vec![false; run.len()];
    let mut n = 0;
    while n < wanted.len() {
        let name = wanted[n].clone();
        n += 1;
        let sets: Vec<usize> = (0..run.len()).filter(|&k| written(world, &t[run[k].0..run[k].1], 0).contains(&name)).collect();
        let &[at] = &sets[..] else { return None };
        let s = &t[run[at].0..run[at].1];
        // one plain statement, with nothing in it that the replacement does too
        let equal = s.iter().position(|x| x.text == "=")?;
        if WORDS.contains(&s[0].text.as_str()) || s[0].text == "{" || names(&handle).contains(&name) || writes.iter().filter(|w| **w == name).count() != 1 {
            return None;
        }
        if s.iter().filter(|x| x.text == "=").count() != 1 || s.iter().any(|x| x.text.ends_with('=') && x.text != "=" || x.text == "++" || x.text == "--") {
            return None;
        }
        if (1..s.len()).any(|k| s[k].text == "(" && is_ident(&s[k - 1].text)) || !some.effects.is_empty() && !s[equal..].iter().any(|x| x.text == "&") {
            return None;
        }
        stays[at] = true;
        for x in &s[equal + 1..] {
            if x.text == into {
                return None;
            }
            if writes.contains(&x.text) && !wanted.contains(&x.text) {
                wanted.push(x.text.clone());
            }
        }
    }
    // a run that ends in a statement of the program's own reached past the resolve, and would put that in front of it
    if stays.last() == Some(&true) {
        return None;
    }
    let mut declares = own(&into);
    let mut kept = (String::new(), String::new());
    for (k, &(a, b)) in run.iter().enumerate() {
        let line = &file.source[t[a].from..t[b - 1].to];
        let bare = !declared[k].is_empty() && !t[a..b].iter().any(|x| x.text == "=");
        // a declaration of what only the rest of the block uses stays too
        let used = |d: &String| *d == into || wanted.contains(d) || t[to..block].iter().any(|x| x.text == *d);
        if bare && declared[k].iter().any(used) || stays[k] && !declared[k].is_empty() {
            if declared[k].contains(&into) {
                if !bare {
                    return None;
                }
                declares = false;
            }
            kept.0.push_str(&format!("{line} "));
        } else if stays[k] {
            kept.1.push_str(&format!("{line} "));
        }
    }
    let kind = some.env.get(&into)?.kind.clone();
    if kind.base == "?" {
        return None;
    }
    let before_declaration = next.is_some_and(|&(k, _)| k != usize::MAX && !declared_by(&t[k..statement_end(t, k).unwrap_or(k + 1)]).is_empty());
    Some(Site {
        from: t[from].from,
        to: t[to - 1].to,
        addressable: addressable && !world.locals.contains_key(&handle),
        handle,
        effect,
        base,
        into: Some(into),
        kind,
        declares,
        before_declaration,
        kept,
    })
}

/// The names a statement declares, none when it is no declaration.
fn declared_by(run: &[Tok]) -> Vec<String> {
    if run.len() < 3 || WORDS.contains(&run[0].text.as_str()) || !is_ident(&run[0].text) {
        return vec![];
    }
    let Some((_, took)) = type_at(run) else { return vec![] };
    let named = run.get(took).is_some_and(|x| is_ident(&x.text)) && run.get(took + 1).is_some_and(|x| ["=", ";", ",", "["].contains(&x.text.as_str()));
    if !named {
        return vec![];
    }
    split_commas(&run[took..run.len() - 1]).iter().filter_map(|p| p.iter().find(|x| x.text != "*").map(|x| x.text.clone())).collect()
}

/// The names a run assigns, in order, through the macros it uses too.
fn written(world: &World, t: &[Tok], depth: usize) -> Vec<String> {
    let mut out = vec![];
    for k in 0..t.len() {
        if t[k].text == "=" || t[k].text == "+=" {
            let mut j = k;
            while j > 0 && t[j - 1].text == ")" {
                j -= 1;
            }
            if j > 0 && is_ident(&t[j - 1].text) && !(j > 1 && ["->", "."].contains(&t[j - 2].text.as_str())) {
                out.push(t[j - 1].text.clone());
            }
        }
        if depth < 3 && t.get(k + 1).is_some_and(|x| x.text == "(") {
            if let (Some(m), Some(close)) = (world.macros.get(&t[k].text), after_close(t, k + 1)) {
                if let Some(body) = expanded(m, &arguments(&t[k + 2..close - 1])) {
                    out.extend(written(world, &body, depth + 1));
                }
            }
        }
    }
    out
}

// ---- forms ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    /// handle, then base
    Handle,
    /// base, then handle
    Base,
    /// the base's address, the handle, the base
    Bank,
    /// both addresses, then both values
    Slots,
    /// the handle, then the base's address and value in one local
    OneLocal,
    /// the slot's address and the handle in one local, the base's address between them
    SlotInHandle,
    /// the handle, the base's address, a copy of the handle, the base
    Copied,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Dead {
    No,
    Handle,
    Two,
    /// one before the test, and one after the load that reads the loaded halfword as a byte
    Byte,
    /// one that sets the local the word is assigned to after the join
    Into,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    /// the result's own local all along
    Direct,
    /// a word of the block, assigned to the local after the join
    Local,
    /// assigned to the local in both arms
    Arms,
    /// all of it under a first test of the handle, whose other arm sets the local to 0
    Guarded,
    /// the same with an empty loop ending that arm, which keeps the copy in it
    GuardedKept,
    /// the same with a never-true call after that loop, of a function that does not return (GCC 2's `const volatile` one): the inner test then branches to the arm's own `b`, not past it
    GuardedCall,
    /// the same with a word of the block, assigned to the local after the join
    GuardedLocal,
    /// the same with the local assigned in both arms
    GuardedArms,
    /// a helper's returned word
    Helper,
    /// a helper's local that starts at 0
    Seeded,
    /// the same, stored through the local's address: one copy more
    Placed,
    /// a helper around that one, with a local of its own that starts at 0
    Nested,
    /// a helper that writes through a pointer to the local, which starts at 0
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Form {
    order: Order,
    result: Ends,
    fence: bool,
    volatile: bool,
    dead: Dead,
    /// The base's address is one local of the function, for every site written so.
    shared: bool,
}

impl Form {
    fn helper(&self) -> bool {
        matches!(self.result, Ends::Helper | Ends::Seeded | Ends::Placed | Ends::Nested | Ends::Out)
    }
}

/// The spellings matched functions used, the likely first. `v` reads the halfword as volatile, `f` fences the base's read.
fn forms() -> Vec<Form> {
    use Dead::{Byte, Handle as H, Into, No, Two};
    use Order::*;
    use Ends::*;
    let form = |order, result, marks: &str, dead| Form { order, result, fence: marks.contains('f'), volatile: marks.contains('v'), dead, shared: false };
    vec![
        form(Copied, Local, "f", H),
        form(Slots, Local, "f", Into),
        form(Bank, Helper, "f", No),
        form(Slots, Direct, "f", H),
        form(Bank, Seeded, "f", H),
        form(OneLocal, Seeded, "", H),
        form(SlotInHandle, Direct, "", H),
        form(OneLocal, Direct, "", H),
        form(Bank, GuardedArms, "", Byte),
        form(Bank, GuardedLocal, "f", Two),
        form(OneLocal, Nested, "v", Two),
        form(Bank, Direct, "", No),
        form(SlotInHandle, Placed, "", H),
        form(Slots, Helper, "f", H),
        form(Bank, Helper, "fv", No),
        form(Copied, Local, "f", Byte),
        form(SlotInHandle, Seeded, "", H),
        form(Bank, Guarded, "", Byte),
        form(Bank, GuardedKept, "", Byte),
        form(Bank, GuardedCall, "", Byte),
        form(Handle, Direct, "v", H),
        form(Copied, Direct, "f", H),
        form(Handle, Direct, "f", Byte),
        form(Bank, Local, "f", H),
        form(OneLocal, Local, "", H),
        form(Slots, Local, "f", H),
        form(Handle, Local, "f", H),
        form(Bank, Out, "f", H),
        form(Slots, Arms, "f", H),
        form(Base, Direct, "", No),
        form(Bank, Direct, "v", Byte),
    ]
}

/// The statements that leave the resolved pointer in `h` (a word), for a handle and a base spelled `handle`, `base`.
fn steps(form: &Form, into: &str, h: &str, slot: &str, handle: &str, base: &str, cast: &str) -> String {
    let u16s = if form.volatile { "volatile u16 *" } else { "u16 *" };
    let read = |what: &str| {
        let line = format!("__base = {what};");
        if form.fence { format!("do {{ {line} }} while (0);") } else { line }
    };
    let bank = if form.shared { SHARED } else { "__bank" };
    let load = match form.order {
        Order::Handle => format!("{h} = {cast}{handle}; {}", read(&format!("(u32){base}"))),
        Order::Base => format!("{} {h} = {cast}{handle};", read(&format!("(u32){base}"))),
        Order::Bank => format!("{bank} = (u32 *)&{base}; {h} = {cast}{handle}; {}", read(&format!("*{bank}"))),
        Order::Slots => format!("__slot = (u32 *){slot}; {bank} = (u32 *)&{base}; {h} = {cast}*__slot; {}", read(&format!("*{bank}"))),
        Order::OneLocal => format!("{h} = {cast}{handle}; __base = (u32)&{base}; {}", read("*(u32 *)__base")),
        Order::SlotInHandle => format!("{h} = {cast}{slot}; {bank} = (u32 *)&{base}; {h} = {cast}*(u32 *){h}; {}", read(&format!("*{bank}"))),
        Order::Copied => format!("__slot = (u32 *){handle}; {bank} = (u32 *)&{base}; {h} = {cast}__slot; {}", read(&format!("*{bank}"))),
    };
    let word = if cast.is_empty() || cast == "(u32)" { h.to_string() } else { format!("(u32){h}") };
    let (pre, post) = match form.dead {
        Dead::No => (String::new(), String::new()),
        Dead::Handle => (String::new(), format!(" if ({word} & 0x10000) {h} = 0;")),
        Dead::Byte => (format!(" if ((u16){word} & 0x10000) {h} = 0;"), format!(" if ((u8){word} & 0x100) {h} = 0;")),
        Dead::Into => (String::new(), format!(" if ({word} & 0x10000) {into} = 0;")),
        Dead::Two => (format!(" if ((u16){word} & 0x10000) {h} = 0;"), format!(" if ((u16){word} & 0x10000) {h} = 0;")),
    };
    let to_pointer = if cast == "(u32)" { "" } else { cast };
    let halfword = if to_pointer.is_empty() { format!("*({u16s}){h}") } else { format!("{to_pointer}(u32)*({u16s}){h}") };
    let add = if to_pointer.is_empty() { format!("{h} += __base;") } else { format!("{h} = {to_pointer}((u32){h} + __base);") };
    format!("{load}{pre} if ({h}) {{ {h} = {halfword};{post} {add} }}")
}

fn needed(form: &Form) -> String {
    let mut out = " u32 __base;".to_string();
    if !form.shared && matches!(form.order, Order::Bank | Order::Slots | Order::SlotInHandle | Order::Copied) {
        out.push_str(" u32 *__bank;");
    }
    if matches!(form.order, Order::Slots | Order::Copied) {
        out.push_str(" u32 *__slot;");
    }
    out
}

fn helper_name(site: &Site, form: &Form) -> String {
    let order = match form.order {
        Order::Handle => "handle",
        Order::Base => "base",
        Order::Bank => "bank",
        Order::Slots => "slots",
        Order::OneLocal => "word",
        Order::SlotInHandle => "slot",
        Order::Copied => "copied",
    };
    let result = match form.result {
        Ends::Seeded | Ends::Placed => "_seeded",
        Ends::Nested => "_nested",
        Ends::Out => "_out",
        _ => "",
    };
    let dead = match form.dead {
        Dead::No => "",
        Dead::Handle => "_h",
        Dead::Two => "_hh",
        Dead::Byte => "_hb",
        Dead::Into => "",
    };
    let kind: String = site.kind.spelled().chars().map(|c| if c == '*' { 'p' } else if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("__resolve_{kind}_{order}{result}{dead}{}{}", if form.fence { "_f" } else { "" }, if form.volatile { "_v" } else { "" })
}

/// `(what takes the site's place, the helper it calls)`, or none when the form can't say this site.
fn written_as(site: &Site, form: &Form) -> Option<(String, Option<(String, String)>)> {
    let to = format!("({})", site.kind.spelled());
    if site.kind.stars == 0 && site.kind.width() != Some(4) {
        return None;
    }
    let slots = matches!(form.order, Order::Slots | Order::SlotInHandle);
    if slots && !site.addressable || form.order == Order::Base && site.effect {
        return None;
    }
    let slot = format!("&{}", site.handle);
    if !form.helper() {
        let into = site.into.as_ref()?;
        if site.before_declaration && site.declares {
            return None;
        }
        // the local itself may be in the handle's spelling (`o = o->next`): it is set before the rest is read
        let same = names(&site.handle).contains(into);
        let head = if site.declares { format!("{}{into}; ", spaced(&site.kind)) } else { String::new() };
        let guarded = matches!(form.result, Ends::Guarded | Ends::GuardedKept | Ends::GuardedCall | Ends::GuardedLocal | Ends::GuardedArms);
        // the handle is worked out twice under a guard, and the local may be what it is read through
        if guarded && (site.effect || same && !(names(&site.handle).len() == 1 && matches!(form.result, Ends::Guarded | Ends::GuardedKept | Ends::GuardedCall))) {
            return None;
        }
        let text = match form.result {
            Ends::GuardedLocal => format!("{head}{{ u32 __h;{} if ({}) {{ {} }} else __h = 0; {into} = {to}__h; }}", needed(form), site.handle, steps(form, into, "__h", &slot, &site.handle, &site.base, "(u32)")),
            Ends::GuardedArms => format!("{head}{{ u32 __h;{} if ({}) {{ {} {into} = {to}__h; }} else {into} = 0; }}", needed(form), site.handle, steps(form, into, "__h", &slot, &site.handle, &site.base, "(u32)")),
            Ends::Direct | Ends::Guarded | Ends::GuardedKept | Ends::GuardedCall => {
                if same && form.order == Order::SlotInHandle {
                    return None;
                }
                let cast = if site.kind.stars == 0 { "(u32)".to_string() } else { to };
                let steps = steps(form, into, into, &slot, &site.handle, &site.base, &cast);
                if site.kind.stars == 0 && site.kind.base != "u32" {
                    return None;
                }
                if guarded {
                    let kept = match form.result {
                        Ends::GuardedKept => " do { } while (0);",
                        Ends::GuardedCall => " do { } while (0); if ((u8)__base & 0x100) ((__Never *)0)();",
                        _ => "",
                    };
                    format!("{head}{{{} if ({}) {{ {steps}{kept} }} else {into} = 0; }}", needed(form), site.handle)
                } else {
                    format!("{head}{{{} {steps} }}", needed(form))
                }
            }
            Ends::Local => format!("{head}{{ u32 __h;{} {} {into} = {to}__h; }}", needed(form), steps(form, into, "__h", &slot, &site.handle, &site.base, "(u32)")),
            _ => {
                let steps = steps(form, into, "__h", &slot, &site.handle, &site.base, "(u32)");
                let steps = format!("{} {into} = {to}__h; }} else {into} = 0;", steps.strip_suffix(" }")?);
                format!("{head}{{ u32 __h;{} {steps} }}", needed(form))
            }
        };
        // file scope, where a helper would go; with a `void` result GCC 2 does not take the qualifiers as "never returns"
        let never = (form.result == Ends::GuardedCall).then(|| ("__Never".to_string(), "typedef int __Fn(void);\ntypedef const volatile __Fn __Never;\n".to_string()));
        return Some((text, never));
    }
    if form.order == Order::OneLocal && form.fence || form.order == Order::Copied {
        return None;
    }
    // the helper: what it is given, in the order the form reads them
    let (params, args) = match form.order {
        Order::Handle | Order::Base | Order::OneLocal => ("u32 __h".to_string(), format!("(u32){}", site.handle)),
        Order::Bank => ("u32 *__bank, u32 __h".to_string(), format!("(u32 *)&{}, (u32){}", site.base, site.handle)),
        Order::Slots => ("u32 *__slot, u32 *__bank".to_string(), format!("(u32 *){slot}, (u32 *)&{}", site.base)),
        Order::SlotInHandle => ("u32 __h, u32 *__bank".to_string(), format!("(u32){slot}, (u32 *)&{}", site.base)),
        Order::Copied => return None,
    };
    let word_result = form.result == Ends::Helper;
    let own = match form.order {
        Order::Slots => " u32 __h; u32 __base;",
        _ => " u32 __base;",
    };
    let inner = steps(form, "", "__h", "__slot", "__h", &site.base, "(u32)");
    // the addresses came in as arguments
    let inner = inner
        .replacen(&format!("__bank = (u32 *)&{}; ", site.base), "", 1)
        .replacen("__slot = (u32 *)__slot; ", "", 1)
        .replacen("__h = (u32)__h; ", "", 1)
        .replacen(" __h = (u32)__h;", "", 1)
        .replacen("__h = (u32)__slot; ", "", 1);
    let name = helper_name(site, form);
    let result = spaced(&site.kind);
    match form.result {
        Ends::Out => {
            let into = site.into.as_ref()?;
            if site.kind.stars == 0 || site.before_declaration || names(&site.handle).contains(into) {
                return None;
            }
            let head = if site.declares { format!("{result}{into} = 0; ") } else { format!("{into} = 0; ") };
            let text = format!("static inline void {name}({params}, {}__out) {{{own} {inner} *__out = {to}__h; }}\n", spaced(&Type::new(&site.kind.base, site.kind.stars + 1)));
            Some((format!("{head}{name}({args}, &{into});"), Some((name, text))))
        }
        _ => {
            let text = if word_result {
                format!("static inline {result}{name}({params}) {{{own} {inner} return {to}__h; }}\n")
            } else {
                format!("static inline {result}{name}({params}) {{{own} {result}__r = 0; {inner} __r = {to}__h; return __r; }}\n")
            };
            let text = if form.result == Ends::Nested {
                let names: Vec<&str> = params.split(", ").map(|p| p.rsplit([' ', '*']).next().unwrap_or(p)).collect();
                format!("{}static inline {result}{name}({params}) {{ {result}__r = 0; __r = {name}_inner({}); return __r; }}\n", text.replacen(&format!("{name}("), &format!("{name}_inner("), 1), names.join(", "))
            } else {
                text
            };
            let call = format!("{name}({args})");
            if form.result == Ends::Placed && (site.into.is_none() || site.before_declaration) {
                return None;
            }
            let place = match &site.into {
                Some(into) if form.result == Ends::Placed => format!("{}*&{into} = {call};", if site.declares { format!("{result}{into}; ") } else { String::new() }),
                Some(into) if site.declares => format!("{result}{into} = {call};"),
                Some(into) => format!("{into} = {call};"),
                None => call,
            };
            Some((place, Some((name, text))))
        }
    }
}

fn spaced(kind: &Type) -> String {
    let s = kind.spelled();
    if kind.stars > 0 { s } else { format!("{s} ") }
}

fn names(text: &str) -> Vec<String> {
    tokens(text).into_iter().map(|t| t.text).filter(|w| is_ident(w)).collect()
}

/// Is `name` declared outside every function?
fn outer(clean: &str, name: &str) -> bool {
    places(clean, name).iter().any(|&at| clean[..at].bytes().fold(0i32, |d, c| d + (c == b'{') as i32 - (c == b'}') as i32) == 0)
}

/// The `extern` line for `name` inside a function, as a line of the file.
fn inner_extern(clean: &str, name: &str) -> Option<String> {
    places(clean, name).into_iter().find_map(|at| {
        let from = clean[..at].rfind([';', '{', '}'])? + 1;
        let line = clean[from..at + clean[at..].find(';')? + 1].trim();
        line.starts_with("extern ").then(|| format!("{line}\n"))
    })
}

/// The source with each site of `chosen` in its form.
fn child(file: &File, chosen: &[(&Site, Form)]) -> Option<String> {
    let mut externs: Vec<String> = vec![];
    let mut out = String::with_capacity(file.source.len() + 400);
    let mut added: Vec<(String, String)> = vec![];
    let shared = chosen.iter().any(|(_, f)| f.shared) && places(&file.source, SHARED).is_empty();
    let mut at = if shared { file.open + 1 } else { file.top };
    let mut body = if shared { format!("{}\n    u32 *{SHARED};", &file.source[file.top..at]) } else { String::new() };
    for (site, form) in chosen {
        let (text, helper) = written_as(site, form)?;
        if let Some(h) = helper.filter(|h| !added.iter().any(|a| a.0 == h.0)) {
            // the shape was written by an earlier step already
            if places(&file.source, &h.0).is_empty() {
                added.push(h);
            }
        }
        // a base only a helper's own `extern` declares
        if is_ident(&site.base) && !outer(&file.clean, &site.base) {
            if let Some(line) = inner_extern(&file.clean[..file.top], &site.base).filter(|l| !externs.contains(l)) {
                externs.push(line);
            }
        }
        body.push_str(&file.source[at..site.from]);
        let (kept, set) = &site.kept;
        body.push_str(&if site.declares { format!("{kept}{text} {set}") } else { format!("{kept}{set}{text}") });
        at = site.to;
    }
    body.push_str(&file.source[at..]);
    out.push_str(&file.source[..file.top]);
    for line in &externs {
        out.push_str(line);
    }
    for (_, text) in &added {
        out.push_str(text);
    }
    out.push_str(&body);
    let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    (plain(&out) != plain(&file.source)).then_some(out)
}

/// One reading of the source: the function's tokens and everything its statements may name.
#[derive(Clone)]
struct Parsed {
    name: String,
    file: File,
    t: Vec<Tok>,
    helpers: HashMap<String, Helper>,
    macros: HashMap<String, Macro>,
    locals: HashMap<String, Type>,
}

fn parsed(source: &[char], name: &[char]) -> Option<Parsed> {
    let (start, end) = find(source, name)?;
    let clean: String = blank(source).iter().collect();
    let own: String = name.iter().collect();
    let t: Vec<Tok> = tokens(&clean[start..end]).into_iter().map(|x| Tok { from: x.from + start, to: x.to + start, text: x.text }).collect();
    let open = t.iter().position(|x| x.text == "{")?;
    // code the machine can't place: a site under a directive may be compiled or not
    if clean[t[open].from..end].contains('#') {
        return None;
    }
    let (helpers, macros, locals) = (helpers(&clean[..start], &own), macros(&clean), local_types(&t, open));
    let top = clean[..start].rfind('\n').map_or(0, |p| p + 1);
    let file = File { source: source.iter().collect(), clean, top, open: t[open].from, end };
    Some(Parsed { name: own, file, t, helpers, macros, locals })
}

impl Parsed {
    fn sites(&self, header: &str) -> Vec<Site> {
        let world = World { source: &self.file.clean[..self.t[0].from], header, helpers: &self.helpers, macros: &self.macros, locals: &self.locals };
        sites(&self.file, &world, &self.t)
    }

    /// The source with the macros written out that hold statements with a test and are no resolve themselves: a digit
    /// drawer's `DIGIT(i, n)` holds its resolve and everything after it.
    fn opened(&self, sites: &[Site]) -> Option<Vec<char>> {
        let (mut out, mut at, mut k, mut grown) = (String::new(), 0, 1, 0);
        while k + 1 < self.t.len() {
            let tok = &self.t[k];
            let statement = [";", "{", "}", ")", "else", "do", ":"].contains(&self.t[k - 1].text.as_str());
            let body = self.macros.get(&tok.text).filter(|_| statement && self.t[k + 1].text == "(").and_then(|m| {
                let close = after_close(&self.t, k + 1)?;
                let body = expanded(m, &arguments(&self.t[k + 2..close - 1]))?;
                (body.iter().any(|x| self.macros.contains_key(&x.text) || x.text == "if") && !sites.iter().any(|s| s.from <= tok.from && tok.from < s.to)).then_some((close, body))
            });
            let Some((close, body)) = body else {
                k += 1;
                continue;
            };
            grown += body.len();
            // blanked text (a string in an argument) can't be written back
            if grown > 4000 || self.file.source.get(tok.from..self.t[close - 1].to) != self.file.clean.get(tok.from..self.t[close - 1].to) {
                return None;
            }
            out.push_str(&self.file.source[at..tok.from]);
            out.push_str(&body.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" "));
            at = self.t[close - 1].to;
            k = close;
        }
        out.push_str(&self.file.source[at..]);
        (at > 0).then(|| cs(&out))
    }
}

/// The function's own sites with the reading they were found in, then those of each `static` helper it calls that has
/// some (a menu's `select(next)` with both its resolves inside).
fn located(source: &[char], name: &[char], header: &str) -> Vec<(Parsed, Vec<Site>)> {
    let Some(own) = parsed(source, name) else { return vec![] };
    let mut called: Vec<String> = vec![];
    for (k, x) in own.t.iter().enumerate().skip(1) {
        if is_ident(&x.text) && own.t.get(k + 1).is_some_and(|p| p.text == "(") && !called.contains(&x.text) {
            called.push(x.text.clone());
        }
    }
    let local = |name: &String| {
        let start = find(source, &cs(name))?.0;
        let head = &own.file.clean[own.file.clean[..start].rfind([';', '}']).map_or(0, |p| p + 1)..own.file.clean[start..].find('{')? + start];
        (head.contains("static") || head.contains("inline")).then(|| parsed(source, &cs(name)))?
    };
    let opened = |mut read: Parsed| {
        let mut found = read.sites(header);
        for _ in 0..2 {
            let Some(open) = read.opened(&found).and_then(|text| parsed(&text, &cs(&read.name))) else { break };
            let more = open.sites(header);
            if more.len() <= found.len() {
                break;
            }
            (read, found) = (open, more);
        }
        (!found.is_empty()).then_some((read, found))
    };
    opened(own.clone()).into_iter().chain(called.iter().filter_map(local).filter_map(opened)).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().chain(name).all(char::is_ascii) {
        return vec![];
    }
    let header: String = header.iter().collect();
    let mut places = located(source, name, &header).into_iter();
    let Some((read, mut found)) = places.next() else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    // a helper's own site changes at every call of the helper: one at a time, beside the function's
    let mut inside = MAX_INSIDE;
    for (read, found) in places {
        for (site, form) in found.iter().flat_map(|s| forms().into_iter().map(move |f| (s, f))) {
            if let Some(c) = (inside > 0 && written_as(site, &form).is_some()).then(|| child(&read.file, &[(site, form)])).flatten() {
                inside -= 1;
                out.push((cs(EACH), cs(&c)));
            }
        }
    }
    let file = read.file;
    found.truncate(MAX_SITES);
    let mut seen: Vec<String> = vec![];
    let mut offer = |family: &str, chosen: &[(&Site, Form)]| {
        let Some(c) = (!chosen.is_empty()).then(|| child(&file, chosen)).flatten().filter(|c| !seen.contains(c)) else { return false };
        out.push((cs(family), cs(&c)));
        seen.push(c);
        true
    };
    let forms = forms();
    let says = |form: &Form| -> Vec<(&Site, Form)> { found.iter().filter(|s| written_as(s, form).is_some()).map(|s| (s, *form)).collect() };
    for form in &forms {
        offer(FAMILY, &says(form));
    }
    if found.len() < 2 {
        return out;
    }
    // one register for the base's address over the whole function
    for form in forms.iter().filter(|f| matches!(f.order, Order::Bank | Order::Slots | Order::SlotInHandle) && !f.helper()) {
        offer(FAMILY, &says(&Form { shared: true, ..*form }));
    }
    let mut left = MAX_ONE;
    for form in &forms {
        for (site, form) in says(form) {
            if left > 0 && offer(EACH, &[(site, form)]) {
                left -= 1;
            }
        }
    }
    // a form drawn for each site, the likely ones more often, some sites left as they are; the same draw every time
    let (mut left, mut state) = (MAX_MIXED, 0x9E37_79B9_7F4A_7C15u64);
    let mut draw = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as usize % below
    };
    // one spelling at every site, with the dead test at some of them: the sites that share a register differ in no more
    let masks = 1usize << found.len().min(8);
    let subsets: Vec<usize> = if found.len() <= 4 { (1..masks - 1).collect() } else { (0..12).map(|_| 1 + draw(masks - 2)).collect() };
    for order in [Order::Copied, Order::Bank] {
        for everywhere in [false, true] {
            for mask in &subsets {
                let form = |k: usize| {
                    let tested = mask >> (k % 8) & 1 == 1;
                    Form { order, result: Ends::Direct, fence: false, volatile: false, dead: if tested { Dead::Handle } else { Dead::No }, shared: tested || everywhere }
                };
                let chosen: Vec<(&Site, Form)> = found.iter().enumerate().map(|(k, s)| (s, form(k))).filter(|(s, f)| written_as(s, f).is_some()).collect();
                if left > MAX_MIXED - MAX_SUBSETS && offer(MIXED, &chosen) {
                    left -= 1;
                }
            }
        }
    }
    for _ in 0..MAX_MIXED * 4 {
        let mut chosen: Vec<(&Site, Form)> = vec![];
        for site in &found {
            let form = forms[draw(forms.len()).min(draw(forms.len()))];
            if draw(5) > 0 && written_as(site, &form).is_some() {
                chosen.push((site, form));
            }
        }
        if left > 0 && chosen.len() > 1 && offer(MIXED, &chosen) {
            left -= 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "thumb_handle_resolve_forms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str = "typedef unsigned char u8;\ntypedef unsigned short u16;\ntypedef unsigned int u32;\nextern u32 gBank;\ntypedef struct Obj { u8 a; u8 b; struct Obj *next; } Obj;\nextern u32 gTable[];\nextern void use(Obj *);\n";

    fn children(c: &str) -> Vec<(String, String)> {
        let s = format!("{TOP}{c}");
        variants(&cs(&s), &cs("f"), &cs("")).into_iter().map(|(f, b)| (f.iter().collect(), b.iter().collect())).collect()
    }

    #[test]
    fn a_statement_after_the_resolve_stays_after_it() {
        let c = "void f(Obj *a, int i) {\n    Obj *o;\n    u8 *h;\n    u32 base;\n    h = (u8 *)gTable[i];\n    base = gBank;\n    if (h) h = (u8 *)(*(u16 *)h + base);\n    o = a;\n    use((Obj *)h);\n    use(o);\n}\n";
        let all = children(c);
        assert!(!all.is_empty());
        for (_, b) in &all {
            let after = b.find("o = a;").unwrap();
            assert!(b.rfind("+= __base").or(b.rfind("+ __base")).or(b.rfind("h = __repair_")).unwrap() < after, "{b}");
        }
    }

    #[test]
    fn the_entry_read_through_a_typed_drafts_record_is_the_handle_too() {
        let c = "typedef struct {\n    u16 unk0;\n} Rec_h;\nvoid f(Obj *a) {\n    Rec_h *h;\n    Rec_o *o;\n    h = (Rec_h *) a->handle;\n    if ((u16 *) h != NULL) {\n        o = (Rec_o *) (u16 *) h;\n        if ((u16 *) (u8 *) (u16 *) h != NULL) {\n            o = (Rec_o *) (h->unk0 + gBank);\n        }\n    } else {\n        o = (Rec_o *) NULL;\n    }\n    o->a = 1;\n}\n";
        assert!(children(c).iter().any(|(_, b)| !b.contains("h->unk0") && b.contains("gBank") && b.contains("o->a = 1;")));
        // another member, or a first member of another width, is no entry
        assert!(children(&c.replace("    u16 unk0;", "    u16 unk;\n    u16 unk0;")).is_empty());
        assert!(children(&c.replace("u16 unk0;", "s16 unk0;")).is_empty());
    }

    const ONE: &str = "void f(int i) {\n    Obj *o;\n    u16 *h = (u16 *)gTable[i];\n    u32 base = gBank;\n    if (h) h = (u16 *)(*h + base);\n    o = (Obj *)h;\n    o->a = 1;\n}\n";

    #[test]
    fn a_plain_resolve_is_written_in_every_form_once() {
        let got = children(ONE);
        assert!(got.len() > 15 && got.len() <= forms().len(), "{}", got.len());
        assert!(got.iter().all(|g| g.0 == FAMILY && g.1.contains("o->a = 1;")));
        assert!(got.iter().any(|g| g.1.contains("static inline")));
    }

    #[test]
    fn two_spellings_of_one_value_give_the_same_sites() {
        let helper = "static inline Obj *get(u32 v) { u32 r = 0; u32 b = gBank; if (v) { r = *(u16 *)v; r += b; } return (Obj *)r; }\nvoid f(int i) {\n    Obj *o;\n    o = get(gTable[i]);\n    o->a = 1;\n}\n";
        let named = "#define GET(o, v) { u32 b = gBank; o = (Obj *)(v); if (o) o = (Obj *)(*(u16 *)o + b); }\nvoid f(int i) {\n    Obj *o;\n    GET(o, gTable[i])\n    o->a = 1;\n}\n";
        for c in [helper, named] {
            assert!(children(c).len() > 15, "{c}");
        }
    }

    #[test]
    fn declarations_before_it_do_not_cut_the_run_short() {
        let c = ONE.replace("    Obj *o;\n", "    Obj *o;\n    u32 a;\n    u32 b;\n    u32 c;\n    u32 d;\n    u32 e;\n");
        assert!(children(&c).iter().any(|g| g.1.contains("__resolve") && !g.1.contains("(Obj *)h")));
    }

    #[test]
    fn what_is_no_resolve_is_left_alone() {
        // the null handle gives the bank, the word is not a halfword, the base is taken away
        for (from, to) in [("if (h) h", "h"), ("*h + base", "*(u32 *)h + base"), ("*h + base", "*h - base")] {
            assert!(children(&ONE.replace(from, to)).is_empty(), "{to}");
        }
        // the handle is read again after the join
        assert!(children(&ONE.replace("o->a = 1;", "o->a = base;")).iter().all(|g| !g.1.contains("o->a = __base")));
    }

    #[test]
    fn a_static_helper_with_the_site_in_it_is_rewritten() {
        let c = format!("static inline {}void g(int i) {{ f(i); }}\n", ONE);
        let s = format!("{TOP}{c}");
        let got = variants(&cs(&s), &cs("g"), &cs(""));
        assert!(got.len() > 15 && got.iter().all(|g| g.1.iter().collect::<String>().ends_with("void g(int i) { f(i); }\n")));
        assert!(variants(&cs(&s.replace("static inline ", "")), &cs("g"), &cs("")).is_empty());
    }

    #[test]
    fn a_guarded_arm_can_end_in_a_call_that_never_returns() {
        let got = children(ONE);
        let c = &got.iter().find(|g| g.1.contains("__Never *")).expect("the form").1;
        assert!(c.contains("typedef int __Fn(void);\ntypedef const volatile __Fn __Never;\nvoid f("), "{c}");
        assert!(c.contains("do { } while (0); if ((u8)__base & 0x100) ((__Never *)0)(); } else o = 0;"), "{c}");
    }

    #[test]
    fn a_helpers_site_is_offered_beside_the_functions_own() {
        let own = variants(&cs(&format!("{TOP}{ONE}")), &cs("f"), &cs(""));
        let helper = ONE.replace("void f(", "static inline void helper(");
        let s = format!("{TOP}{helper}{}", ONE.replacen('{', "{ helper(i); ", 1));
        let both = variants(&cs(&s), &cs("f"), &cs(""));
        assert!(!own.is_empty() && both.len() > own.len(), "{} {}", own.len(), both.len());
        assert!(both.iter().map(|g| g.1.iter().collect::<String>()).any(|c| c.ends_with(&ONE.replacen('{', "{ helper(i); ", 1))));
    }

    #[test]
    fn sites_are_changed_together_one_by_one_and_mixed() {
        let two = ONE.replace("    o->a = 1;\n", "    o->a = 1;\n    h = (u16 *)gTable[i + 1];\n    base = gBank;\n    if (h) h = (u16 *)(*h + base);\n    o = (Obj *)h;\n    use(o);\n");
        let got = children(&two);
        let of = |f: &str| got.iter().filter(|g| g.0 == f).count();
        assert!(of(FAMILY) > 15 && of(EACH) > of(FAMILY) && of(EACH) <= MAX_ONE);
        assert!(of(MIXED) > 40 && of(MIXED) <= MAX_MIXED);
        assert_eq!(got, children(&two));
    }
}
