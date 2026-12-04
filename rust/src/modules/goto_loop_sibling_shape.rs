//! goto_loop_sibling_shape.py: a row loop kept as a labelled `goto` block, and its one commuted statement, written the way
//! its siblings are, as one child. Complete; `Err` (answered `ni`) only for a digit string no integer type reads.
use super::chain_weight_scope::statements_in;
use super::debris::{close as dclose, jumps_out};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "goto_loop_sibling_shape";
const LIMIT: usize = 12;
const TYPES: [&str; 16] = ["u8", "s8", "u16", "s16", "u32", "s32", "f32", "f64", "int", "short", "char", "unsigned", "signed", "float",
    "double", "long"];

fn g(t: &[char]) -> String {
    t.iter().collect()
}

fn is_type(t: &[char]) -> bool {
    TYPES.iter().any(|w| t == &cs(w)[..])
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Num,
    Id,
    Op,
}

type Token = (Kind, Text);

/// `_tokens`: `None` where the text has a character no token takes.
fn tokens(text: &[char]) -> Option<Vec<Token>> {
    let tok = re(r"\s*(?:(0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*)|([A-Za-z_]\w*)|(->|<<|>>|[-+*/%()\[\].]))");
    let text = strip(text);
    let mut out = vec![];
    let mut pos = 0;
    while pos < text.len() {
        let m = tok.match_at(text, pos)?;
        let kind = if let Some(a) = m[2] {
            (Kind::Num, text[a..m[3].unwrap()].to_vec())
        } else if let Some(a) = m[4] {
            (Kind::Id, text[a..m[5].unwrap()].to_vec())
        } else {
            (Kind::Op, text[m[6].unwrap()..m[7].unwrap()].to_vec())
        };
        out.push(kind);
        pos = m[1].unwrap();
    }
    Some(out)
}

#[derive(Clone)]
enum Node {
    Paren(Box<Node>),
    Bin(Text, Box<Node>, Box<Node>),
    Cast(Text, Box<Node>),
    Un(Text, Box<Node>),
    Index(Box<Node>, Box<Node>),
    Member(Text, Box<Node>, Text),
    Atom(Text),
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_is(&self, kind: Kind, texts: &[&str]) -> bool {
        self.peek().is_some_and(|(k, t)| *k == kind && texts.iter().any(|x| t == &cs(x)[..]))
    }

    fn take(&mut self) -> R<Token> {
        let t = self.tokens.get(self.pos).cloned().ok_or(())?;
        self.pos += 1;
        Ok(t)
    }

    fn take_value(&mut self, value: &str) -> R<Token> {
        match self.peek() {
            Some((_, t)) if t == &cs(value)[..] => self.take(),
            _ => Err(()),
        }
    }

    fn expression(&mut self) -> R<Node> {
        let node = self.additive()?;
        if self.pos != self.tokens.len() {
            return Err(());
        }
        Ok(node)
    }

    fn additive(&mut self) -> R<Node> {
        self.binary(&["+", "-"], 0)
    }

    fn multiplicative(&mut self) -> R<Node> {
        self.binary(&["*", "/", "%"], 2)
    }

    fn below(&mut self, level: u8) -> R<Node> {
        match level {
            0 => self.binary(&["<<", ">>"], 1),
            1 => self.multiplicative(),
            _ => self.unary(),
        }
    }

    fn binary(&mut self, operators: &[&str], level: u8) -> R<Node> {
        let mut node = self.below(level)?;
        while self.peek_is(Kind::Op, operators) {
            let op = self.take()?.1;
            let right = self.below(level)?;
            node = Node::Bin(op, Box::new(node), Box::new(right));
        }
        Ok(node)
    }

    fn unary(&mut self) -> R<Node> {
        if let Some((_, text)) = self.peek().cloned() {
            if text == ['('] && self.pos + 2 < self.tokens.len() && is_type(&self.tokens[self.pos + 1].1) {
                let mut end = self.pos + 1;
                while end < self.tokens.len() && self.tokens[end].1 != [')'] {
                    if !is_type(&self.tokens[end].1) && self.tokens[end].1 != ['*'] {
                        return Err(());
                    }
                    end += 1;
                }
                let words: Vec<&[char]> = self.tokens[self.pos + 1..end].iter().map(|t| &t.1[..]).collect();
                let cast = words.join(&' ');
                self.pos = end + 1;
                let inner = self.unary()?;
                return Ok(Node::Cast(cast, Box::new(inner)));
            }
            if self.peek_is(Kind::Op, &["-", "*", "&"]) {
                self.take()?;
                let inner = self.unary()?;
                return Ok(Node::Un(text, Box::new(inner)));
            }
        }
        self.postfix()
    }

    fn postfix(&mut self) -> R<Node> {
        let (kind, text) = self.take()?;
        let mut node = if text == ['('] {
            let inner = self.additive()?;
            self.take_value(")")?;
            Node::Paren(Box::new(inner))
        } else if kind == Kind::Num || kind == Kind::Id {
            Node::Atom(text)
        } else {
            return Err(());
        };
        while self.peek_is(Kind::Op, &["[", ".", "->"]) {
            let op = self.take()?.1;
            if op == ['['] {
                let idx = self.additive()?;
                node = Node::Index(Box::new(node), Box::new(idx));
                self.take_value("]")?;
            } else {
                let name = self.take()?.1;
                node = Node::Member(op, Box::new(node), name);
            }
        }
        if self.peek().is_some_and(|t| t.1 == ['(']) {
            return Err(());
        }
        Ok(node)
    }
}

/// `_parse`: `None` for anything this family does not read.
fn parse(text: &[char]) -> Option<Node> {
    let replaced: Text = text.iter().flat_map(|&c| if c == '#' { vec!['9', '9', '9', '9'] } else { vec![c] }).collect();
    let toks = tokens(&replaced)?;
    if toks.is_empty() {
        return None;
    }
    Parser { tokens: toks, pos: 0 }.expression().ok()
}

fn flatten(node: &Node, op: &[char]) -> Vec<Node> {
    let node = if let Node::Paren(inner) = node { inner } else { node };
    if let Node::Bin(o, l, r) = node {
        if o == op {
            let mut v = flatten(l, op);
            v.extend(flatten(r, op));
            return v;
        }
    }
    vec![node.clone()]
}

/// `_canon`: the tree as text with `+` and `*` operands in a fixed order.
fn canon(node: &Node) -> Text {
    match node {
        Node::Paren(n) => canon(n),
        Node::Bin(op, l, r) => {
            if op == &['+'] || op == &['*'] {
                let mut parts: Vec<Text> = flatten(node, op).iter().map(canon).collect();
                parts.sort();
                let mut out = vec!['('];
                out.extend(parts.join(&op[..]));
                out.push(')');
                out
            } else {
                let mut out = vec!['('];
                out.extend(canon(l));
                out.extend_from_slice(op);
                out.extend(canon(r));
                out.push(')');
                out
            }
        }
        Node::Cast(k, n) => {
            let mut out = vec!['('];
            out.extend_from_slice(k);
            out.push(')');
            out.extend(canon(n));
            out
        }
        Node::Un(op, n) => {
            let mut out = op.clone();
            out.extend(canon(n));
            out
        }
        Node::Index(b, i) => {
            let mut out = canon(b);
            out.push('[');
            out.extend(canon(i));
            out.push(']');
            out
        }
        Node::Member(op, b, name) => {
            let mut out = canon(b);
            out.extend_from_slice(op);
            out.extend_from_slice(name);
            out
        }
        Node::Atom(t) => t.clone(),
    }
}

/// `_blank_indices`: `text` with every `[number]` written `[#]`, or `None` when it has none.
fn blank_indices(text: &[char], number: &str) -> Option<Text> {
    let hits = re(&format!(r"\[\s*{number}\s*\]")).find_all(text);
    if hits.is_empty() {
        return None;
    }
    let mut out = vec![];
    let mut pos = 0;
    for h in hits {
        out.extend_from_slice(&text[pos..h[0].unwrap()]);
        out.extend(cs("[#]"));
        pos = h[1].unwrap();
    }
    out.extend_from_slice(&text[pos..]);
    Some(out)
}

fn int(t: &[char]) -> R<i128> {
    g(t).parse::<i128>().map_err(|_| ())
}

fn replace_all(text: &[char], old: &str, new: &str) -> Text {
    let (o, n) = (cs(old), cs(new));
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(&o) {
            out.extend_from_slice(&n);
            i += o.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `_shape_fixes`: `(edit start, edit end, new text)` for each statement written unlike its parallel siblings in this block.
fn shape_fixes(clean: &[char], start: usize, limit: usize) -> R<Vec<Edit>> {
    let statements: Vec<(usize, usize)> = statements_in(clean, start, limit).into_iter().filter(|s| s.2).map(|s| (s.0, s.1)).collect();
    let assign = cs(r"\s*([^;=]+?)\s*=(?!=)\s*([^;]+);");
    let mut parsed: Vec<Option<(usize, usize, Text, Text)>> = vec![];
    for &(a, b) in &statements {
        let t = &clean[a..b];
        parsed.push(fullmatch(&[&assign], 0, t).map(|h| (a, b, strip(grp(t, &h, 1).unwrap()).to_vec(), strip(grp(t, &h, 2).unwrap()).to_vec())));
    }
    let mut fixes: Vec<Edit> = vec![];
    for i in 0..parsed.len() {
        let Some(first) = &parsed[i] else { continue };
        if i + 1 >= parsed.len() || parsed[i + 1].is_none() {
            continue;
        }
        let second = parsed[i + 1].as_ref().unwrap();
        let p1 = cs(&format!(r"({IDENT}(?:\.{IDENT}|->{IDENT})*)\s*\[\s*(\d+)\s*\]"));
        let Some(index) = fullmatch(&[&p1], 0, &first.2) else { continue };
        let p2 = cs(r"([^\[]+)\[\s*(\d+)\s*\]");
        let Some(again) = fullmatch(&[&p2], 0, &second.2) else { continue };
        let (ibase, ik) = (grp(&first.2, &index, 1).unwrap(), grp(&first.2, &index, 2).unwrap());
        let (abase, ak) = (grp(&second.2, &again, 1).unwrap(), grp(&second.2, &again, 2).unwrap());
        if abase != ibase || int(ak)? != int(ik)? + 1 {
            continue;
        }
        let Some(template) = blank_indices(&first.3, &g(ik)) else { continue };
        if template.is_empty() || blank_indices(&second.3, &g(ak)).as_ref() != Some(&template) {
            continue;
        }
        let nxt = int(ak)? + 1;
        let Some(tree) = parse(&template) else { continue };
        let want = canon(&tree);
        for odd in parsed[i + 2..].iter().flatten() {
            let Some(blanked) = blank_indices(&odd.3, &nxt.to_string()) else { continue };
            if blanked == template {
                continue;
            }
            let Some(bt) = parse(&blanked) else { continue };
            if canon(&bt) != want {
                continue;
            }
            let temp = fullmatch(&[&cs(IDENT)], 0, &odd.2).is_some();
            let (stored, direct) = if temp {
                let pre = cs(&format!(r"^\s*{}\s*\[\s*{nxt}\s*\]\s*=\s*{}\s*;", g(&escape(ibase)), g(&escape(&odd.2))));
                let rest = &clean[odd.1..limit.min(clean.len()).max(odd.1)];
                (re_m(&g(&pre)).search(rest, 0).is_some(), false)
            } else {
                let nospace = |t: &[char]| -> Text { t.iter().copied().filter(|&c| c != ' ').collect() };
                let mut want_text = nospace(ibase);
                want_text.extend(cs(&format!("[{nxt}]")));
                (false, nospace(&odd.2) == want_text)
            };
            if !(stored || direct) {
                continue;
            }
            let new = replace_all(&template, "[#]", &format!("[{nxt}]"));
            let eq = clean[odd.0..odd.1].iter().position(|&c| c == '=').ok_or(())?;
            let mut text = vec![' '];
            text.extend(new);
            fixes.push((odd.0 + eq + 1, odd.1 - 1, text));
            break;
        }
    }
    Ok(fixes)
}

struct Loop {
    start: usize,
    end: usize,
    body_start: usize,
    body_end: usize,
    cond: Text,
}

/// `_goto_loops`: each `L: { B } if (C) goto L;` with a `__repair_*` label.
fn goto_loops(clean: &[char]) -> Vec<Loop> {
    let mut out = vec![];
    for hit in re(r"(__repair_\w+)\s*:\s*\{").find_all(clean) {
        let label = g(&clean[hit[2].unwrap()..hit[3].unwrap()]);
        if re(&format!(r"\bgoto\s+{label}\s*;")).find_all(clean).len() != 1 {
            continue;
        }
        let brace = hit[1].unwrap() - 1;
        let Some(end) = dclose(clean, brace, '{', '}') else { continue };
        let Some(cond) = re(r"\s*if\s*\(").match_at(&clean[end..], 0) else { continue };
        let open = end + cond[1].unwrap() - 1;
        let Some(close_) = dclose(clean, open, '(', ')') else { continue };
        let Some(jump) = re(&format!(r"\s*(?:\{{\s*goto\s+{label}\s*;\s*\}}|goto\s+{label}\s*;)")).match_at(&clean[close_..], 0) else { continue };
        if jumps_out(&clean[brace + 1..end - 1]) {
            continue;
        }
        out.push(Loop {
            start: hit[0].unwrap(),
            end: close_ + jump[1].unwrap(),
            body_start: brace + 1,
            body_end: end - 1,
            cond: strip(&clean[open + 1..close_ - 1]).to_vec(),
        });
    }
    out
}

fn do_while(body: &[char], cond: &[char]) -> Text {
    let mut t = cs("do {");
    t.extend_from_slice(body);
    t.extend(cs("} while ("));
    t.extend_from_slice(cond);
    t.extend(cs(");"));
    t
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__|setjmp|longjmp|volatile)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let loops = goto_loops(&clean[..part.end]);
    let mut blocks = vec![(part.opening + 1, part.end - 1)];
    blocks.extend(loops.iter().map(|l| (l.body_start, l.body_end)));
    let mut out: Vec<(String, Text)> = vec![];
    for (low, high) in blocks {
        let fixes = shape_fixes(clean, low, high)?;
        if fixes.is_empty() {
            continue;
        }
        match loops.iter().find(|l| (l.body_start, l.body_end) == (low, high)) {
            Some(l) => {
                let inner: Vec<Edit> = fixes.iter().map(|(a, b, t)| (a - l.body_start, b - l.body_start, t.clone())).collect();
                let body = edit(&source[l.body_start..l.body_end], &inner);
                out.push((FAMILY.to_string(), edit(source, &[(l.start, l.end, do_while(&body, &l.cond))])));
                out.push((FAMILY.to_string(), edit(source, &fixes)));
                out.push((FAMILY.to_string(), edit(source, &[(l.start, l.end, do_while(&source[l.body_start..l.body_end], &l.cond))])));
            }
            None => out.push((FAMILY.to_string(), edit(source, &fixes))),
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_loop_sibling_shape.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))),
        _ => None,
    }
}
