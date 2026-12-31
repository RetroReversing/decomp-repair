//! store_run_order.py: independent stores through one base pointer written in another order, and a constant stored twice kept
//! in a local. `variants(source, name, header)` answers `None` (keep the Python) where the Python raises: `int(x, 0)` of
//! a literal it rejects (a decimal with a leading zero, a float token in an index) and the other raising spellings.
use super::csource::{blank, sub_with};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, py_int, rstrip, slice};
use super::statement_slide::runs_min;
use super::wave3_m_util::{int0, strip};
use super::wave13_c_util::{g, go, txt, R};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::{BTreeSet, HashMap, HashSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "store_run_order";
const FAMILY_CONSTANT: &str = "store_run_constant_local";
const LIMIT: usize = 24;
const CONSTANT_LIMIT: usize = 4;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

pub const WIDTH: [(&str, i128); 21] = [
    ("s8", 1), ("u8", 1), ("char", 1), ("M2C_UNK8", 1), ("s16", 2), ("u16", 2), ("short", 2), ("M2C_UNK16", 2),
    ("s32", 4), ("u32", 4), ("f32", 4), ("int", 4), ("float", 4), ("long", 4), ("unsigned", 4), ("M2C_UNK", 4), ("M2C_UNK32", 4),
    ("s64", 8), ("u64", 8), ("f64", 8), ("double", 8),
];
const INTEGER: [&str; 10] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "char", "short", "long"];
const EXTRA_TYPE_WORDS: [&str; 7] = ["signed", "void", "const", "volatile", "struct", "union", "size_t"];
const NOT_DECLARATIONS: [&str; 9] = ["return", "goto", "case", "else", "extern", "typedef", "break", "continue", "default"];
const ASSIGN: [&str; 11] = ["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
const BINARY: [(&str, i32); 18] = [
    ("||", 1), ("&&", 2), ("|", 3), ("^", 4), ("&", 5), ("==", 6), ("!=", 6), ("<", 7), (">", 7), ("<=", 7), (">=", 7),
    ("<<", 8), (">>", 8), ("+", 9), ("-", 9), ("*", 10), ("/", 10), ("%", 10),
];

fn pt(p: &str) -> String {
    p.replace("@I@", IDENT).replace("@N@", NUMBER)
}
fn rg(p: &str) -> Regex {
    rx(&[&cs(&pt(p))], 0)
}
fn fm(p: &str, t: &[char]) -> Option<Caps> {
    rx(&[&cs("(?:"), &cs(&pt(p)), &cs(r")\Z")], 0).match_at(t, 0)
}
fn has(t: &[char], p: &str) -> bool {
    rg(p).search(t, 0).is_some()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
pub fn width_of(word: &str) -> Option<i128> {
    WIDTH.iter().find(|(w, _)| *w == word).map(|x| x.1)
}
fn is_type_word(w: &str) -> bool {
    width_of(w).is_some() || EXTRA_TYPE_WORDS.contains(&w)
}
/// `int(text.rstrip('uUlL'), 0)`: `Err` when Python raises.
fn int_lit(t: &[char]) -> R<i128> {
    let mut e = t.len();
    while e > 0 && "uUlL".contains(t[e - 1]) {
        e -= 1;
    }
    int_signed(&t[..e])
}
/// `int(text, 0)` with an optional sign.
fn int_signed(t: &[char]) -> R<i128> {
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let v = match int0(rest)? {
        Some(v) if v < (1u128 << 100) => v as i128,
        _ => return Err(()),
    };
    Ok(if neg { -v } else { v })
}
fn words(t: &[char]) -> Vec<Text> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

// ---------------------------------------------------------------------------------------------------------- tokens

pub struct Bad;
pub type PR<T> = Result<T, Bad>;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Num,
    Id,
    Op,
}

pub fn tokens(text: &[char]) -> PR<Vec<(Kind, Text)>> {
    let field = rg(r"M2C_FIELD\(\s*(@I@)\s*,\s*([^,()]+?)\s*,\s*(@N@)\s*\)");
    let text = sub_with(&field, text, |t, m| cs(&format!("*({})((char *){} + {})", txt(g(t, m, 2)), txt(g(t, m, 1)), txt(g(t, m, 3)))));
    let tok = rg(r"\s*(?:(0[xX][0-9a-fA-F]+[uUlL]*|\d+\.\d*[fF]?|\.\d+[fF]?|\d+[uUlL]*)|(@I@)|(<<=|>>=|->|<<|>>|<=|>=|==|!=|&&|\|\||\+\+|--|[-+*/%&|^]=|[-+*/%&|^~!<>=?:,.()\[\]]))");
    let mut out = vec![];
    let mut pos = 0;
    while !strip(&text[pos..]).is_empty() {
        let Some(hit) = tok.match_at(&text, pos) else { return Err(Bad) };
        let kind = if hit[2].is_some() {
            Kind::Num
        } else if hit[4].is_some() {
            Kind::Id
        } else {
            Kind::Op
        };
        let k = match kind {
            Kind::Num => 1,
            Kind::Id => 2,
            Kind::Op => 3,
        };
        out.push((kind, g(&text, &hit, k).to_vec()));
        pos = hit[1].unwrap();
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub enum Node {
    Assign(Text, Box<Node>, Box<Node>),
    Tern(Box<Node>, Box<Node>, Box<Node>),
    Bin(Text, Box<Node>, Box<Node>),
    Un(Text, Box<Node>),
    Deref(Box<Node>),
    Addr(Box<Node>),
    Cast(Text, Box<Node>),
    Num(Text),
    Name(Text),
    Arrow(Box<Node>, Text),
    Index(Box<Node>, Box<Node>),
    Call,
    Dot(Box<Node>, Text),
}

pub struct Parser {
    toks: Vec<(Kind, Text)>,
    at: usize,
}

impl Parser {
    pub fn new(text: &[char]) -> PR<Parser> {
        Ok(Parser { toks: tokens(text)?, at: 0 })
    }
    fn peek(&self) -> Option<String> {
        self.toks.get(self.at).map(|t| txt(&t.1))
    }
    fn take(&mut self, expected: Option<&str>) -> PR<(Kind, Text)> {
        if self.at >= self.toks.len() || expected.map_or(false, |e| txt(&self.toks[self.at].1) != e) {
            return Err(Bad);
        }
        self.at += 1;
        Ok(self.toks[self.at - 1].clone())
    }
    pub fn parse(&mut self) -> PR<Node> {
        let node = self.assign()?;
        if self.at != self.toks.len() {
            return Err(Bad);
        }
        Ok(node)
    }
    fn assign(&mut self) -> PR<Node> {
        let left = self.ternary()?;
        if self.peek().map_or(false, |p| ASSIGN.contains(&p.as_str())) {
            let op = self.take(None)?.1;
            let right = self.assign()?;
            return Ok(Node::Assign(op, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }
    fn ternary(&mut self) -> PR<Node> {
        let cond = self.binary(1)?;
        if self.peek().as_deref() == Some("?") {
            self.take(None)?;
            let one = self.assign()?;
            self.take(Some(":"))?;
            let other = self.ternary()?;
            return Ok(Node::Tern(Box::new(cond), Box::new(one), Box::new(other)));
        }
        Ok(cond)
    }
    fn binary(&mut self, least: i32) -> PR<Node> {
        let mut left = self.unary()?;
        loop {
            let Some(p) = self.peek() else { break };
            let Some(&(_, prec)) = BINARY.iter().find(|(o, _)| *o == p) else { break };
            if prec < least {
                break;
            }
            let op = self.take(None)?.1;
            let right = self.binary(prec + 1)?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn cast_type(&mut self) -> Option<Text> {
        if self.peek().as_deref() != Some("(") {
            return None;
        }
        let mut index = self.at + 1;
        let mut ws: Vec<String> = vec![];
        while index < self.toks.len() && (self.toks[index].0 == Kind::Id || txt(&self.toks[index].1) == "*") {
            ws.push(txt(&self.toks[index].1));
            index += 1;
        }
        if ws.is_empty() || index >= self.toks.len() || txt(&self.toks[index].1) != ")" {
            return None;
        }
        let names: Vec<&String> = ws.iter().filter(|w| *w != "*").collect();
        if (ws.last().unwrap() == "*" && !names.is_empty()) || (!names.is_empty() && names.iter().all(|w| is_type_word(w))) {
            self.at = index + 1;
            return Some(cs(&ws.join(" ")));
        }
        None
    }
    fn unary(&mut self) -> PR<Node> {
        if let Some(tok) = self.peek() {
            match tok.as_str() {
                "-" | "+" | "~" | "!" => {
                    self.take(None)?;
                    let inner = self.unary()?;
                    return Ok(Node::Un(cs(&tok), Box::new(inner)));
                }
                "*" => {
                    self.take(None)?;
                    return Ok(Node::Deref(Box::new(self.unary()?)));
                }
                "&" => {
                    self.take(None)?;
                    return Ok(Node::Addr(Box::new(self.unary()?)));
                }
                "++" | "--" => return Err(Bad),
                _ => {}
            }
        }
        if let Some(kind) = self.cast_type() {
            let inner = self.unary()?;
            return Ok(Node::Cast(kind, Box::new(inner)));
        }
        let p = self.primary()?;
        self.postfix(p)
    }
    fn primary(&mut self) -> PR<Node> {
        let (kind, text) = self.take(None)?;
        match kind {
            Kind::Num => Ok(Node::Num(text)),
            Kind::Id => Ok(Node::Name(text)),
            Kind::Op if txt(&text) == "(" => {
                let node = self.assign()?;
                self.take(Some(")"))?;
                Ok(node)
            }
            _ => Err(Bad),
        }
    }
    fn postfix(&mut self, mut node: Node) -> PR<Node> {
        loop {
            let tok = self.peek();
            match tok.as_deref() {
                Some("->") => {
                    self.take(None)?;
                    let member = self.take(None)?.1;
                    node = Node::Arrow(Box::new(node), member);
                }
                Some("[") => {
                    self.take(None)?;
                    let inner = self.assign()?;
                    node = Node::Index(Box::new(node), Box::new(inner));
                    self.take(Some("]"))?;
                }
                Some("(") if matches!(node, Node::Name(_)) => {
                    self.take(None)?;
                    while self.peek().as_deref() != Some(")") {
                        self.assign()?;
                        if self.peek().as_deref() == Some(",") {
                            self.take(None)?;
                        }
                    }
                    self.take(Some(")"))?;
                    node = Node::Call;
                }
                Some(".") if matches!(node, Node::Name(_)) => {
                    self.take(None)?;
                    let member = self.take(None)?.1;
                    node = Node::Dot(Box::new(node), member);
                }
                Some(".") | Some("++") | Some("--") | Some("(") => return Err(Bad),
                _ => return Ok(node),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------- cells

/// A one-member record: (member name, member width, member type text).
pub type Record = (Text, i128, Text);
pub type Records = HashMap<Text, Record>;

pub fn width(type_text: &[char], records: &Records) -> i128 {
    let ws = words(type_text);
    if ws.iter().any(|w| *w == cs("*")) {
        return 4;
    }
    for w in ws.iter().rev() {
        if let Some(n) = width_of(&txt(w)) {
            return n;
        }
    }
    if let Some(last) = ws.last() {
        if let Some(r) = records.get(last) {
            return r.1;
        }
    }
    8
}

pub fn find_records(text: &[char]) -> Records {
    let mut found: Records = HashMap::new();
    let r = rg(r"typedef\s+struct\s*(?:@I@)?\s*\{([^{}]*)\}\s*(@I@)\s*;");
    for m in r.find_all(text) {
        let (members, name) = (g(text, &m, 1), g(text, &m, 2));
        let fields: Vec<&[char]> = members.split(|&c| c == ';').map(strip).filter(|p| !p.is_empty()).collect();
        if fields.len() == 1 {
            if let Some(hit) = fm(r"(.*?)(@I@)", fields[0]) {
                let ty = strip(g(fields[0], &hit, 1));
                found.insert(name.to_vec(), (g(fields[0], &hit, 2).to_vec(), width(ty, &HashMap::new()), ty.to_vec()));
            }
        }
    }
    found
}

fn ends_star(t: &[char]) -> bool {
    t.last() == Some(&'*')
}
/// `kind[:-1].strip()`.
fn drop_star(t: &[char]) -> Text {
    strip(&t[..t.len().saturating_sub(1)]).to_vec()
}

fn address(node: &Node) -> R<Option<(Text, i128)>> {
    match node {
        Node::Cast(kind, inner) if ends_star(kind) => address(inner),
        Node::Name(n) => Ok(Some((n.clone(), 0))),
        Node::Bin(op, l, r) if *op == cs("+") => {
            if let (Node::Num(num), Node::Cast(k, inner)) = (&**r, &**l) {
                if *k == cs("char *") {
                    if let Some(w) = address(inner)? {
                        if w.1 == 0 {
                            return Ok(Some((w.0, int_lit(num)?)));
                        }
                    }
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Val {
    I(i128),
    T(Text),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Cell {
    pub base: Text,
    pub fam: u8, // 0 off, 1 member, 2 index
    pub lo: Val,
    pub hi: Val,
}

pub fn cell_of(node: &Node, records: &Records, aggregates: &HashSet<Text>) -> R<Option<Cell>> {
    let mk = |base: Text, fam: u8, lo: Val, hi: Val| Some(Cell { base, fam, lo, hi });
    match node {
        Node::Deref(inner) => {
            if let Node::Cast(kind, x) = &**inner {
                if ends_star(kind) {
                    if let Some(w) = address(x)? {
                        return Ok(mk(w.0, 0, Val::I(w.1), Val::I(w.1 + width(&drop_star(kind), records))));
                    }
                }
            }
            if let Node::Name(n) = &**inner {
                return Ok(mk(n.clone(), 0, Val::I(0), Val::I(8)));
            }
            Ok(None)
        }
        Node::Arrow(obj, member) => match &**obj {
            Node::Cast(kind, x) if ends_star(kind) => {
                let w = address(x)?;
                let record = records.get(&drop_star(kind));
                if let (Some(w), Some(r)) = (w, record) {
                    if r.0 == *member {
                        return Ok(mk(w.0, 0, Val::I(w.1), Val::I(w.1 + r.1)));
                    }
                }
                Ok(None)
            }
            Node::Name(n) => Ok(mk(n.clone(), 1, Val::T(member.clone()), Val::T(member.clone()))),
            _ => Ok(None),
        },
        Node::Dot(obj, member) => {
            if let Node::Name(n) = &**obj {
                if aggregates.contains(n) {
                    return Ok(mk(n.clone(), 1, Val::T(member.clone()), Val::T(member.clone())));
                }
            }
            Ok(None)
        }
        Node::Index(obj, idx) => {
            if let (Node::Name(n), Node::Num(i)) = (&**obj, &**idx) {
                return Ok(mk(n.clone(), 2, Val::I(int_lit(i)?), Val::I(0)));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Key {
    V(Text),
    G(Text),
    C(Cell),
}

pub type Apart = HashSet<(Text, Text)>;

pub fn clash(one: &Key, two: &Key, apart: &Apart) -> bool {
    if matches!(one, Key::G(_)) || matches!(two, Key::G(_)) {
        return one == two || matches!(one, Key::C(_)) || matches!(two, Key::C(_));
    }
    if matches!(one, Key::V(_)) || matches!(two, Key::V(_)) {
        return one == two;
    }
    let (Key::C(a), Key::C(b)) = (one, two) else { return false };
    if a.base != b.base {
        return !apart.contains(&(a.base.clone(), b.base.clone()));
    }
    if a.fam != b.fam {
        return true;
    }
    if a.fam == 0 {
        return match (&a.lo, &a.hi, &b.lo, &b.hi) {
            (Val::I(al), Val::I(ah), Val::I(bl), Val::I(bh)) => al < bh && bl < ah,
            _ => false,
        };
    }
    a.lo == b.lo
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EKind {
    Local,
    Global,
    Store,
}

#[derive(Clone)]
pub struct Effects {
    pub kind: EKind,
    pub writes: BTreeSet<Key>,
    pub reads: BTreeSet<Key>,
    pub value: bool,
}

impl Effects {
    pub fn commutes(&self, other: &Effects, apart: &Apart) -> bool {
        let first = self.writes.iter().any(|w| other.writes.iter().chain(other.reads.iter()).any(|k| clash(w, k, apart)));
        let second = other.writes.iter().any(|w| self.reads.iter().any(|k| clash(w, k, apart)));
        !(first || second)
    }
}

fn read_value(node: &Node, names: &HashSet<Text>, records: &Records, cells: &mut BTreeSet<Key>, locals: &mut BTreeSet<Key>, agg: &HashSet<Text>) -> R<bool> {
    match node {
        Node::Num(_) => Ok(true),
        Node::Name(n) => {
            if names.contains(n) {
                locals.insert(Key::V(n.clone()));
                Ok(true)
            } else {
                Ok(false)
            }
        }
        Node::Cast(kind, inner) => Ok(!txt(kind).ends_with("volatile") && read_value(inner, names, records, cells, locals, agg)?),
        Node::Un(_, inner) => read_value(inner, names, records, cells, locals, agg),
        Node::Addr(inner) => Ok(matches!(&**inner, Node::Name(n) if !names.contains(n))),
        Node::Bin(op, l, r) => {
            if (*op == cs("/") || *op == cs("%")) && !matches!(&**r, Node::Num(_)) {
                return Ok(false);
            }
            Ok(read_value(l, names, records, cells, locals, agg)? && read_value(r, names, records, cells, locals, agg)?)
        }
        Node::Tern(a, b, c) => Ok(read_value(a, names, records, cells, locals, agg)?
            && read_value(b, names, records, cells, locals, agg)?
            && read_value(c, names, records, cells, locals, agg)?),
        other => match cell_of(other, records, agg)? {
            Some(cell) => {
                locals.insert(Key::V(cell.base.clone()));
                cells.insert(Key::C(cell));
                Ok(true)
            }
            None => Ok(false),
        },
    }
}

pub fn effects_of(text: &[char], names: &HashSet<Text>, records: &Records, agg: &HashSet<Text>, scalars: &HashSet<Text>) -> R<Option<Effects>> {
    let trimmed = strip(text);
    let mut e = trimmed.len();
    while e > 0 && trimmed[e - 1] == ';' {
        e -= 1;
    }
    let tree = match Parser::new(&trimmed[..e]).and_then(|mut p| p.parse()) {
        Ok(t) => t,
        Err(Bad) => return Ok(None),
    };
    let Node::Assign(op, left, right) = tree else { return Ok(None) };
    let mut reads = BTreeSet::new();
    let mut locals = BTreeSet::new();
    if !read_value(&right, names, records, &mut reads, &mut locals, agg)? {
        return Ok(None);
    }
    let plain = op == cs("=");
    let (kind, writes);
    match &*left {
        Node::Name(n) if names.contains(n) => {
            let target = Key::V(n.clone());
            kind = EKind::Local;
            writes = BTreeSet::from([target.clone()]);
            if !plain {
                locals.insert(target);
            }
        }
        Node::Name(n) if scalars.contains(n) => {
            let target = Key::G(n.clone());
            kind = EKind::Global;
            writes = BTreeSet::from([target.clone()]);
            if !plain {
                reads.insert(target);
            }
        }
        other => {
            let Some(cell) = cell_of(other, records, agg)? else { return Ok(None) };
            let target = Key::C(cell.clone());
            kind = EKind::Store;
            writes = BTreeSet::from([target.clone()]);
            locals.insert(Key::V(cell.base));
            if !plain {
                reads.insert(target);
            }
        }
    }
    let value = (plain && (matches!(&*right, Node::Num(_)) || matches!(&*right, Node::Un(_, x) if matches!(&**x, Node::Num(_)))))
        || (plain && matches!(&*right, Node::Addr(_)))
        || matches!(&*right, Node::Cast(_, x) if matches!(&**x, Node::Addr(_)));
    reads.extend(locals);
    Ok(Some(Effects { kind, writes, reads, value }))
}

// ------------------------------------------------------------------------------------------------------ the function

fn find_all_group(t: &[char], r: &Regex, k: usize) -> Vec<Text> {
    r.find_all(t).iter().map(|m| g(t, m, k).to_vec()).collect()
}

pub fn gather_names(part: &View, source: &[char]) -> HashSet<Text> {
    let head = &source[..part.opening];
    let signature: Text = if head.contains(&'(') {
        let start = head[..part.opening.min(head.len())].iter().rposition(|&c| c == '(').unwrap();
        slice(head, start, part.opening).to_vec()
    } else {
        vec![]
    };
    let mut names: HashSet<Text> = find_all_group(
        &signature,
        &rg(r"(?:^|[(,])\s*(?:(?:const|unsigned|signed|struct)\s+)*@I@(?:\s+@I@)*[\s*]+(@I@)\s*(?=[,)\[])"),
        1,
    )
    .into_iter()
    .collect();
    let body = slice(&part.clean, part.opening, part.end);
    let decl = rg(r"(?m)^[ \t]*(?:(?:register|unsigned|signed|struct)[ \t]+)*(@I@)[ \t]*[\s*]*[ \t*](@I@)[ \t]*;");
    for hit in decl.find_all(body) {
        let (a, b) = (txt(g(body, &hit, 1)), txt(g(body, &hit, 2)));
        if !NOT_DECLARATIONS.contains(&a.as_str()) && !NOT_DECLARATIONS.contains(&b.as_str()) {
            names.insert(cs(&b));
        }
    }
    names.into_iter().filter(|n| !has(body, &format!(r"(?&)\s*{}\b", esc(n)))).collect()
}

pub fn gather_scalars(part: &View, header: &[char], names: &HashSet<Text>) -> HashSet<Text> {
    let mut text = blank(header);
    text.push('\n');
    text.extend_from_slice(&part.clean[..part.opening]);
    let r = rg(r"(?m)^[ \t]*extern[ \t]+((?:(?:unsigned|signed|volatile|const|struct)[ \t]+)*@I@)[ \t]+(@I@)[ \t]*;");
    let mut found = HashSet::new();
    for hit in r.find_all(&text) {
        if !has(g(&text, &hit, 1), "volatile") {
            found.insert(g(&text, &hit, 2).to_vec());
        }
    }
    found.retain(|n| !names.contains(n));
    found
}

pub fn gather_aggregates(part: &View, header: &[char]) -> HashSet<Text> {
    let mut types: HashSet<Text> = HashSet::new();
    for text in [blank(header), part.clean.clone()] {
        types.extend(find_all_group(&text, &rg(r"\btypedef\s+struct\s*(?:@I@)?\s*\{[^{}]*\}\s*(@I@)\s*;"), 1));
        for tag in find_all_group(&text, &rg(r"\bstruct\s+(@I@)\s*\{[^{}]*\}"), 1) {
            types.insert(cs(&format!("struct {}", txt(&tag))));
        }
    }
    let body = slice(&part.clean, part.opening, part.end);
    let mut found: HashSet<Text> = find_all_group(body, &rg(r"(?m)(?:^|(?<=[{;]))\s*struct(?:\s+@I@)?\s*\{[^{}]*\}\s*(@I@)\s*;"), 1).into_iter().collect();
    for kind in types {
        let spelled: Vec<String> = words(&kind).iter().map(|w| esc(w)).collect();
        let r = rg(&format!(r"(?m)^[ \t]*{}[ \t]+(@I@)[ \t]*;", spelled.join(r"\s+")));
        found.extend(find_all_group(body, &r, 1));
    }
    found
}

pub fn gather_apart(source: &[char], part: &View, aggregates: &HashSet<Text>) -> Apart {
    let mut out = HashSet::new();
    if aggregates.is_empty() {
        return out;
    }
    let head = &source[..part.opening];
    let lp = head.iter().rposition(|&c| c == '(').map_or(-1, |i| i as isize);
    let rp = head.iter().rposition(|&c| c == ')').map_or(-1, |i| i as isize);
    let a = (lp + 1) as usize;
    let b = if rp < 0 { (head.len() as isize + rp).max(0) as usize } else { rp as usize };
    let signature = slice(head, a, b);
    let body = slice(&part.clean, part.opening, part.end);
    let mut kept: HashSet<Text> = HashSet::new();
    for piece in signature.split(|&c| c == ',') {
        let Some(found) = rg(r"(@I@)\s*(?:\[\s*\])?\s*$").search(piece, 0) else { continue };
        if words(piece).len() < 2 {
            continue;
        }
        let nm = g(piece, &found, 1).to_vec();
        let n = esc(&nm);
        let changed = format!(
            r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b(?!\s*(?:->|\[))"
        );
        if !has(body, &changed) {
            kept.insert(nm);
        }
    }
    for one in aggregates {
        for two in kept.iter().chain(aggregates.iter()) {
            if one != two {
                out.insert((one.clone(), two.clone()));
                out.insert((two.clone(), one.clone()));
            }
        }
    }
    out
}

pub type Group = Vec<(usize, usize, Effects)>;

pub fn segments(source: &[char], part: &View, names: &HashSet<Text>, records: &Records, agg: &HashSet<Text>, scalars: &HashSet<Text>) -> R<Vec<Group>> {
    let mut found = vec![];
    let stop = part.clean[part.opening..part.end].iter().rposition(|&c| c == '}').map(|i| part.opening + i).ok_or(())?;
    let label = rg(r"\b(?:case\b[^:;{}?]*|default[ \t]*):(?!:)");
    let labelled = sub_with(&label, &part.clean, |t, m| {
        let whole = &t[m[0].unwrap()..m[1].unwrap()];
        let mut r = whole[..whole.len() - 1].to_vec();
        r.push(';');
        r
    });
    for run in runs_min(&labelled, part.opening + 1, stop, 1)? {
        let mut group: Group = vec![];
        for (start, end) in run {
            match effects_of(&source[start..end], names, records, agg, scalars)? {
                None => {
                    if group.len() >= 2 {
                        found.push(std::mem::take(&mut group));
                    }
                    group = vec![];
                }
                Some(e) => group.push((start, end, e)),
            }
        }
        if group.len() >= 2 {
            found.push(group);
        }
    }
    Ok(found)
}

pub fn rebuild(source: &[char], group: &Group, order: &[usize]) -> Text {
    let spans: Vec<(usize, usize)> = group.iter().map(|(s, e, _)| (*s, *e)).collect();
    let mut child = source[..spans[0].0].to_vec();
    for (slot, &index) in order.iter().enumerate() {
        if slot > 0 {
            child.extend_from_slice(slice(source, spans[slot - 1].1, spans[slot].0));
        }
        child.extend_from_slice(&source[spans[index].0..spans[index].1]);
    }
    child.extend_from_slice(&source[spans.last().unwrap().1..]);
    child
}

pub fn moves(group: &Group, apart: &Apart) -> Vec<(usize, usize, Vec<usize>)> {
    let count = group.len();
    let effects: Vec<&Effects> = group.iter().map(|g| &g.2).collect();
    let mut found = vec![];
    let mut seen: HashSet<Vec<usize>> = HashSet::new();
    let mut mv = |index: usize, target: usize, kind: usize| {
        let between: Vec<usize> = if target > index { (index + 1..=target).collect() } else { (target..index).rev().collect() };
        if !between.iter().all(|&k| effects[index].commutes(effects[k], apart)) {
            return;
        }
        let mut order: Vec<usize> = (0..count).collect();
        let item = order.remove(index);
        order.insert(target, item);
        if !seen.insert(order.clone()) {
            return;
        }
        let wanted = std::iter::once(index).chain(between.iter().copied()).any(|k| effects[k].value);
        found.push((kind * 2 + if wanted { 0 } else { 1 }, index.abs_diff(target), order));
    };
    for index in 0..count.saturating_sub(1) {
        mv(index, index + 1, 0);
    }
    for index in 2..count {
        mv(index, 0, 1);
    }
    for index in 0..count.saturating_sub(2) {
        mv(index, count - 1, 2);
    }
    found
}

fn order_children(source: &[char], segs: &[Group], apart: &Apart) -> Vec<Text> {
    let mut ranked: Vec<(usize, usize, usize, Vec<usize>, &Group)> = vec![];
    for (number, group) in segs.iter().enumerate() {
        for (rank, distance, order) in moves(group, apart) {
            ranked.push((rank, distance, number, order, group));
        }
    }
    ranked.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    let mut result: Vec<Text> = vec![];
    for (_, _, _, order, group) in ranked {
        let child = rebuild(source, group, &order);
        if child != source && !result.contains(&child) {
            result.push(child);
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn insert_declaration(source: &[char], part: &View, declaration: &str) -> R<Text> {
    let body = &part.clean;
    let pos = part.opening + 1;
    let mut last = pos;
    let region = slice(body, pos, part.end);
    let decl = format!(r"(?:(?:register|unsigned|signed|struct)\s+)*@I@[\s*]+@I@(?:\s*=[^;]*)?;");
    for hit in rg(r"[^;{}]*;").find_all(region) {
        let text = strip(&region[hit[0].unwrap()..hit[1].unwrap()]);
        let first = words(text).first().cloned();
        if fm(&decl, text).is_none() || first.map_or(false, |f| NOT_DECLARATIONS.contains(&txt(&f).as_str())) {
            break;
        }
        last = pos + hit[1].unwrap();
    }
    let tail = slice(source, part.opening, source.len());
    let Some(m) = rg(r"\n([ \t]*)\S").search(tail, 0) else { return Err(()) };
    let mut ind = g(tail, &m, 1).to_vec();
    if ind.is_empty() {
        ind = cs("    ");
    }
    Ok(edit(source, &[(last, last, cs(&format!("\n{}{declaration}", txt(&ind))))]))
}

fn cell_type(left: &Node, records: &Records) -> Option<String> {
    let kind: Text = match left {
        Node::Deref(inner) => match &**inner {
            Node::Cast(k, _) => drop_star(k),
            _ => return None,
        },
        Node::Arrow(obj, _) => match &**obj {
            Node::Cast(k, _) => records.get(&drop_star(k)).map(|r| r.2.clone()).unwrap_or_default(),
            _ => return None,
        },
        _ => return None,
    };
    let k = txt(&kind);
    if INTEGER.contains(&k.as_str()) || k == "M2C_UNK" || k == "M2C_UNK32" {
        return Some(if k.starts_with("M2C") { "s32".to_string() } else { k });
    }
    None
}

/// The innermost brace block around `at`, by its opening brace, and the brace that closes it.
fn block_of(clean: &[char], opening: usize, at: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut open = None;
    for i in (opening..at.min(clean.len())).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                open = Some(i);
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let open = open?;
    let mut depth = 0;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        depth += (c == '{') as i32 - (c == '}') as i32;
        if depth == 0 {
            return Some((open, i));
        }
    }
    None
}

/// Whether an assignment written at `at` has run whenever one of `uses` does: every use follows it in its own block, it is
/// a statement of that block (not a body without braces), and no `case` jumps in between them.
fn runs_before(clean: &[char], opening: usize, at: usize, uses: &[usize]) -> bool {
    let Some((open, close)) = block_of(clean, opening, at) else { return false };
    let before = clean[..at].iter().rposition(|c| !c.is_whitespace()).map(|i| clean[i]);
    if !matches!(before, Some('{' | '}' | ';' | ':')) || uses.iter().any(|&u| u < at || u >= close) {
        return false;
    }
    let last = uses.iter().copied().max().unwrap_or(at);
    let rest: String = clean[at..last].iter().collect();
    if rest.trim_start().starts_with("else") {
        return false;
    }
    rg(r"\b(?:case\b[^:;{}?]*|default[ \t]*):(?!:)").find_all(&clean[at..last]).iter().all(|m| {
        let label = at + m[0].unwrap();
        block_of(clean, opening, label).is_some_and(|(o, _)| o >= at && o >= open)
    })
}

/// Where an assignment runs before all of `uses`: the start of the statement that holds the first of them, in the nearest
/// block around them all where that does.
fn dominating(clean: &[char], opening: usize, uses: &[usize]) -> Option<usize> {
    let first = uses.iter().copied().min()?;
    let mut inner = first;
    while let Some((open, _)) = block_of(clean, opening, inner) {
        let mut at = first;
        while at > open {
            let whole = block_of(clean, opening, at).is_some_and(|(o, _)| o == open);
            if whole && !clean[at].is_whitespace() && runs_before(clean, opening, at, uses) {
                let parens = clean[open..at].iter().map(|&c| (c == '(') as i32 - (c == ')') as i32).sum::<i32>();
                let joins: String = clean[at..(at + 6).min(clean.len())].iter().collect();
                if parens == 0 && !joins.starts_with("while") && !joins.starts_with('{') && !joins.starts_with('}') && !joins.starts_with(';') {
                    return Some(at);
                }
            }
            at -= 1;
        }
        if open <= opening {
            break;
        }
        inner = open;
    }
    None
}

fn constant_children(source: &[char], part: &View, name: &[char], names: &HashSet<Text>, records: &Records) -> R<Vec<Text>> {
    let mut groups: Vec<((i128, String), Vec<(usize, usize, usize, usize)>)> = vec![];
    let stop = part.clean[part.opening..part.end].iter().rposition(|&c| c == '}').map(|i| part.opening + i).ok_or(())?;
    let empty = HashSet::new();
    let vre = rx(&[&cs("(?:"), &cs(&pt(r"(.*?)(?<![=!<>+\-*/&|^%])=(?!=)\s*(?P<value>[-+]?\s*@N@)\s*;\s*")), &cs(r")\Z")], DOTALL);
    for run in runs_min(&part.clean, part.opening + 1, stop, 1)? {
        let run_first = run[0].0;
        for &(start, end) in &run {
            let text = &source[start..end];
            let Some(hit) = vre.match_at(text, 0) else { continue };
            let Some(effects) = effects_of(text, names, records, &empty, &empty)? else { continue };
            if effects.kind != EKind::Store {
                continue;
            }
            let (vs, ve) = super::wave10_p_util::gspan(&hit, &vre, "value").unwrap();
            let vtext: Text = text[vs..ve].iter().copied().filter(|&c| c != ' ').collect();
            let value = int_lit(&vtext)?;
            let trimmed = strip(text);
            let mut e = trimmed.len();
            while e > 0 && trimmed[e - 1] == ';' {
                e -= 1;
            }
            let Node::Assign(_, left, _) = Parser::new(&trimmed[..e]).and_then(|mut p| p.parse()).map_err(|_| ())? else { return Err(()) };
            let kind = cell_type(&left, records);
            if let (true, Some(kind)) = (value != 0, kind) {
                let item = (start, start + vs, start + ve, run_first);
                match groups.iter_mut().find(|(k, _)| *k == (value, kind.clone())) {
                    Some((_, v)) => v.push(item),
                    None => groups.push(((value, kind), vec![item])),
                }
            }
        }
    }
    let mut result: Vec<Text> = vec![];
    let used: HashSet<Text> = find_all_group_ident(&part.clean);
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(groups[i].1.len()));
    for i in order.into_iter().take(CONSTANT_LIMIT) {
        let ((value, kind), items) = &groups[i];
        let local = format!("k_{}{:X}", if *value < 0 { "m" } else { "" }, value.unsigned_abs());
        if items.len() < 2 || used.contains(&cs(&local)) {
            continue;
        }
        let first = items[0];
        let mut ats = vec![first.0];
        if first.3 != first.0 {
            ats.push(first.3);
        }
        // A place that not every use goes through would leave the local unset there: take one that they all do.
        let uses: Vec<usize> = items.iter().map(|item| item.0).collect();
        for at in &mut ats {
            if !runs_before(&part.clean, part.opening, *at, &uses) {
                *at = dominating(&part.clean, part.opening, &uses).unwrap_or(usize::MAX);
            }
        }
        ats.retain(|&at| at != usize::MAX);
        ats.dedup();
        for at in ats {
            let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let lead = if strip(slice(source, line, at)).is_empty() { slice(source, line, at).to_vec() } else { vec![] };
            let mut edits: Vec<(usize, usize, Text)> = items.iter().map(|&(_, v0, v1, _)| (v0, v1, cs(&local))).collect();
            edits.push((at, at, cs(&format!("{local} = {value};\n{}", txt(&lead)))));
            let child = edit(source, &edits);
            if let Some(moved) = view(&child, name) {
                let child = insert_declaration(&child, &moved, &format!("{kind} {local};"))?;
                if child != source && !result.contains(&child) {
                    result.push(child);
                }
            }
        }
    }
    Ok(result)
}

fn find_all_group_ident(t: &[char]) -> HashSet<Text> {
    rg("@I@").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name, header='')`: `[(family, new_source)]`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, header).ok()
}

fn run(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has(slice(&part.clean, part.opening, part.end), r"\b(?:volatile|asm|__asm__|goto)\b") {
        return Ok(vec![]);
    }
    let names = gather_names(&part, source);
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let records = find_records(&both);
    let aggregates = gather_aggregates(&part, header);
    let scalars = gather_scalars(&part, header, &names);
    let segs = segments(source, &part, &names, &records, &aggregates, &scalars)?;
    let mut result: Vec<(String, Text)> = order_children(source, &segs, &gather_apart(source, &part, &aggregates)).into_iter().map(|c| (FAMILY.to_string(), c)).collect();
    for c in constant_children(source, &part, name, &names, &records)? {
        result.push((FAMILY_CONSTANT.to_string(), c));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_run_order.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(source: &str) -> Vec<String> {
        let found = variants(&cs(source), &cs("f"), &[]).unwrap_or_default();
        found.into_iter().filter(|(f, _)| f == FAMILY_CONSTANT).map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_constant_local_is_set_where_every_use_goes_through() {
        let arms = "void f(s32 c, void *p) {\n    g();\n    if (c) {\n        M2C_FIELD(p, s32 *, 0) = 5;\n    } else {\n        M2C_FIELD(p, s32 *, 4) = 5;\n    }\n}\n";
        let got = kept(arms);
        assert!(!got.is_empty());
        for child in &got {
            assert!(child.find("k_5 = 5;").unwrap() < child.find("if (c)").unwrap(), "{child}");
        }
    }

    #[test]
    fn a_constant_local_is_not_set_inside_a_body_without_braces_or_a_case() {
        let bare = "void f(s32 c, void *p) {\n    if (c)\n        M2C_FIELD(p, s32 *, 0) = 5;\n    M2C_FIELD(p, s32 *, 4) = 5;\n}\n";
        for child in kept(bare) {
            assert!(child.find("k_5 = 5;").unwrap() < child.find("if (c)").unwrap(), "{child}");
        }
        let cases = "void f(s32 c, void *p) {\n    switch (c) {\n    case 0:\n        M2C_FIELD(p, s32 *, 0) = 5;\n        break;\n    case 1:\n        M2C_FIELD(p, s32 *, 4) = 5;\n        break;\n    }\n}\n";
        for child in kept(cases) {
            assert!(child.find("k_5 = 5;").unwrap() < child.find("switch").unwrap(), "{child}");
        }
        let plain = "void f(void *p) {\n    M2C_FIELD(p, s32 *, 0) = 5;\n    M2C_FIELD(p, s32 *, 4) = 5;\n}\n";
        assert!(kept(plain).iter().any(|c| c.contains("k_5 = 5;\n    M2C_FIELD(p, s32 *, 0) = k_5;")));
    }
}
