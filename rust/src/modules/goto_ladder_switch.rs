//! goto_ladder_switch.py: m2c's goto ladder over one variable, written back as the `switch` it came from.
//! Complete; a case the Python raises for (a decimal literal with a leading zero, which `int(x, 0)` rejects), a literal
//! beyond 128 bits, non-ASCII digits, or statement nesting deeper than 300 levels is handed back.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, re, slice};
use super::wave3_m_util::int0;
use super::cs;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
/// `FAMILY`.
pub const FAMILY: &str = "goto_ladder_switch";
const MAX_RANGE: i128 = 16;
const MIN_CASES: usize = 4;
const STEPS: usize = 4000;
const KEYWORDS: [&str; 12] = ["if", "else", "goto", "return", "while", "for", "do", "switch", "case", "default", "break", "continue"];
const TYPES: [&str; 16] = ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "long", "short", "char", "unsigned", "signed", "f32", "f64"];
const MAX_DEPTH: usize = 300;

/// `_Unsupported` (the Python skips the block) or a case the port hands back (the Python raises something else).
#[derive(Debug, PartialEq)]
enum Fail {
    Unsupported,
    Raises,
}

type R<T> = Result<T, Fail>;

#[derive(Clone, Debug, PartialEq)]
enum Operand {
    Num(i128, String),
    Var(String),
}

type Cond = (Operand, String, Operand);

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Block(Vec<Node>),
    If(Cond, Box<Node>, Option<Box<Node>>),
    Goto(String),
    Label(String),
    Assign(String, Operand),
}

#[derive(Clone, Debug)]
enum Code {
    Assign(String, Operand),
    Goto(String),
    Label(String),
    IfNot(Cond, String),
}

fn is_ident(t: &str) -> bool {
    t.chars().next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_')
}

fn tokens(text: &[char]) -> R<Vec<String>> {
    let token = re(r"\s*(?P<t>0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|[A-Za-z_]\w*|==|!=|<=|>=|[{}();:=<>])");
    let (mut out, mut at) = (vec![], 0);
    while at < text.len() {
        if text[at..].iter().all(|&c| py_isspace(c)) {
            break;
        }
        let m = token.match_at(text, at).ok_or(Fail::Unsupported)?;
        out.push(text[m[2].unwrap()..m[3].unwrap()].iter().collect());
        at = m[1].unwrap();
    }
    Ok(out)
}

/// `_number(token)`.
fn number(token: &str) -> R<Option<i128>> {
    let first = token.chars().next().unwrap_or(' ');
    if !token.is_ascii() && !is_ident(token) {
        return Err(Fail::Raises);
    }
    if !(first.is_ascii_digit()) {
        return Ok(None);
    }
    let body = token.trim_end_matches(|c| "uUlL".contains(c));
    let chars: Vec<char> = body.chars().collect();
    match int0(&chars) {
        Err(()) => Err(Fail::Raises),
        Ok(None) => Err(Fail::Raises),
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(Some(v as i128)),
        Ok(Some(_)) => Err(Fail::Raises),
    }
}

struct Parser {
    t: Vec<String>,
    i: usize,
    declared: BTreeSet<String>,
    depth: usize,
}

impl Parser {
    fn peek(&self, k: usize) -> Option<&str> {
        self.t.get(self.i + k).map(|s| s.as_str())
    }

    fn take(&mut self, expect: Option<&str>) -> R<String> {
        if self.i >= self.t.len() || expect.map_or(false, |e| self.t[self.i] != e) {
            return Err(Fail::Unsupported);
        }
        self.i += 1;
        Ok(self.t[self.i - 1].clone())
    }

    fn operand(&mut self) -> R<Operand> {
        let t = self.take(None)?;
        if let Some(n) = number(&t)? {
            return Ok(Operand::Num(n, t));
        }
        if is_ident(&t) && !KEYWORDS.contains(&t.as_str()) {
            return Ok(Operand::Var(t));
        }
        Err(Fail::Unsupported)
    }

    fn statement(&mut self) -> R<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Fail::Raises);
        }
        let r = self.statement_inner();
        self.depth -= 1;
        r
    }

    fn statement_inner(&mut self) -> R<Node> {
        let t = self.peek(0).ok_or(Fail::Unsupported)?.to_string();
        if t == "{" {
            self.take(None)?;
            let mut body = vec![];
            while self.peek(0) != Some("}") {
                body.push(self.statement()?);
            }
            self.take(Some("}"))?;
            return Ok(Node::Block(body));
        }
        if t == ";" {
            self.take(None)?;
            return Ok(Node::Block(vec![]));
        }
        if t == "if" {
            self.take(None)?;
            self.take(Some("("))?;
            let left = self.operand()?;
            let op = self.take(None)?;
            if !["==", "!=", "<", "<=", ">", ">="].contains(&op.as_str()) {
                return Err(Fail::Unsupported);
            }
            let right = self.operand()?;
            self.take(Some(")"))?;
            let then = self.statement()?;
            let mut other = None;
            if self.peek(0) == Some("else") {
                self.take(None)?;
                other = Some(Box::new(self.statement()?));
            }
            return Ok(Node::If((left, op, right), Box::new(then), other));
        }
        if t == "goto" {
            self.take(None)?;
            let name = self.take(None)?;
            self.take(Some(";"))?;
            return Ok(Node::Goto(name));
        }
        if KEYWORDS.contains(&t.as_str()) {
            return Err(Fail::Unsupported);
        }
        if self.peek(1) == Some(":") {
            self.take(None)?;
            self.take(Some(":"))?;
            return Ok(Node::Label(t));
        }
        if TYPES.contains(&t.as_str()) && self.peek(1).map_or(false, is_ident) && self.peek(2) == Some(";") {
            self.take(None)?;
            let name = self.take(None)?;
            self.declared.insert(name);
            self.take(Some(";"))?;
            return Ok(Node::Block(vec![]));
        }
        if is_ident(&t) && self.peek(1) == Some("=") {
            self.take(None)?;
            self.take(Some("="))?;
            let value = self.operand()?;
            self.take(Some(";"))?;
            return Ok(Node::Assign(t, value));
        }
        Err(Fail::Unsupported)
    }
}

fn flatten(node: &Node, code: &mut Vec<Code>, fresh: &mut usize, depth: usize) -> R<()> {
    if depth > MAX_DEPTH {
        return Err(Fail::Raises);
    }
    match node {
        Node::Block(body) => {
            for n in body {
                flatten(n, code, fresh, depth + 1)?;
            }
        }
        Node::Assign(n, v) => code.push(Code::Assign(n.clone(), v.clone())),
        Node::Goto(n) => code.push(Code::Goto(n.clone())),
        Node::Label(n) => code.push(Code::Label(n.clone())),
        Node::If(cond, then, other) => {
            *fresh += 1;
            let false_label = format!(".f{fresh}");
            *fresh += 1;
            let end_label = format!(".e{fresh}");
            code.push(Code::IfNot(cond.clone(), false_label.clone()));
            flatten(then, code, fresh, depth + 1)?;
            if let Some(o) = other {
                code.push(Code::Goto(end_label.clone()));
                code.push(Code::Label(false_label));
                flatten(o, code, fresh, depth + 1)?;
                code.push(Code::Label(end_label));
            } else {
                code.push(Code::Label(false_label));
            }
        }
    }
    Ok(())
}

fn compare(a: i128, op: &str, b: i128) -> bool {
    match op {
        "==" => a == b,
        "!=" => a != b,
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        _ => a >= b,
    }
}

type State = BTreeMap<String, i128>;

/// `_run(code, labels, var, value, start, exit_label)`: the variables' values when the block is left.
fn run(code: &[Code], labels: &BTreeMap<String, usize>, var: &str, value: i128, start: &State, exit_label: Option<&str>) -> R<State> {
    let mut state = start.clone();
    state.insert(var.to_string(), value);
    let (mut at, mut steps) = (0, 0);
    while at < code.len() {
        steps += 1;
        if steps > STEPS {
            return Err(Fail::Unsupported);
        }
        let node = &code[at];
        at += 1;
        let target: &str = match node {
            Code::Assign(name, right) => {
                let v = match right {
                    Operand::Num(n, _) => *n,
                    Operand::Var(v) => *state.get(v).ok_or(Fail::Unsupported)?,
                };
                state.insert(name.clone(), v);
                continue;
            }
            Code::Label(_) => continue,
            Code::IfNot((left, op, right), label) => {
                let mut values = vec![];
                for side in [left, right] {
                    values.push(match side {
                        Operand::Num(n, _) => *n,
                        Operand::Var(v) => *state.get(v).ok_or(Fail::Unsupported)?,
                    });
                }
                if compare(values[0], op, values[1]) {
                    continue;
                }
                label
            }
            Code::Goto(t) => t,
        };
        if let Some(&l) = labels.get(target) {
            at = l;
        } else if exit_label == Some(target) {
            return Ok(state);
        } else {
            return Err(Fail::Unsupported);
        }
    }
    Ok(state)
}

fn numbers(code: &[Code], var: &str) -> BTreeSet<i128> {
    let mut found = BTreeSet::new();
    for node in code {
        match node {
            Code::IfNot((l, _, r), _) => {
                for side in [l, r] {
                    if let Operand::Num(n, _) = side {
                        found.insert(*n);
                    }
                }
            }
            Code::Assign(name, Operand::Num(n, _)) if name != var => {
                found.insert(*n);
            }
            _ => {}
        }
    }
    found
}

fn scrutinee(code: &[Code]) -> Option<String> {
    let mut count: Vec<(String, usize)> = vec![];
    for node in code {
        if let Code::IfNot((left, _, right), _) = node {
            for (a, b) in [(left, right), (right, left)] {
                if let (Operand::Var(v), Operand::Num(..)) = (a, b) {
                    match count.iter_mut().find(|(n, _)| n == v) {
                        Some(e) => e.1 += 1,
                        None => count.push((v.clone(), 1)),
                    }
                }
            }
        }
    }
    let mut best: Option<&(String, usize)> = None;
    for e in &count {
        if best.map_or(true, |b| e.1 > b.1) {
            best = Some(e);
        }
    }
    best.map(|b| b.0.clone())
}

/// `_hex(n)`.
fn hex(n: i128) -> String {
    if n.abs() > 9 {
        if n < 0 { format!("-0x{:X}", -n) } else { format!("0x{:X}", n) }
    } else {
        n.to_string()
    }
}

struct Found {
    var: String,
    prefix: Vec<(String, Operand)>,
    cases: BTreeMap<i128, State>,
    default: State,
    seen: Vec<String>,
    appears: Vec<(String, i128)>,
}

fn analyse(inside: &[char], after: Option<&[char]>) -> R<Option<Found>> {
    let mut parser = Parser { t: tokens(inside)?, i: 0, declared: BTreeSet::new(), depth: 0 };
    let mut body: Vec<Node> = vec![];
    while parser.peek(0).is_some() {
        body.push(parser.statement()?);
    }
    let mut prefix: Vec<(String, Operand)> = vec![];
    while let Some(first) = body.first() {
        match first {
            Node::Block(b) if b.is_empty() => {
                body.remove(0);
            }
            Node::Assign(n, v @ Operand::Num(..)) => {
                prefix.push((n.clone(), v.clone()));
                body.remove(0);
            }
            _ => break,
        }
    }
    let mut code = vec![];
    flatten(&Node::Block(body), &mut code, &mut 0, 0)?;
    if !code.iter().any(|n| matches!(n, Code::Goto(_) | Code::Label(_))) {
        return Ok(None);
    }
    let mut labels: BTreeMap<String, usize> = BTreeMap::new();
    for (i, n) in code.iter().enumerate() {
        if let Code::Label(l) = n {
            labels.insert(l.clone(), i);
        }
    }
    let Some(var) = scrutinee(&code) else { return Ok(None) };
    let mut exits: BTreeSet<String> = BTreeSet::new();
    for n in &code {
        match n {
            Code::Goto(t) if !labels.contains_key(t) => {
                exits.insert(t.clone());
            }
            Code::IfNot(_, t) if !labels.contains_key(t) => {
                exits.insert(t.clone());
            }
            _ => {}
        }
    }
    let after_s: Option<String> = after.map(|a| a.iter().collect());
    if exits.len() > 1 || (!exits.is_empty() && (after_s.is_none() || exits.iter().next() != after_s.as_ref())) {
        return Ok(None);
    }
    let exit_label: Option<String> = exits.iter().next().cloned();
    let mut start: State = BTreeMap::new();
    for (n, v) in &prefix {
        if let Operand::Num(x, _) = v {
            start.insert(n.clone(), *x);
        }
    }
    let marks: BTreeSet<i128> = numbers(&code, &var).iter().flat_map(|&k| [k, k + 1]).collect();
    let marks: Vec<i128> = marks.into_iter().collect();
    if marks.len() < MIN_CASES {
        return Ok(None);
    }
    let mut segments: Vec<(Option<i128>, Option<i128>, i128)> = vec![(None, Some(marks[0]), marks[0] - 1)];
    for w in marks.windows(2) {
        segments.push((Some(w[0]), Some(w[1]), w[0]));
    }
    segments.push((Some(*marks.last().unwrap()), None, marks.last().unwrap() + 1));
    let mut effects: Vec<(Option<i128>, Option<i128>, State)> = vec![];
    for (low, high, probe) in segments {
        let end = run(&code, &labels, &var, probe, &start, exit_label.as_deref())?;
        let mut diff: State = end
            .iter()
            .filter(|(v, x)| **v != var && start.get(*v) != Some(*x) && !parser.declared.contains(*v))
            .map(|(v, x)| (v.clone(), *x))
            .collect();
        if end[&var] != probe {
            diff.insert(var.clone(), end[&var]);
        }
        effects.push((low, high, diff));
    }
    let default = effects[0].2.clone();
    if effects.last().unwrap().2 != default {
        return Ok(None);
    }
    let mut cases: BTreeMap<i128, State> = BTreeMap::new();
    for (low, high, diff) in &effects[1..effects.len() - 1] {
        if *diff == default {
            continue;
        }
        let (low, high) = (low.unwrap(), high.unwrap());
        if high - low > MAX_RANGE {
            return Ok(None);
        }
        for value in low..high {
            cases.insert(value, diff.clone());
        }
    }
    if cases.len() < MIN_CASES {
        return Ok(None);
    }
    let mut seen: Vec<String> = vec![];
    let mut appears = vec![];
    for n in &code {
        if let Code::Assign(name, right) = n {
            if !seen.contains(name) && !parser.declared.contains(name) {
                seen.push(name.clone());
            }
            if let Operand::Num(v, _) = right {
                if !parser.declared.contains(name) {
                    appears.push((name.clone(), *v));
                }
            }
        }
    }
    Ok(Some(Found { var, prefix, cases, default, seen, appears }))
}

/// `_groups(cases, appears, var)`: the case groups in order of the ladder's own assignments, and by value.
fn groups(found: &Found) -> (Vec<Vec<i128>>, Vec<Vec<i128>>) {
    let mut by_effect: Vec<(Vec<(String, i128)>, Vec<i128>)> = vec![];
    for (&value, effect) in &found.cases {
        let key: Vec<(String, i128)> = effect.iter().map(|(k, v)| (k.clone(), *v)).collect();
        match by_effect.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1.push(value),
            None => by_effect.push((key, vec![value])),
        }
    }
    let groups: Vec<Vec<i128>> = by_effect.into_iter().map(|(_, g)| g).collect();
    let first = |group: &Vec<i128>| -> usize {
        let key = &found.cases[&group[0]];
        found.appears.iter().position(|(n, v)| key.get(n) == Some(v)).unwrap_or(found.appears.len())
    };
    let mut by_ladder = groups.clone();
    by_ladder.sort_by_key(|g| first(g));
    let mut ascending = groups;
    ascending.sort_by_key(|g| g[0]);
    (by_ladder, ascending)
}

fn arm(effect: &State, seen: &[String], indent: &str) -> String {
    let mut out = String::new();
    for v in seen {
        if let Some(x) = effect.get(v) {
            out.push_str(&format!("{indent}    {v} = {};\n", hex(*x)));
        }
    }
    out.push_str(&format!("{indent}    break;\n"));
    out
}

/// `variants(source, name)`: the ladder written back as a `switch`, with the `default:` first or last and the case groups
/// in ladder or ascending order. `None`: a case the port hands back (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&k| clean[k] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let mut result: Vec<(String, Text)> = vec![];
    let mut depth_at = opening + 1;
    let if_re = re(r"\bif\s*\(");
    let limited = &clean[..end.min(clean.len())];
    let count = |c: char, a: usize, b: usize| clean[a..b].iter().filter(|&&x| x == c).count() as i64;
    loop {
        let Some(hit) = if_re.search(limited, depth_at) else { break };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        depth_at = he;
        if count('{', opening, hs) - count('}', opening, hs) != 1 {
            continue;
        }
        let paren = (hs..clean.len()).find(|&k| clean[k] == '(').unwrap();
        let Some(cond_close) = close_paren(&clean, paren) else { continue };
        let Some(block) = (cond_close..clean.len()).find(|&k| clean[k] == '{') else { continue };
        if !slice(&clean, cond_close, block).iter().all(|&c| py_isspace(c)) {
            continue;
        }
        let Some(block_close) = close(&clean, block, '{', '}') else { continue };
        let rest = slice(&clean, block_close, end);
        let after = re(r"\s*([A-Za-z_]\w*)\s*:").match_at(rest, 0);
        if re(r"\s*else\b").match_at(rest, 0).is_some() {
            continue;
        }
        let inside = slice(&clean, block + 1, block_close - 1);
        let after_text = after.as_ref().map(|m| &rest[m[2].unwrap()..m[3].unwrap()]);
        let found = match analyse(inside, after_text) {
            Ok(Some(f)) => f,
            Ok(None) | Err(Fail::Unsupported) => continue,
            Err(Fail::Raises) => return None,
        };
        let line_start = clean[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = clean[line_start..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
        let pad = format!("{indent}    ");
        let (first, ascending) = groups(&found);
        for order in [&first, &ascending] {
            for default_first in [true, false] {
                let mut arms = String::new();
                for group in order {
                    for v in group {
                        arms.push_str(&format!("{pad}case {}:\n", hex(*v)));
                    }
                    arms.push_str(&arm(&found.cases[&group[0]], &found.seen, &pad));
                }
                let default_arm = format!("{pad}default:\n{}", arm(&found.default, &found.seen, &pad));
                let mut text = String::from("\n");
                for (n, v) in &found.prefix {
                    if let Operand::Num(_, tok) = v {
                        text.push_str(&format!("{pad}{n} = {tok};\n"));
                    }
                }
                text.push_str(&format!("{pad}switch ({}) {{\n", found.var));
                text.push_str(&if default_first { format!("{default_arm}{arms}") } else { format!("{arms}{default_arm}") });
                text.push_str(&format!("{pad}}}\n{indent}"));
                let mut candidate: Text = source[..block + 1].to_vec();
                candidate.extend(cs(&text));
                candidate.extend_from_slice(&source[block_close - 1..]);
                if !result.iter().any(|(_, t)| *t == candidate) {
                    result.push((FAMILY.to_string(), candidate));
                }
            }
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_ladder_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
