//! A drawing position that m2c wrote out again at each call, back as two locals advanced in place:
//! `draw(x, y); x += w; y += 1; draw(x, y);`.
//!
//! uopt keeps such a position in two registers that the source steps between the calls. m2c follows the constants
//! through, so each call gets `0x82`, then `w + 0x82`, then `((w + 0x82) + (w + width)) & 0xFFFF`, with `0x10E`,
//! `0x10F`, `0x10F - 1` beside them, and the register that held a width lands on the second local. An IDO -O1 panel
//! function went from 4855 to 1035 by writing the steps back.
//!
//! Why not a JSON rule: each step is the difference between this call's position and the last one, worked out over
//! `+` and `* k` of locals and call results, through both arms of an `if` and the join after it. Rules have no
//! arithmetic on captured text and no walk of arms.

use super::cs;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re_m, span};
use crate::modules::RustRepairMeta;
use std::collections::HashMap;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "advanced_call_positions";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// A sum of a constant and multiples of named values, the names in the order they were met.
#[derive(Clone, Debug, Default)]
struct Lin {
    constant: i64,
    terms: Vec<(String, i64)>,
}

impl Lin {
    fn number(constant: i64) -> Lin {
        Lin { constant, terms: vec![] }
    }
    fn atom(name: &str) -> Lin {
        Lin { constant: 0, terms: vec![(name.to_string(), 1)] }
    }
    fn add(&self, other: &Lin, sign: i64) -> Lin {
        let mut out = self.clone();
        out.constant += sign * other.constant;
        for (name, k) in &other.terms {
            match out.terms.iter_mut().find(|t| &t.0 == name) {
                Some(t) => t.1 += sign * k,
                None => out.terms.push((name.clone(), sign * k)),
            }
        }
        out.terms.retain(|t| t.1 != 0);
        out
    }
    fn is_zero(&self) -> bool {
        self.constant == 0 && self.terms.is_empty()
    }
    fn same(&self, other: &Lin) -> bool {
        self.add(other, -1).is_zero()
    }
    fn mentions(&self, name: &str) -> bool {
        self.terms.iter().any(|t| t.0 == name)
    }
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifiers and numbers of `clean[a..b]` as `(start, end)`.
fn words(clean: &[char], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = a;
    while i < b {
        if word_char(clean[i]) {
            let start = i;
            while i < b && word_char(clean[i]) {
                i += 1;
            }
            out.push((start, i));
        } else {
            i += 1;
        }
    }
    out
}

fn string(clean: &[char], a: usize, b: usize) -> String {
    clean[a..b].iter().collect()
}

fn mentions(clean: &[char], a: usize, b: usize, name: &str) -> bool {
    words(clean, a, b).iter().any(|&(s, e)| string(clean, s, e) == name)
}

fn skip(clean: &[char], mut i: usize, end: usize) -> usize {
    while i < end && clean[i].is_whitespace() {
        i += 1;
    }
    i
}

fn matching(clean: &[char], open: usize, end: usize) -> Option<usize> {
    let (left, right) = if clean[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0;
    for i in open..end {
        if clean[i] == left {
            depth += 1;
        } else if clean[i] == right {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

enum Stmt {
    /// `start..end`, `end` past the `;`
    Simple(usize, usize),
    If { start: usize, condition: (usize, usize), then: Block, other: Option<Block> },
    /// a loop, switch or bare block: nothing is rewritten across it
    Other(usize, usize),
}

struct Block {
    close: usize,
    body: Vec<Stmt>,
}

/// The statements of `clean[from..close]`, `close` the block's closing brace.
fn block(clean: &[char], from: usize, close: usize) -> Option<Block> {
    let mut body = vec![];
    let mut i = skip(clean, from, close);
    while i < close {
        let mut j = i;
        while j < close && word_char(clean[j]) {
            j += 1;
        }
        let head = string(clean, i, j);
        if head == "if" {
            let (stmt, end) = branch(clean, i, close)?;
            body.push(stmt);
            i = skip(clean, end, close);
        } else if matches!(head.as_str(), "for" | "while" | "switch" | "do") || clean[i] == '{' {
            // Everything that follows stays as it is; the caller stops at this statement.
            body.push(Stmt::Other(i, close));
            break;
        } else {
            let mut depth = 0i32;
            let mut k = i;
            while k < close && !(clean[k] == ';' && depth == 0) {
                depth += (matches!(clean[k], '(' | '{' | '[')) as i32 - (matches!(clean[k], ')' | '}' | ']')) as i32;
                k += 1;
            }
            if k >= close {
                return None;
            }
            body.push(Stmt::Simple(i, k + 1));
            i = skip(clean, k + 1, close);
        }
    }
    Some(Block { close, body })
}

fn branch(clean: &[char], start: usize, end: usize) -> Option<(Stmt, usize)> {
    let open = skip(clean, start + 2, end);
    if open >= end || clean[open] != '(' {
        return None;
    }
    let shut = matching(clean, open, end)?;
    let brace = skip(clean, shut + 1, end);
    if brace >= end || clean[brace] != '{' {
        return None;
    }
    let close = matching(clean, brace, end)?;
    let then = block(clean, brace + 1, close)?;
    let mut past = close + 1;
    let mut other = None;
    let next = skip(clean, past, end);
    if next + 4 <= end && string(clean, next, next + 4) == "else" {
        let brace = skip(clean, next + 4, end);
        if brace >= end || clean[brace] != '{' {
            return None;
        }
        let close = matching(clean, brace, end)?;
        other = Some(block(clean, brace + 1, close)?);
        past = close + 1;
    }
    Some((Stmt::If { start, condition: (open + 1, shut), then, other }, past))
}

/// `F(a, b, ..)` as a whole statement: the name and each argument's span.
fn call(clean: &[char], start: usize, end: usize) -> Option<(String, Vec<(usize, usize)>)> {
    let mut j = start;
    while j < end && word_char(clean[j]) {
        j += 1;
    }
    let open = skip(clean, j, end);
    if j == start || open >= end || clean[open] != '(' {
        return None;
    }
    let shut = matching(clean, open, end)?;
    if skip(clean, shut + 1, end) + 1 != end {
        return None;
    }
    let (mut args, mut depth, mut from) = (vec![], 0i32, open + 1);
    for i in open + 1..=shut {
        let c = clean[i];
        if (c == ',' && depth == 0) || i == shut {
            args.push((from, i));
            from = i + 1;
        }
        depth += matches!(c, '(' | '[') as i32 - matches!(c, ')' | ']') as i32;
    }
    Some((string(clean, start, j), args))
}

fn trimmed(clean: &[char], (mut a, mut b): (usize, usize)) -> (usize, usize) {
    while a < b && clean[a].is_whitespace() {
        a += 1;
    }
    while b > a && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

fn literal(text: &str) -> Option<i64> {
    let text = text.trim_end_matches(['u', 'U', 'l', 'L']);
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// What one expression's reading found besides its value.
#[derive(Default)]
struct Found {
    /// the spans of calls, each a value of its own
    calls: Vec<(usize, usize)>,
    /// `(name = value)` inside the expression
    stored: Vec<(String, Lin)>,
}

struct Reader<'a> {
    clean: &'a [char],
    at: usize,
    end: usize,
    values: &'a HashMap<String, Lin>,
    /// the local each call's result goes to
    result: &'a str,
    found: Found,
}

impl Reader<'_> {
    fn peek(&mut self) -> Option<char> {
        self.at = skip(self.clean, self.at, self.end);
        (self.at < self.end).then(|| self.clean[self.at])
    }
    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += found as usize;
        found
    }
    fn word(&mut self) -> String {
        self.peek();
        let start = self.at;
        while self.at < self.end && word_char(self.clean[self.at]) {
            self.at += 1;
        }
        string(self.clean, start, self.at)
    }
    fn sum(&mut self) -> Option<Lin> {
        let mut value = self.term()?;
        loop {
            let sign = match self.peek() {
                Some('+') => 1,
                Some('-') => -1,
                Some('&') => {
                    // the truncation a u16 local does by itself
                    self.at += 1;
                    if literal(&self.word()) != Some(0xFFFF) {
                        return None;
                    }
                    continue;
                }
                _ => return Some(value),
            };
            self.at += 1;
            let next = self.term()?;
            value = value.add(&next, sign);
        }
    }
    fn term(&mut self) -> Option<Lin> {
        let value = self.factor()?;
        if !self.eat('*') {
            return Some(value);
        }
        let other = self.factor()?;
        let (k, v) = if value.terms.is_empty() { (value.constant, other) } else if other.terms.is_empty() {
            (other.constant, value)
        } else {
            return None;
        };
        let mut scaled = Lin::number(v.constant * k);
        scaled.terms = v.terms.iter().map(|t| (t.0.clone(), t.1 * k)).filter(|t| t.1 != 0).collect();
        Some(scaled)
    }
    fn factor(&mut self) -> Option<Lin> {
        if self.eat('(') {
            let save = self.at;
            let name = self.word();
            if matches!(name.as_str(), "u16" | "s16" | "u32" | "s32" | "int") && self.eat(')') {
                return self.factor();
            }
            let inner = if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && self.eat('=') {
                let value = self.sum()?;
                self.found.stored.push((name, value.clone()));
                value
            } else {
                self.at = save;
                self.sum()?
            };
            return self.eat(')').then_some(inner);
        }
        self.peek();
        let start = self.at;
        let name = self.word();
        if name.is_empty() {
            return None;
        }
        if name.starts_with(|c: char| c.is_ascii_digit()) {
            return literal(&name).map(Lin::number);
        }
        if self.peek() == Some('(') {
            let shut = matching(self.clean, self.at, self.end)?;
            self.at = shut + 1;
            self.found.calls.push((start, shut + 1));
            return Some(Lin::atom(self.result));
        }
        if matches!(self.peek(), Some('[') | Some('.')) {
            return None;
        }
        Some(self.values.get(&name).cloned().unwrap_or_else(|| Lin::atom(&name)))
    }
}

fn read(clean: &[char], span: (usize, usize), values: &HashMap<String, Lin>, result: &str) -> Option<(Lin, Found)> {
    let mut r = Reader { clean, at: span.0, end: span.1, values, result, found: Found::default() };
    let value = r.sum()?;
    (r.peek().is_none()).then_some((value, r.found))
}

#[derive(Clone)]
struct State {
    /// what the draft holds in each local
    values: HashMap<String, Lin>,
    /// what the two position locals hold in the rewritten code
    held: [Lin; 2],
}

struct Walk<'a> {
    source: &'a [char],
    clean: &'a [char],
    names: [String; 2],
    callee: String,
    at: usize,
    result: String,
    edits: Vec<Edit>,
    calls: usize,
    steps: usize,
    joins: usize,
}

impl Walk<'_> {
    fn line_start(&self, at: usize) -> usize {
        self.clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
    }
    fn indent(&self, at: usize) -> String {
        let start = self.line_start(at);
        self.source[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
    }
    /// The span that takes a whole statement and its line away.
    fn line_of(&self, start: usize, end: usize) -> (usize, usize) {
        let first = self.line_start(start);
        let alone = self.source[first..start].iter().all(|c| c.is_whitespace());
        let rest = self.source[end..].iter().position(|&c| c == '\n').map(|i| end + i + 1);
        match rest {
            Some(next) if alone && self.source[end..next].iter().all(|c| c.is_whitespace()) => (first, next),
            _ => (start, end),
        }
    }

    /// Writes the steps from what the locals hold to what the draft wants of them, after `anchor` (past a statement).
    fn step(&mut self, state: &mut State, wanted: [Lin; 2], mut anchor: usize, limit: usize, indent: &str) {
        // A step can't come before the call whose result it adds.
        if (0..2).any(|k| wanted[k].add(&state.held[k], -1).mentions(&self.result)) {
            if let Some(made) = self.made(anchor, limit) {
                anchor = anchor.max(made);
            }
        }
        let mut lines = String::new();
        for k in 0..2 {
            let delta = wanted[k].add(&state.held[k], -1);
            if delta.is_zero() {
                continue;
            }
            let name = &self.names[k];
            let line = if delta.terms.is_empty() && delta.constant < 0 {
                format!("{name} -= {};", number(-delta.constant))
            } else {
                let mut parts: Vec<String> = vec![];
                for (atom, factor) in &delta.terms {
                    let sign = if *factor < 0 { "- " } else if parts.is_empty() { "" } else { "+ " };
                    let atom = atom.split('@').next().unwrap_or(atom);
                    parts.push(match factor.abs() {
                        1 => format!("{sign}{atom}"),
                        k => format!("{sign}{atom} * {k}"),
                    });
                }
                if delta.constant != 0 {
                    let sign = if delta.constant < 0 { "- " } else if parts.is_empty() { "" } else { "+ " };
                    parts.push(format!("{sign}{}", number(delta.constant.abs())));
                }
                format!("{name} += {};", parts.join(" "))
            };
            lines.push_str(&format!("{indent}{line}\n"));
            self.steps += 1;
        }
        state.held = wanted;
        if lines.is_empty() {
            return;
        }
        let at = self.source[anchor..].iter().position(|&c| c == '\n').map_or(anchor, |i| anchor + i + 1);
        // Two flushes can land on one line; they are written in the order they were met.
        match self.edits.iter_mut().find(|e| e.0 == at && e.1 == at) {
            Some(e) => e.2.extend(lines.chars()),
            None => self.edits.push((at, at, lines.chars().collect())),
        }
    }

    fn wanted(&self, state: &State) -> [Lin; 2] {
        [0, 1].map(|k| state.values.get(&self.names[k]).cloned().unwrap_or_default())
    }

    /// Walks one block; `anchor` is where steps go until a call of the block is passed.
    fn walk(&mut self, block: &Block, state: &mut State, mut anchor: Option<usize>, top: bool) -> Option<()> {
        let clean = self.clean;
        for stmt in &block.body {
            match stmt {
                Stmt::Other(start, _) => {
                    let close = block.close;
                    let used = self.names.iter().chain([&self.callee]).any(|n| mentions(clean, *start, close, n));
                    if !top || used {
                        return None;
                    }
                    break;
                }
                Stmt::If { start, condition, then, other } => {
                    if self.names.iter().any(|n| mentions(clean, condition.0, condition.1, n)) {
                        return None;
                    }
                    let mut arms = vec![];
                    for arm in [Some(then), other.as_ref()] {
                        let mut inner = state.clone();
                        if let Some(arm) = arm {
                            // A step owed inside an arm goes inside it, never before the `if`.
                            self.walk(arm, &mut inner, None, false)?;
                        }
                        arms.push(inner);
                    }
                    if other.is_none() {
                        // A step before the `if` would run on both paths; without an `else` they must agree.
                        if (0..2).any(|k| !arms[0].held[k].same(&arms[1].held[k])) {
                            return None;
                        }
                    }
                    self.joins += 1;
                    for k in 0..2 {
                        let value = if arms[0].held[k].same(&arms[1].held[k]) {
                            arms[0].held[k].clone()
                        } else {
                            Lin::atom(&format!("{}@{}", self.names[k], self.joins))
                        };
                        state.held[k] = value.clone();
                        state.values.insert(self.names[k].clone(), value);
                    }
                    let end = other.as_ref().map_or(then.close, |o| o.close) + 1;
                    let others: Vec<String> =
                        state.values.keys().filter(|k| !self.names.contains(k)).cloned().collect();
                    for name in others {
                        if mentions(clean, *start, end, &name) {
                            state.values.remove(&name);
                        }
                    }
                    anchor = Some(end);
                }
                Stmt::Simple(start, end) => self.simple(*start, *end, state, &mut anchor)?,
            }
        }
        // The end of an arm: what the locals hold must be what the draft holds there.
        if !top {
            let wanted = self.wanted(state);
            let at = anchor.unwrap_or(self.line_start(block.close).saturating_sub(1));
            let indent = match block.body.last() {
                Some(Stmt::Simple(start, _)) => self.indent(*start),
                _ => format!("{}    ", self.indent(block.close)),
            };
            self.step(state, wanted, at, block.close, &indent);
        }
        Some(())
    }

    fn simple(&mut self, start: usize, end: usize, state: &mut State, anchor: &mut Option<usize>) -> Option<()> {
        let clean = self.clean;
        let indent = self.indent(start);
        let used = self.names.iter().any(|n| mentions(clean, start, end, n));
        if let Some((callee, args)) = call(clean, start, end) {
            if callee == self.callee && args.len() > self.at + 1 {
                let mut wanted = self.wanted(state);
                for k in 0..2 {
                    let span = trimmed(clean, args[self.at + k]);
                    let (value, found) = read(clean, span, &state.values, &self.result)?;
                    if !found.calls.is_empty() {
                        return None;
                    }
                    for (name, stored) in found.stored {
                        state.values.insert(name, stored);
                    }
                    wanted[k] = value;
                    if string(clean, span.0, span.1) != self.names[k] {
                        self.edits.push((span.0, span.1, cs(&self.names[k])));
                    }
                }
                if args.iter().enumerate().any(|(i, a)| {
                    i != self.at && i != self.at + 1 && self.names.iter().any(|n| mentions(clean, a.0, a.1, n))
                }) {
                    return None;
                }
                let before = anchor.unwrap_or(self.line_start(start).saturating_sub(1));
                for k in 0..2 {
                    state.values.insert(self.names[k].clone(), wanted[k].clone());
                }
                self.step(state, wanted, before, start, &indent);
                self.calls += 1;
                *anchor = Some(end);
                return Some(());
            }
            return (!used).then_some(());
        }
        // `v = e`, `v op= e`
        let mut j = start;
        while j < end && word_char(clean[j]) {
            j += 1;
        }
        let name = string(clean, start, j);
        let mut op = skip(clean, j, end);
        let kind = if op < end && matches!(clean[op], '+' | '-' | '&') && clean.get(op + 1) == Some(&'=') {
            op += 1;
            Some(clean[op - 1])
        } else if op < end && clean[op] == '=' && clean.get(op + 1) != Some(&'=') {
            None
        } else {
            return (!used).then_some(());
        };
        let span = trimmed(clean, (op + 1, end - 1));
        let tracked = self.names.iter().any(|n| *n == name);
        if !tracked {
            // A name the position is made of must keep its value from here on.
            if self.wanted(state).iter().any(|v| v.mentions(&name)) || (used && name != self.result) {
                return None;
            }
            state.values.remove(&name);
            return Some(());
        }
        let current = state.values.get(&name).cloned().unwrap_or_default();
        let (value, found) = read(clean, span, &state.values, &self.result)?;
        let value = match kind {
            None => value,
            Some('+') => current.add(&value, 1),
            Some('-') => current.add(&value, -1),
            Some(_) if value.terms.is_empty() && value.constant == 0xFFFF => current,
            Some(_) => return None,
        };
        for (stored_name, stored) in found.stored {
            state.values.insert(stored_name, stored);
        }
        state.values.insert(name, value);
        match found.calls.as_slice() {
            [] => {
                let (a, b) = self.line_of(start, end);
                self.edits.push((a, b, vec![]));
            }
            [(a, b)] => {
                // Only the call stays, its result in a local of its own: the register m2c reused was the position's.
                if self.edits.iter().any(|e| e.0 >= start && e.1 <= end) {
                    return None;
                }
                let mut text: Text = cs(&format!("{} = ", self.result));
                text.extend_from_slice(&self.source[*a..*b]);
                text.push(';');
                self.edits.push((start, end, text));
            }
            _ => return None,
        }
        Some(())
    }

    /// The end of the statement between `from` and `to` that now sets the result local.
    fn made(&self, from: usize, to: usize) -> Option<usize> {
        let head = cs(&format!("{} = ", self.result));
        self.edits.iter().filter(|e| e.0 >= from && e.1 <= to && e.2.starts_with(&head)).map(|e| e.1).max()
    }
}

fn number(value: i64) -> String {
    if value < 10 { value.to_string() } else { format!("0x{value:X}") }
}

/// A plain integer local: `register` ones are what the position lives in.
struct Local {
    name: String,
    kind: (usize, usize),
}

fn locals(part: &View) -> Vec<Local> {
    let clean = &part.clean;
    let declaration = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?({INTEGER})[ \t]+({IDENT})[ \t]*;"));
    finditer(&declaration, clean, part.opening + 1, part.end)
        .iter()
        .map(|m| {
            let (a, b) = span(m, 2);
            Local { name: string(clean, a, b), kind: span(m, 1) }
        })
        .filter(|l| !address_taken(part.body(), &cs(&l.name)))
        .collect()
}

/// A local that only ever holds a value m2c named inside an expression, free to take a call's result.
fn spare(part: &View, decls: &[Local]) -> Option<String> {
    let clean = &part.clean;
    for decl in decls {
        let name = decl.name.clone();
        if !matches!(string(clean, decl.kind.0, decl.kind.1).as_str(), "int" | "s32") {
            continue;
        }
        let uses: Vec<(usize, usize)> = words(clean, part.opening + 1, part.end - 1)
            .into_iter()
            .filter(|&(s, e)| string(clean, s, e) == name)
            .collect();
        let embedded = |&(s, e): &(usize, usize)| {
            let before = clean[..s].iter().rev().find(|c| !c.is_whitespace());
            let after = skip(clean, e, clean.len());
            before == Some(&'(') && clean.get(after) == Some(&'=') && clean.get(after + 1) != Some(&'=')
        };
        if uses.len() > 1 && uses[1..].iter().all(embedded) {
            return Some(name);
        }
    }
    None
}

fn blocks<'a>(b: &'a Block, out: &mut Vec<&'a Block>) {
    out.push(b);
    for stmt in &b.body {
        if let Stmt::If { then, other, .. } = stmt {
            blocks(then, out);
            if let Some(o) = other {
                blocks(o, out);
            }
        }
    }
}

/// The first call of `callee` in the statements, in the order they are written.
fn first_call(clean: &[char], body: &[Stmt], callee: &str) -> Option<Vec<(usize, usize)>> {
    for stmt in body {
        match stmt {
            Stmt::Simple(start, end) => {
                if let Some((name, args)) = call(clean, *start, *end) {
                    if name == callee {
                        return Some(args);
                    }
                }
            }
            Stmt::If { then, other, .. } => {
                let found = first_call(clean, &then.body, callee)
                    .or_else(|| other.as_ref().and_then(|o| first_call(clean, &o.body, callee)));
                if found.is_some() {
                    return found;
                }
            }
            Stmt::Other(..) => return None,
        }
    }
    None
}

/// `(callee, position, x, y)`: every pair of locals some call passes side by side.
fn pairs(part: &View, names: &[String]) -> Vec<(String, usize, String, String)> {
    let clean = &part.clean;
    let mut out: Vec<(String, usize, String, String)> = vec![];
    let mut i = part.opening + 1;
    while i < part.end - 1 {
        if clean[i] == ';' || clean[i] == '{' || clean[i] == '}' {
            let start = skip(clean, i + 1, part.end - 1);
            let end = (start..part.end - 1).find(|&k| clean[k] == ';');
            if let Some(end) = end {
                if let Some((callee, args)) = call(clean, start, end + 1) {
                    for p in 0..args.len().saturating_sub(1) {
                        let [x, y] = [p, p + 1].map(|k| {
                            let (a, b) = trimmed(clean, args[k]);
                            string(clean, a, b)
                        });
                        let found = (callee.clone(), p, x.clone(), y.clone());
                        if x != y && names.contains(&x) && names.contains(&y) && !out.contains(&found) {
                            out.push(found);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decls = locals(&part);
    let names: Vec<String> = decls.iter().map(|d| d.name.clone()).collect();
    let pairs = pairs(&part, &names);
    if pairs.is_empty() {
        return vec![];
    }
    let Some(close) = matching(clean, part.opening, clean.len()) else { return vec![] };
    let Some(body) = block(clean, part.opening + 1, close) else { return vec![] };
    let mut all = vec![];
    blocks(&body, &mut all);
    let decl = |name: &str| decls.iter().find(|d| d.name == name);
    let mut out: Vec<(Text, Text)> = vec![];
    for (callee, at, x, y) in &pairs {
        for scope in &all {
            for (index, stmt) in scope.body.iter().enumerate() {
                // The position starts where its second half is set to the value the next call passes.
                let Stmt::Simple(start, end) = stmt else { continue };
                let text: String = clean[*start..*end - 1].iter().filter(|c| !c.is_whitespace()).collect();
                let Some(y0) = text.strip_prefix(&format!("{y}=")).and_then(literal) else { continue };
                let rest = &scope.body[index + 1..];
                let Some(args) = first_call(clean, rest, callee) else { continue };
                if args.len() <= at + 1 {
                    continue;
                }
                let constant = |k: usize| {
                    let (a, b) = trimmed(clean, args[k]);
                    literal(&string(clean, a, b))
                };
                let (Some(x0), Some(first_y)) = (constant(*at), constant(at + 1)) else { continue };
                if first_y != y0 {
                    continue;
                }
                let spare = spare(&part, &decls);
                let result = spare.clone().unwrap_or_else(|| "step_result".to_string());
                if spare.is_none() && names.contains(&result) {
                    continue;
                }
                let mut walk = Walk {
                    source,
                    clean,
                    names: [x.clone(), y.clone()],
                    callee: callee.clone(),
                    at: *at,
                    result: result.clone(),
                    edits: vec![],
                    calls: 0,
                    steps: 0,
                    joins: 0,
                };
                let held = [Lin::number(x0), Lin::number(y0)];
                let values = HashMap::from([(x.clone(), held[0].clone()), (y.clone(), held[1].clone())]);
                let mut state = State { values, held };
                let tail = Block {
                    close: scope.close,
                    body: rest.iter().map(copy).collect(),
                };
                if walk.walk(&tail, &mut state, None, true).is_none() || walk.calls < 2 || walk.steps == 0 {
                    continue;
                }
                // The locals end the block holding what the draft's last call passed, not what the draft left in them.
                let later = [x, y].iter().any(|n| mentions(clean, scope.close, part.end, n));
                let ahead = walk.wanted(&state);
                if later && (0..2).any(|k| !ahead[k].same(&state.held[k])) {
                    continue;
                }
                let mut edits = walk.edits;
                let init = walk_indent(source, clean, *start);
                edits.push((init.0, init.0, cs(&format!("{}{x} = {};\n", init.1, number(x0)))));
                let uses_result = edits.iter().any(|e| e.2.starts_with(&cs(&format!("{result} = "))));
                if uses_result && spare.is_none() {
                    let Some(d) = decl(x) else { continue };
                    let line = walk_indent(source, clean, d.kind.0);
                    edits.push((line.0, line.0, cs(&format!("{}s32 {result};\n", line.1))));
                }
                let (Some(dx), Some(dy)) = (decl(x), decl(y)) else { continue };
                let (tx, ty): (Text, Text) = (clean[dx.kind.0..dx.kind.1].to_vec(), clean[dy.kind.0..dy.kind.1].to_vec());
                if tx != ty && tx.iter().collect::<String>().trim() == "u16" {
                    let mut typed = edits.clone();
                    typed.push((dy.kind.0, dy.kind.1, tx));
                    push(&mut out, edit(source, &typed));
                }
                push(&mut out, edit(source, &edits));
            }
        }
    }
    out
}

fn push(out: &mut Vec<(Text, Text)>, text: Text) {
    if !out.iter().any(|o| o.1 == text) {
        out.push((cs(FAMILY), text));
    }
}

fn walk_indent(source: &[char], clean: &[char], at: usize) -> (usize, String) {
    let start = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    (start, source[start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect())
}

fn copy(stmt: &Stmt) -> Stmt {
    let block = |b: &Block| Block { close: b.close, body: b.body.iter().map(copy).collect() };
    match stmt {
        Stmt::Simple(a, b) => Stmt::Simple(*a, *b),
        Stmt::Other(a, b) => Stmt::Other(*a, *b),
        Stmt::If { start, condition, then, other } => {
            Stmt::If { start: *start, condition: *condition, then: block(then), other: other.as_ref().map(block) }
        }
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "advanced_call_positions.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const DRAFT: &str = "void f(void) {
    int named_sum;
    register u16 px;
    register s32 py;
    register u16 w;

    w = *(u16 *)0x80000000;
    py = 0x10E;
    if (flag != 0) {
        draw(out, 0x82, 0x10E, 1);
        say(1);
        draw(out, (w + 0x82), 0x10F, 1);
        py = width(out);
        px = ((named_sum = w + 0x82) + (w + py)) & 0xFFFF;
        py = (0x10F - 1);
        py &= 0xFFFF;
    } else {
        say(2);
        px = ((w * 2) + width(out) + 0x82) & 0xFFFF;
    }
    draw(out, px, py, 2);
    py = (py + 1) & 0xFFFF;
    say(3);
    draw(out, (px + w) & 0xFFFF, py, 3);
}
";

    #[test]
    fn written_out_positions_become_steps() {
        let got = all(DRAFT);
        assert_eq!(got.len(), 2);
        let want = "void f(void) {
    int named_sum;
    register u16 px;
    register u16 py;
    register u16 w;

    w = *(u16 *)0x80000000;
    px = 0x82;
    py = 0x10E;
    if (flag != 0) {
        draw(out, px, py, 1);
        px += w;
        py += 1;
        say(1);
        draw(out, px, py, 1);
        named_sum = width(out);
        px += w + named_sum;
        py -= 1;
    } else {
        say(2);
        named_sum = width(out);
        px += w * 2 + named_sum;
    }
    draw(out, px, py, 2);
    px += w;
    py += 1;
    say(3);
    draw(out, px, py, 3);
}
";
        assert_eq!(got[0], want);
        assert_eq!(got[1], want.replace("register u16 py;", "register s32 py;"));
    }

    #[test]
    fn a_new_local_takes_the_width_when_none_is_spare() {
        let got = all("void f(void) {
    u16 px;
    u16 py;

    py = 8;
    draw(4, 8);
    px = width() + 4;
    draw(px, py);
}
");
        assert_eq!(got, vec!["void f(void) {
    s32 step_result;
    u16 px;
    u16 py;

    px = 4;
    py = 8;
    draw(px, py);
    step_result = width();
    px += step_result;
    draw(px, py);
}
"]);
    }

    #[test]
    fn other_shapes_are_left_alone() {
        // no constant start
        assert!(all("void f(void) {\n    u16 px;\n    u16 py;\n    draw(px, py);\n    draw(px, py);\n}\n").is_empty());
        // the step's name changes between the calls
        assert!(all("void f(void) {
    u16 px;
    u16 py;
    s32 w;
    py = 8;
    draw(4, 8);
    w = 3;
    draw(w + 4, 8);
    w = 5;
    draw(w + 4, py);
    draw(px, py);
}
")
        .is_empty());
    }
}
