//! Rust-only repair: m2c's `if` ladder over one value, with `goto`s into its own arms, written back as a `switch` by
//! running it. Each case value is walked through the tests and jumps, and the statements it passes are that arm.
//!
//! GCC lays a small dense switch out as a balanced compare tree and cross-jumps the arms' common tails, so m2c writes
//! nested ifs whose arms `goto` into each other. `goto_ladder_switch` reads only ladders whose leaves set constants, and
//! `compare_tree_default_switch` only the jump into a default. Here the statements stay opaque: a jump is followed, the
//! tail it reaches is copied into the arm, a local set to a constant for a shared tail is written in, and a test of
//! something else that a jump goes through becomes an `if` with the rest of the path in each side (a second selector's
//! tree there is then read the same way). Why no JSON rule: which statements an arm has comes from walking the labels.
//!
//! A ladder whose block goes on with loops ends at a label of its own block or with its first `if`, and a jump to the
//! statement after it is a `break`. Values far apart are read one by one, and a local an enclosing `if (x == N)`
//! names counts as N.
//!
//! Children: the tail all arms share after the switch or in every arm, the arms running on into one another, by value or
//! as the draft wrote them, and the default last or first. At most 12.
//!
//! When some arms leave (a `return`, or nothing at all in a ladder that ends a `void` function) and the others end alike,
//! the tail of those others goes after the switch and an empty arm becomes `return;`: copied into each arm instead, GCC
//! 2.7.2 kept a second switch twice (1289 -> 6119, and 1239 with it after the switch). A test that only jumps away
//! (`if (!x) goto far;`) is also read with the code under it first (`if (x) { under } else { far }`), the order the
//! target has them in: every second child (3735 -> 130 on a state machine of nested ladders, where the other order
//! gives 7105). And a local set to a constant in one side of a test stays when the path after that test reads it.
//! The second child is the first with the value compared unsigned (`switch ((u32) v)`), when no case is negative: a
//! signed 0..2 is a tree of `slti` (680 -> 750 as written, 0 unsigned).
//!
//! The switch sends every value below the lowest one tested to `default`, so the ladder has to do the same: one value
//! far below is walked too, and a ladder that sends it elsewhere is not rewritten (`x < 2` then `x != 0` runs its
//! "one" arm for -1, which `case 0`..`2` would not). A selector with no value below 0 (`never_negative`: an unsigned
//! type, or an `int` that only holds unsigned reads) needs no such walk. A ladder with a test that narrows the selector
//! with a cast is not rewritten.
//!
//! A ladder with no jump at all is left to the other modules, except one whose every path returns a constant (GCC's
//! compare tree for a `switch` that classifies a value, which m2c writes as nested `if`s).
//!
//! A jump from before the ladder into one of its arms (a menu's earlier block sharing the arms' last store) takes the
//! statements it would have run and then has to leave where the ladder does: `return;` when the function ends there, a
//! jump to the label that stands there, or to one written there (`after_ladder:`).
use super::compare_tree_default_switch::statement_if;
use super::csource::{blank, find};
use super::line_scan::apply;
use super::pattern_repairs::{close, finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ladder_trace_switch",
    families: &["ladder_trace_switch"],
    needs: &["source", "name"],
    order: 176,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ladder_trace_switch";
/// The label written after the ladder when a jump from outside it has to go there and the draft names no place.
const AFTER: &str = "after_ladder";
const STEPS: usize = 20_000;
const MAX_CASES: usize = 24;
const LADDERS: usize = 3;
/// The work one call may do, in characters parsed or written (a step of a walk counts as `STEP_COST`); past it, no more
/// ladders and no more children. The heaviest function met (45 KB, 9 s before) spends about 20 million.
const BUDGET: usize = 40_000_000;
const STEP_COST: usize = 10;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Debug)]
enum Node {
    Plain(String),
    If { cond: String, test: Option<(String, String, String)>, then: usize, other: Option<usize>, src: (usize, usize), kept: std::cell::OnceCell<String> },
    Label(String),
    Goto(String),
    Return(String),
}

/// Blocks of statements; a label is found again as (block, index).
#[derive(Default)]
struct Tree {
    blocks: Vec<Vec<Node>>,
    labels: BTreeMap<String, (usize, usize)>,
    /// The block a block's `if` stands in and the index after that `if`: where falling off its end goes on.
    up: Vec<Option<(usize, usize)>>,
}

/// The text from `a` to `b`, its later lines moved left by the indentation of the first.
fn indented(source: &[char], a: usize, b: usize) -> String {
    let line = source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let width = source[line..a].iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let mut out = String::new();
    for (k, l) in st(&source[a..b]).trim_end().split('\n').enumerate() {
        let cut = if k == 0 { 0 } else { l.chars().take(width).take_while(|c| *c == ' ' || *c == '\t').count() };
        // a label inside a statement kept whole is nobody's target any more
        if k > 0 && l.trim_end().ends_with(':') && re(r"^\s*(?!default\b)[A-Za-z_]\w*\s*:\s*$").search(&cs(l), 0).is_some() {
            continue;
        }
        if k > 0 {
            out.push('\n');
        }
        out.push_str(&l[cut..]);
    }
    out
}

struct Parse<'a> {
    source: &'a [char],
    clean: &'a [char],
    tree: Tree,
}

impl Parse<'_> {
    fn skip(&self, mut i: usize, end: usize) -> usize {
        while i < end && self.clean[i].is_whitespace() {
            i += 1;
        }
        i
    }

    fn block(&mut self, start: usize, end: usize, up: Option<(usize, usize)>, depth: usize) -> Option<usize> {
        let id = self.tree.blocks.len();
        self.tree.blocks.push(vec![]);
        self.tree.up.push(up);
        let mut i = self.skip(start, end);
        while i < end {
            let next = self.statement(id, i, end, depth)?;
            i = self.skip(next, end);
        }
        Some(id)
    }

    /// The body of an `if` or `else`, braced or one statement: its block and where it ends.
    fn body(&mut self, at: usize, end: usize, up: (usize, usize), depth: usize) -> Option<(usize, usize)> {
        if *self.clean.get(at)? == '{' {
            let stop = close(self.clean, at, '{', '}')?;
            return Some((self.block(at + 1, stop - 1, Some(up), depth + 1)?, stop));
        }
        let b = self.tree.blocks.len();
        self.tree.blocks.push(vec![]);
        self.tree.up.push(Some(up));
        let stop = self.statement(b, at, end, depth + 1)?;
        Some((b, stop))
    }

    fn statement(&mut self, id: usize, i: usize, end: usize, depth: usize) -> Option<usize> {
        if depth > 60 {
            return None;
        }
        let rest = &self.clean[i..end];
        let at = self.tree.blocks[id].len();
        if let Some(m) = rest.starts_with(&['i', 'f']).then(|| re(r"if\s*\(").match_at(rest, 0)).flatten() {
            let open = i + m[1].unwrap() - 1;
            let cond_end = close(self.clean, open, '(', ')')?;
            let mut brace = self.skip(cond_end, end);
            self.tree.blocks[id].push(Node::Plain(String::new()));
            let (then, then_end) = self.body(brace, end, (id, at + 1), depth)?;
            let mut after = then_end;
            let mut other = None;
            let j = self.skip(then_end, end);
            if let Some(e) = re(r"else\b").match_at(&self.clean[j..end], 0) {
                brace = self.skip(j + e[1].unwrap(), end);
                let (b, stop) = self.body(brace, end, (id, at + 1), depth)?;
                (other, after) = (Some(b), stop);
            }
            let cond = st(&self.source[open + 1..cond_end - 1]);
            let test = condition(&cond);
            self.tree.blocks[id][at] = Node::If { cond, test, then, other, src: (i, after), kept: Default::default() };
            return Some(after);
        }
        // a label is a name and then a colon
        let word = rest.iter().take_while(|c| c.is_alphanumeric() || **c == '_').count();
        let colon = rest[word..].iter().find(|c| !c.is_whitespace()) == Some(&':');
        if let Some(m) = colon.then(|| re(r"(?!default\b|case\b)([A-Za-z_]\w*)\s*:(?!:)").match_at(rest, 0)).flatten() {
            let name = st(&rest[m[2].unwrap()..m[3].unwrap()]);
            self.tree.labels.insert(name.clone(), (id, at));
            self.tree.blocks[id].push(Node::Label(name));
            return Some(i + m[1].unwrap());
        }
        if let Some(m) = rest.starts_with(&['g', 'o']).then(|| re(r"goto\s+([A-Za-z_]\w*)\s*;").match_at(rest, 0)).flatten() {
            self.tree.blocks[id].push(Node::Goto(st(&rest[m[2].unwrap()..m[3].unwrap()])));
            return Some(i + m[1].unwrap());
        }
        let loops = matches!(rest[0], 'f' | 'w' | 's').then(|| re(r"(?:for|while|switch)\s*\(").match_at(rest, 0)).flatten();
        let stop = if let Some(m) = loops {
            let cond_end = close(self.clean, i + m[1].unwrap() - 1, '(', ')')?;
            let brace = self.skip(cond_end, end);
            if self.clean.get(brace) != Some(&'{') {
                return None;
            }
            close(self.clean, brace, '{', '}')?
        } else if let Some(m) = rest.starts_with(&['d', 'o']).then(|| re(r"do\s*\{").match_at(rest, 0)).flatten() {
            let body = close(self.clean, i + m[1].unwrap() - 1, '{', '}')?;
            body + self.clean[body..end].iter().position(|&c| c == ';')? + 1
        } else if rest[0] == '{' {
            close(self.clean, i, '{', '}')?
        } else {
            let mut level = 0i64;
            let mut k = i;
            loop {
                match *self.clean.get(k).filter(|_| k < end)? {
                    '(' | '[' | '{' => level += 1,
                    ')' | ']' | '}' => level -= 1,
                    ';' if level == 0 => break,
                    _ => {}
                }
                k += 1;
            }
            k + 1
        };
        let text = indented(self.source, i, stop);
        let node = if text.starts_with("return") && re(r"^return\b").search(&cs(&text), 0).is_some() { Node::Return(text) } else { Node::Plain(text) };
        self.tree.blocks[id].push(node);
        Some(stop)
    }
}

/// The value an `if` compares, the operator and what it is compared with, casts and outer parentheses dropped.
fn condition(cond: &str) -> Option<(String, String, String)> {
    if cond.contains("&&") || cond.contains("||") {
        return None;
    }
    let text = cs(cond);
    let cast = re(r"\(\s*(?:(?:signed|unsigned)\s+)?(?:s8|u8|s16|u16|s32|u32|int|short|char)\s*\)");
    let text = super::csource::sub(&cast, &text, &[]);
    let ops = re(r"==|!=|<=|>=|(?<![<])<(?![<=])|(?<![>-])>(?![>=])").find_all(&text);
    if ops.len() != 1 {
        return None;
    }
    let (a, b) = (ops[0][0].unwrap(), ops[0][1].unwrap());
    let tidy = |x: &[char]| {
        let mut s: String = x.iter().filter(|c| !c.is_whitespace()).collect();
        while s.starts_with('(') && close(&cs(&s), 0, '(', ')') == Some(s.chars().count()) {
            s = s[1..s.len() - 1].to_string();
        }
        s
    };
    let (left, right) = (tidy(&text[..a]), tidy(&text[b..]));
    let mut op = st(&text[a..b]);
    if number(&left).is_some() {
        op = op.replace('<', "~").replace('>', "<").replace('~', ">");
        return Some((right, op, left));
    }
    Some((left, op, right))
}

fn number(x: &str) -> Option<i64> {
    let x = x.trim_end_matches(['u', 'U', 'l', 'L']);
    let (neg, x) = x.strip_prefix('-').map_or((false, x), |r| (true, r));
    let v = match x.strip_prefix("0x").or_else(|| x.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None if x.len() > 1 && x.starts_with('0') => return None,
        None => x.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

#[derive(Clone, PartialEq, Debug)]
enum Out {
    Line(String),
    Branch(String, Vec<Out>, Vec<Out>),
}

struct Walk<'a> {
    source: &'a [char],
    tree: &'a Tree,
    selector: &'a str,
    value: i64,
    steps: usize,
    /// Branches being walked inside one another: a loop in a jumped path would nest them without end.
    nested: usize,
    /// The path has given the selector another value: its later tests are not about this case.
    changed: bool,
    /// A test that only jumps away is written with the code under it first.
    fall_first: bool,
}

impl Walk<'_> {
    /// Does anything under `block` jump, get jumped to, or test the selector?
    fn tangled(&self, block: usize) -> bool {
        self.tree.blocks[block].iter().any(|n| match n {
            Node::Goto(_) | Node::Label(_) => true,
            Node::If { test, then, other, .. } => {
                test.as_ref().is_some_and(|c| c.0 == self.selector) || self.tangled(*then) || other.is_some_and(|o| self.tangled(o))
            }
            _ => false,
        })
    }

    fn run(&mut self, mut block: usize, mut at: usize, mut set: BTreeMap<String, i64>) -> Option<Vec<Out>> {
        let mut out = vec![];
        if block >= self.tree.blocks.len() {
            return None;
        }
        loop {
            self.steps += 1;
            if self.steps > STEPS {
                return None;
            }
            let Some(node) = self.tree.blocks[block].get(at) else {
                match self.tree.up[block] {
                    Some((b, a)) => {
                        (block, at) = (b, a);
                        continue;
                    }
                    None => return Some(out),
                }
            };
            at += 1;
            match node {
                Node::Label(_) => {}
                Node::Plain(text) => {
                    if let Some(m) = re(r"^([A-Za-z_]\w*)\s*=\s*(-?\w+)\s*;$").match_at(&cs(text), 0) {
                        let t = cs(text);
                        if let Some(k) = number(&st(&t[m[4].unwrap()..m[5].unwrap()])) {
                            set.insert(st(&t[m[2].unwrap()..m[3].unwrap()]), k);
                        }
                    }
                    let name = super::escape(&cs(self.selector));
                    let write = format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", st(&name));
                    self.changed |= re(&write).search(&cs(text), 0).is_some();
                    out.push(Out::Line(text.clone()));
                }
                Node::Return(text) => {
                    out.push(Out::Line(text.clone()));
                    return Some(out);
                }
                Node::Goto(label) => match self.tree.labels.get(label) {
                    Some(&(b, a)) => (block, at) = (b, a),
                    None => {
                        out.push(Out::Line(format!("goto {label};")));
                        return Some(out);
                    }
                },
                Node::If { cond, test, then, other, src, kept } => {
                    let test = test.as_ref().filter(|c| c.0 == self.selector && !self.changed);
                    if let Some((_, op, k)) = test {
                        let k = number(k).or_else(|| set.get(k).copied())?;
                        let yes = match op.as_str() {
                            "==" => self.value == k,
                            "!=" => self.value != k,
                            "<" => self.value < k,
                            "<=" => self.value <= k,
                            ">" => self.value > k,
                            _ => self.value >= k,
                        };
                        let next = if yes { Some(*then) } else { *other };
                        if let Some(n) = next {
                            (block, at) = (n, 0);
                        }
                    } else if !self.tangled(*then) && !other.is_some_and(|o| self.tangled(o)) {
                        let source = self.source;
                        out.push(Out::Line(kept.get_or_init(|| indented(source, src.0, src.1)).clone()));
                    } else {
                        let changed = self.changed;
                        if self.nested == 40 {
                            return None;
                        }
                        self.nested += 1;
                        let mut yes = self.run(*then, 0, set.clone())?;
                        self.changed = changed;
                        let mut no = match other {
                            Some(o) => self.run(*o, 0, set.clone())?,
                            None => self.run(block, at, set.clone())?,
                        };
                        self.nested -= 1;
                        let tail = common_tail(&[&yes, &no]);
                        let shared = yes.split_off(yes.len() - tail);
                        no.truncate(no.len() - tail);
                        let jumps = other.is_none() && matches!(self.tree.blocks[*then].as_slice(), [Node::Goto(_)]);
                        if self.fall_first && jumps && !yes.is_empty() && !no.is_empty() {
                            out.push(Out::Branch(negated(cond), no, yes));
                        } else if !yes.is_empty() || !no.is_empty() {
                            out.push(Out::Branch(cond.clone(), yes, no));
                        } else {
                            return None;
                        }
                        out.extend(shared);
                        return Some(out);
                    }
                }
            }
        }
    }
}

fn common_tail(arms: &[&Vec<Out>]) -> usize {
    let mut n = 0;
    while let Some(last) = arms.first().and_then(|a| a.len().checked_sub(n + 1).map(|i| &a[i])) {
        if arms.iter().any(|a| a.len() <= n || a[a.len() - 1 - n] != *last) {
            break;
        }
        n += 1;
    }
    n
}

fn ends(arm: &[Out]) -> bool {
    match arm.last() {
        Some(Out::Line(l)) => l.starts_with("return") || l.starts_with("goto "),
        Some(Out::Branch(_, a, b)) => ends(a) && ends(b),
        None => false,
    }
}

/// A local set to a constant for a shared tail: the constant written where the tail reads it.
fn constants(arm: &mut Vec<Out>, locals: &BTreeSet<String>) {
    let set = re(r"^([A-Za-z_]\w*)\s*=\s*(-?(?:0x[0-9A-Fa-f]+|\d+))[uU]?\s*;$");
    let mut i = 0;
    while i < arm.len() {
        let found = match &arm[i] {
            Out::Line(l) => {
                let t = cs(l);
                set.match_at(&t, 0).map(|m| (st(&t[m[2].unwrap()..m[3].unwrap()]), st(&t[m[4].unwrap()..m[5].unwrap()])))
            }
            _ => None,
        };
        if let Some((v, k)) = found.filter(|f| locals.contains(&f.0)) {
            let word = re(&format!(r"(?<![\w.>]){v}\b"));
            let writes = re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?&))\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--)"));
            // up to the next plain store to the local; anything else that writes it, or a branch, keeps it
            let store = re(&format!(r"^{v}\s*=(?!=)\s*(?![^;]*\b{v}\b)[^;]*;$"));
            let next = arm[i + 1..].iter().position(|o| matches!(o, Out::Line(l) if store.search(&cs(l), 0).is_some()));
            let stop = next.map_or(arm.len(), |n| i + 1 + n);
            if arm[i + 1..stop].iter().all(|o| matches!(o, Out::Line(l) if writes.search(&cs(l), 0).is_none())) {
                for o in &mut arm[i + 1..stop] {
                    if let Out::Line(l) = o {
                        *l = st(&super::csource::sub(&word, &cs(l), &cs(&k)));
                    }
                }
                arm.remove(i);
                continue;
            }
        }
        i += 1;
    }
    for j in 0..arm.len() {
        if !matches!(arm[j], Out::Branch(..)) {
            continue;
        }
        // a store in one side that the path after the test reads is not dead
        let read_later: Vec<&String> = locals.iter().filter(|v| mentions(&arm[j + 1..], v)).collect();
        let inner: BTreeSet<String> = if read_later.is_empty() { BTreeSet::new() } else { locals.iter().filter(|v| !read_later.contains(v)).cloned().collect() };
        let inner = if read_later.is_empty() { locals } else { &inner };
        if let Out::Branch(_, a, b) = &mut arm[j] {
            constants(a, inner);
            constants(b, inner);
        }
    }
}

/// The opposite test, written as a comparison when it is one, so a later reading still sees it.
fn negated(cond: &str) -> String {
    let text = cs(cond);
    let ops = re(r"==|!=|<=|>=|(?<![<])<(?![<=])|(?<![>-])>(?![>=])").find_all(&text);
    if ops.len() != 1 || cond.contains("&&") || cond.contains("||") || cond.starts_with('!') {
        return format!("!({cond})");
    }
    let (a, b) = (ops[0][0].unwrap(), ops[0][1].unwrap());
    let op = match st(&text[a..b]).as_str() {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        "<=" => ">",
        ">" => "<=",
        _ => "<",
    };
    format!("{}{op}{}", st(&text[..a]), st(&text[b..]))
}

fn write(arm: &[Out], pad: &str, out: &mut String) {
    for o in arm {
        match o {
            Out::Line(l) => {
                for line in l.split('\n') {
                    out.push_str(&format!("{pad}{line}\n"));
                }
            }
            Out::Branch(cond, a, b) => {
                let deeper = format!("{pad}    ");
                if a.is_empty() {
                    out.push_str(&format!("{pad}if ({}) {{\n", negated(cond)));
                    write(b, &deeper, out);
                } else {
                    out.push_str(&format!("{pad}if ({cond}) {{\n"));
                    write(a, &deeper, out);
                    if !b.is_empty() {
                        out.push_str(&format!("{pad}}} else {{\n"));
                        write(b, &deeper, out);
                    }
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
    }
}

struct Ladder {
    /// Where the `if` starts and where its block closes.
    start: usize,
    end: usize,
    selector: String,
    cases: BTreeMap<i64, Vec<Out>>,
    default: Vec<Out>,
    /// Values the tree tests on their own that go where the default goes.
    named_default: Vec<i64>,
    tree: Tree,
    /// Locals the tree compares with whose value an enclosing `if (x == N)` gives.
    known: BTreeMap<String, i64>,
    /// How its paths were walked (`Walk::fall_first`).
    fall_first: bool,
}

/// The type a plain name is declared with, when every declaration of it in the text agrees.
fn declared(clean: &[char], name: &str) -> Option<String> {
    if !re(r"^[A-Za-z_]\w*$").match_at(&cs(name), 0).is_some() {
        return None;
    }
    let found: BTreeSet<String> = finditer(&re(&format!(r"(?<![\w.>])(s8|u8|s16|u16|s32|u32|int)\s+{name}\s*[;,)=]")), clean, 0, clean.len())
        .iter()
        .map(|m| st(&clean[m[2].unwrap()..m[3].unwrap()]))
        .collect();
    (found.len() == 1).then(|| found.into_iter().next()).flatten()
}

/// A value no `int` below 0 comes from: an unsigned byte or halfword read, one shifted down, or a mask with a constant.
fn unsigned_value(value: &str) -> bool {
    let read = r"(?:M2C_FIELD\((?:[^()]|\([^()]*\))*,\s*u(?:8|16)\s*\*\s*,(?:[^()]|\([^()]*\))*\)|\(\s*u(?:8|16)\s*\)\s*[A-Za-z_]\w*)";
    let count = r"(?:0x[0-9A-Fa-f]+|\d+)";
    let held = [
        count.to_string(),
        format!(r"(?:\(\s*s32\s*\)\s*)?{read}(?:\s*>>\s*{count})?"),
        format!(r"(?:{read}|[A-Za-z_]\w*)\s*&\s*{count}"),
    ];
    held.iter().any(|p| re(&format!(r"^(?:{p})$")).match_at(&cs(value.trim()), 0).is_some())
}

/// Whether the selector has no value below 0: declared `u8` or `u16`; declared `u32` with no test that casts it to a
/// signed type; or an `int` local whose every store is of such a value.
fn never_negative(clean: &[char], ladder: &[char], selector: &str) -> bool {
    let Some(kind) = declared(clean, selector) else { return false };
    match kind.as_str() {
        "u8" | "u16" => true,
        "s8" | "s16" => false,
        _ => {
            let signed = re(&format!(r"\(\s*(?:signed\s+)?(?:s8|s16|s32|int|short|char)\s*\)\s*\(*\s*{selector}\b"));
            if kind == "u32" {
                // an order test against a negative constant is an unsigned one too, which the walk does not do
                return signed.search(ladder, 0).is_none() && re(r"[<>]=?\s*-").search(ladder, 0).is_none();
            }
            // a parameter comes with any value, and so does a local something else writes
            let parameter = re(&format!(r"(?<![\w.>])(?:s32|int)\s+{selector}\s*[,)]"));
            let other = re(&format!(r"(?<![\w.>]){selector}\s*(?:[-+*/%&|^]|<<|>>)=|(?:\+\+|--|(?&))\s*{selector}\b|(?<![\w.>]){selector}\s*(?:\+\+|--)"));
            if parameter.search(clean, 0).is_some() || other.search(clean, 0).is_some() {
                return false;
            }
            let store = re(&format!(r"(?<![\w.>]){selector}\s*=(?!=)\s*([^;{{}}]*);"));
            let stores = finditer(&store, clean, 0, clean.len());
            !stores.is_empty() && stores.iter().all(|m| unsigned_value(&st(&clean[m[2].unwrap()..m[3].unwrap()])))
        }
    }
}

/// Whether a test casts the selector to a narrower type than it is declared with, which [`condition`] drops:
/// `(u8) x == 1` holds for x = 257.
fn narrowed(clean: &[char], ladder: &[char], selector: &str) -> bool {
    let cast = re(r"\(\s*((?:(?:signed|unsigned)\s+)?(?:s8|u8|s16|u16|char|short))\s*\)");
    let squeezed: String = selector.chars().filter(|c| !c.is_whitespace()).collect();
    let own = declared(clean, selector);
    finditer(&cast, ladder, 0, ladder.len()).iter().any(|m| {
        if own.as_deref() == Some(st(&ladder[m[2].unwrap()..m[3].unwrap()]).as_str()) {
            return false;
        }
        let rest: String = ladder[m[1].unwrap()..].iter().filter(|c| !c.is_whitespace()).take(squeezed.chars().count() + 8).collect();
        let tail = rest.trim_start_matches('(').strip_prefix(squeezed.as_str());
        tail.is_some_and(|t| !t.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.' || c == '-' || c == '['))
    })
}

/// Whether every path of the ladder comes to `return K;`.
fn returns_constants(ladder: &Ladder, locals: &BTreeSet<String>) -> bool {
    let constant = re(r"^return\s+-?(?:0x[0-9A-Fa-f]+|\d+)[uU]?\s*;$");
    ladder.cases.values().chain([&ladder.default]).all(|arm| {
        let mut arm = arm.clone();
        constants(&mut arm, locals);
        matches!(arm.as_slice(), [Out::Line(l)] if constant.match_at(&cs(l), 0).is_some())
    })
}

/// The value of a local at `start` when an `if (local == N) {` around it says so and nothing wrote it since. GCC
/// reuses that register for a case's own compare, so m2c writes `!= temp` for `!= N`.
fn enclosing_value(clean: &[char], start: usize, local: &str) -> Option<i64> {
    if !re(r"^[A-Za-z_]\w*$").match_at(&cs(local), 0).is_some() {
        return None;
    }
    let before = cs(&st(&clean[..start]));
    let test = re(&format!(r"\bif\s*\(\s*{local}\s*==\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\s*\)\s*\{{"));
    let found = test.find_all(&before);
    let m = found.last()?;
    let mut depth = 0i64;
    for &c in &before[m[1].unwrap()..] {
        depth += (c == '{') as i64 - (c == '}') as i64;
        if depth < 0 {
            return None;
        }
    }
    let writes = re(&format!(r"(?<![\w.>]){local}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?&))\s*{local}\b|(?<![\w.>]){local}\s*(?:\+\+|--)"));
    if writes.search(&before[m[1].unwrap()..], 0).is_some() {
        return None;
    }
    number(&st(&before[m[2].unwrap()..m[3].unwrap()]))
}

fn tests(tree: &Tree) -> Vec<(String, String, String)> {
    tree.blocks.iter().flatten().filter_map(|n| if let Node::If { test, .. } = n { test.clone() } else { None }).collect()
}

/// The names the function declares as plain integer locals: only their stores can be dead.
fn integer_locals(function: &[char]) -> BTreeSet<String> {
    let declaration = re(r"[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    function
        .split(|&c| c == '\n')
        .filter(|line| line.contains(&';'))
        .filter_map(|line| declaration.match_at(line, 0).map(|m| st(&line[m[2].unwrap()..m[3].unwrap()])))
        .collect()
}

/// The words of a text and how often each stands in it: a pattern per local reads a long function over and over.
fn words(text: &[char]) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    for word in text.split(|c| !(c.is_alphanumeric() || *c == '_')) {
        *found.entry(st(word)).or_default() += 1;
    }
    found
}

/// The local a line sets to a constant.
fn constant_store(line: &str) -> Option<String> {
    let t = cs(line);
    let m = re(r"^([A-Za-z_]\w*)\s*=\s*-?(?:0x[0-9A-Fa-f]+|\d+)[uU]?\s*;$").match_at(&t, 0)?;
    Some(st(&t[m[2].unwrap()..m[3].unwrap()]))
}

fn mentions(arm: &[Out], v: &str) -> bool {
    let word = re(&format!(r"(?<![\w.>]){v}\b"));
    arm.iter().any(|o| match o {
        Out::Line(l) => word.search(&cs(l), 0).is_some(),
        Out::Branch(c, a, b) => word.search(&cs(c), 0).is_some() || mentions(a, v) || mentions(b, v),
    })
}

/// A local set to a comparison of locals and constants (`v = dz < -0x680;`), its parts.
fn compared(line: &str, names: &BTreeSet<String>) -> Option<(String, String)> {
    let t = cs(line);
    let operand = r"(?:[A-Za-z_]\w*|-?(?:0x[0-9A-Fa-f]+|\d+)[uU]?)";
    let m = re(&format!(r"^([A-Za-z_]\w*)\s*=\s*({operand}\s*(?:<=|>=|==|!=|<|>)\s*{operand})\s*;$")).match_at(&t, 0)?;
    let (v, e) = (st(&t[m[2].unwrap()..m[3].unwrap()]), st(&t[m[4].unwrap()..m[5].unwrap()]));
    let plain = e.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit()))
        .all(|w| names.contains(w) && w != v);
    plain.then_some((v, e))
}

/// Whether every read of `v` on this path comes after a store of it: then no store of it is read by a later run.
fn stored_before_read(arm: &[Out], v: &str, mut stored: bool) -> Option<bool> {
    let word = re(&format!(r"(?<![\w.>]){v}\b"));
    let store = re(&format!(r"^{v}\s*=(?!=)\s*(?![^;]*\b{v}\b)[^;]*;$"));
    for o in arm {
        match o {
            Out::Line(l) if store.search(&cs(l), 0).is_some() => stored = true,
            Out::Line(l) if !stored && word.search(&cs(l), 0).is_some() => return None,
            Out::Line(_) => {}
            Out::Branch(c, a, b) => {
                if !stored && word.search(&cs(c), 0).is_some() {
                    return None;
                }
                stored = stored_before_read(a, v, stored)? & stored_before_read(b, v, stored)?;
            }
        }
    }
    Some(stored)
}

/// A store of a comparison that no later line of the path reads goes: left in, the values that pass it on the way to
/// nothing look like cases of their own (a tree that sets `v0 = dz < -0x680;` above the test that needs it, 4575 ->
/// 1780 with the switch the module could not read before). One only the next test reads is written into the test.
fn drop_unread(arm: &mut Vec<Out>, after: &dyn Fn(&str) -> bool, scratch: &BTreeSet<String>, names: &BTreeSet<String>) {
    let mut i = 0;
    while i < arm.len() {
        if let Some((v, e)) = match &arm[i] { Out::Line(l) => compared(l, names), _ => None }.filter(|f| scratch.contains(&f.0)) {
            let rest = &arm[i + 1..];
            if !mentions(rest, &v) && !after(&v) {
                arm.remove(i);
                continue;
            }
            if let Some(Out::Line(l)) = rest.first() {
                // an `if` that was kept whole
                let t = cs(l);
                let test = re(&format!(r"^if\s*\(\s*{v}\s*(?:(!=|==)\s*0\s*)?\)"));
                if let Some(m) = test.match_at(&t, 0) {
                    let head = m[1].unwrap();
                    if !re(&format!(r"(?<![\w.>]){v}\b")).search(&t[head..], 0).is_some() && !mentions(&rest[1..], &v) && !after(&v) {
                        let zero = m[2].is_some_and(|a| t[a] == '=');
                        let cond = if zero { negated(&e) } else { e };
                        let text = format!("if ({cond}){}", st(&t[head..]));
                        arm.splice(i..i + 2, [Out::Line(text)]);
                        continue;
                    }
                }
            }
            if let Some(Out::Branch(c, a, b)) = rest.first() {
                let test: String = c.chars().filter(|c| !c.is_whitespace() && *c != '(' && *c != ')').collect();
                let held = test == v || test == format!("{v}!=0");
                if (held || test == format!("{v}==0")) && !mentions(a, &v) && !mentions(b, &v) && !mentions(&rest[1..], &v) && !after(&v) {
                    let cond = if held { e } else { negated(&e) };
                    let branch = Out::Branch(cond, a.clone(), b.clone());
                    arm.splice(i..i + 2, [branch]);
                    continue;
                }
            }
        }
        i += 1;
    }
    for j in 0..arm.len() {
        let (head, tail) = arm.split_at_mut(j + 1);
        if let Out::Branch(_, a, b) = &mut head[j] {
            let later = |v: &str| mentions(tail, v) || after(v);
            drop_unread(a, &later, scratch, names);
            drop_unread(b, &later, scratch, names);
        }
    }
}

/// A local set to a constant just before a `return` that does not read it: left in, two arms that do the same
/// thing look different (a range of values that all return is then read as cases of its own).
fn drop_dead(arm: &mut Vec<Out>, locals: &BTreeSet<String>) {
    while arm.len() >= 2 && matches!(&arm[arm.len() - 1], Out::Line(l) if l.starts_with("return")) {
        let dead = match &arm[arm.len() - 2] {
            Out::Line(l) => constant_store(l).is_some_and(|v| locals.contains(&v) && !mentions(&arm[arm.len() - 1..], &v)),
            _ => false,
        };
        if !dead {
            break;
        }
        arm.remove(arm.len() - 2);
    }
    for o in arm.iter_mut() {
        if let Out::Branch(_, a, b) = o {
            drop_dead(a, locals);
            drop_dead(b, locals);
        }
    }
}

/// The value the first `if` of the block compares, and every comparison of it in that `if`'s own tree (not in one
/// that happens to follow it) with, for a ladder written flat, those of the `if`s straight after. `None` when they are
/// too few to be a ladder.
fn comparisons(tree: &Tree, need_jump: bool) -> Option<(String, Vec<(String, String)>)> {
    let Node::If { test, then, other, .. } = tree.blocks[0].first()? else { return None };
    let first = test.clone()?;
    let selector = first.0;
    if number(&selector).is_some() || !re(r"^[A-Za-z_(*&]").match_at(&cs(&selector), 0).is_some() {
        return None;
    }
    let mut mine: Vec<(String, String)> = vec![];
    let mut todo = vec![*then];
    todo.extend(*other);
    mine.push((first.1, first.2));
    while let Some(b) = todo.pop() {
        for n in &tree.blocks[b] {
            if let Node::If { test, then, other, .. } = n {
                if let Some(c) = test.as_ref().filter(|c| c.0 == selector) {
                    mine.push((c.1.clone(), c.2.clone()));
                }
                todo.push(*then);
                todo.extend(*other);
            }
        }
    }
    if need_jump {
        // a ladder written flat: the tests of the same value that follow the first one without a statement between
        for n in &tree.blocks[0][1..] {
            let Node::If { test, .. } = n else { break };
            let Some(c) = test.as_ref().filter(|c| c.0 == selector) else { break };
            mine.push((c.1.clone(), c.2.clone()));
        }
    }
    (mine.len() >= if need_jump { 2 } else { 3 }).then_some((selector, mine))
}

/// Whether the `if` at `start` can be a ladder at all, from that statement alone (and the `if`s straight after it):
/// parsing the rest of its block for every `if` of a long function costs the square of its length.
fn promising(source: &[char], clean: &[char], start: usize, end: usize, need_jump: bool, budget: &mut usize) -> bool {
    let mut parse = Parse { source, clean, tree: Tree::default() };
    parse.tree.blocks.push(vec![]);
    parse.tree.up.push(None);
    let mut i = start;
    loop {
        let Some(next) = parse.statement(0, i, end, 0) else { return false };
        *budget = budget.saturating_sub(next - i);
        i = parse.skip(next, end);
        let flat = need_jump && i < end && re(r"if\s*\(").match_at(&clean[i..end], 0).is_some();
        let same = |n: &Node| match (n, &parse.tree.blocks[0][0]) {
            (Node::If { test, .. }, Node::If { test: first, .. }) => test.as_ref().map(|c| &c.0) == first.as_ref().map(|c| &c.0),
            _ => false,
        };
        if !flat || !parse.tree.blocks[0].last().is_some_and(same) {
            break;
        }
    }
    comparisons(&parse.tree, need_jump).is_some()
}

fn read(source: &[char], clean: &[char], start: usize, end: usize, need_jump: bool, fall_first: bool, budget: &mut usize, locals: &std::cell::OnceCell<BTreeSet<String>>) -> Option<Ladder> {
    if *budget < end - start {
        *budget = 0;
        return None;
    }
    *budget -= end - start;
    let mut parse = Parse { source, clean, tree: Tree::default() };
    parse.block(start, end, None, 0)?;
    let tree = parse.tree;
    let (selector, mine) = comparisons(&tree, need_jump)?;
    if need_jump && !tree.blocks.iter().flatten().any(|n| matches!(n, Node::Goto(_) | Node::Label(_))) {
        return None;
    }
    let known: BTreeMap<String, i64> =
        mine.iter().filter(|(_, k)| number(k).is_none()).filter_map(|(_, k)| Some((k.clone(), enclosing_value(clean, start, k)?))).collect();
    let value_of = |k: &str| number(k).or_else(|| known.get(k).copied());
    let bounds: Vec<i64> = mine.iter().filter_map(|(_, k)| value_of(k)).collect();
    let (low, high) = (*bounds.iter().min()?, *bounds.iter().max()?);
    // values far apart (a switch on a flag field) are read one by one, with their neighbours
    let sparse = high - low > 64;
    let locals = locals.get_or_init(|| integer_locals(clean));
    // locals named only by their declaration and the ladder's block: nothing else reads what a path leaves in them
    let (all, inside) = (words(clean), words(&clean[start..end]));
    let scratch: BTreeSet<String> = locals.iter()
        .filter(|v| all.get(*v).copied().unwrap_or(0) == inside.get(*v).copied().unwrap_or(0) + 1)
        .filter(|v| re(&format!(r"(?&)\s*{v}\b")).search(clean, 0).is_none())
        .cloned().collect();
    let mut walk = |value: i64| {
        if *budget == 0 {
            return None;
        }
        let mut path = Walk { source, tree: &tree, selector: &selector, value, steps: 0, nested: 0, changed: false, fall_first };
        let arm = path.run(0, 0, known.clone());
        *budget = budget.saturating_sub(path.steps * STEP_COST);
        let mut arm = arm?;
        drop_dead(&mut arm, locals);
        Some(arm)
    };
    let mut default = walk(high + 100_000)?;
    if narrowed(clean, &clean[start..end], &selector) || (!never_negative(clean, &clean[start..end], &selector) && walk(low.min(0) - 100_000)? != default) {
        return None;
    }
    let negative = tests(&tree).iter().any(|t| t.0 == selector && number(&t.2).is_some_and(|k| k < 0));
    let mut cases = BTreeMap::new();
    let mut named_default = vec![];
    let values: BTreeSet<i64> = if sparse {
        bounds.iter().flat_map(|&k| [k - 1, k, k + 1]).collect()
    } else {
        ((if negative { low - 1 } else { 0 })..=high + 1).collect()
    };
    let mut arms = vec![];
    for value in values {
        arms.push((value, walk(value)?));
    }
    let unread: BTreeSet<String> = scratch.into_iter()
        .filter(|v| arms.iter().map(|a| &a.1).chain([&default]).all(|arm| stored_before_read(arm, v, false).is_some()))
        .collect();
    if !unread.is_empty() {
        let nothing = |_: &str| false;
        // what a comparison may read: integer locals and integer parameters, never a global
        let parameter = re(r"(?<![\w.>])(?:s8|u8|s16|u16|s32|u32|int|short|char)\s+([A-Za-z_]\w*)\s*(?=[,)])");
        let mut names = locals.clone();
        names.extend(finditer(&parameter, clean, 0, clean.len()).iter().map(|m| st(&clean[m[2].unwrap()..m[3].unwrap()])));
        drop_unread(&mut default, &nothing, &unread, &names);
        for (_, arm) in &mut arms {
            drop_unread(arm, &nothing, &unread, &names);
        }
    }
    for (value, arm) in arms {
        if arm != default {
            // a neighbour of a sparse value that does something else is a range, not a case
            if sparse && !bounds.contains(&value) {
                return None;
            }
            cases.insert(value, arm);
        } else if mine.iter().any(|(op, k)| (op == "==" || op == "!=") && value_of(k) == Some(value)) {
            named_default.push(value);
        }
    }
    if cases.len() < 2 || cases.len() > MAX_CASES || cases.contains_key(&(high + 1)) {
        return None;
    }
    Some(Ladder { start, end, selector, cases, default, named_default, tree, known, fall_first })
}

fn condition_at(source: &[char], clean: &[char], at: usize) -> Option<String> {
    let p = statement_if(clean, at)?;
    condition(&st(&source[p.cond.0..p.cond.1])).map(|c| c.0)
}

fn ladders_of(source: &[char], name: &[char], need_jump: bool, fall_first: bool, most: usize, budget: &mut usize) -> Vec<Ladder> {
    let mut found = vec![];
    let Some((start, stop)) = find(source, name) else { return found };
    let clean = blank(source);
    let locals = std::cell::OnceCell::new();
    let Some(opening) = (start..stop.min(clean.len())).find(|&i| clean[i] == '{') else { return found };
    // a ladder that can't be read is not read in pieces
    let mut refused = 0;
    for hit in finditer(&re(r"\bif\s*\("), &clean, opening, stop) {
        let at = hit[0].unwrap();
        if found.len() == most || *budget == 0 {
            break;
        }
        if at < refused {
            continue;
        }
        let back = clean[..at].iter().rposition(|c| !c.is_whitespace()).map_or(0, |p| p + 1);
        if clean[..back].ends_with(&['e', 'l', 's', 'e']) {
            continue;
        }
        let mut depth = 0i64;
        let Some(end) = (at..clean.len()).find(|&i| {
            depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
            depth < 0
        }) else {
            break;
        };
        let ladder = promising(source, &clean, at, end, need_jump, budget);
        let whole = ladder.then(|| read(source, &clean, at, end, need_jump, fall_first, budget, &locals)).flatten().or_else(|| {
            if !need_jump || !ladder {
                return None;
            }
            // the block goes on with loops of its own: end the ladder at a label its arms join at, or with its first `if`
            let first = statement_if(&clean, at)?.end;
            let mut ends: Vec<usize> = finditer(&re(r"(?m)^(?:block_\d+)\s*:"), &clean, first, end).iter()
                .map(|m| m[0].unwrap())
                // only between statements of the ladder's own block: a label deeper in is not where an end can be
                .filter(|&l| clean[first..l].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum::<i64>() == 0)
                .collect();
            ends.push((first..end).find(|&i| !clean[i].is_whitespace()).unwrap_or(end));
            ends.into_iter().find_map(|e| read(source, &clean, at, e, need_jump, fall_first, budget, &locals))
        });
        match whole {
            Some(l) => {
                found.push(l);
                refused = statement_if(&clean, at).map_or(at, |p| p.end);
            }
            None => {
                if let Some(p) = statement_if(&clean, at) {
                    *budget = budget.saturating_sub(p.end - at);
                    let own = condition(&st(&source[p.cond.0..p.cond.1])).map_or(0, |c| {
                        re(r"\bif\s*\(\s*[^\n]*").find_all(&clean[at..p.end]).iter().filter(|m| condition_at(source, &clean, at + m[0].unwrap()).is_some_and(|d| d == c.0)).count()
                    });
                    if own >= 2 {
                        refused = p.end;
                    }
                }
            }
        }
    }
    found
}

fn literal(v: i64) -> String {
    if v > 9 { format!("0x{v:X}") } else { v.to_string() }
}

/// The function with the ladder written as a `switch`; `shared` puts the tail every arm has after it.
fn returns_nothing(clean: &[char], start: usize, name: &[char]) -> bool {
    let head: Vec<char> = clean[start..].iter().take_while(|c| **c != '{').copied().collect();
    re(&format!(r"\bvoid\s+{}\s*\(", st(&escape(name)))).search(&head, 0).is_some()
}

/// Where control goes from `at`, the end of a statement: past the braces of the `if`s and `else`s it is in, to the next
/// statement, the brace of a loop or a `switch`, or the function's own (the last place before `stop`).
fn exit(clean: &[char], mut at: usize, start: usize, stop: usize) -> usize {
    let skip = |mut i: usize| {
        while i < stop && clean[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let ifs = re(r"(?:\bif\s*\(@@\)|\belse)\s*\Z");
    loop {
        at = skip(at);
        if at + 1 >= stop || clean[at] != '}' {
            return at;
        }
        let mut depth = 0i64;
        let Some(open) = (start..at).rev().find(|&i| {
            depth += (clean[i] == '}') as i64 - (clean[i] == '{') as i64;
            depth < 0
        }) else {
            return at;
        };
        // the head before the brace, its condition written as `(@@)`
        let mut head = clean[start..open].iter().rposition(|c| !c.is_whitespace()).map_or(start, |p| start + p + 1);
        let mut tail = String::new();
        if clean[..head].ends_with(&[')']) {
            let mut level = 0i64;
            let Some(paren) = (start..head).rev().find(|&i| {
                level += (clean[i] == ')') as i64 - (clean[i] == '(') as i64;
                level == 0
            }) else {
                return at;
            };
            (head, tail) = (paren, "(@@)".to_string());
        }
        if ifs.search(&cs(&(st(&clean[head.saturating_sub(12).max(start)..head]) + &tail)), 0).is_none() {
            return at;
        }
        at = skip(at + 1);
        while clean[at..].starts_with(&['e', 'l', 's', 'e']) && !clean.get(at + 4).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            at = skip(at + 4);
            if let Some(m) = re(r"if\s*\(").match_at(&clean[at..], 0) {
                let Some(p) = close(clean, at + m[1].unwrap() - 1, '(', ')') else { return at };
                at = skip(p);
            }
            let Some(p) = close(clean, at, '{', '}') else { return at };
            at = skip(p);
        }
    }
}

fn render(source: &[char], name: &[char], ladder: &Ladder, shared: bool, by_value: bool, default_first: bool, fall: bool) -> Option<Vec<char>> {
    let (start, stop) = find(source, name)?;
    let clean = blank(source);
    let mut cases: Vec<(i64, Vec<Out>)> = ladder.cases.iter().map(|(k, v)| (*k, v.clone())).collect();
    let mut default = ladder.default.clone();
    // a jump to the statement right after the ladder is the arm's `break`
    let rest = cs(&st(&clean[ladder.end..stop.min(clean.len())]));
    if let Some(m) = re(r"([A-Za-z_]\w*)\s*:(?!:)").match_at(&rest, 0) {
        let jump = Out::Line(format!("goto {};", st(&rest[m[2].unwrap()..m[3].unwrap()])));
        for arm in cases.iter_mut().map(|c| &mut c.1).chain([&mut default]) {
            if arm.last() == Some(&jump) {
                arm.pop();
            }
        }
    }
    let mut tail = vec![];
    if shared {
        let mut all: Vec<&Vec<Out>> = cases.iter().map(|c| &c.1).collect();
        all.push(&default);
        let mut n = common_tail(&all);
        let mut from = default.clone();
        let leaving = n == 0;
        if leaving {
            // some arms leave and the others end alike: the tail of those others
            let goes: Vec<&Vec<Out>> = all.iter().copied().filter(|a| !a.is_empty() && !ends(a)).collect();
            if goes.len() < 2 || goes.len() == all.len() {
                return None;
            }
            n = common_tail(&goes);
            // an arm with nothing in it has to leave too, which only the end of a `void` function lets it do
            let last = st(&clean[ladder.end..stop.min(clean.len())]).trim() == "}";
            let void = returns_nothing(&clean, start, name);
            if n == 0 || (all.iter().any(|a| a.is_empty()) && !(last && void)) {
                return None;
            }
            from = goes[0].clone();
        }
        tail = from[from.len() - n..].to_vec();
        for arm in cases.iter_mut().map(|c| &mut c.1).chain([&mut default]) {
            if leaving && arm.is_empty() {
                arm.push(Out::Line("return;".to_string()));
            } else if !(leaving && ends(arm)) {
                arm.truncate(arm.len() - n);
            }
        }
    }
    // only locals nothing after the ladder mentions can be written away
    let later = words(&clean[ladder.end..stop.min(clean.len())]);
    let locals: BTreeSet<String> = integer_locals(&clean[start..stop.min(clean.len())])
        .into_iter()
        .filter(|v| !later.contains_key(v))
        .filter(|v| !tail.iter().any(|o| matches!(o, Out::Line(l) if l.contains(v.as_str()) && re(&format!(r"\b{v}\b")).search(&cs(l), 0).is_some())))
        .collect();
    for c in &mut cases {
        constants(&mut c.1, &locals);
    }
    constants(&mut default, &locals);
    // a store the tail after the switch makes again, not read before it gets there
    let stored: Vec<(Out, String)> = tail.iter().filter_map(|o| match o {
        Out::Line(l) => constant_store(l).filter(|v| locals.contains(v)).map(|v| (o.clone(), v)),
        _ => None,
    }).collect();
    for arm in cases.iter_mut().map(|c| &mut c.1).chain([&mut default]) {
        for (line, v) in &stored {
            while let Some(i) = (0..arm.len()).find(|&i| arm[i] == *line && !mentions(&arm[i + 1..], v)) {
                arm.remove(i);
            }
        }
    }
    // values with one and the same arm share it
    let mut groups: Vec<(Vec<i64>, Vec<Out>)> = vec![];
    for (value, arm) in cases {
        match groups.iter_mut().find(|g| g.1 == arm) {
            Some(g) => g.0.push(value),
            None => groups.push((vec![value], arm)),
        }
    }
    if !by_value {
        let text = st(source);
        groups.sort_by_key(|g| match g.1.first() {
            Some(Out::Line(l)) => text.find(l.lines().next().unwrap_or("")).unwrap_or(usize::MAX),
            _ => usize::MAX,
        });
    }
    let line = source[..ladder.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let pad: String = source[line..ladder.start].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let deeper = format!("{pad}    ");
    let arm = |label: String, body: &[Out], falls: bool| {
        let mut s = label;
        write(body, &deeper, &mut s);
        if !falls && !ends(body) {
            s.push_str(&format!("{deeper}break;\n"));
        }
        s
    };
    let mut fell = false;
    let mut arms = String::new();
    for (i, (values, body)) in groups.iter().enumerate() {
        // an arm that ends with all of the next one runs on into it
        let next = groups.get(i + 1).map(|g| &g.1).filter(|n| fall && !n.is_empty() && n.len() < body.len() && body.ends_with(n));
        let own = next.map_or(&body[..], |n| &body[..body.len() - n.len()]);
        fell |= next.is_some();
        arms.push_str(&arm(values.iter().map(|v| format!("{pad}case {}:\n", literal(*v))).collect(), own, next.is_some()));
    }
    if fall && !fell {
        return None;
    }
    if !default.is_empty() || !ladder.named_default.is_empty() {
        let label: String = ladder.named_default.iter().map(|v| format!("{pad}case {}:\n", literal(*v))).collect();
        let d = arm(format!("{label}{pad}default:\n"), &default, false);
        arms = if default_first { d + &arms } else { arms + &d };
    } else if default_first {
        return None;
    }
    let mut text = format!("switch ({}) {{\n{arms}{pad}}}\n", ladder.selector);
    write(&tail, &pad, &mut text);
    let close_line = source[..ladder.end].iter().rposition(|&c| c == '\n').map_or(ladder.end, |p| p + 1);
    let (mut before, mut after): (Vec<Edit>, Vec<Edit>) = (vec![], vec![]);
    // a jump from elsewhere into the ladder takes the statements it would have run there, and then goes where the ladder
    // ends: a jumper whose own place goes on somewhere else is told to
    let last = clean[..stop.min(clean.len())].iter().rposition(|&c| c == '}')? + 1;
    let mut named = false;
    let leaves = exit(&clean, ladder.end, start, last);
    for label in ladder.tree.labels.keys() {
        let jumps: Vec<(usize, usize, usize)> = finditer(&re(&format!(r"(?m)^[ \t]*(goto\s+{label}\s*;)")), &clean, start, stop.min(clean.len()))
            .iter()
            .map(|m| (m[0].unwrap(), m[2].unwrap(), m[1].unwrap()))
            .filter(|j| j.2 <= ladder.start || j.0 >= close_line)
            .collect();
        if jumps.is_empty() {
            continue;
        }
        let (b, a) = ladder.tree.labels[label];
        let mut run = Walk { source, tree: &ladder.tree, selector: &ladder.selector, value: 0, steps: 0, nested: 0, changed: false, fall_first: ladder.fall_first }.run(b, a, ladder.known.clone())?;
        constants(&mut run, &locals);
        let starts: Vec<usize> = jumps.iter().map(|j| j.1).collect();
        for (line, word, end) in jumps {
            let indent = st(&source[line..word]);
            let mut copy = String::new();
            let side = if end <= ladder.start { &mut before } else { &mut after };
            let offset = if end <= ladder.start { 0 } else { close_line };
            if starts.contains(&exit(&clean, end, start, last)) {
                // the arm runs on into the same jump: one copy, there
                side.push((line - offset, end - offset, vec![]));
                continue;
            }
            write(&run, &indent, &mut copy);
            if !ends(&run) && exit(&clean, end, start, last) != leaves {
                let on = if leaves + 1 >= last && returns_nothing(&clean, start, name) {
                    "return;".to_string()
                } else if let Some(m) = re(r"(?!default\b|case\b)([A-Za-z_]\w*)\s*:(?!:)").match_at(&clean[leaves..], 0) {
                    format!("goto {};", st(&clean[leaves + m[2].unwrap()..leaves + m[3].unwrap()]))
                } else {
                    named = true;
                    format!("goto {AFTER};")
                };
                copy.push_str(&format!("{indent}{on}\n"));
            }
            side.push((line - offset, end - offset, cs(copy.trim_end())));
        }
    }
    if named {
        if words(&clean[start..last]).contains_key(AFTER) {
            return None;
        }
        // a label needs a statement: before a closing brace, an empty one
        let own = if clean[leaves] == '}' { ";" } else { "" };
        let line = clean[..leaves].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1).max(close_line);
        after.push((line - close_line, line - close_line, cs(&format!("{AFTER}:{own}\n"))));
    }
    let written = |text: &[char], mut edits: Vec<Edit>| {
        edits.sort_by_key(|e| e.0);
        apply(text, &edits)
    };
    let (before, after) = (written(&source[..ladder.start], before), written(&source[close_line..], after));
    let mut result = [before, cs(&text), after].concat();
    // the function ends where it did, moved by what the rewrite added
    let new_stop = (stop + result.len()).saturating_sub(source.len()).min(result.len());
    let count = words(&blank(&result)[start..new_stop]);
    for v in &locals {
        if count.get(v) == Some(&1) {
            let decl = re(&format!(r"\n[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+{v}[ \t]*;"));
            result = super::csource::sub(&decl, &result, &[]);
        }
    }
    Some(result)
}

/// The renderings of one ladder, each with the ladders left in its arms written too.
fn texts_of(source: &[char], name: &[char], ladder: &Ladder, inners: &mut HashMap<Vec<char>, Option<Ladder>>, budget: &mut usize) -> Vec<Vec<char>> {
    let mut texts: Vec<Vec<char>> = vec![];
    for shared in [true, false] {
        for (by_value, fall) in [(true, true), (true, false), (false, false)] {
            for default_first in [false, true] {
                if *budget == 0 {
                    break;
                }
                let Some(mut text) = render(source, name, ladder, shared, by_value, default_first, fall) else { continue };
                *budget = budget.saturating_sub(text.len());
                // a second selector's tree, left in an arm, needs no jump any more
                for _ in 0..3 {
                    // many of the renders are the same text: read each once
                    if !inners.contains_key(&text) {
                        let read = ladders_of(&text, name, false, ladder.fall_first, 1, budget).pop();
                        inners.insert(text.clone(), read);
                    }
                    let Some(inner) = &inners[&text] else { break };
                    let Some(next) = render(&text, name, inner, true, by_value, default_first, false)
                        .or_else(|| render(&text, name, inner, false, by_value, default_first, false))
                        .or_else(|| render(&text, name, inner, false, by_value, false, false))
                    else {
                        break;
                    };
                    text = next;
                }
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        }
    }
    texts
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut budget = BUDGET;
    let mut ladders = ladders_of(source, name, true, false, LADDERS, &mut budget);
    if ladders.is_empty() {
        if let Some((start, stop)) = find(source, name) {
            let clean = blank(source);
            let locals = integer_locals(&clean[start..stop.min(clean.len())]);
            ladders = ladders_of(source, name, false, false, 1, &mut budget);
            ladders.retain(|ladder| returns_constants(ladder, &locals));
        }
    }
    let mut inners: HashMap<Vec<char>, Option<Ladder>> = HashMap::new();
    let mut found: Vec<Vec<Vec<char>>> = ladders.iter().map(|ladder| texts_of(source, name, ladder, &mut inners, &mut budget)).collect();
    // the same ladders with the code under a jump first, where that reads differently: every second child
    let turned = ladders_of(source, name, true, true, LADDERS, &mut budget);
    let mut inners = HashMap::new();
    for (ladder, texts) in ladders.iter().zip(&mut found) {
        let Some(other) = turned.iter().find(|t| t.start == ladder.start && t.end == ladder.end) else { continue };
        if other.cases == ladder.cases && other.default == ladder.default {
            continue;
        }
        let mut mixed: Vec<Vec<char>> = vec![];
        let mut second = texts_of(source, name, other, &mut inners, &mut budget).into_iter();
        for text in std::mem::take(texts) {
            mixed.push(text);
            mixed.extend(second.next());
        }
        mixed.extend(second);
        for text in mixed {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    // GCC reads a dense switch of a signed value as a tree of signed compares: the best reading again, compared unsigned
    for (ladder, texts) in ladders.iter().zip(&mut found) {
        let subject = format!("switch ({}) {{", ladder.selector);
        let fits = ladder.cases.keys().all(|k| *k >= 0) && !ladder.selector.starts_with("(u");
        // where the ladder stood, or before it by the declarations the rewrite took out
        let at = texts.first().and_then(|t| st(&t[..(ladder.start + subject.len()).min(t.len())]).rfind(&subject).map(|b| st(t)[..b].chars().count()));
        if let Some(at) = at.filter(|_| fits) {
            let first = &texts[0];
            let text = [&first[..at], &cs(&format!("switch ((u32) {}) {{", ladder.selector))[..], &first[at + subject.chars().count()..]].concat();
            if !texts.contains(&text) {
                texts.insert(1, text);
            }
        }
    }
    // the ladders in turn, so none is crowded out
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for n in 0..8 {
        for texts in &found {
            if let Some(text) = texts.get(n).filter(|t| !out.iter().any(|o| o.1 == **t)) {
                out.push((cs(FAMILY), text.clone()));
            }
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ladder_trace_switch.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    const DRAFT: &str = "void f(Rec *o, s32 n) {\n    s32 v;\n\n    if (o->kind != 1) {\n        if (o->kind < 2) {\n            if (o->kind != 0) {\n                goto block_9;\n            }\n            a();\n            v = 2;\n            goto block_8;\n        }\n        if (o->kind != 2) {\nblock_9:\n            d();\n        } else {\n            c();\n            v = 4;\n            goto block_8;\n        }\n    } else {\n        v = 3;\nblock_8:\n        g(v);\n    }\n    e();\n}\n";

    #[test]
    fn walks_the_tree_and_copies_the_shared_tail_into_arms() {
        let out = run(DRAFT);
        assert_eq!(
            out[0],
            "void f(Rec *o, s32 n) {\n\n    switch (o->kind) {\n    case 0:\n        a();\n        g(2);\n        break;\n    case 1:\n        g(3);\n        break;\n    case 2:\n        c();\n        g(4);\n        break;\n    default:\n        d();\n        break;\n    }\n    e();\n}\n"
        );
    }

    #[test]
    fn runs_on_into_the_next_case_with_a_value_the_enclosing_test_gives() {
        let out = run("void f(s32 m) {\n    s32 t;\n\n    t = g;\n    if (t == 1) {\n        if (m != t) {\n            if (m >= 2) {\n                if (m != 2) {\n                    if (m != 4) {\n\n                    } else {\n                        goto block_4;\n                    }\n                } else {\n                    goto block_3;\n                }\n            } else if (m != 0) {\n\n            } else {\n                a();\n                goto block_2;\n            }\n        } else {\nblock_2:\n            b();\nblock_3:\n            c();\nblock_4:\n            d();\n        }\n    }\n}\n");
        assert!(out[0].contains("case 0:\n            a();\n        case 1:\n            b();\n        case 2:\n            c();\n        case 4:\n            d();\n            break;\n        }"), "{}", out[0]);
    }

    #[test]
    fn reads_sparse_values_one_by_one() {
        let out = run(&DRAFT.replace("o->kind != 1)", "o->kind != 0x20000000)").replace("o->kind < 2)", "o->kind < 0x20000000)").replace("o->kind != 0)", "o->kind != 0x10000000)").replace("o->kind != 2)", "o->kind != 0x30000000)"));
        assert!(out[0].contains("case 0x10000000:") && out[0].contains("case 0x30000000:"), "{}", out[0]);
    }

    #[test]
    fn ends_the_ladder_before_a_loop_that_follows_it() {
        let out = run(&DRAFT.replace("    e();\n", "    e();\nagain:\n    if (h()) {\n        goto again;\n    }\n"));
        assert!(out[0].contains("switch (o->kind)") && out[0].contains("goto again;"), "{}", out[0]);
    }

    const COMPARED: &str = "void f(Rec *o, s32 d) {\n    s32 near;\n    s32 arg;\n    u16 t;\n\n    t = o->kind;\n    if (t != 0x2C) {\n        if ((s32) t < 0x2D) {\n            near = d < -5;\n            if (t != 0x15) {\n\n            } else {\n                goto block_18;\n            }\n        } else if (t != 0x2D) {\n            if (t != 0x2E) {\n\n            } else {\n                goto block_22;\n            }\n        } else {\n            near = d < -5;\nblock_18:\n            if (near != 0) {\n                arg = 24;\n            } else {\n                arg = 12;\n            }\n            goto block_23;\n        }\n    } else {\nblock_22:\n        arg = 50;\nblock_23:\n        g(arg);\n    }\n    e();\n}\n";

    #[test]
    fn a_comparison_stored_on_the_way_to_its_test_is_written_into_it() {
        let out = run(COMPARED);
        assert!(out[0].contains("switch (t)") && out[0].contains("case 0x15:\n    case 0x2D:\n        if (d < -5) {")
            && out[0].contains("g(50);") && !out[0].contains("near = "), "{}", out[0]);
        // read after the ladder, or before it is stored on a path, the store stays
        for other in [COMPARED.replace("    e();", "    e(near);"), COMPARED.replace("        arg = 50;", "        arg = near + 50;")] {
            assert!(run(&other).iter().all(|c| c.contains("near = d < -5;")), "{:?}", run(&other));
        }
    }

    #[test]
    fn drops_stores_that_nothing_reads() {
        let mut arm = vec![Out::Line("v = 0x1E;".into()), Out::Line("return 1;".into())];
        drop_dead(&mut arm, &BTreeSet::from(["v".to_string()]));
        assert_eq!(arm, [Out::Line("return 1;".into())]);
        let mut global = vec![Out::Line("gv = 1;".into()), Out::Line("return 1;".into())];
        drop_dead(&mut global, &BTreeSet::new());
        assert_eq!(global.len(), 2);
    }

    #[test]
    fn puts_the_tail_of_the_arms_that_go_on_after_the_switch_when_others_leave() {
        let draft = "void f(Rec *o) {\n    s32 k;\n\n    k = o->kind;\n    if (k != 1) {\n        if (k != 0) {\n            goto outline_block_8;\n        }\n    } else {\n        if (o->x > 1) {\n            a();\n        }\ngoto block_8;\noutline_block_8:\n        if (k != 2) {\n            goto block_8;\n        }\n        if (o->x > 2) {\n            b();\n            return;\n        }\nblock_8:\n        switch (o->kind) {\n            case 1:\n                c();\n                break;\n        }\n    }\n}\n";
        let out = run(draft);
        assert!(out[0].contains("    switch (k) {\n    case 0:\n        return;\n    case 1:\n        if (o->x > 1) {\n            a();\n        }\n        break;\n    case 2:\n        if (o->x > 2) {\n            b();\n            return;\n        }\n        break;\n    }\n    switch (o->kind) {"), "{}", out[0]);
        assert_eq!(out[0].matches("c();").count(), 1, "{}", out[0]);
        // an empty arm can't leave a function that returns something, or one that goes on after the ladder
        for other in [draft.replace("void f(", "s32 f("), draft.replace("        }\n    }\n}\n", "        }\n    }\n    e();\n}\n")] {
            let out = run(&other);
            assert!(!out.is_empty() && out.iter().all(|t| !t.contains("case 0:\n        return;") && t.matches("c();").count() > 1), "{}", out[0]);
        }
    }

    #[test]
    fn reads_a_test_that_only_jumps_away_with_the_code_under_it_first() {
        let out = run("void f(Rec *o) {\n    s32 k;\n\n    k = o->kind;\n    if (k == 1) goto one;\n    if (k == 2) goto two;\n    goto rest;\none:\n    a();\n    return;\ntwo:\n    b();\n    return;\nrest:\n    if (o->x == 0) goto far;\n    c();\n    return;\nfar:\n    d();\n    return;\n}\n");
        assert!(out[0].contains("if (o->x == 0) {\n            d();"), "{}", out[0]);
        assert!(out[2].contains("if (o->x != 0) {\n            c();\n        } else {\n            d();"), "{}", out[2]);
    }

    #[test]
    fn keeps_a_constant_store_in_one_side_that_the_path_after_the_test_reads() {
        let mut arm = vec![Out::Branch("p".into(), vec![Out::Line("v = 1;".into()), Out::Line("a();".into())], vec![Out::Line("b();".into())]), Out::Line("if (v != 0) {\n    c();\n}".into())];
        constants(&mut arm, &BTreeSet::from(["v".to_string()]));
        assert!(matches!(&arm[0], Out::Branch(_, yes, _) if yes.len() == 2), "{arm:?}");
        let mut dead = vec![Out::Branch("p".into(), vec![Out::Line("v = 1;".into()), Out::Line("a();".into())], vec![Out::Line("b();".into())]), Out::Line("c();".into())];
        constants(&mut dead, &BTreeSet::from(["v".to_string()]));
        assert!(matches!(&dead[0], Out::Branch(_, yes, _) if yes.len() == 1), "{dead:?}");
    }

    #[test]
    fn offers_the_first_child_compared_unsigned() {
        let out = run(DRAFT);
        assert_eq!(out[1], out[0].replace("switch (o->kind) {", "switch ((u32) o->kind) {"));
        assert_ne!(out[1], out[0]);
        // not when a case is negative
        let negative = run(&DRAFT.replace("o->kind != 0)", "o->kind != -1)").replace("o->kind < 2)", "o->kind < 1)").replace("o->kind != 1)", "o->kind != 1)"));
        assert!(negative.iter().all(|t| !t.contains("(u32)")), "{:?}", negative.first());
    }

    #[test]
    fn gives_up_quietly_when_the_work_is_spent() {
        assert!(ladders_of(&cs(DRAFT), &cs("f"), true, false, LADDERS, &mut 10).is_empty());
    }

    #[test]
    fn a_jump_from_before_the_ladder_leaves_where_the_ladder_does() {
        let ladder = &DRAFT[DRAFT.find("    if (o->kind != 1)").unwrap()..DRAFT.find("    e();").unwrap()];
        let ladder: String = ladder.lines().map(|l| if l.starts_with("block") { format!("{l}\n") } else { format!("    {l}\n") }).collect();
        let draft = format!("void f(Rec *o, s32 n) {{\n    s32 v;\n\n    if (p()) {{\n        if (q()) {{\n            v = 9;\n            goto block_8;\n        }}\n        h();\n        if (r()) {{\n{ladder}        }}\n    }}\n}}\n");
        let out = run(&draft);
        assert!(!out.is_empty() && out.iter().all(|t| t.contains("            g(v);\n            return;\n        }\n        h();")), "{}", out[0]);
        // an arm that runs on into the same jump leaves the copy to it
        let twice = run(&draft.replace("            goto block_8;\n        }\n        h();", "            if (s()) {\n                w();\n                goto block_8;\n            }\n            goto block_8;\n        }\n        h();"));
        assert!(!twice.is_empty() && twice.iter().all(|t| t.matches("return;").count() == 1 && t.contains("w();")), "{twice:?}");
        // a statement without a name follows, or the end of a loop: it gets one
        let unnamed = run(&draft.replace("        }\n    }\n}\n", "        }\n    }\n    e();\n}\n"));
        assert!(!unnamed.is_empty() && unnamed.iter().all(|t| t.contains("            goto after_ladder;\n") && t.contains("after_ladder:\n    e();\n}")), "{unnamed:?}");
        let looped = run(&draft.replace("if (p())", "while (p())"));
        assert!(!looped.is_empty() && looped.iter().all(|t| t.contains("            goto after_ladder;\n") && t.contains("after_ladder:;\n    }\n}")), "{looped:?}");
        let named = run(&draft.replace("        }\n    }\n}\n", "        }\n    }\nblock_20:\n    e();\n}\n"));
        assert!(!named.is_empty() && named.iter().all(|t| t.contains("            g(v);\n            goto block_20;\n")), "{}", named[0]);
        // the jumper's own block ends where the ladder does
        let beside = run(&draft.replace("        }\n        h();\n        if (r()) {", "        } else if (r()) {"));
        assert!(!beside.is_empty() && beside.iter().all(|t| t.contains("            g(v);\n        } else if")), "{}", beside[0]);
    }

    #[test]
    fn declines_when_a_value_below_the_cases_takes_an_arm() {
        let ladder = "void f(s32 x) {\n    if (x != 1) {\n        if (x < 2) {\n            if (x != 0) {\n                g(10);\n                goto done;\n            }\n            g(20);\n        } else {\n            if (x == 2) {\n                g(30);\n            }\n        }\n    } else {\n        g(40);\n    }\ndone:\n    h();\n}\n";
        // -1 runs g(10): no case of a switch on 0..2 would
        assert!(run(ladder).is_empty(), "{:?}", run(ladder));
        // an unsigned selector has no -1, nor an int that holds an unsigned halfword shifted down
        assert!(!run(&ladder.replace("s32 x", "u8 x")).is_empty());
        assert!(!run(&ladder.replace("s32 x", "u32 x")).is_empty());
        assert!(run(&ladder.replace("s32 x", "u32 x").replace("x < 2", "x < -2")).is_empty());
        let local = ladder.replace("s32 x) {\n", "Rec *o) {\n    s32 x;\n\n    x = (s32) M2C_FIELD(o, u16 *, 4) >> 0xE;\n");
        assert!(!run(&local).is_empty());
        assert!(run(&local.replace("u16 *", "s16 *")).is_empty());
        assert!(run(&local.replace("    h();", "    x -= 1;\n    h();")).is_empty());
        // and a test of a narrowed selector is another test
        assert!(run(&DRAFT.replace("o->kind != 0)", "(u8) o->kind != 0)")).is_empty());
    }

    #[test]
    fn reads_a_tree_without_jumps_that_returns_constants() {
        let tree = "s32 f(u16 x) {\n    s32 v;\n\n    if (x != 1) {\n        if ((s32) x >= 2) {\n            v = 4;\n            if ((s32) x < 4) {\n                return 2;\n            }\n            return v;\n        }\n        v = 0;\n        if (x != 0) {\n            return 4;\n        }\n        return v;\n    }\n    return 1;\n}\n";
        let out = run(tree);
        assert!(out.iter().any(|t| t.contains("case 0:\n        return 0;\n    case 1:\n        return 1;\n    case 2:\n    case 3:\n        return 2;\n    default:\n        return 4;")), "{out:?}");
        // a path that does something else is left to the other modules
        assert!(run(&tree.replace("return 1;", "a();\n    return 1;")).is_empty());
    }

    #[test]
    fn leaves_other_code_alone() {
        assert!(run("void f(s32 x) {\n    if (x != 1) {\n        a();\n    } else {\n        b();\n    }\n}\n").is_empty());
        // a jump back would never end
        assert!(run(&DRAFT.replace("        g(v);\n", "        g(v);\n        goto block_9;\n").replace("            d();\n", "            d();\n            goto block_8;\n")).is_empty());
    }
}
