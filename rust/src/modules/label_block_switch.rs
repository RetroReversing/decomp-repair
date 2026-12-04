//! label_block_switch.py: an if-tree that jumps to one shared block, written as the `switch` whose cases name the values
//! that reach it. Texts are `&[char]`, offsets code points.
//!
//! The Python decides each `if` by turning its C condition into a Python expression and `eval`ing it. `eval` is ported here
//! as a small evaluator of the expression grammar the allowed characters can form (ints, `x`, `and`/`or`/`not`, comparisons
//! with chaining, `+`/`-`, `<<`/`>>`, parentheses, the empty tuple `()` and calls, which always fail), evaluated lazily like
//! Python (short circuit, chained comparison). What the evaluator is not sure of (a number glued to `and`/`or`/`not`,
//! whitespace other than space and tab, integers or shifts beyond 128 bits) answers `None`: keep the Python.
//! The Python's `str.rindex` raising for an `if (` line without `)` is also `None`.
use super::csource::{sub, sub_with};
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines, Line};
use super::pattern_repairs::{re, rstrip};
use super::wave3_m_util::{grp, join};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "label_block_switch";
const LIMIT: usize = 2;
const MAX_CASES: usize = 16;

/// `Stop` is the Python's `Stop` (or any exception inside its try); `Ni` is "keep the Python".
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fail {
    Stop,
    Ni,
}

type R<T> = Result<T, Fail>;

fn cast() -> crate::pyre::Regex {
    re(r"\(\s*(?:int|s32|u32|unsigned(?:\s+int)?|s16|u16|s8|u8|signed\s+int)\s*\)")
}

fn replace_lit(t: &[char], from: &str, to: &str) -> Text {
    let (f, r) = (cs(from), cs(to));
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&f) {
            out.extend_from_slice(&r);
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `_python(condition, name)`.
fn python(condition: &[char], name: &[char]) -> R<Text> {
    let mut text = sub(&cast(), condition, &cs(" "));
    text = sub(&re(r"\binline_fn\w*\s*\("), &text, &cs("("));
    text = replace_lit(&text, "&&", " and ");
    text = replace_lit(&text, "||", " or ");
    text = sub(&re(r"!(?!=)"), &text, &cs(" not "));
    let esc: String = escape(name).iter().collect();
    text = sub(&re(&format!(r"(?<![\w.]){esc}\b")), &text, &cs("x"));
    let (mut stop, mut ni) = (false, false);
    text = sub_with(&re(r"(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*"), &text, |t, m| {
        let g: String = t[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let v = if let Some(h) = g.strip_prefix("0x").or_else(|| g.strip_prefix("0X")) {
            u128::from_str_radix(h, 16).ok()
        } else if g.len() > 1 && g.starts_with('0') && g.chars().any(|c| c != '0') {
            stop = true; // int('010', 0) raises ValueError
            return vec![];
        } else {
            g.parse::<u128>().ok()
        };
        match v {
            Some(v) => cs(&v.to_string()),
            None => {
                ni = true; // beyond 128 bits: Python's big int, unsure here
                vec![]
            }
        }
    });
    if stop {
        return Err(Fail::Stop);
    }
    if ni {
        return Err(Fail::Ni);
    }
    if text.iter().any(|&c| !(py_isspace(c) || "x0123456789()<>=!+-andotr".contains(c))) {
        return Err(Fail::Stop);
    }
    Ok(text)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(i128),
    Name(Text),
    And,
    Or,
    Not,
    LP,
    RP,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    Shl,
    Shr,
    Plus,
    Minus,
}

fn tokens(text: &[char]) -> R<Vec<Tok>> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == ' ' || c == '\t' {
            i += 1;
        } else if py_isspace(c) {
            return Err(Fail::Ni);
        } else if c.is_ascii_digit() {
            let s = i;
            while i < text.len() && text[i].is_ascii_digit() {
                i += 1;
            }
            if i < text.len() && text[i].is_ascii_alphabetic() {
                let rest: String = text[i..].iter().collect();
                return Err(if rest.starts_with("and") || rest.starts_with("or") || rest.starts_with("not") { Fail::Ni } else { Fail::Stop });
            }
            let v: String = text[s..i].iter().collect();
            out.push(Tok::Num(v.parse::<i128>().map_err(|_| Fail::Ni)?));
        } else if c.is_ascii_alphabetic() {
            let s = i;
            while i < text.len() && (text[i].is_ascii_alphanumeric() || text[i] == '_') {
                i += 1;
            }
            let w: String = text[s..i].iter().collect();
            out.push(match w.as_str() {
                "and" => Tok::And,
                "or" => Tok::Or,
                "not" => Tok::Not,
                _ => Tok::Name(text[s..i].to_vec()),
            });
        } else {
            let two: String = text[i..].iter().take(2).collect();
            let (tok, n) = match (c, two.as_str()) {
                ('<', "<<") => (Tok::Shl, 2),
                ('>', ">>") => (Tok::Shr, 2),
                ('<', "<=") => (Tok::Le, 2),
                ('>', ">=") => (Tok::Ge, 2),
                ('=', "==") => (Tok::Eq, 2),
                ('!', "!=") => (Tok::Ne, 2),
                ('<', _) => (Tok::Lt, 1),
                ('>', _) => (Tok::Gt, 1),
                ('+', _) => (Tok::Plus, 1),
                ('-', _) => (Tok::Minus, 1),
                ('(', _) => (Tok::LP, 1),
                (')', _) => (Tok::RP, 1),
                _ => return Err(Fail::Stop),
            };
            out.push(tok);
            i += n;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    Shl,
    Shr,
    Add,
    Sub,
}

#[derive(Debug, Clone)]
enum E {
    Num(i128),
    Var,
    Other,
    Tuple,
    Call,
    Not(Box<E>),
    Neg(Box<E>),
    Pos(Box<E>),
    Bin(Op, Box<E>, Box<E>),
    And(Box<E>, Box<E>),
    Or(Box<E>, Box<E>),
    Cmp(Box<E>, Vec<(Op, E)>),
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn or_test(&mut self) -> R<E> {
        let mut l = self.and_test()?;
        while self.peek() == Some(&Tok::Or) {
            self.i += 1;
            let r = self.and_test()?;
            l = E::Or(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn and_test(&mut self) -> R<E> {
        let mut l = self.not_test()?;
        while self.peek() == Some(&Tok::And) {
            self.i += 1;
            let r = self.not_test()?;
            l = E::And(Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn not_test(&mut self) -> R<E> {
        if self.peek() == Some(&Tok::Not) {
            self.i += 1;
            return Ok(E::Not(Box::new(self.not_test()?)));
        }
        self.comparison()
    }
    fn comparison(&mut self) -> R<E> {
        let first = self.shift()?;
        let mut rest = vec![];
        loop {
            let op = match self.peek() {
                Some(Tok::Lt) => Op::Lt,
                Some(Tok::Gt) => Op::Gt,
                Some(Tok::Le) => Op::Le,
                Some(Tok::Ge) => Op::Ge,
                Some(Tok::Eq) => Op::Eq,
                Some(Tok::Ne) => Op::Ne,
                _ => break,
            };
            self.i += 1;
            rest.push((op, self.shift()?));
        }
        Ok(if rest.is_empty() { first } else { E::Cmp(Box::new(first), rest) })
    }
    fn shift(&mut self) -> R<E> {
        let mut l = self.arith()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Shl) => Op::Shl,
                Some(Tok::Shr) => Op::Shr,
                _ => break,
            };
            self.i += 1;
            let r = self.arith()?;
            l = E::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn arith(&mut self) -> R<E> {
        let mut l = self.factor()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => Op::Add,
                Some(Tok::Minus) => Op::Sub,
                _ => break,
            };
            self.i += 1;
            let r = self.factor()?;
            l = E::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn factor(&mut self) -> R<E> {
        match self.peek() {
            Some(Tok::Plus) => {
                self.i += 1;
                Ok(E::Pos(Box::new(self.factor()?)))
            }
            Some(Tok::Minus) => {
                self.i += 1;
                Ok(E::Neg(Box::new(self.factor()?)))
            }
            _ => self.primary(),
        }
    }
    fn primary(&mut self) -> R<E> {
        let mut e = match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                E::Num(n)
            }
            Some(Tok::Name(n)) => {
                self.i += 1;
                if n == ['x'] { E::Var } else { E::Other }
            }
            Some(Tok::LP) => {
                self.i += 1;
                if self.peek() == Some(&Tok::RP) {
                    self.i += 1;
                    E::Tuple
                } else {
                    let inner = self.or_test()?;
                    if self.peek() != Some(&Tok::RP) {
                        return Err(Fail::Stop);
                    }
                    self.i += 1;
                    inner
                }
            }
            _ => return Err(Fail::Stop),
        };
        while self.peek() == Some(&Tok::LP) {
            self.i += 1;
            if self.peek() != Some(&Tok::RP) {
                self.or_test()?;
            }
            if self.peek() != Some(&Tok::RP) {
                return Err(Fail::Stop);
            }
            self.i += 1;
            e = E::Call;
        }
        Ok(e)
    }
}

fn parse(text: &[char]) -> R<E> {
    let mut p = P { t: tokens(text)?, i: 0 };
    let e = p.or_test()?;
    if p.i != p.t.len() {
        return Err(Fail::Stop);
    }
    Ok(e)
}

#[derive(Clone, Copy, PartialEq)]
enum V {
    I(i128),
    T,
}

fn truthy(v: V) -> bool {
    matches!(v, V::I(n) if n != 0)
}

fn eval(e: &E, x: i128) -> R<V> {
    Ok(match e {
        E::Num(n) => V::I(*n),
        E::Var => V::I(x),
        E::Other | E::Call => return Err(Fail::Stop),
        E::Tuple => V::T,
        E::Not(a) => V::I(!truthy(eval(a, x)?) as i128),
        E::Neg(a) => match eval(a, x)? {
            V::I(n) => V::I(n.checked_neg().ok_or(Fail::Ni)?),
            V::T => return Err(Fail::Stop),
        },
        E::Pos(a) => match eval(a, x)? {
            V::I(n) => V::I(n),
            V::T => return Err(Fail::Stop),
        },
        E::And(a, b) => {
            let l = eval(a, x)?;
            if !truthy(l) { l } else { eval(b, x)? }
        }
        E::Or(a, b) => {
            let l = eval(a, x)?;
            if truthy(l) { l } else { eval(b, x)? }
        }
        E::Bin(op, a, b) => {
            let (l, r) = (eval(a, x)?, eval(b, x)?);
            match (l, r) {
                (V::T, V::T) if *op == Op::Add => V::T,
                (V::I(l), V::I(r)) => match op {
                    Op::Add => V::I(l.checked_add(r).ok_or(Fail::Ni)?),
                    Op::Sub => V::I(l.checked_sub(r).ok_or(Fail::Ni)?),
                    Op::Shl | Op::Shr => {
                        if r < 0 {
                            return Err(Fail::Stop);
                        }
                        if r >= 100 {
                            return Err(Fail::Ni);
                        }
                        if *op == Op::Shr {
                            V::I(l >> r)
                        } else {
                            let v = l.checked_mul(1i128.checked_shl(r as u32).ok_or(Fail::Ni)?).ok_or(Fail::Ni)?;
                            V::I(v)
                        }
                    }
                    _ => return Err(Fail::Stop),
                },
                _ => return Err(Fail::Stop),
            }
        }
        E::Cmp(first, rest) => {
            let mut left = eval(first, x)?;
            for (op, rhs) in rest {
                let right = eval(rhs, x)?;
                let ok = match (left, right) {
                    (V::I(a), V::I(b)) => match op {
                        Op::Lt => a < b,
                        Op::Gt => a > b,
                        Op::Le => a <= b,
                        Op::Ge => a >= b,
                        Op::Eq => a == b,
                        _ => a != b,
                    },
                    (V::T, V::T) => matches!(op, Op::Eq | Op::Le | Op::Ge),
                    _ => match op {
                        Op::Eq => false,
                        Op::Ne => true,
                        _ => return Err(Fail::Stop),
                    },
                };
                if !ok {
                    return Ok(V::I(0));
                }
                left = right;
            }
            V::I(1)
        }
    })
}

#[derive(Debug, Clone)]
enum Node {
    If(Text, Vec<Node>, Vec<Node>),
    Block(Vec<Node>),
    Goto(Text),
    Label(Text),
    Stmt(usize),
}

fn is_if(text: &[char]) -> bool {
    re(r"if\s*\(").match_at(text, 0).is_some()
}

fn close(body: &[Line], index: usize) -> R<usize> {
    block_end(body, index).ok_or(Fail::Stop)
}

fn parse_nodes(body: &[Line], mut index: usize, end: usize) -> R<Vec<Node>> {
    let mut nodes = vec![];
    while index < end {
        let (node, next) = statement(body, index, end)?;
        if let Some(n) = node {
            nodes.push(n);
        }
        index = next;
    }
    Ok(nodes)
}

fn statement(body: &[Line], index: usize, end: usize) -> R<(Option<Node>, usize)> {
    let text = body[index].stripped();
    if text.is_empty() {
        return Ok((None, index + 1));
    }
    if text == ['{'] {
        let c = close(body, index)?;
        return Ok((Some(Node::Block(parse_nodes(body, index + 1, c)?)), c + 1));
    }
    if is_if(text) {
        let open = text.iter().position(|&c| c == '(').unwrap();
        let Some(shut) = text.iter().rposition(|&c| c == ')') else { return Err(Fail::Ni) };
        let condition: Text = if open + 1 <= shut { text[open + 1..shut].to_vec() } else { vec![] };
        if index + 1 >= end || body[index + 1].stripped() != ['{'] {
            return Err(Fail::Stop);
        }
        let c = close(body, index + 1)?;
        let then = parse_nodes(body, index + 2, c)?;
        let mut next = c + 1;
        let mut otherwise = vec![];
        if next < end && body[next].stripped() == &cs("else")[..] {
            if next + 1 < end && body[next + 1].stripped() == ['{'] {
                let c2 = close(body, next + 1)?;
                otherwise = parse_nodes(body, next + 2, c2)?;
                next = c2 + 1;
            } else if next + 1 < end && is_if(body[next + 1].stripped()) {
                let (node, n2) = statement(body, next + 1, end)?;
                otherwise = vec![node.unwrap()];
                next = n2;
            } else {
                return Err(Fail::Stop);
            }
        }
        return Ok((Some(Node::If(condition, then, otherwise)), next));
    }
    if let Some(g) = re(r"goto\s+(\w+)\s*;\Z").match_at(text, 0) {
        return Ok((Some(Node::Goto(grp(text, &g, 1).unwrap().to_vec())), index + 1));
    }
    if let Some(l) = re(r"(?:([A-Za-z_]\w*)\s*:)\Z").match_at(text, 0) {
        return Ok((Some(Node::Label(grp(text, &l, 1).unwrap().to_vec())), index + 1));
    }
    Ok((Some(Node::Stmt(index)), index + 1))
}

/// `_run(nodes, x, name, state)`: true when the walk reaches a `goto` or the label.
fn run(nodes: &[Node], x: i128, name: &[char]) -> R<bool> {
    for node in nodes {
        match node {
            Node::If(cond, then, otherwise) => {
                let expr = parse(&python(cond, name)?)?;
                let taken = truthy(eval(&expr, x)?);
                if run(if taken { then } else { otherwise }, x, name)? {
                    return Ok(true);
                }
            }
            Node::Block(inner) => {
                if run(inner, x, name)? {
                    return Ok(true);
                }
            }
            Node::Goto(_) | Node::Label(_) => return Ok(true),
            Node::Stmt(_) => return Err(Fail::Stop),
        }
    }
    Ok(false)
}

fn label_block(nodes: &[Node], label: &[char]) -> Option<Vec<usize>> {
    for node in nodes {
        match node {
            Node::If(_, a, b) => {
                for branch in [a, b] {
                    if let Some(f) = label_block(branch, label) {
                        return Some(f);
                    }
                }
            }
            Node::Block(inner) => {
                if let Some(f) = label_block(inner, label) {
                    return Some(f);
                }
            }
            _ => {}
        }
    }
    for (at, node) in nodes.iter().enumerate() {
        if let Node::Label(l) = node {
            if l == label {
                let rest = &nodes[at + 1..];
                if !rest.is_empty() && rest.iter().all(|n| matches!(n, Node::Stmt(_))) {
                    return Some(rest.iter().map(|n| if let Node::Stmt(i) = n { *i } else { 0 }).collect());
                }
                return None;
            }
        }
    }
    None
}

fn walk<'a>(nodes: &'a [Node], out: &mut Vec<&'a Node>) {
    for node in nodes {
        out.push(node);
        match node {
            Node::If(_, a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Node::Block(inner) => walk(inner, out),
            _ => {}
        }
    }
}

/// `variants(source, name)`. `None`: a case the port keeps in Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = lines(&part, source);
    let mut out: Vec<Text> = vec![];
    for index in 0..body.len() {
        let line = &body[index];
        if !is_if(line.stripped()) || index + 1 >= body.len() || body[index + 1].stripped() != ['{'] {
            continue;
        }
        let attempt = (|| -> R<Option<(Text, Vec<usize>, Vec<i128>, usize)>> {
            let Some(mut end) = block_end(&body, index + 1) else { return Ok(None) };
            let nxt = end + 1;
            if nxt < body.len() && body[nxt].stripped() == &cs("else")[..] && nxt + 1 < body.len() && body[nxt + 1].stripped() == ['{'] {
                match block_end(&body, nxt + 1) {
                    Some(e) => end = e,
                    None => return Ok(None),
                }
            }
            let tree = parse_nodes(&body, index, end + 1)?;
            let st = line.stripped();
            let open = st.iter().position(|&c| c == '(').unwrap();
            let stripped_inline = sub(&re(r"\binline_fn\w*"), &st[open..], &cs(" "));
            let cleaned = sub(&cast(), &stripped_inline, &cs(" "));
            let Some(v) = re(r"\b([A-Za-z_]\w*)\b").search(&cleaned, 0) else { return Ok(None) };
            let variable = cleaned[v[2].unwrap()..v[3].unwrap()].to_vec();
            let mut nodes = vec![];
            walk(&tree, &mut nodes);
            let label = nodes.iter().find_map(|n| if let Node::Label(l) = n { Some(l.clone()) } else { None });
            let gotos: Vec<&Text> = nodes.iter().filter_map(|n| if let Node::Goto(g) = n { Some(g) } else { None }).collect();
            let Some(label) = label else { return Ok(None) };
            if gotos.iter().any(|g| **g != label) {
                return Ok(None);
            }
            let Some(block) = label_block(&tree, &label) else { return Ok(None) };
            if block.is_empty() {
                return Ok(None);
            }
            let mut cases = vec![];
            for x in -8i128..64 {
                if run(&tree, x, &variable)? {
                    cases.push(x);
                }
            }
            if cases.is_empty() || cases.len() > MAX_CASES || cases.len() == 72 {
                return Ok(None);
            }
            Ok(Some((variable, block, cases, end)))
        })();
        let (variable, block, cases, end) = match attempt {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(Fail::Stop) => continue,
            Err(Fail::Ni) => return None,
        };
        let indent = line.indent().to_vec();
        let mut inner: Text = vec![];
        for (k, &at) in block.iter().enumerate() {
            if k > 0 {
                inner.push('\n');
            }
            inner.extend(join(&[&indent, &cs("    "), body[at].stripped()]));
        }
        let mut labels: Text = vec![];
        for (k, c) in cases.iter().enumerate() {
            if k > 0 {
                labels.push('\n');
            }
            labels.extend(join(&[&indent, &cs(&format!("  case {c}:"))]));
        }
        let text = join(&[&indent, &cs("switch ("), &variable, &cs(")\n"), &indent, &cs("{\n"), &labels, &cs("\n"), &inner, &cs("\n"), &indent, &cs("    break;\n"), &indent, &cs("}\n")]);
        out.push(apply(source, &[(body[index].start, body[end].end, text)]));
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    let _ = rstrip;
    Some(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "label_block_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
