//! libgcc_soft_float_types: a draft that passes libgcc's single-precision helpers their values as words, typed as the
//! `float` arithmetic it is.
//!
//! ```text
//! s32 __addsf3(s32, s32);                      float __addsf3(float, float) __attribute__((const));
//! s32 f(s32 arg0, s32 arg1) {            ->    float f(float arg0, float arg1) {
//!     s32 temp_r4;                                 float temp_r4;
//!     temp_r4 = __mulsf3(arg0, 0x3F000000);        temp_r4 = __mulsf3(arg0, 0.5f);
//! ```
//!
//! m2c reads a soft-float target's calls as calls of integers, so every value is an `s32` and every constant a bit
//! pattern. The compiler moves a float constant, and a call it knows to have no effect, otherwise than those. A
//! 170-instruction cosine kernel of a GBA game's C library (agbcc -O2) is exact from m2c's draft with nothing but this
//! change (4000 -> 0).
//!
//! Two children: the helpers declared as the `const` float functions they are, and the same with the arithmetic and the
//! conversions written as the operators (macros before the function, so nested calls stay as they read), which also
//! puts a constant operand second and a store's address before the conversion. A draft that already declares the helpers
//! `float` gets the second only.
//!
//! What is a float is read from the function, never guessed from a value: an argument or the result of a helper, then
//! every local, parameter and callee joined to one by a plain copy, unless it is also used as a number. Where the two
//! kinds meet (`0x7FFFFFFF & arg0`, the published source's `GET_FLOAT_WORD`) the bits go through a union, as
//! they must: a cast would convert them. A statement the reader does not know, or a name with another meaning, and there
//! is no child: half a function typed is another program.
//!
//! A JSON rule can't say it: each edit depends on the kind of every value the statement touches, which is a walk over
//! all of the function's assignments and calls.
use super::csource::{blank, hidden};
use super::float_bit_argument_repairs::float_text;
use super::integer_repair_support::{edit, split_args, view};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "libgcc_soft_float_types",
    families: &["libgcc_soft_float_types", "libgcc_soft_float_operators"],
    needs: &["source", "name", "header"],
    order: 30,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The helpers: name, whether each argument is a float, whether the result is one (else its integer type), and the
/// operator the compiler makes the call from.
const HELPERS: [(&str, &[bool], &str, &str); 15] = [
    ("__addsf3", &[true, true], "float", "((float) (a) + (float) (b))"),
    ("__subsf3", &[true, true], "float", "((float) (a) - (float) (b))"),
    ("__mulsf3", &[true, true], "float", "((float) (a) * (float) (b))"),
    ("__divsf3", &[true, true], "float", "((float) (a) / (float) (b))"),
    ("__negsf2", &[true], "float", "(-(float) (a))"),
    ("__floatsisf", &[false], "float", "((float) (s32) (a))"),
    ("__fixsfsi", &[true], "s32", "((s32) (float) (a))"),
    ("__fixunssfsi", &[true], "u32", "((u32) (float) (a))"),
    // the comparisons answer a number the draft tests itself: they stay calls
    ("__cmpsf2", &[true, true], "s32", ""),
    ("__eqsf2", &[true, true], "s32", ""),
    ("__nesf2", &[true, true], "s32", ""),
    ("__gtsf2", &[true, true], "s32", ""),
    ("__gesf2", &[true, true], "s32", ""),
    ("__ltsf2", &[true, true], "s32", ""),
    ("__lesf2", &[true, true], "s32", ""),
];

const WORD_TYPES: [&str; 8] = ["s32", "u32", "int", "unsigned", "unsigned int", "long", "M2C_UNK", "M2C_UNK32"];

fn helper(name: &str) -> Option<&'static (&'static str, &'static [bool], &'static str, &'static str)> {
    HELPERS.iter().find(|h| h.0 == name)
}

fn is_word(ty: &str) -> bool {
    WORD_TYPES.contains(&ty.split_whitespace().filter(|w| *w != "extern").collect::<Vec<_>>().join(" ").as_str())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Name,
    Number,
    Op,
}

/// The tokens of `clean[from..to]`: names, numbers and operators; `None` at a character C has no such token for.
fn tokens(clean: &[char], from: usize, to: usize) -> Option<Vec<(Tok, usize, usize)>> {
    const LONG: [&str; 21] = ["<<=", ">>=", "...", "->", "++", "--", "<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "+=", "-=", "*=", "/=", "&=", "|=", "^="];
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut out, mut at) = (vec![], from);
    while at < to {
        let c = clean[at];
        let start = at;
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        if word(c) {
            let number = c.is_ascii_digit();
            while at < to && (word(clean[at]) || number && clean[at] == '.') {
                at += 1;
            }
            out.push((if number { Tok::Number } else { Tok::Name }, start, at));
            continue;
        }
        if !"()[]{}<>=+-*/%&|^~!?:;,.".contains(c) {
            return None; // a string, a directive: not a draft of arithmetic
        }
        let long = LONG.iter().find(|op| clean[at..to].starts_with(&cs(op)));
        at += long.map_or(1, |op| op.len());
        out.push((Tok::Op, start, at));
    }
    Some(out)
}

/// An expression, with where it stands in the text.
#[derive(Clone, Debug)]
struct Node {
    from: usize,
    to: usize,
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Literal(Option<u32>),
    Name(String),
    Call(String, Vec<Node>),
    /// A word in memory, `*p`, `a[i]`, `*(s32 *)(p + 4)`, `M2C_FIELD(p, s32 *, 4)`: what it is computed from, and where the
    /// pointer type is written, when it is.
    Memory(Vec<Node>, Option<(usize, usize)>),
    Paren(Box<Node>),
    Choice(Box<Node>, Box<Node>, Box<Node>),
    Assign(Box<Node>, Box<Node>),
    /// Anything else: a number computed from numbers.
    Number(Vec<Node>),
}

struct Reader<'a> {
    clean: &'a [char],
    toks: Vec<(Tok, usize, usize)>,
    at: usize,
}

impl Reader<'_> {
    fn text(&self, k: usize) -> String {
        self.toks.get(k).map_or(String::new(), |t| self.clean[t.1..t.2].iter().collect())
    }
    fn next_is(&self, op: &str) -> bool {
        self.text(self.at) == op
    }
    fn take(&mut self, op: &str) -> Option<()> {
        self.next_is(op).then(|| self.at += 1)
    }
    fn start(&self) -> Option<usize> {
        self.toks.get(self.at).map(|t| t.1)
    }
    fn end(&self) -> usize {
        self.toks[self.at - 1].2
    }
    /// The type of a cast that opens here, `(s32 *)`: its text and place, past its closing parenthesis.
    fn cast(&mut self) -> Option<(String, (usize, usize))> {
        let mut k = self.at + 1;
        let mut words = vec![];
        while self.toks.get(k).is_some_and(|t| t.0 == Tok::Name) {
            words.push(self.text(k));
            k += 1;
        }
        let mut stars = 0;
        while self.text(k) == "*" {
            stars += 1;
            k += 1;
        }
        let ty = words.join(" ");
        let known = matches!(words.first()?.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "void" | "char" | "short" | "int" | "long" | "unsigned" | "signed" | "float" | "double" | "struct" | "volatile" | "const" | "s64" | "u64")
            || words[0].starts_with("M2C_UNK");
        if self.text(k) != ")" || !(known || stars > 0) {
            return None;
        }
        let place = (self.toks[self.at + 1].1, self.toks[k - 1].2);
        self.at = k + 1;
        Some((format!("{ty}{}", if stars > 0 { format!(" {}", "*".repeat(stars)) } else { String::new() }), place))
    }

    fn list(&mut self, close: &str) -> Option<Vec<Node>> {
        let mut out = vec![];
        if self.take(close).is_some() {
            return Some(out);
        }
        loop {
            out.push(self.assignment()?);
            if self.take(close).is_some() {
                return Some(out);
            }
            self.take(",")?;
        }
    }

    fn assignment(&mut self) -> Option<Node> {
        let from = self.start()?;
        let left = self.choice()?;
        let op = self.text(self.at);
        if op == "=" {
            self.at += 1;
            let right = self.assignment()?;
            let to = right.to;
            return Some(Node { from, to, kind: Kind::Assign(Box::new(left), Box::new(right)) });
        }
        if op.len() >= 2 && op.ends_with('=') && !matches!(op.as_str(), "==" | "!=" | "<=" | ">=") {
            self.at += 1;
            let right = self.assignment()?;
            let to = right.to;
            return Some(Node { from, to, kind: Kind::Number(vec![left, right]) });
        }
        Some(left)
    }

    fn choice(&mut self) -> Option<Node> {
        let from = self.start()?;
        let test = self.binary()?;
        if self.take("?").is_none() {
            return Some(test);
        }
        let yes = self.assignment()?;
        self.take(":")?;
        let no = self.choice()?;
        let to = no.to;
        Some(Node { from, to, kind: Kind::Choice(Box::new(test), Box::new(yes), Box::new(no)) })
    }

    /// Operands joined by any binary operators: which binds first does not matter, every one makes a number of numbers.
    fn binary(&mut self) -> Option<Node> {
        let from = self.start()?;
        let mut parts = vec![self.unary()?];
        while matches!(self.text(self.at).as_str(), "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>" | "<" | ">" | "<=" | ">=" | "==" | "!=" | "&&" | "||") {
            self.at += 1;
            parts.push(self.unary()?);
        }
        if parts.len() == 1 {
            return parts.pop();
        }
        Some(Node { from, to: self.end(), kind: Kind::Number(parts) })
    }

    fn unary(&mut self) -> Option<Node> {
        let from = self.start()?;
        let op = self.text(self.at);
        match op.as_str() {
            "*" => {
                self.at += 1;
                if self.next_is("(") {
                    let back = self.at;
                    if let Some((ty, place)) = self.cast() {
                        let inner = self.unary()?;
                        let word = ty.strip_suffix(" *").is_some_and(is_word);
                        let kind = if word { Kind::Memory(vec![inner], Some(place)) } else { Kind::Number(vec![inner]) };
                        return Some(Node { from, to: self.end(), kind });
                    }
                    self.at = back;
                }
                let inner = self.unary()?;
                Some(Node { from, to: self.end(), kind: Kind::Memory(vec![inner], None) })
            }
            "-" | "+" | "~" | "!" | "&" | "++" | "--" => {
                self.at += 1;
                let inner = self.unary()?;
                Some(Node { from, to: self.end(), kind: Kind::Number(vec![inner]) })
            }
            "(" => {
                if self.cast().is_some() {
                    let inner = self.unary()?;
                    return Some(Node { from, to: self.end(), kind: Kind::Number(vec![inner]) });
                }
                self.postfix()
            }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Option<Node> {
        let &(tok, from, to) = self.toks.get(self.at)?;
        let word = self.text(self.at);
        self.at += 1;
        let mut node = match tok {
            Tok::Number => {
                let digits = word.trim_end_matches(['u', 'U', 'l', 'L']);
                let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => digits.parse().ok(),
                };
                Node { from, to, kind: Kind::Literal(value) }
            }
            Tok::Name if word == "sizeof" => return None,
            Tok::Name if word == "M2C_FIELD" => {
                self.take("(")?;
                let base = self.assignment()?;
                self.take(",")?;
                let first = self.at;
                while !self.next_is(",") {
                    self.start()?;
                    self.at += 1;
                }
                let place = (self.toks[first].1, self.end());
                let ty: String = self.clean[place.0..place.1].iter().collect();
                self.take(",")?;
                let offset = self.assignment()?;
                self.take(")")?;
                let whole = ty.trim().strip_suffix('*').is_some_and(|t| is_word(t.trim()));
                let parts = vec![base, offset];
                Node { from, to: self.end(), kind: if whole { Kind::Memory(parts, Some(place)) } else { Kind::Number(parts) } }
            }
            Tok::Name if self.next_is("(") => {
                self.at += 1;
                let arguments = self.list(")")?;
                Node { from, to: self.end(), kind: Kind::Call(word, arguments) }
            }
            Tok::Name => Node { from, to, kind: Kind::Name(word) },
            Tok::Op if word == "(" => {
                let inner = self.assignment()?;
                self.take(")")?;
                Node { from, to: self.end(), kind: Kind::Paren(Box::new(inner)) }
            }
            Tok::Op => return None,
        };
        loop {
            let op = self.text(self.at);
            match op.as_str() {
                "[" => {
                    self.at += 1;
                    let index = self.assignment()?;
                    self.take("]")?;
                    node = Node { from, to: self.end(), kind: Kind::Memory(vec![node, index], None) };
                }
                "++" | "--" => {
                    self.at += 1;
                    node = Node { from, to: self.end(), kind: Kind::Number(vec![node]) };
                }
                "(" | "." | "->" => return None, // a call through a pointer, a record's member: its type is not known here
                _ => return Some(node),
            }
        }
    }
}

/// A place a value is kept: a parameter or a local, a callee's parameter or result, or the function's own result.
type Slot = (String, Option<usize>);

/// What a statement gives a value to.
enum Use {
    Value(Node),
    /// `return e;`
    Result(Node),
}

struct Program {
    uses: Vec<Use>,
    /// The word locals and parameters: where the name's type is written.
    words: BTreeMap<String, (usize, usize)>,
    /// The locals that point at words, or hold them in an array, whose elements may be floats.
    pointers: BTreeSet<String>,
}

const RESULT: &str = "return";

/// The statements of the function's body, `None` when one is not read.
fn program(clean: &[char], opening: usize, end: usize, words: BTreeMap<String, (usize, usize)>, pointers: BTreeSet<String>) -> Option<Program> {
    let toks = tokens(clean, opening + 1, end - 1)?;
    let mut r = Reader { clean, toks, at: 0 };
    let mut p = Program { uses: vec![], words, pointers };
    while r.at < r.toks.len() {
        let (tok, word) = (r.toks[r.at].0, r.text(r.at));
        if matches!(word.as_str(), "{" | "}" | ";" | "else" | "do") {
            r.at += 1;
            continue;
        }
        if tok == Tok::Name && r.text(r.at + 1) == ":" && word != "default" {
            r.at += 2;
            continue;
        }
        match word.as_str() {
            "goto" | "break" | "continue" | "case" | "default" => {
                let stop = if matches!(word.as_str(), "case" | "default") { ":" } else { ";" };
                while !r.next_is(stop) {
                    r.start()?;
                    r.at += 1;
                }
                r.at += 1;
            }
            "if" | "while" | "switch" => {
                r.at += 1;
                r.take("(")?;
                let test = r.assignment()?;
                r.take(")")?;
                p.uses.push(Use::Value(Node { from: test.from, to: test.to, kind: Kind::Number(vec![test]) }));
            }
            "for" => {
                r.at += 1;
                r.take("(")?;
                for (k, stop) in [";", ";", ")"].into_iter().enumerate() {
                    while !r.next_is(stop) {
                        let e = r.assignment()?;
                        p.uses.push(Use::Value(if k == 1 { Node { from: e.from, to: e.to, kind: Kind::Number(vec![e]) } } else { e }));
                        if !r.next_is(stop) {
                            r.take(",")?;
                        }
                    }
                    r.at += 1;
                }
            }
            "return" => {
                r.at += 1;
                if !r.next_is(";") {
                    let value = r.assignment()?;
                    p.uses.push(Use::Result(value));
                }
                r.take(";")?;
            }
            _ => {
                if tok == Tok::Name && declaration(&mut r, &mut p)? {
                    continue;
                }
                let value = r.assignment()?;
                r.take(";")?;
                p.uses.push(Use::Value(value));
            }
        }
    }
    Some(p)
}

/// Reads a declaration of one name without a value (`s32 temp_r0;`, `s32 *p;`, `s32 sp0[16];`), as m2c writes them. False when
/// the statement is something else, `None` for a declaration of another shape or a second one of the name.
fn declaration(r: &mut Reader, p: &mut Program) -> Option<bool> {
    let mut k = r.at;
    while r.toks.get(k).is_some_and(|t| t.0 == Tok::Name) {
        k += 1;
    }
    let mut stars = 0;
    while r.text(k + stars) == "*" {
        stars += 1;
    }
    let named = if stars > 0 { r.toks.get(k + stars).is_some_and(|t| t.0 == Tok::Name) } else { k - r.at >= 2 };
    if !named {
        return Some(false);
    }
    let type_end = if stars > 0 { k } else { k - 1 };
    let name = r.text(if stars > 0 { k + stars } else { k - 1 });
    let mut after = if stars > 0 { k + stars + 1 } else { k };
    if stars > 0 && k - r.at == 1 && !matches!(r.text(after).as_str(), ";" | "[") {
        return Some(false); // `a * b` as a statement's start
    }
    let array = r.text(after) == "[";
    while !matches!(r.text(after).as_str(), ";" | "=" | "," | "") {
        after += 1;
    }
    if r.text(after) != ";" || p.words.contains_key(&name) || p.pointers.contains(&name) {
        return None;
    }
    let place = (r.toks[r.at].1, r.toks[type_end - 1].2);
    let word = is_word(&r.clean[place.0..place.1].iter().collect::<String>());
    match (stars, array) {
        (0, false) if word => {
            p.words.insert(name, place);
        }
        (1, false) | (0, true) if word => {
            p.pointers.insert(name);
        }
        _ => {}
    }
    r.at = after + 1;
    Some(true)
}

struct Kinds<'a> {
    program: &'a Program,
    floats: BTreeSet<Slot>,
    /// The callees whose prototype the file may change: their parameters' and result's places.
    callees: &'a BTreeMap<String, Callee>,
    result_is_word: bool,
}

/// A callee declared once in the file with word parameters: where its result's type and each parameter stand.
#[derive(Clone, Debug)]
struct Callee {
    result: Option<(usize, usize)>,
    parameters: Vec<Option<(usize, usize)>>,
}

impl Kinds<'_> {
    /// The slot whose value the expression is, when it is only that.
    fn slot(&self, node: &Node) -> Option<Slot> {
        match &node.kind {
            Kind::Name(n) if self.program.words.contains_key(n) => Some((n.clone(), None)),
            Kind::Call(f, _) if helper(f).is_none() => self.callees.get(f).filter(|c| c.result.is_some()).map(|_| (f.clone(), None)),
            Kind::Paren(inner) => self.slot(inner),
            _ => None,
        }
    }

    /// Whether the expression is a float as it stands: `Some(false)` a number, `None` a value that could be either (a literal, a word
    /// in memory).
    fn is_float(&self, node: &Node) -> Option<bool> {
        if let Some(slot) = self.slot(node) {
            return Some(self.floats.contains(&slot));
        }
        match &node.kind {
            Kind::Literal(_) | Kind::Memory(..) => None,
            Kind::Call(f, _) => Some(helper(f).is_some_and(|h| h.2 == "float")),
            Kind::Paren(inner) => self.is_float(inner),
            Kind::Assign(left, right) => self.is_float(left).or_else(|| self.is_float(right)),
            Kind::Choice(_, yes, no) => match (self.is_float(yes), self.is_float(no)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (None, None) => None,
                _ => Some(false),
            },
            Kind::Name(_) | Kind::Number(_) => Some(false),
        }
    }

    /// The slot a call hands its argument `k` to.
    fn parameter(&self, callee: &str, k: usize) -> Option<Slot> {
        self.callees.get(callee)?.parameters.get(k)?.as_ref().map(|_| (callee.to_string(), Some(k)))
    }

    /// Whether the callee's parameter `k` takes a float.
    fn wants_float(&self, callee: &str, k: usize) -> bool {
        match helper(callee) {
            Some(h) => h.1.get(k) == Some(&true),
            None => self.parameter(callee, k).is_some_and(|slot| self.floats.contains(&slot)),
        }
    }

    /// Walks the expression: `copies` gets each pair of slots a plain copy joins, `numbers` each slot used as a number, `known`
    /// each slot a helper says is a float.
    fn learn(&self, node: &Node, number: bool, out: &mut Evidence) {
        if number {
            if let Some(slot) = self.slot(node) {
                out.numbers.insert(slot);
            }
        }
        match &node.kind {
            Kind::Literal(_) | Kind::Name(_) => {}
            Kind::Paren(inner) => self.learn(inner, number, out),
            Kind::Number(parts) | Kind::Memory(parts, _) => parts.iter().for_each(|n| self.learn(n, true, out)),
            Kind::Choice(test, yes, no) => {
                self.learn(test, true, out);
                self.learn(yes, number, out);
                self.learn(no, number, out);
            }
            Kind::Assign(left, right) => {
                self.learn(left, false, out);
                self.learn(right, false, out);
                if let Some(slot) = self.slot(left) {
                    self.give(right, slot, out);
                }
            }
            Kind::Call(f, arguments) => {
                for (k, argument) in arguments.iter().enumerate() {
                    self.learn(argument, helper(f).is_some_and(|h| h.1.get(k) == Some(&false)), out);
                    if helper(f).is_some_and(|h| h.1.get(k) == Some(&true)) {
                        self.known(argument, out);
                    } else if let Some(slot) = self.parameter(f, k) {
                        self.give(argument, slot, out);
                    }
                }
            }
        }
    }

    /// The value goes to `slot`.
    fn give(&self, value: &Node, slot: Slot, out: &mut Evidence) {
        match &value.kind {
            Kind::Paren(inner) => self.give(inner, slot, out),
            Kind::Assign(left, _) => self.give(left, slot, out),
            Kind::Choice(_, yes, no) => {
                self.give(yes, slot.clone(), out);
                self.give(no, slot, out);
            }
            Kind::Call(f, _) if helper(f).is_some() => {
                (if helper(f).unwrap().2 == "float" { &mut out.floats } else { &mut out.numbers }).insert(slot);
            }
            Kind::Number(_) => {
                out.numbers.insert(slot);
            }
            _ => {
                if let Some(from) = self.slot(value) {
                    out.copies.push((from, slot));
                }
            }
        }
    }

    /// The value is taken by a helper as a float.
    fn known(&self, value: &Node, out: &mut Evidence) {
        match &value.kind {
            Kind::Paren(inner) => self.known(inner, out),
            Kind::Assign(left, _) => self.known(left, out),
            Kind::Choice(_, yes, no) => {
                self.known(yes, out);
                self.known(no, out);
            }
            _ => {
                if let Some(slot) = self.slot(value) {
                    out.floats.insert(slot);
                }
            }
        }
    }
}

#[derive(Default)]
struct Evidence {
    floats: BTreeSet<Slot>,
    numbers: BTreeSet<Slot>,
    copies: Vec<(Slot, Slot)>,
}

/// The expression's text with every value in the kind its place wants.
fn write(kinds: &Kinds, source: &[char], node: &Node, float: bool) -> Option<String> {
    let text = |a: usize, b: usize| source[a..b].iter().collect::<String>();
    let filled = |parts: Vec<(&Node, bool)>, retyped: Option<((usize, usize), &str)>| -> Option<String> {
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for (part, wants) in parts {
            edits.push((part.from, part.to, write(kinds, source, part, wants)?));
        }
        if let Some(((a, b), ty)) = retyped {
            edits.push((a, b, ty.to_string()));
        }
        edits.sort();
        let (mut out, mut at) = (String::new(), node.from);
        for (a, b, new) in edits {
            out.push_str(&text(at, a));
            out.push_str(&new);
            at = b;
        }
        out.push_str(&text(at, node.to));
        Some(out)
    };
    // the bits of one kind as the other
    let turned = |inner: String, is_float: bool| {
        if is_float == float {
            inner
        } else if float {
            format!("({{ union {{ s32 word; float value; }} bits_; bits_.word = {inner}; bits_.value; }})")
        } else {
            format!("({{ union {{ float value; s32 word; }} bits_; bits_.value = {inner}; bits_.word; }})")
        }
    };
    match &node.kind {
        Kind::Literal(value) if float => literal((*value)?),
        Kind::Literal(_) | Kind::Name(_) => Some(turned(text(node.from, node.to), kinds.is_float(node) == Some(true))),
        Kind::Paren(inner) => filled(vec![(inner, float)], None),
        Kind::Choice(test, yes, no) => filled(vec![(test, false), (yes, float), (no, float)], None),
        Kind::Number(parts) => Some(turned(filled(parts.iter().map(|p| (p, false)).collect(), None)?, false)),
        Kind::Memory(parts, place) => match place {
            _ if !float => filled(parts.iter().map(|p| (p, false)).collect(), None),
            Some(place) => filled(parts.iter().map(|p| (p, false)).collect(), Some((*place, "float *"))),
            None => {
                // the element of a local pointer or array of words; any other element's type is not known
                let known = matches!(&parts[0].kind, Kind::Name(n) if kinds.program.pointers.contains(n));
                known.then(|| filled(parts.iter().map(|p| (p, false)).collect(), None)).flatten().map(|t| format!("*(float *) &{t}"))
            }
        },
        Kind::Assign(left, right) => {
            let kind = kinds.is_float(left).or_else(|| kinds.is_float(right)).unwrap_or(false);
            // a word stored whole: the place takes the value's kind
            let whole = filled(vec![(left, kind), (right, kind)], None)?;
            (kind == float).then_some(whole)
        }
        Kind::Call(f, arguments) => {
            if helper(f).is_some_and(|h| h.1.len() != arguments.len()) || kinds.callees.get(f).is_some_and(|c| c.parameters.len() != arguments.len()) {
                return None; // an argument the draft lost: which one is not known
            }
            let parts = arguments.iter().enumerate().map(|(k, a)| (a, kinds.wants_float(f, k))).collect();
            Some(turned(filled(parts, None)?, kinds.is_float(node) == Some(true)))
        }
    }
}

/// The float whose bits a word holds, as a literal; none for a word no source writes as one (a denormal, an infinity).
fn literal(bits: u32) -> Option<String> {
    let magnitude = bits & 0x7FFF_FFFF;
    let sign = if bits != magnitude { "-" } else { "" };
    if let Some(text) = float_text(magnitude as u128) {
        return Some(format!("{sign}{text}"));
    }
    let value = f32::from_bits(magnitude);
    value.is_normal().then(|| format!("{sign}{value:e}f")).map(|t| if t.contains('.') { t } else { t.replacen('e', ".0e", 1) })
}

/// `type name(list);` of `callee`, declared once in `clean` before `top`: (where the prototype stands, its result's type, its list).
fn prototype(clean: &[char], top: usize, callee: &str) -> Option<((usize, usize), (usize, usize), (usize, usize))> {
    let pattern = super::pattern_repairs::re_m(&format!(r"^[ \t]*((?:extern\s+)?[A-Za-z_][\w ]*?)\s*\b{callee}\s*\(([^;{{}}()]*)\)\s*(?:__attribute__\s*\(\(\s*\w+\s*\)\)\s*)?;"));
    let found = pattern.find_all(&clean[..top]);
    let [m] = &found[..] else { return None };
    Some(((m[2]?, m[1]?), (m[2]?, m[3]?), (m[4]?, m[5]?)))
}

/// A call whose value the draft dropped, just before a statement that calls a helper with no argument: the value is that
/// argument, still in the first register (`__addsf3(a, b); n = __fixsfsi();` is `n = __fixsfsi(__addsf3(a, b));`).
fn dropped_arguments(source: &[char], name: &[char]) -> Option<Text> {
    let one: String = HELPERS.iter().filter(|h| h.1.len() == 1).map(|h| h.0).collect::<Vec<_>>().join("|");
    let call = super::pattern_repairs::re_m(&format!(r"^[ \t]*([A-Za-z_]\w*\s*\([^;{{}}]*\));[ \t]*\n([^;{{}}()]*?\b(?:{one})\()\)"));
    let mut text = source.to_vec();
    for _ in 0..64 {
        let part = view(&text, name)?;
        let body = &part.clean[part.opening..part.end];
        let Some(m) = call.search(body, 0) else { return Some(text) };
        let place = |k: usize| Some((part.opening + m[k]?, part.opening + m[k + 1]?));
        let ((from, to), (value, value_end), (next, next_end)) = (place(0)?, place(2)?, place(4)?);
        let mut new = text[next..next_end].to_vec();
        new.extend_from_slice(&text[value..value_end]);
        new.push(')');
        text = edit(&text, &[(from, to, new)]);
    }
    None
}

/// The operators as macros, for the helpers the function calls; empty when it calls none that has one.
fn operators(used: &[&str]) -> String {
    let macros = HELPERS.iter().filter(|h| used.contains(&h.0) && !h.3.is_empty());
    macros.map(|(name, takes, _, text)| format!("#define {name}({}) {text}\n", if takes.len() == 2 { "a, b" } else { "a" })).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    children(source, name, header).unwrap_or_default()
}

fn children(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let fname: String = name.iter().collect();
    let text: String = source.iter().collect();
    if !HELPERS.iter().any(|h| text.contains(h.0)) || text.contains("#define __") {
        return None;
    }
    let source = dropped_arguments(source, name)?;
    let part = view(&source, name)?;
    let clean = &part.clean;
    // a file may declare the helpers for another function
    let body: String = clean[part.opening..part.end.min(clean.len())].iter().collect();
    if !HELPERS.iter().any(|h| body.contains(&format!("{}(", h.0))) {
        // `#define MUL(a, b) __mulsf3(a, b)`: the call may be in a macro
        if !text.lines().any(|l| l.trim_start().starts_with("#define") && HELPERS.iter().any(|h| l.contains(h.0))) {
            return None;
        }
    }
    if hidden(&source).iter().any(|h| !h.comment && part.opening < h.start && h.start < part.end) {
        return None;
    }
    // the definition: its result's type and its parameters
    let define = super::pattern_repairs::re_m(&format!(r"^((?:static\s+)?[A-Za-z_][\w ]*?)\s*\**\s*\b{fname}\s*\(([^{{}};]*)\)\s*\{{"));
    let m = define.find_all(clean).into_iter().find(|m| m[1] == Some(part.opening + 1))?;
    let top = m[0]?;
    let used: Vec<&str> = HELPERS.iter().map(|h| h.0).filter(|h| text.contains(&format!("{h}("))).collect();
    let bh: String = blank(header).iter().collect();
    let declared: Vec<_> = used.iter().map(|h| (*h, prototype(clean, top, h))).collect();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let list_text = |(a, b): (usize, usize)| clean[a..b].iter().collect::<String>();
    // a draft whose helpers are declared `float` needs only the operators
    if declared.iter().any(|(h, p)| helper(h).unwrap().1[0] && p.is_some_and(|p| list_text(p.2).contains("float") || list_text(p.2).contains("f32"))) {
        let typed = declared.iter().all(|(h, p)| p.is_some_and(|p| !helper(h).unwrap().1[0] || list_text(p.2).contains("float") || list_text(p.2).contains("f32")));
        let macros = operators(&used);
        return (typed && !macros.is_empty()).then(|| vec![(cs("libgcc_soft_float_operators"), edit(&source, &[(top, top, cs(&macros))]))]);
    }
    for (h, found) in &declared {
        let Some((whole, result, list)) = found else { return None };
        let (_, takes, gives, _) = helper(h)?;
        let words = list_text(*list);
        if bh.contains(&format!("{h}(")) || !(is_word(&list_text(*result)) || matches!(list_text(*result).as_str(), "s16" | "u16" | "s8" | "u8")) || words.contains('*') {
            return None;
        }
        let takes: Vec<&str> = takes.iter().map(|f| if *f { "float" } else { "s32" }).collect();
        edits.push((whole.0, whole.1, cs(&format!("{gives} {h}({}) __attribute__((const));", takes.join(", ")))));
    }
    // the parameters
    let (mut words, mut pointers) = (BTreeMap::new(), BTreeSet::new());
    let list = (m[4]?, m[5]?);
    for (a, b) in split_args(&clean[list.0..list.1]) {
        let one: String = clean[list.0 + a..list.0 + b].iter().collect();
        let at = list.0 + a + one.len() - one.trim_start().len();
        let one = one.trim();
        let Some(cut) = one.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) else { continue };
        let (ty, parameter) = (one[..=cut].trim_end(), one[cut + 1..].to_string());
        if is_word(ty) {
            words.insert(parameter, (at, at + ty.len()));
        } else if ty.strip_suffix('*').is_some_and(|t| is_word(t.trim())) {
            pointers.insert(parameter);
        }
    }
    let read = program(clean, part.opening, part.end, words, pointers)?;
    // the other callees the file declares, whose words may be floats too
    let mut callees = BTreeMap::new();
    let called = super::pattern_repairs::re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(").find_all(&clean[part.opening..part.end]);
    for callee in called.iter().filter_map(|c| Some(clean[part.opening + c[2]?..part.opening + c[3]?].iter().collect::<String>())) {
        if helper(&callee).is_some() || callee == fname || callees.contains_key(&callee) || bh.contains(&format!("{callee}(")) {
            continue;
        }
        let Some((_, result, list)) = prototype(clean, top, &callee) else { continue };
        if list_text(list).trim().is_empty() {
            continue; // `f()`: nothing says what it takes
        }
        let parameters = split_args(&clean[list.0..list.1]).into_iter().map(|(a, b)| {
            let one = list_text((list.0 + a, list.0 + b));
            is_word(one.trim()).then(|| (list.0 + a + one.len() - one.trim_start().len(), list.0 + a + one.trim_end().len()))
        });
        callees.insert(callee, Callee { result: is_word(&list_text(result)).then_some(result), parameters: parameters.collect() });
    }
    let own = (m[2]?, m[3]?);
    let mut kinds = Kinds { program: &read, floats: BTreeSet::new(), callees: &callees, result_is_word: is_word(list_text(own).trim_start_matches("static ")) };
    let mut found = Evidence::default();
    for one in &read.uses {
        match one {
            Use::Value(e) => kinds.learn(e, false, &mut found),
            Use::Result(e) => {
                kinds.learn(e, false, &mut found);
                if kinds.result_is_word {
                    kinds.give(e, (RESULT.into(), None), &mut found);
                }
            }
        }
    }
    kinds.floats = found.floats;
    loop {
        let before = kinds.floats.len();
        for (a, b) in &found.copies {
            for (from, to) in [(a, b), (b, a)] {
                if kinds.floats.contains(from) && !found.numbers.contains(to) {
                    kinds.floats.insert(to.clone());
                }
            }
        }
        if kinds.floats.len() == before {
            break;
        }
    }
    let result = kinds.result_is_word && kinds.floats.contains(&(RESULT.into(), None));
    for one in &read.uses {
        let (node, float) = match one {
            Use::Value(e) => (e, kinds.is_float(e) == Some(true)),
            Use::Result(e) => (e, result),
        };
        let new = write(&kinds, &source, node, float)?;
        if new.chars().ne(source[node.from..node.to].iter().copied()) {
            edits.push((node.from, node.to, cs(&new)));
        }
    }
    let mut retyped: Vec<(usize, usize)> = read.words.iter().filter(|(n, _)| kinds.floats.contains(&((*n).clone(), None))).map(|(_, &p)| p).collect();
    for (callee, places) in &callees {
        if kinds.floats.contains(&(callee.clone(), None)) {
            retyped.extend(places.result);
        }
        retyped.extend(places.parameters.iter().enumerate().filter(|(k, _)| kinds.floats.contains(&(callee.clone(), Some(*k)))).filter_map(|(_, p)| *p));
    }
    if result {
        retyped.push(own);
    }
    for (a, b) in retyped {
        let lead = ["static ", "extern "].into_iter().find(|w| list_text((a, b)).starts_with(w)).unwrap_or("");
        edits.push((a, b, cs(&format!("{lead}float"))));
    }
    let typed = edit(&source, &edits);
    let mut out = vec![(cs("libgcc_soft_float_types"), typed.clone())];
    let macros = operators(&used);
    if !macros.is_empty() {
        let at = view(&typed, name).and_then(|v| define.find_all(&v.clean).into_iter().find(|m| m[1] == Some(v.opening + 1)))?[0]?;
        out.push((cs("libgcc_soft_float_operators"), edit(&typed, &[(at, at, cs(&macros))])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "libgcc_soft_float_types.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "s32 __addsf3(s32, s32); /* extern */\ns32 __mulsf3(s32, s32);\ns32 __fixsfsi(s32);\ns32 __floatsisf();\ns32 level(s32, s32);\n\n";

    fn run(body: &str) -> Vec<(String, String)> {
        let source = format!("{HEAD}{body}");
        variants(&cs(&source), &cs("f"), &[]).iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    #[test]
    fn words_through_the_helpers_become_floats() {
        let out = run("s32 f(s32 arg0, s32 arg1) {\n    s32 t;\n    s32 n;\n\n    t = __mulsf3(arg0, 0x3F000000);\n    n = arg1 + 1;\n    if (n > 3) {\n        t = 0xBF800000;\n    }\n    return __addsf3(t, level(n, t));\n}\n");
        assert_eq!(out.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>(), ["libgcc_soft_float_types", "libgcc_soft_float_operators"]);
        let typed = &out[0].1;
        for text in [
            "float __addsf3(float, float) __attribute__((const)); /* extern */",
            "s32 __fixsfsi(float) __attribute__((const));",
            "float __floatsisf(s32) __attribute__((const));",
            "float level(s32, float);",
            "float f(float arg0, s32 arg1) {\n    float t;\n    s32 n;",
            "t = __mulsf3(arg0, 0.5f);\n    n = arg1 + 1;",
            "t = -1.0f;",
            "return __addsf3(t, level(n, t));",
        ] {
            assert!(typed.contains(text), "{text}\n{typed}");
        }
        assert!(out[1].1.contains("#define __mulsf3(a, b) ((float) (a) * (float) (b))\n"), "{}", out[1].1);
        assert!(!out[1].1.contains("#define __eqsf2"));
    }

    #[test]
    fn the_bits_cross_through_a_union_never_a_cast() {
        let out = run("s32 f(s32 arg0) {\n    s32 bits;\n    s32 t;\n\n    bits = 0x7FFFFFFF & arg0;\n    if (bits > 0x3F480000) {\n        t = 0x3E900000;\n    } else {\n        t = bits + 0xFF000000;\n    }\n    return __addsf3(arg0, t);\n}\n");
        let typed = &out[0].1;
        assert!(typed.contains("s32 bits;\n    float t;"), "{typed}");
        assert!(typed.contains("bits = 0x7FFFFFFF & ({ union { float value; s32 word; } bits_; bits_.value = arg0; bits_.word; });"), "{typed}");
        assert!(typed.contains("t = ({ union { s32 word; float value; } bits_; bits_.word = bits + 0xFF000000; bits_.value; });"), "{typed}");
        assert!(typed.contains("if (bits > 0x3F480000) {\n        t = 0.28125f;"), "{typed}");
    }

    #[test]
    fn memory_takes_the_kind_of_the_value_beside_it() {
        let out = run("void f(void *arg0, s32 *arg1, s32 arg2) {\n    s32 t;\n\n    t = M2C_FIELD(arg0, s32 *, 4);\n    M2C_FIELD(arg0, s32 *, 8) = __addsf3(t, *(s32 *)(arg2 * 4));\n    arg1[1] = __floatsisf(arg2);\n    arg1[2] = arg2;\n}\n");
        let typed = &out[0].1;
        assert!(typed.contains("t = M2C_FIELD(arg0, float *, 4);\n    M2C_FIELD(arg0, float *, 8) = __addsf3(t, *(float *)(arg2 * 4));"), "{typed}");
        assert!(typed.contains("*(float *) &arg1[1] = __floatsisf(arg2);\n    arg1[2] = arg2;"), "{typed}");
    }

    #[test]
    fn a_dropped_argument_is_the_call_before() {
        let out = run("s32 f(s32 arg0) {\n    __mulsf3(arg0, 0x40000000);\n    return __fixsfsi();\n}\n");
        assert!(out[0].1.contains("{\n    return __fixsfsi(__mulsf3(arg0, 2.0f));\n}"), "{}", out[0].1);
        // one of two arguments lost: which one is not known
        assert!(run("s32 f(s32 arg0) {\n    return __addsf3(arg0);\n}\n").is_empty());
    }

    #[test]
    fn what_is_not_read_makes_no_child() {
        assert!(run("s32 f(s32 arg0) {\n    return arg0 + 1;\n}\n").is_empty(), "no helper called");
        assert!(run("s32 f(struct S *arg0) {\n    return __addsf3(arg0->x, 0);\n}\n").is_empty(), "a member's type is not known");
        assert!(run("s32 f(s32 arg0, u8 *arg1) {\n    return __addsf3(arg0, arg1[2]);\n}\n").is_empty(), "nor is an element's");
        assert!(run("s32 f(s32 arg0) {\n    return __addsf3(arg0, 0x7F800000);\n}\n").is_empty(), "an infinity has no literal");
        let header = cs("s32 __addsf3(s32, s32);\n");
        assert!(variants(&cs(&format!("{HEAD}s32 f(s32 a) {{\n    return __addsf3(a, a);\n}}\n")), &cs("f"), &header).is_empty(), "the header says otherwise");
    }

    #[test]
    fn helpers_declared_float_get_the_operators_only() {
        let source = "extern float __mulsf3(float, float) __attribute__((const));\n#define MUL(a, b) __mulsf3(a, b)\n\nfloat f(float x) {\n    return MUL(0.5f, x);\n}\n";
        let out = variants(&cs(source), &cs("f"), &[]);
        assert_eq!(out.len(), 1);
        let child: String = out[0].1.iter().collect();
        assert_eq!(child, source.replace("float f(", "#define __mulsf3(a, b) ((float) (a) * (float) (b))\nfloat f("));
        assert!(variants(&out[0].1, &cs("f"), &[]).is_empty(), "once");
    }
}
