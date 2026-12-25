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
//! Five N64 functions (KMC GCC 2.7.2), e.g. 3105 -> 200 before a second repair reaches 0.
use super::compare_tree_default_switch::statement_if;
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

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
const STEPS: usize = 20_000;
const MAX_CASES: usize = 24;
const LADDERS: usize = 3;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Debug)]
enum Node {
    Plain(String),
    If { cond: String, then: usize, other: Option<usize>, src: String },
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

    /// The text from `a` to `b`, its later lines moved left by the indentation of the first.
    fn text(&self, a: usize, b: usize) -> String {
        let line = self.source[..a].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let width = self.source[line..a].iter().take_while(|c| **c == ' ' || **c == '\t').count();
        let mut out = String::new();
        for (k, l) in st(&self.source[a..b]).trim_end().split('\n').enumerate() {
            let cut = if k == 0 { 0 } else { l.chars().take(width).take_while(|c| *c == ' ' || *c == '\t').count() };
            // a label inside a statement kept whole is nobody's target any more
            if k > 0 && re(r"^\s*(?!default\b)[A-Za-z_]\w*\s*:\s*$").search(&cs(l), 0).is_some() {
                continue;
            }
            if k > 0 {
                out.push('\n');
            }
            out.push_str(&l[cut..]);
        }
        out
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
        if let Some(m) = re(r"if\s*\(").match_at(rest, 0) {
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
            self.tree.blocks[id][at] = Node::If { cond, then, other, src: self.text(i, after) };
            return Some(after);
        }
        if let Some(m) = re(r"(?!default\b|case\b)([A-Za-z_]\w*)\s*:(?!:)").match_at(rest, 0) {
            let name = st(&rest[m[2].unwrap()..m[3].unwrap()]);
            self.tree.labels.insert(name.clone(), (id, at));
            self.tree.blocks[id].push(Node::Label(name));
            return Some(i + m[1].unwrap());
        }
        if let Some(m) = re(r"goto\s+([A-Za-z_]\w*)\s*;").match_at(rest, 0) {
            self.tree.blocks[id].push(Node::Goto(st(&rest[m[2].unwrap()..m[3].unwrap()])));
            return Some(i + m[1].unwrap());
        }
        let loops = re(r"(?:for|while|switch)\s*\(").match_at(rest, 0);
        let stop = if let Some(m) = loops {
            let cond_end = close(self.clean, i + m[1].unwrap() - 1, '(', ')')?;
            let brace = self.skip(cond_end, end);
            if self.clean.get(brace) != Some(&'{') {
                return None;
            }
            close(self.clean, brace, '{', '}')?
        } else if let Some(m) = re(r"do\s*\{").match_at(rest, 0) {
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
        let text = self.text(i, stop);
        let node = if re(r"^return\b").search(&cs(&text), 0).is_some() { Node::Return(text) } else { Node::Plain(text) };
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
    tree: &'a Tree,
    selector: &'a str,
    value: i64,
    steps: usize,
    /// Branches being walked inside one another: a loop in a jumped path would nest them without end.
    nested: usize,
    /// The path has given the selector another value: its later tests are not about this case.
    changed: bool,
}

impl Walk<'_> {
    /// Does anything under `block` jump, get jumped to, or test the selector?
    fn tangled(&self, block: usize) -> bool {
        self.tree.blocks[block].iter().any(|n| match n {
            Node::Goto(_) | Node::Label(_) => true,
            Node::If { cond, then, other, .. } => {
                condition(cond).is_some_and(|c| c.0 == self.selector) || self.tangled(*then) || other.is_some_and(|o| self.tangled(o))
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
                Node::If { cond, then, other, src } => {
                    let test = condition(cond).filter(|c| c.0 == self.selector && !self.changed);
                    if let Some((_, op, k)) = test {
                        let k = number(&k).or_else(|| set.get(&k).copied())?;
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
                        out.push(Out::Line(src.clone()));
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
                        if !yes.is_empty() || !no.is_empty() {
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
            let writes = re(&format!(r"(?<![\w.>]){v}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|&)\s*{v}\b|(?<![\w.>]){v}\s*(?:\+\+|--)"));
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
    for o in arm.iter_mut() {
        if let Out::Branch(_, a, b) = o {
            constants(a, locals);
            constants(b, locals);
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
    let writes = re(&format!(r"(?<![\w.>]){local}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--|&)\s*{local}\b|(?<![\w.>]){local}\s*(?:\+\+|--)"));
    if writes.search(&before[m[1].unwrap()..], 0).is_some() {
        return None;
    }
    number(&st(&before[m[2].unwrap()..m[3].unwrap()]))
}

fn tests(tree: &Tree) -> Vec<(String, String, String)> {
    tree.blocks.iter().flatten().filter_map(|n| if let Node::If { cond, .. } = n { condition(cond) } else { None }).collect()
}

/// The names the function declares as plain integer locals: only their stores can be dead.
fn integer_locals(function: &[char]) -> BTreeSet<String> {
    let declaration = re(r"(?m)^[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let body = cs(&st(function));
    declaration.find_all(&body).iter().map(|m| st(&body[m[2].unwrap()..m[3].unwrap()])).collect()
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

fn read(source: &[char], clean: &[char], start: usize, end: usize, need_jump: bool) -> Option<Ladder> {
    let mut parse = Parse { source, clean, tree: Tree::default() };
    parse.block(start, end, None, 0)?;
    let tree = parse.tree;
    let Node::If { cond, then, other, .. } = tree.blocks[0].first()? else { return None };
    let first = condition(cond)?;
    let selector = first.0;
    if number(&selector).is_some() || !re(r"^[A-Za-z_(*&]").match_at(&cs(&selector), 0).is_some() {
        return None;
    }
    // the tests of the first `if`'s own tree, not of one that happens to follow it
    let mut mine: Vec<(String, String)> = vec![];
    let mut todo = vec![*then];
    todo.extend(*other);
    let mut jumps = false;
    mine.push((first.1, first.2));
    while let Some(b) = todo.pop() {
        for n in &tree.blocks[b] {
            match n {
                Node::If { cond, then, other, .. } => {
                    if let Some(c) = condition(cond).filter(|c| c.0 == selector) {
                        mine.push((c.1, c.2));
                    }
                    todo.push(*then);
                    todo.extend(*other);
                }
                Node::Goto(_) | Node::Label(_) => jumps = true,
                _ => {}
            }
        }
    }
    if need_jump {
        jumps = tree.blocks.iter().flatten().any(|n| matches!(n, Node::Goto(_) | Node::Label(_)));
        // a ladder written flat: the tests of the same value that follow the first one without a statement between
        for n in &tree.blocks[0][1..] {
            let Node::If { cond, .. } = n else { break };
            let Some(c) = condition(cond).filter(|c| c.0 == selector) else { break };
            mine.push((c.1, c.2));
        }
    }
    if mine.len() < if need_jump { 2 } else { 3 } || (need_jump && !jumps) {
        return None;
    }
    let known: BTreeMap<String, i64> =
        mine.iter().filter(|(_, k)| number(k).is_none()).filter_map(|(_, k)| Some((k.clone(), enclosing_value(clean, start, k)?))).collect();
    let value_of = |k: &str| number(k).or_else(|| known.get(k).copied());
    let bounds: Vec<i64> = mine.iter().filter_map(|(_, k)| value_of(k)).collect();
    let (low, high) = (*bounds.iter().min()?, *bounds.iter().max()?);
    // values far apart (a switch on a flag field) are read one by one, with their neighbours
    let sparse = high - low > 64;
    let locals = integer_locals(clean);
    let walk = |value: i64| {
        let mut arm = Walk { tree: &tree, selector: &selector, value, steps: 0, nested: 0, changed: false }.run(0, 0, known.clone())?;
        drop_dead(&mut arm, &locals);
        Some(arm)
    };
    let default = walk(high + 100_000)?;
    let negative = tests(&tree).iter().any(|t| t.0 == selector && number(&t.2).is_some_and(|k| k < 0));
    let mut cases = BTreeMap::new();
    let mut named_default = vec![];
    let values: BTreeSet<i64> = if sparse {
        bounds.iter().flat_map(|&k| [k - 1, k, k + 1]).collect()
    } else {
        ((if negative { low - 1 } else { 0 })..=high + 1).collect()
    };
    for value in values {
        let arm = walk(value)?;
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
    Some(Ladder { start, end, selector, cases, default, named_default, tree, known })
}

fn condition_at(source: &[char], clean: &[char], at: usize) -> Option<String> {
    let p = statement_if(clean, at)?;
    condition(&st(&source[p.cond.0..p.cond.1])).map(|c| c.0)
}

fn first_ladder(source: &[char], name: &[char], need_jump: bool, nth: usize) -> Option<Ladder> {
    let mut skip = nth;
    let (start, stop) = find(source, name)?;
    let clean = blank(source);
    let opening = (start..stop.min(clean.len())).find(|&i| clean[i] == '{')?;
    // a ladder that can't be read is not read in pieces
    let mut refused = 0;
    for hit in finditer(&re(r"\bif\s*\("), &clean, opening, stop) {
        let at = hit[0].unwrap();
        if at < refused {
            continue;
        }
        if clean[..at].iter().rev().collect::<String>().trim_start().starts_with("esle") {
            continue;
        }
        let mut depth = 0i64;
        let end = (at..clean.len()).find(|&i| {
            depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
            depth < 0
        })?;
        let whole = read(source, &clean, at, end, need_jump).or_else(|| {
            if !need_jump {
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
            ends.into_iter().find_map(|e| read(source, &clean, at, e, need_jump))
        });
        match whole {
            Some(l) if skip == 0 => return Some(l),
            Some(_) => {
                skip -= 1;
                refused = statement_if(&clean, at).map_or(at, |p| p.end);
            }
            None => {
                if let Some(p) = statement_if(&clean, at) {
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
    None
}

fn literal(v: i64) -> String {
    if v > 9 { format!("0x{v:X}") } else { v.to_string() }
}

/// The function with the ladder written as a `switch`; `shared` puts the tail every arm has after it.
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
        let n = common_tail(&all);
        if n == 0 {
            return None;
        }
        tail = default[default.len() - n..].to_vec();
        for c in &mut cases {
            c.1.truncate(c.1.len() - n);
        }
        default.truncate(default.len() - n);
    }
    // only locals nothing after the ladder mentions can be written away
    let later = st(&clean[ladder.end..stop.min(clean.len())]);
    let declaration = re(r"(?m)^[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let body = cs(&st(&clean[start..stop.min(clean.len())]));
    let locals: BTreeSet<String> = declaration
        .find_all(&body)
        .iter()
        .map(|m| st(&body[m[2].unwrap()..m[3].unwrap()]))
        .filter(|v| re(&format!(r"\b{v}\b")).search(&cs(&later), 0).is_none())
        .filter(|v| !tail.iter().any(|o| matches!(o, Out::Line(l) if re(&format!(r"\b{v}\b")).search(&cs(l), 0).is_some())))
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
    let mut before = source[..ladder.start].to_vec();
    let mut after = source[close_line..].to_vec();
    // a jump from elsewhere into the ladder takes the statements it would have run there
    let labels: Vec<String> = ladder.tree.labels.keys().cloned().collect();
    for label in labels {
        let jump = re(&format!(r"(?m)^([ \t]*)goto\s+{label}\s*;"));
        if jump.search(&before, 0).is_none() && jump.search(&after, 0).is_none() {
            continue;
        }
        let (b, a) = ladder.tree.labels[&label];
        let mut run = Walk { tree: &ladder.tree, selector: &ladder.selector, value: 0, steps: 0, nested: 0, changed: false }.run(b, a, ladder.known.clone())?;
        constants(&mut run, &locals);
        for part in [&mut before, &mut after] {
            while let Some(m) = jump.search(part, 0) {
                let indent = st(&part[m[2].unwrap()..m[3].unwrap()]);
                let mut copy = String::new();
                write(&run, &indent, &mut copy);
                *part = [part[..m[0].unwrap()].to_vec(), cs(copy.trim_end()), part[m[1].unwrap()..].to_vec()].concat();
            }
        }
    }
    let mut result = [before, cs(&text), after].concat();
    for v in &locals {
        let (a, b) = find(&result, name)?;
        let word = re(&format!(r"\b{v}\b"));
        if word.find_all(&blank(&result)[a..b.min(result.len())]).len() == 1 {
            let decl = re(&format!(r"\n[ \t]*(?:s8|u8|s16|u16|s32|u32|int|short|char)[ \t]+{v}[ \t]*;"));
            result = super::csource::sub(&decl, &result, &[]);
        }
    }
    Some(result)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let ladders: Vec<Ladder> = (0..LADDERS).map_while(|n| first_ladder(source, name, true, n)).collect();
    let mut found: Vec<Vec<Vec<char>>> = vec![vec![]; ladders.len()];
    for (ladder, texts) in ladders.iter().zip(&mut found) {
        for shared in [true, false] {
            for (by_value, fall) in [(true, true), (true, false), (false, false)] {
                for default_first in [false, true] {
                    let Some(mut text) = render(source, name, ladder, shared, by_value, default_first, fall) else { continue };
                    // a second selector's tree, left in an arm, needs no jump any more
                    for _ in 0..3 {
                        let Some(inner) = first_ladder(&text, name, false, 0) else { break };
                        let Some(next) = render(&text, name, &inner, true, by_value, default_first, false)
                            .or_else(|| render(&text, name, &inner, false, by_value, default_first, false))
                            .or_else(|| render(&text, name, &inner, false, by_value, false, false))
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
    fn leaves_other_code_alone() {
        assert!(run("void f(s32 x) {\n    if (x != 1) {\n        a();\n    } else {\n        b();\n    }\n}\n").is_empty());
        // a jump back would never end
        assert!(run(&DRAFT.replace("        g(v);\n", "        g(v);\n        goto block_9;\n").replace("            d();\n", "            d();\n            goto block_8;\n")).is_empty());
    }
}
