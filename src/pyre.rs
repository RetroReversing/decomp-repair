//! A Python-compatible regular-expression engine, std only: the repair modules use `re` at about 24,000 call sites, with
//! lookahead and lookbehind, named groups and backreferences, conditionals, possessive quantifiers and inline flags, which
//! no std-only substitute offers. Patterns are parsed to a tree (`Node`), compiled to a small program and run by a
//! backtracking machine with an explicit stack (no recursion per character, so a long text cannot overflow the stack).
//!
//! Semantics follow CPython's `re` (3.12) for `str` patterns: leftmost, first-alternative-wins, greedy/lazy/possessive,
//! the last iteration's capture, an iteration that matched nothing ends its loop. `tests/regex_diff.py` checks every
//! literal pattern the library uses against Python itself. Known approximation: `\d` and case folding outside ASCII.
//! `Regex::new` answers `Err` for anything it does not take; the caller then keeps Python's `re` for that pattern.

use std::cell::Cell;
use std::collections::HashMap;

/// How many backtracks one match or search may take before it gives up and answers "no match". CPython's `re` has no limit, and a
/// nested quantifier over a long function's source backtracked for minutes inside one repair (`shared_value_inline` on a
/// 329-instruction function), so the whole Rust deep search reported nothing until the app stopped it. A repair that cannot
/// decide in this many steps proposes nothing for that text; every candidate is still judged, so this costs a proposal, never
/// a wrong match. Ordinary patterns take thousands of steps.
pub const STEP_BUDGET: u64 = 5_000_000;

thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(0) };
    static LIMIT: Cell<u64> = const { Cell::new(STEP_BUDGET) };
    /// every backtrack since `Meter::start`, the most it allows, and whether a search gave up since then
    static TOTAL: Cell<u64> = const { Cell::new(0) };
    static TOTAL_LIMIT: Cell<u64> = const { Cell::new(u64::MAX) };
    /// the running search's budget: `LIMIT`, and under a `Meter` at least `PER_CHARACTER` for each character of its text
    static SEARCH: Cell<u64> = const { Cell::new(STEP_BUDGET) };
    static GAVE_UP: Cell<bool> = const { Cell::new(false) };
    /// the work done under an `Allowance`, and the most it allows (`u64::MAX`: none is living)
    static WORK: Cell<u64> = const { Cell::new(0) };
    static ALLOWED: Cell<u64> = const { Cell::new(u64::MAX) };
    /// set by giving up, so that a `catch_unwind` in between cannot make an unfinished run look finished
    static USED_UP: Cell<bool> = const { Cell::new(false) };
}

/// The most one repair module may do on one request, in work units: a start position a search tries, or a backtrack. Rules
/// have their `Meter`; modules had nothing, and on a 250,000-character source some ran for over 500 s. The app stops waiting
/// long before that, but the thread stays busy. Counted in units, so the same request gives the same answer on every machine.
pub const MODULE_ALLOWANCE: u64 = 30_000_000_000;

/// What an `Allowance` that is used up unwinds with.
pub struct UsedUp;

/// A budget for one repair module's run. Unlike a `Meter` it does not answer "no match" once it is used up, because a module
/// reads "no match" as "not there" (no write in between, no other use): it unwinds out of the whole run, so nothing built on
/// an unfinished search survives, and `within` answers `None`. A single search that spends its own budget does the same.
struct Allowance {
    work: u64,
    allowed: u64,
}

impl Drop for Allowance {
    fn drop(&mut self) {
        WORK.with(|w| w.set(w.get().saturating_add(self.work)));
        ALLOWED.with(|a| a.set(self.allowed));
    }
}

/// `run` with at most `allowed` units of work on this thread; `None` when it needed more. A `run` inside another keeps the
/// outer budget.
pub fn within<T>(allowed: u64, run: impl FnOnce() -> T) -> Option<T> {
    if ALLOWED.with(Cell::get) != u64::MAX {
        return Some(run());
    }
    let guard = Allowance { work: WORK.with(|w| w.replace(0)), allowed: ALLOWED.with(|a| a.replace(allowed)) };
    let before = USED_UP.with(|u| u.replace(false));
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    drop(guard);
    let used_up = USED_UP.with(|u| u.replace(before));
    match done {
        _ if used_up => None,
        Ok(value) => Some(value),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// Unwinds out of the running `within`, without the panic message: giving up is not a fault.
fn give_up() -> ! {
    USED_UP.with(|u| u.set(true));
    std::panic::resume_unwind(Box::new(UsedUp))
}

/// Counts `units` of work against the `Allowance` around this thread, if there is one. A module with a loop of its own that
/// searches nothing calls this too.
pub fn charge(units: u64) {
    let allowed = ALLOWED.with(Cell::get);
    if allowed == u64::MAX {
        return;
    }
    let done = WORK.with(|w| {
        let n = w.get().saturating_add(units);
        w.set(n);
        n
    });
    if done > allowed {
        give_up();
    }
}

/// A budget over many searches, for one piece of work made of them (a JSON rule on one source): each search has its own budget,
/// and nothing bounded how many of them one rule ran. While a `Meter` lives, the backtracks of every search on this thread add
/// up, and once they pass its limit every search answers "no match" at once. `gave_up` says whether that happened, or a single
/// search spent its own budget: either way a "no match" may stand for "not found yet", so what was built on the answers is no
/// longer to be trusted (a guard that asks "is there no write in between?" hears "none"). Counted in steps, so the same text
/// gives the same answer on every machine. Dropping it restores the meter around it.
pub struct Meter {
    total: u64,
    limit: u64,
    gave_up: bool,
}

impl Meter {
    pub fn start(limit: u64) -> Meter {
        Meter { total: TOTAL.with(|t| t.replace(0)), limit: TOTAL_LIMIT.with(|l| l.replace(limit)), gave_up: GAVE_UP.with(|g| g.replace(false)) }
    }

    pub fn gave_up(&self) -> bool {
        GAVE_UP.with(Cell::get)
    }

    /// Backtracks since this meter started.
    pub fn steps(&self) -> u64 {
        TOTAL.with(Cell::get)
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        TOTAL.with(|t| t.set(t.get().saturating_add(self.total)));
        TOTAL_LIMIT.with(|l| l.set(self.limit));
        GAVE_UP.with(|g| g.set(g.get() || self.gave_up));
    }
}

thread_local! {
    static GIVE_UPS: Cell<u64> = const { Cell::new(0) };
}

/// How many times anything on this thread has found its budget spent, and whether the meter's still is: an answer computed
/// while either moved may be a "no match" that stands for "not found yet", and is not one to remember.
pub fn gave_up_mark() -> (u64, bool) {
    (GIVE_UPS.with(Cell::get), TOTAL.with(Cell::get) > TOTAL_LIMIT.with(Cell::get))
}

/// Sets this thread's budget (default [`STEP_BUDGET`]) and returns the previous one. The C ABI's `dispatch` entry points raise it so
/// that a repair answers what the Python `re` answers, however long that takes within reason (service.rs, `DISPATCH_STEP_BUDGET`).
pub fn set_step_budget(steps: u64) -> u64 {
    LIMIT.with(|l| l.replace(steps))
}

/// What one search may take for each character of its text under a `Meter`: an ordinary scan of a 250,000-character source
/// backtracks some twenty times a character, so the fixed budget stopped it half way and the rule saw half a function.
pub const PER_CHARACTER: u64 = 64;

/// Starts a fresh budget for one top-level match or search of a text `length` long (nested lookaround runs share it).
fn reset_steps(length: usize) {
    STEPS.with(|s| s.set(0));
    let limit = LIMIT.with(Cell::get);
    let metered = TOTAL_LIMIT.with(Cell::get) != u64::MAX || ALLOWED.with(Cell::get) != u64::MAX;
    SEARCH.with(|l| l.set(if metered { limit.max(length as u64 * PER_CHARACTER) } else { limit }));
}

/// Counts one backtrack; true once the search's budget, or the meter's around it, is spent.
fn spent() -> bool {
    let total = TOTAL.with(|t| {
        let n = t.get().saturating_add(1);
        t.set(n);
        n > TOTAL_LIMIT.with(Cell::get)
    });
    let one = STEPS.with(|s| {
        let n = s.get() + 1;
        s.set(n);
        n > SEARCH.with(Cell::get)
    });
    if one || total {
        GAVE_UP.with(|g| g.set(true));
        GIVE_UPS.with(|n| n.set(n.get().saturating_add(1)));
    }
    if ALLOWED.with(Cell::get) != u64::MAX && TOTAL_LIMIT.with(Cell::get) == u64::MAX {
        // a module's run: the search that gives up takes the run with it
        if one {
            give_up();
        }
        charge(1);
    }
    one || total
}

/// Whether the last top-level match or search on this thread ran out of steps (and so answered "no match" early).
pub fn budget_spent() -> bool {
    STEPS.with(|s| s.get() > SEARCH.with(Cell::get)) || TOTAL.with(Cell::get) > TOTAL_LIMIT.with(Cell::get)
}

pub const IGNORECASE: u32 = 2;
pub const MULTILINE: u32 = 8;
pub const DOTALL: u32 = 16;
pub const VERBOSE: u32 = 64;
pub const ASCII: u32 = 256;

#[derive(Clone, Debug, PartialEq)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Clone, Debug, PartialEq)]
struct Class {
    negate: bool,
    items: Vec<ClassItem>,
    ci: bool,
    /// bit `c` is set when ASCII character `c` is in the class (filled in once, when the pattern is compiled)
    ascii: u128,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Empty,
    Char(char, bool),
    Any(bool),
    Class(Class),
    Bol(bool),
    Eol(bool),
    TextStart,
    TextEnd,
    WordB(bool),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, Option<usize>),
    Repeat { node: Box<Node>, min: usize, max: Option<usize>, greedy: bool, possessive: bool },
    Look { ahead: bool, neg: bool, node: Box<Node> },
    Atomic(Box<Node>),
    Backref(usize, bool),
    Cond { group: usize, yes: Box<Node>, no: Box<Node> },
    /// `(?&)`: one `&` that is C's address-of operator (`crate::address_of`), not Python syntax
    AddressOf,
}

use crate::unicode::{isdecimal as is_digit, isspace as is_space, isword as is_word, lower};

// ---------------------------------------------------------------------------------------------------- parser

struct Parser<'a> {
    p: &'a [char],
    i: usize,
    flags: u32,
    groups: usize,
    names: HashMap<String, usize>,
    group_open: Vec<bool>,
}

type PResult<T> = Result<T, String>;

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.p.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn starts(&self, s: &str) -> bool {
        let v: Vec<char> = s.chars().collect();
        self.p[self.i..].starts_with(&v)
    }
    fn ci(&self) -> bool {
        self.flags & IGNORECASE != 0
    }

    fn skip_verbose(&mut self) {
        if self.flags & VERBOSE == 0 {
            return;
        }
        loop {
            match self.peek() {
                Some(c) if is_space(c) => self.i += 1,
                Some('#') => {
                    while let Some(c) = self.peek() {
                        self.i += 1;
                        if c == '\n' {
                            break;
                        }
                    }
                }
                _ => return,
            }
        }
    }

    fn alternation(&mut self) -> PResult<Node> {
        let mut branches = vec![self.sequence()?];
        while self.eat('|') {
            branches.push(self.sequence()?);
        }
        Ok(if branches.len() == 1 { branches.pop().unwrap() } else { Node::Alt(branches) })
    }

    fn sequence(&mut self) -> PResult<Node> {
        let mut items = vec![];
        loop {
            self.skip_verbose();
            match self.peek() {
                None | Some('|') | Some(')') => break,
                _ => {}
            }
            let atom = self.atom()?;
            let atom = match atom {
                Some(a) => a,
                None => continue, // a flag group or comment
            };
            self.skip_verbose();
            let atom = self.quantifier(atom)?;
            items.push(atom);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap(),
            _ => Node::Cat(items),
        })
    }

    fn number(&mut self) -> Option<usize> {
        let s = self.i;
        while self.peek().map_or(false, |c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if s == self.i {
            None
        } else {
            self.p[s..self.i].iter().collect::<String>().parse().ok()
        }
    }

    fn quantifier(&mut self, mut atom: Node) -> PResult<Node> {
        loop {
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.i += 1;
                    (0, None)
                }
                Some('+') => {
                    self.i += 1;
                    (1, None)
                }
                Some('?') => {
                    self.i += 1;
                    (0, Some(1))
                }
                Some('{') => {
                    let save = self.i;
                    self.i += 1;
                    let lo = self.number();
                    let (min, max) = if self.eat(',') {
                        let hi = self.number();
                        (lo.unwrap_or(0), hi)
                    } else if let Some(l) = lo {
                        (l, Some(l))
                    } else {
                        self.i = save;
                        return Ok(atom);
                    };
                    if lo.is_none() && max.is_none() && self.p.get(save + 1) != Some(&',') {
                        self.i = save;
                        return Ok(atom);
                    }
                    if !self.eat('}') {
                        self.i = save;
                        return Ok(atom);
                    }
                    if let Some(m) = max {
                        if m < min {
                            return Err("min repeat greater than max repeat".into());
                        }
                    }
                    (min, max)
                }
                _ => return Ok(atom),
            };
            if matches!(atom, Node::Bol(_) | Node::Eol(_) | Node::TextStart | Node::TextEnd | Node::WordB(_) | Node::Look { .. }) && false {
                return Err("nothing to repeat".into());
            }
            let (greedy, possessive) = if self.eat('?') {
                (false, false)
            } else if self.eat('+') {
                (true, true)
            } else {
                (true, false)
            };
            atom = Node::Repeat { node: Box::new(atom), min, max, greedy, possessive };
            // a second quantifier directly after is "multiple repeat" in Python
            self.skip_verbose();
            if matches!(self.peek(), Some('*') | Some('+') | Some('?')) {
                return Err("multiple repeat".into());
            }
        }
    }

    fn atom(&mut self) -> PResult<Option<Node>> {
        let c = self.peek().ok_or("unexpected end of pattern")?;
        self.i += 1;
        Ok(Some(match c {
            '.' => Node::Any(self.flags & DOTALL != 0),
            '^' => Node::Bol(self.flags & MULTILINE != 0),
            '$' => Node::Eol(self.flags & MULTILINE != 0),
            '[' => Node::Class(self.class()?),
            '(' => return self.group(),
            '*' | '+' | '?' => return Err("nothing to repeat".into()),
            '\\' => self.escape(false)?,
            c => Node::Char(c, self.ci()),
        }))
    }

    fn group(&mut self) -> PResult<Option<Node>> {
        if self.eat('?') {
            let c = self.peek().ok_or("unexpected end of pattern")?;
            self.i += 1;
            match c {
                '&' => {
                    self.close()?;
                    Ok(Some(Node::AddressOf))
                }
                ':' => {
                    let n = self.alternation()?;
                    self.close()?;
                    Ok(Some(Node::Group(Box::new(n), None)))
                }
                '#' => {
                    while let Some(c) = self.peek() {
                        self.i += 1;
                        if c == ')' {
                            return Ok(None);
                        }
                    }
                    Err("missing ), unterminated comment".into())
                }
                '=' | '!' => {
                    let n = self.alternation()?;
                    self.close()?;
                    Ok(Some(Node::Look { ahead: true, neg: c == '!', node: Box::new(n) }))
                }
                '>' => {
                    let n = self.alternation()?;
                    self.close()?;
                    Ok(Some(Node::Atomic(Box::new(n))))
                }
                '<' => {
                    let neg = match self.peek() {
                        Some('=') => false,
                        Some('!') => true,
                        other => return Err(format!("unknown extension ?<{}", other.map_or(String::new(), |c| c.to_string()))),
                    };
                    self.i += 1;
                    let n = self.alternation()?;
                    self.close()?;
                    Ok(Some(Node::Look { ahead: false, neg, node: Box::new(n) }))
                }
                'P' => {
                    if self.eat('<') {
                        let name = self.name('>')?;
                        // why: Python wants an identifier (`(?P<1x>a)` is refused)
                        let ident = name.chars().next().map_or(false, |c| c == '_' || c.is_alphabetic()) && name.chars().all(|c| c == '_' || c.is_alphanumeric());
                        if !ident {
                            return Err(if name.is_empty() { "missing group name".to_string() } else { format!("bad character in group name '{name}'") });
                        }
                        if let Some(first) = self.names.get(&name) {
                            return Err(format!("redefinition of group name '{name}' as group {}; was group {first}", self.groups + 1));
                        }
                        self.groups += 1;
                        let idx = self.groups;
                        self.names.insert(name, idx);
                        self.group_open.push(true);
                        let n = self.alternation()?;
                        self.close()?;
                        self.group_open[idx - 1] = false;
                        Ok(Some(Node::Group(Box::new(n), Some(idx))))
                    } else if self.eat('=') {
                        let name = self.name(')')?;
                        let idx = *self.names.get(&name).ok_or_else(|| format!("unknown group name '{name}'"))?;
                        if self.group_open[idx - 1] {
                            return Err("cannot refer to an open group".into());
                        }
                        Ok(Some(Node::Backref(idx, self.ci())))
                    } else {
                        Err("unknown extension ?P".into())
                    }
                }
                '(' => {
                    let name = self.name(')')?;
                    let group = if let Ok(n) = name.parse::<usize>() {
                        n
                    } else {
                        *self.names.get(&name).ok_or_else(|| format!("unknown group name '{name}'"))?
                    };
                    let yes = self.sequence()?;
                    let no = if self.eat('|') { self.sequence()? } else { Node::Empty };
                    if self.peek() == Some('|') {
                        return Err("conditional backref with more than two branches".into());
                    }
                    self.close()?;
                    Ok(Some(Node::Cond { group, yes: Box::new(yes), no: Box::new(no) }))
                }
                _ => {
                    self.i -= 1;
                    self.flag_group()
                }
            }
        } else {
            self.groups += 1;
            let idx = self.groups;
            self.group_open.push(true);
            let n = self.alternation()?;
            self.close()?;
            self.group_open[idx - 1] = false;
            Ok(Some(Node::Group(Box::new(n), Some(idx))))
        }
    }

    fn close(&mut self) -> PResult<()> {
        if self.eat(')') {
            Ok(())
        } else {
            Err("missing ), unterminated subpattern".into())
        }
    }

    fn name(&mut self, end: char) -> PResult<String> {
        let s = self.i;
        while let Some(c) = self.peek() {
            if c == end {
                let n: String = self.p[s..self.i].iter().collect();
                self.i += 1;
                return Ok(n);
            }
            self.i += 1;
        }
        Err(format!("missing {end}, unterminated name"))
    }

    /// `(?imsx-imsx)` for the rest of the enclosing group, or `(?imsx-imsx:...)` for a scope.
    fn flag_group(&mut self) -> PResult<Option<Node>> {
        let (mut on, mut off, mut neg) = (0u32, 0u32, false);
        loop {
            let c = self.peek().ok_or("missing -, : or )")?;
            self.i += 1;
            let bit = match c {
                'i' => IGNORECASE,
                'm' => MULTILINE,
                's' => DOTALL,
                'x' => VERBOSE,
                'a' => ASCII,
                'u' | 'L' => 0,
                '-' if !neg => {
                    neg = true;
                    continue;
                }
                ':' | ')' => {
                    let saved = self.flags;
                    let new = (self.flags | on) & !off;
                    if c == ')' {
                        self.flags = new; // to the end of the enclosing group: the caller restores it at `)`
                        return Ok(None);
                    }
                    self.flags = new;
                    let n = self.alternation()?;
                    self.close()?;
                    self.flags = saved;
                    return Ok(Some(Node::Group(Box::new(n), None)));
                }
                _ => return Err("unknown flag".into()),
            };
            if neg {
                off |= bit;
            } else {
                on |= bit;
            }
        }
    }

    fn class(&mut self) -> PResult<Class> {
        let negate = self.eat('^');
        let mut items = vec![];
        let mut first = true;
        loop {
            let c = self.peek().ok_or("unterminated character set")?;
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' { self.class_escape()? } else { Left::Char(c) };
            let lo = match lo {
                Left::Item(it) => {
                    items.push(it);
                    continue;
                }
                Left::Char(ch) => ch,
            };
            if self.peek() == Some('-') && self.p.get(self.i + 1).map_or(false, |&n| n != ']') {
                self.i += 1;
                let h = self.peek().ok_or("unterminated character set")?;
                self.i += 1;
                let hi = if h == '\\' { self.class_escape()? } else { Left::Char(h) };
                match hi {
                    Left::Char(hc) => {
                        if hc < lo {
                            return Err(format!("bad character range {lo}-{hc}"));
                        }
                        items.push(ClassItem::Range(lo, hc));
                    }
                    Left::Item(_) => return Err("bad character range".into()),
                }
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Class { negate, items, ci: self.ci(), ascii: 0 })
    }

    fn class_escape(&mut self) -> PResult<Left> {
        let c = self.peek().ok_or("bad escape (end of pattern)")?;
        self.i += 1;
        Ok(match c {
            'd' => Left::Item(ClassItem::Digit(true)),
            'D' => Left::Item(ClassItem::Digit(false)),
            'w' => Left::Item(ClassItem::Word(true)),
            'W' => Left::Item(ClassItem::Word(false)),
            's' => Left::Item(ClassItem::Space(true)),
            'S' => Left::Item(ClassItem::Space(false)),
            'b' => Left::Char('\x08'),
            _ => Left::Char(self.simple_escape(c)?),
        })
    }

    fn hex(&mut self, n: usize) -> PResult<char> {
        let s: String = self.p[self.i..(self.i + n).min(self.p.len())].iter().collect();
        if s.len() != n {
            return Err("incomplete escape".into());
        }
        self.i += n;
        u32::from_str_radix(&s, 16).ok().and_then(char::from_u32).ok_or_else(|| "bad escape".to_string())
    }

    /// The escapes that stand for one character, outside and inside classes (`c` already consumed).
    fn simple_escape(&mut self, c: char) -> PResult<char> {
        Ok(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\x0c',
            'v' => '\x0b',
            'a' => '\x07',
            '0' => {
                let mut v = 0u32;
                let mut k = 0;
                while k < 2 && self.peek().map_or(false, |d| ('0'..='7').contains(&d)) {
                    v = v * 8 + self.peek().unwrap().to_digit(8).unwrap();
                    self.i += 1;
                    k += 1;
                }
                char::from_u32(v).unwrap()
            }
            'x' => self.hex(2)?,
            'u' => self.hex(4)?,
            'U' => self.hex(8)?,
            c if c.is_ascii_alphanumeric() => return Err(format!("bad escape \\{c}")),
            c => c,
        })
    }

    fn escape(&mut self, _in_class: bool) -> PResult<Node> {
        let c = self.peek().ok_or("bad escape (end of pattern)")?;
        self.i += 1;
        let cls = |it| Node::Class(Class { negate: false, items: vec![it], ci: false, ascii: 0 });
        Ok(match c {
            'd' => cls(ClassItem::Digit(true)),
            'D' => cls(ClassItem::Digit(false)),
            'w' => cls(ClassItem::Word(true)),
            'W' => cls(ClassItem::Word(false)),
            's' => cls(ClassItem::Space(true)),
            'S' => cls(ClassItem::Space(false)),
            'b' => Node::WordB(true),
            'B' => Node::WordB(false),
            'A' => Node::TextStart,
            'Z' => Node::TextEnd,
            '1'..='9' => {
                let mut n = c.to_digit(10).unwrap() as usize;
                if self.peek().map_or(false, |d| d.is_ascii_digit()) {
                    // two digits: a group number, unless it reads as octal (three octal digits)
                    let d = self.peek().unwrap();
                    if ('0'..='7').contains(&c) && ('0'..='7').contains(&d) && self.p.get(self.i + 1).map_or(false, |&e| ('0'..='7').contains(&e)) {
                        let v = self.p[self.i - 1..self.i + 2].iter().collect::<String>();
                        self.i += 2;
                        return Ok(Node::Char(char::from_u32(u32::from_str_radix(&v, 8).unwrap()).unwrap(), self.ci()));
                    }
                    n = n * 10 + d.to_digit(10).unwrap() as usize;
                    self.i += 1;
                }
                if n > self.groups {
                    return Err(format!("invalid group reference {n}"));
                }
                if self.group_open[n - 1] {
                    return Err("cannot refer to an open group".into());
                }
                Node::Backref(n, self.ci())
            }
            c => Node::Char(self.simple_escape(c)?, self.ci()),
        })
    }
}

enum Left {
    Char(char),
    Item(ClassItem),
}

// ---------------------------------------------------------------------------------------------------- program

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    CharI(char),
    Any,
    AnyNl,
    Class(usize),
    Split(usize, usize), // try .0 first, then .1
    Jmp(usize),
    Save(usize),
    Bol,
    BolM,
    Eol,
    EolM,
    TextStart,
    TextEnd,
    WordB,
    NotWordB,
    Backref(usize, bool),
    /// a sub-run (lookaround, atomic group) whose body is `pc+1 ..= end - 1` (ending in `Match`), continuing at `end`
    Look { ahead: bool, neg: bool, width: usize, end: usize },
    Atomic { end: usize },
    CondGroup { group: usize, no: usize },
    AddressOf,
    /// remember the position at the start of a loop iteration in register `reg`
    Mark(usize),
    /// at the end of a loop iteration: when nothing was consumed, leave the loop (to `exit`) instead of going round
    NoProgress { reg: usize, exit: usize },
    /// greedy loop over one-character `inner`: min..=max copies, backing off one at a time
    SimpleStar { inner: Box<Inst>, min: usize, max: usize, greedy: bool },
    Match,
}

struct Compiler {
    prog: Vec<Inst>,
    classes: Vec<Class>,
    regs: usize,
}

fn single_width(n: &Node) -> Option<Inst> {
    match n {
        Node::Char(c, false) => Some(Inst::Char(*c)),
        Node::Char(c, true) => Some(Inst::CharI(lower(*c))),
        Node::Any(false) => Some(Inst::Any),
        Node::Any(true) => Some(Inst::AnyNl),
        Node::Group(inner, None) => single_width(inner),
        _ => None,
    }
}

fn width(n: &Node) -> Option<usize> {
    Some(match n {
        Node::Empty | Node::Bol(_) | Node::Eol(_) | Node::TextStart | Node::TextEnd | Node::WordB(_) | Node::Look { .. } => 0,
        Node::Char(..) | Node::Any(_) | Node::Class(_) | Node::AddressOf => 1,
        Node::Cat(v) => v.iter().map(width).sum::<Option<usize>>()?,
        Node::Alt(v) => {
            let w = width(&v[0])?;
            if v.iter().any(|x| width(x) != Some(w)) {
                return None;
            }
            w
        }
        Node::Group(n, _) | Node::Atomic(n) => width(n)?,
        Node::Repeat { node, min, max, .. } => {
            if Some(*min) != *max {
                return None;
            }
            width(node)? * min
        }
        Node::Backref(..) | Node::Cond { .. } => return None,
    })
}

impl Compiler {
    fn emit(&mut self, i: Inst) -> usize {
        self.prog.push(i);
        self.prog.len() - 1
    }

    fn node(&mut self, n: &Node) -> Result<(), String> {
        match n {
            Node::Empty => {}
            Node::AddressOf => {
                self.emit(Inst::AddressOf);
            }
            Node::Char(c, false) => {
                self.emit(Inst::Char(*c));
            }
            Node::Char(c, true) => {
                self.emit(Inst::CharI(lower(*c)));
            }
            Node::Any(false) => {
                self.emit(Inst::Any);
            }
            Node::Any(true) => {
                self.emit(Inst::AnyNl);
            }
            Node::Class(c) => {
                self.classes.push(c.clone());
                let k = self.classes.len() - 1;
                self.emit(Inst::Class(k));
            }
            Node::Bol(m) => {
                self.emit(if *m { Inst::BolM } else { Inst::Bol });
            }
            Node::Eol(m) => {
                self.emit(if *m { Inst::EolM } else { Inst::Eol });
            }
            Node::TextStart => {
                self.emit(Inst::TextStart);
            }
            Node::TextEnd => {
                self.emit(Inst::TextEnd);
            }
            Node::WordB(b) => {
                self.emit(if *b { Inst::WordB } else { Inst::NotWordB });
            }
            Node::Cat(v) => {
                for x in v {
                    self.node(x)?;
                }
            }
            Node::Alt(v) => {
                let mut jumps = vec![];
                for (k, x) in v.iter().enumerate() {
                    if k + 1 < v.len() {
                        let split = self.emit(Inst::Split(0, 0));
                        self.node(x)?;
                        jumps.push(self.emit(Inst::Jmp(0)));
                        let next = self.prog.len();
                        self.prog[split] = Inst::Split(split + 1, next);
                    } else {
                        self.node(x)?;
                    }
                }
                let end = self.prog.len();
                for j in jumps {
                    self.prog[j] = Inst::Jmp(end);
                }
            }
            Node::Group(x, None) => self.node(x)?,
            Node::Group(x, Some(k)) => {
                self.emit(Inst::Save(2 * k));
                self.node(x)?;
                self.emit(Inst::Save(2 * k + 1));
            }
            Node::Repeat { node, min, max, greedy, possessive } => {
                if *possessive {
                    let inner = Node::Repeat { node: node.clone(), min: *min, max: *max, greedy: true, possessive: false };
                    return self.node(&Node::Atomic(Box::new(inner)));
                }
                self.repeat(node, *min, *max, *greedy)?;
            }
            Node::Look { ahead, neg, node } => {
                let w = if *ahead { 0 } else { width(node).ok_or("look-behind requires fixed-width pattern")? };
                let at = self.emit(Inst::Match);
                self.node(node)?;
                self.emit(Inst::Match);
                let end = self.prog.len();
                self.prog[at] = Inst::Look { ahead: *ahead, neg: *neg, width: w, end };
            }
            Node::Atomic(node) => {
                let at = self.emit(Inst::Match);
                self.node(node)?;
                self.emit(Inst::Match);
                let end = self.prog.len();
                self.prog[at] = Inst::Atomic { end };
            }
            Node::Backref(k, ci) => {
                self.emit(Inst::Backref(*k, *ci));
            }
            Node::Cond { group, yes, no } => {
                let c = self.emit(Inst::CondGroup { group: *group, no: 0 });
                self.node(yes)?;
                let j = self.emit(Inst::Jmp(0));
                let no_at = self.prog.len();
                self.node(no)?;
                let end = self.prog.len();
                self.prog[c] = Inst::CondGroup { group: *group, no: no_at };
                self.prog[j] = Inst::Jmp(end);
            }
        }
        Ok(())
    }

    fn repeat(&mut self, node: &Node, min: usize, max: Option<usize>, greedy: bool) -> Result<(), String> {
        if let Some(inner) = single_width(node) {
            self.emit(Inst::SimpleStar { inner: Box::new(inner), min, max: max.unwrap_or(usize::MAX), greedy });
            return Ok(());
        }
        if let Some(c) = max {
            if c > 200 || min > 200 {
                return Err("repeat count too large for the unrolled program".into());
            }
        }
        if min > 200 {
            return Err("repeat count too large".into());
        }
        for _ in 0..min {
            self.node(node)?;
        }
        match max {
            None => {
                // x* : L: split(body, exit); body; noprogress; jmp L
                let reg = self.regs;
                self.regs += 1;
                let l = self.emit(Inst::Split(0, 0));
                self.emit(Inst::Mark(reg));
                self.node(node)?;
                let np = self.emit(Inst::NoProgress { reg, exit: 0 });
                self.emit(Inst::Jmp(l));
                let exit = self.prog.len();
                self.prog[np] = Inst::NoProgress { reg, exit };
                self.prog[l] = if greedy { Inst::Split(l + 1, exit) } else { Inst::Split(exit, l + 1) };
            }
            Some(m) => {
                // (x(x(x)?)?)? for the remaining m - min copies
                let extra = m - min;
                let mut splits = vec![];
                for _ in 0..extra {
                    let s = self.emit(Inst::Split(0, 0));
                    splits.push(s);
                    self.node(node)?;
                }
                let exit = self.prog.len();
                for s in splits {
                    self.prog[s] = if greedy { Inst::Split(s + 1, exit) } else { Inst::Split(exit, s + 1) };
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------------- machine

pub struct RegexData {
    prog: Vec<Inst>,
    classes: Vec<Class>,
    pub groups: usize,
    pub names: HashMap<String, usize>,
    regs: usize,
    /// the characters a match can begin with, when the pattern cannot match the empty string (see `first_set`)
    first: Option<FirstSet>,
    /// for a pattern that must end where the text does: every character a match can consume (see `tail_set`)
    tail: Option<FirstSet>,
    /// a pattern the repairs use everywhere that a hand-written scanner answers exactly (see `Shape`)
    shape: Option<Shape>,
    /// text that every match reads at or after where it starts (see `required`): without it there is nothing to search for
    needed: Vec<Vec<char>>,
}

/// Writes a run of the same optional part, `(?:X)?(?:X)?(?:X)?`, as `(?:X(?:X(?:X)?)?)?`. Both take the same text and try
/// the counts in the same order, but the run as written also tries every way of choosing which of its parts take the `k`
/// copies there are: a rule that allows twenty statements this way spent its whole budget where five stood and the line
/// after them did not fit. Only for parts that capture nothing, where those ways cannot be told apart.
fn nest_optionals(node: &mut Node) {
    fn captures(node: &Node) -> bool {
        match node {
            Node::Group(inner, index) => index.is_some() || captures(inner),
            Node::Cat(parts) | Node::Alt(parts) => parts.iter().any(captures),
            Node::Repeat { node, .. } | Node::Look { node, .. } | Node::Atomic(node) => captures(node),
            Node::Cond { yes, no, .. } => captures(yes) || captures(no),
            _ => false,
        }
    }
    fn optional(node: &Node) -> bool {
        matches!(node, Node::Repeat { node, min: 0, max: Some(1), greedy: true, possessive: false } if !captures(node))
    }
    match node {
        Node::Cat(parts) => {
            parts.iter_mut().for_each(nest_optionals);
            let mut out: Vec<Node> = Vec::with_capacity(parts.len());
            let mut rest = std::mem::take(parts).into_iter().peekable();
            while let Some(first) = rest.next() {
                let mut copies = 1;
                if optional(&first) {
                    while rest.next_if_eq(&first).is_some() {
                        copies += 1;
                    }
                }
                let mut nested = first.clone();
                let Node::Repeat { node: part, .. } = first else {
                    out.push(nested);
                    continue;
                };
                for _ in 1..copies {
                    nested = Node::Repeat { node: Box::new(Node::Cat(vec![(*part).clone(), nested])), min: 0, max: Some(1), greedy: true, possessive: false };
                }
                out.push(nested);
            }
            *parts = out;
        }
        Node::Alt(parts) => parts.iter_mut().for_each(nest_optionals),
        Node::Group(inner, _) | Node::Atomic(inner) => nest_optionals(inner),
        Node::Repeat { node, .. } | Node::Look { node, .. } => nest_optionals(node),
        Node::Cond { yes, no, .. } => {
            nest_optionals(yes);
            nest_optionals(no);
        }
        _ => {}
    }
}

/// How many of a pattern's required texts a search looks for, the longest first.
const NEEDED: usize = 3;

/// The literals every match of `node` reads at or after its start: runs of plain characters outside alternatives, optional
/// parts, conditionals, lookbehinds and negative lookarounds. A rule pattern that starts at every line and then scans on
/// (`[\s\S]*?`) spent its whole step budget on a function that lacks a word it needs, and then made no child at all.
fn needed(node: &Node) -> Vec<Vec<char>> {
    fn flush(run: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
        if !run.is_empty() {
            out.push(std::mem::take(run));
        }
    }
    fn walk(node: &Node, run: &mut Vec<char>, out: &mut Vec<Vec<char>>) {
        match node {
            Node::Char(c, false) => run.push(*c),
            Node::Cat(parts) => parts.iter().for_each(|part| walk(part, run, out)),
            // a group matches where it stands, so the literals around it and its own join up
            Node::Group(inner, _) => walk(inner, run, out),
            Node::Empty => {}
            Node::Repeat { node, min, .. } => {
                flush(run, out);
                if *min > 0 {
                    walk(node, run, out);
                    flush(run, out);
                }
            }
            Node::Atomic(inner) | Node::Look { ahead: true, neg: false, node: inner } => {
                flush(run, out);
                walk(inner, run, out);
                flush(run, out);
            }
            _ => flush(run, out),
        }
    }
    let (mut run, mut out) = (vec![], vec![]);
    walk(node, &mut run, &mut out);
    flush(&mut run, &mut out);
    // one plain character other than a letter or digit (`{`, `;`, `=`) is in every body: not worth a scan
    out.retain(|text: &Vec<char>| text.len() > 1);
    out.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    out.dedup();
    out.truncate(NEEDED);
    out
}

/// The last start of `needle` in `t` at or after `from`.
fn last_from(t: &[char], from: usize, needle: &[char]) -> Option<usize> {
    let last = t.len().checked_sub(needle.len())?;
    let first = needle[0];
    (from..=last).rev().find(|&at| t[at] == first && t[at..at + needle.len()] == *needle)
}

/// Patterns hundreds of repairs run over whole functions, answered by a scanner instead of the backtracking machine. Each scanner
/// gives exactly the spans the pattern would (leftmost start, the same greedy extent), checked against the machine in the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `[A-Za-z_]\w*`
    Ident,
    /// `\b[A-Za-z_]\w*\b`
    Word,
    /// `[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*`: an operand with its members and subscripts
    Chain,
    /// `/\*.*?\*/`, a comment (`true`: with DOTALL, so it may span lines)
    Comment(bool),
    /// `[(\[{)\]};]`
    Punct,
    /// `(?<![\w.>])([A-Za-z_]\w*)\s*\(`: a call's name (group 1) and its opening parenthesis
    Call,
}

impl Shape {
    fn of(pattern: &[char], flags: u32) -> Option<Shape> {
        // IGNORECASE and ASCII change what `[A-Za-z_]` and `\w` match, VERBOSE how the text reads; MULTILINE does not matter to
        // these patterns, DOTALL only to the comment.
        if flags & (IGNORECASE | ASCII | VERBOSE) != 0 {
            return None;
        }
        let text: String = pattern.iter().collect();
        match text.as_str() {
            r"[A-Za-z_]\w*" => Some(Shape::Ident),
            r"\b[A-Za-z_]\w*\b" => Some(Shape::Word),
            r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*" => Some(Shape::Chain),
            r"/\*.*?\*/" => Some(Shape::Comment(flags & DOTALL != 0)),
            r"[(\[{)\]};]" => Some(Shape::Punct),
            r"(?<![\w.>])([A-Za-z_]\w*)\s*\(" => Some(Shape::Call),
            _ => None,
        }
    }

    /// The captures of this shape's match starting exactly at `i`, if one does.
    fn at(self, t: &[char], i: usize) -> Option<Vec<Option<usize>>> {
        let ident = |i: usize| -> Option<usize> {
            if i < t.len() && (t[i].is_ascii_alphabetic() || t[i] == '_') {
                let mut j = i + 1;
                while j < t.len() && is_word(t[j]) {
                    j += 1;
                }
                Some(j)
            } else {
                None
            }
        };
        let span = |end: usize| Some(vec![Some(i), Some(end)]);
        match self {
            Shape::Ident => span(ident(i)?),
            // the word ends where `\w*` stops, which is always a boundary; the start needs one before it
            Shape::Word => {
                if i > 0 && is_word(t[i - 1]) {
                    return None;
                }
                span(ident(i)?)
            }
            Shape::Punct => {
                if i < t.len() && matches!(t[i], '(' | '[' | '{' | ')' | ']' | '}' | ';') {
                    span(i + 1)
                } else {
                    None
                }
            }
            Shape::Comment(dotall) => {
                if !(i + 1 < t.len() && t[i] == '/' && t[i + 1] == '*') {
                    return None;
                }
                let mut k = i + 2;
                while k + 1 < t.len() {
                    if t[k] == '*' && t[k + 1] == '/' {
                        return span(k + 2);
                    }
                    if t[k] == '\n' && !dotall {
                        return None;
                    }
                    k += 1;
                }
                None
            }
            Shape::Call => {
                if i > 0 && (is_word(t[i - 1]) || t[i - 1] == '.' || t[i - 1] == '>') {
                    return None;
                }
                // `\w*` gives nothing back: a shorter name is followed by a word character, never by `\s*(`
                let j = ident(i)?;
                let mut k = j;
                while k < t.len() && is_space(t[k]) {
                    k += 1;
                }
                if k < t.len() && t[k] == '(' {
                    Some(vec![Some(i), Some(k + 1), Some(i), Some(j)])
                } else {
                    None
                }
            }
            Shape::Chain => {
                let mut j = ident(i)?;
                // `(?:...)*` with nothing after it: each repetition is tried greedily and a failed one leaves the match where it was.
                loop {
                    let mut k = j;
                    while k < t.len() && is_space(t[k]) {
                        k += 1;
                    }
                    if k < t.len() && t[k] == '.' || k + 1 < t.len() && t[k] == '-' && t[k + 1] == '>' {
                        k += if t[k] == '.' { 1 } else { 2 };
                        while k < t.len() && is_space(t[k]) {
                            k += 1;
                        }
                        match ident(k) {
                            Some(e) => {
                                j = e;
                                continue;
                            }
                            None => return span(j),
                        }
                    }
                    if k < t.len() && t[k] == '[' {
                        let mut m = k + 1;
                        while m < t.len() && t[m] != '[' && t[m] != ']' {
                            m += 1;
                        }
                        if m < t.len() && t[m] == ']' {
                            j = m + 1;
                            continue;
                        }
                    }
                    return span(j);
                }
            }
        }
    }
}

/// ASCII characters a match can start with (bit per code point), and whether a non-ASCII character might.
#[derive(Clone, Copy)]
struct FirstSet {
    ascii: u128,
    other: bool,
}

impl FirstSet {
    #[inline]
    fn has(&self, c: char) -> bool {
        if (c as u32) < 128 {
            (self.ascii >> (c as u32)) & 1 == 1
        } else {
            self.other
        }
    }
}

#[derive(Clone, Copy)]
enum Frame {
    Branch(usize, usize),
    /// the position range left to try for a one-character loop: continue at `pc` with each position in `lo..=hi` (greedy: hi down)
    Range { pc: usize, lo: usize, hi: usize, down: bool },
    Cap(usize, Option<usize>),
    Reg(usize, usize),
}


/// After a sub-run that matched, drop its alternatives (a lookaround or atomic group is not backtracked into) but keep the
/// capture-restore frames, in order, so an outer backtrack still undoes the captures it set. A lookaround's register changes
/// are reverted (`undo_regs`); an atomic group's stay, as they always have.
fn keep_captures(stack: &mut Vec<Frame>, mark: usize, regs: &mut [usize], undo_regs: bool) {
    if undo_regs {
        for i in (mark..stack.len()).rev() {
            if let Frame::Reg(r, old) = stack[i] {
                regs[r] = old;
            }
        }
    }
    let mut w = mark;
    for r in mark..stack.len() {
        if matches!(stack[r], Frame::Cap(..)) {
            stack.swap(w, r);
            w += 1;
        }
    }
    stack.truncate(w);
}

/// Pop every frame above `mark`, restoring the captures and registers they saved.
fn undo_to(stack: &mut Vec<Frame>, mark: usize, caps: &mut [Option<usize>], regs: &mut [usize]) {
    while stack.len() > mark {
        match stack.pop().unwrap() {
            Frame::Cap(slot, old) => caps[slot] = old,
            Frame::Reg(r, old) => regs[r] = old,
            _ => {}
        }
    }
}

/// A compiled pattern. Cloning is a reference-count bump, so compiled patterns can be cached and shared (see `modules::rx`).
#[derive(Clone)]
pub struct Regex(std::sync::Arc<RegexData>);

impl std::ops::Deref for Regex {
    type Target = RegexData;
    fn deref(&self) -> &RegexData {
        &self.0
    }
}

impl Regex {
    pub fn new(pattern: &[char], flags: u32) -> Result<Regex, String> {
        RegexData::compile(pattern, flags).map(|d| Regex(std::sync::Arc::new(d)))
    }
}

impl RegexData {
    pub fn compile(pattern: &[char], flags: u32) -> Result<RegexData, String> {
        let mut p = Parser { p: pattern, i: 0, flags, groups: 0, names: HashMap::new(), group_open: vec![] };
        let mut node = p.alternation()?;
        nest_optionals(&mut node);
        if p.i < pattern.len() {
            return Err("unbalanced parenthesis".into());
        }
        let _ = flags;
        // conditionals may name a group that only exists later; check the numbers
        let mut c = Compiler { prog: vec![], classes: vec![], regs: 0 };
        c.emit(Inst::Save(0));
        c.node(&node)?;
        c.emit(Inst::Save(1));
        c.emit(Inst::Match);
        let mut data = RegexData { prog: c.prog, classes: c.classes, groups: p.groups, names: p.names, regs: c.regs, first: None, tail: None, shape: Shape::of(pattern, flags), needed: needed(&node) };
        for k in 0..data.classes.len() {
            let bits = data.ascii_bits(k);
            data.classes[k].ascii = bits;
        }
        data.first = data.first_set();
        data.tail = data.tail_set(&node);
        Ok(data)
    }

    /// The characters a match of a pattern ending in `$` or `\Z` can consume. A match then lies within the longest end of the
    /// text made of them, and a search need not try anything before it: modules ask `else\s*$` of all the text before each
    /// use of a name, which scanned a large function once for every one. `None` for any other pattern.
    fn tail_set(&self, node: &Node) -> Option<FirstSet> {
        let Node::Cat(parts) = node else { return None };
        if !matches!(parts.last(), Some(Node::Eol(false) | Node::TextEnd)) {
            return None;
        }
        let mut set = FirstSet { ascii: 0, other: false };
        for inst in &self.prog {
            match inst {
                Inst::Backref(..) => return None,
                Inst::AddressOf => set.ascii |= 1u128 << ('&' as u32),
                Inst::SimpleStar { inner, .. } => {
                    if !self.add_first(inner, &mut set) {
                        return None;
                    }
                }
                other => {
                    self.add_first(other, &mut set);
                }
            }
        }
        Some(set)
    }

    /// The first position a match of an end-anchored pattern can start at.
    fn tail_start(&self, tail: &FirstSet, t: &[char]) -> usize {
        let walk = |end: usize| (0..end).rev().find(|&i| !tail.has(t[i])).map_or(0, |i| i + 1);
        let mut start = walk(t.len());
        // `$` also stands before a last newline, which the match then need not hold
        if t.last() == Some(&'\n') {
            start = start.min(walk(t.len() - 1));
        }
        start
    }

    /// The set of characters a match can begin with, found by following the program from its first instruction through
    /// everything that consumes nothing. `None` (no filtering) when the pattern can match the empty string, or uses a
    /// construct this does not follow. A superset is fine: it only decides which start positions are worth trying.
    fn first_set(&self) -> Option<FirstSet> {
        let mut set = FirstSet { ascii: 0, other: false };
        let mut seen = vec![false; self.prog.len()];
        let mut todo = vec![1usize];
        while let Some(pc) = todo.pop() {
            if pc >= self.prog.len() || seen[pc] {
                continue;
            }
            seen[pc] = true;
            match &self.prog[pc] {
                Inst::Match => return None, // can match nothing at all
                Inst::Split(a, b) => {
                    todo.push(*a);
                    todo.push(*b);
                }
                Inst::Jmp(a) => todo.push(*a),
                Inst::Save(_) | Inst::Mark(_) | Inst::Bol | Inst::BolM | Inst::Eol | Inst::EolM | Inst::TextStart
                | Inst::TextEnd | Inst::WordB | Inst::NotWordB => todo.push(pc + 1),
                Inst::Look { end, .. } => todo.push(*end), // zero width: the main path goes on at `end`
                Inst::NoProgress { exit, .. } => {
                    todo.push(pc + 1);
                    todo.push(*exit);
                }
                Inst::Backref(..) | Inst::Atomic { .. } | Inst::CondGroup { .. } => return None,
                Inst::SimpleStar { inner, min, .. } => {
                    if !self.add_first(inner, &mut set) {
                        return None;
                    }
                    if *min == 0 {
                        todo.push(pc + 1);
                    }
                }
                one => {
                    if !self.add_first(one, &mut set) {
                        return None;
                    }
                }
            }
        }
        Some(set)
    }

    /// Add the characters a one-character instruction can match to `set`; false for anything else.
    fn add_first(&self, inst: &Inst, set: &mut FirstSet) -> bool {
        match inst {
            Inst::Char(x) => {
                if (*x as u32) < 128 {
                    set.ascii |= 1u128 << (*x as u32);
                } else {
                    set.other = true;
                }
            }
            Inst::CharI(x) => {
                // `lower(c) == x`: the ASCII letter in both cases, and non-ASCII characters (the Kelvin sign lowers to `k`)
                if (*x as u32) < 128 {
                    set.ascii |= 1u128 << (*x as u32);
                    set.ascii |= 1u128 << (x.to_ascii_uppercase() as u32);
                }
                set.other = true;
            }
            Inst::Any => {
                set.ascii |= !(1u128 << ('\n' as u32));
                set.other = true;
            }
            Inst::AnyNl => {
                set.ascii = u128::MAX;
                set.other = true;
            }
            Inst::Class(k) => {
                set.ascii |= self.classes[*k].ascii;
                set.other = true;
            }
            _ => return false,
        }
        true
    }

    #[inline]
    fn class_has(&self, k: usize, c: char) -> bool {
        if (c as u32) < 128 {
            return (self.classes[k].ascii >> (c as u32)) & 1 == 1;
        }
        self.class_has_slow(k, c)
    }

    /// Which ASCII characters class `k` holds, its items taken as sets of bits. Testing all 128 against every item of
    /// every class was most of the time a pattern took to compile, and a pass over the rules compiles thousands.
    fn ascii_bits(&self, k: usize) -> u128 {
        static SETS: std::sync::OnceLock<[u128; 3]> = std::sync::OnceLock::new();
        let cl = &self.classes[k];
        if cl.ci {
            return (0..128u8).filter(|&c| self.class_has_slow(k, char::from(c))).fold(0, |bits, c| bits | 1u128 << c);
        }
        let [digit, word, space] = *SETS.get_or_init(|| {
            let of = |test: fn(char) -> bool| (0..128u8).filter(|&c| test(char::from(c))).fold(0u128, |bits, c| bits | 1u128 << c);
            [of(is_digit), of(is_word), of(is_space)]
        });
        let bits = cl.items.iter().fold(0u128, |bits, item| {
            bits | match *item {
                ClassItem::Range(a, b) => {
                    let (a, b) = (u32::from(a), u32::from(b).min(127));
                    if a <= b { (u128::MAX >> (127 - (b - a))) << a } else { 0 }
                }
                ClassItem::Digit(p) => if p { digit } else { !digit },
                ClassItem::Word(p) => if p { word } else { !word },
                ClassItem::Space(p) => if p { space } else { !space },
            }
        });
        if cl.negate { !bits } else { bits }
    }

    fn class_has_slow(&self, k: usize, c: char) -> bool {
        let cl = &self.classes[k];
        let test = |c: char| {
            cl.items.iter().any(|it| match it {
                ClassItem::Range(a, b) => *a <= c && c <= *b,
                ClassItem::Digit(p) => is_digit(c) == *p,
                ClassItem::Word(p) => is_word(c) == *p,
                ClassItem::Space(p) => is_space(c) == *p,
            })
        };
        let mut hit = test(c);
        if !hit && cl.ci {
            let l = lower(c);
            let u = { let mut it = c.to_uppercase(); match (it.next(), it.next()) { (Some(x), None) => x, _ => c } };
            hit = test(l) || test(u);
        }
        hit != cl.negate
    }

    fn one(&self, inst: &Inst, t: &[char], pos: usize) -> bool {
        if pos >= t.len() {
            return false;
        }
        let c = t[pos];
        match inst {
            Inst::Char(x) => c == *x,
            Inst::CharI(x) => lower(c) == *x,
            Inst::Any => c != '\n',
            Inst::AnyNl => true,
            Inst::Class(k) => self.class_has(*k, c),
            _ => false,
        }
    }

    /// The captures `[start0, end0, start1, end1, ...]` of the first match at or after `pos` (`search`).
    pub fn search(&self, t: &[char], pos: usize) -> Option<Vec<Option<usize>>> {
        if pos > t.len() {
            return None;
        }
        self.search_from(t, pos, false)
    }

    /// `search`, `must_advance`: a match that is empty at `pos` does not count (what follows an empty match).
    pub fn search_from(&self, t: &[char], pos: usize, must_advance: bool) -> Option<Vec<Option<usize>>> {
        if pos > t.len() {
            return None;
        }
        if let Some(shape) = self.shape {
            // neither shape matches the empty string, so `must_advance` changes nothing
            reset_steps(t.len());
            let mut last = pos;
            let found = (pos..t.len()).find_map(|start| {
                last = start;
                shape.at(t, start)
            });
            charge((last - pos) as u64 + 1);
            return found;
        }
        // One capture/register buffer for the whole scan: a failed run restores them (every write is undone through the backtrack
        // stack), so each start position reuses them instead of allocating.
        let mut caps = vec![None; 2 * (self.groups + 1)];
        let mut regs = vec![usize::MAX; self.regs];
        let mut stack: Vec<Frame> = Vec::new();
        // The first real instruction (after `Save(0)`) decides which start positions can possibly match: skip the rest, as
        // CPython's `re` skips ahead to a literal prefix. Only a pattern that *begins* with such an instruction is filtered.
        let first = self.prog.get(1);
        reset_steps(t.len());
        let from = self.tail.as_ref().map_or(pos, |tail| pos.max(self.tail_start(tail, t)));
        // no match starts after the last place a required text stands, and none at all without it
        let mut to = t.len();
        for text in &self.needed {
            let Some(last) = last_from(t, from, text) else {
                charge(t.len().saturating_sub(from) as u64 + 1);
                return None;
            };
            to = to.min(last);
        }
        let mut charged = from;
        for start in from..=to {
            // in stretches, so that a scan of a long text is not counted only when it ends
            if start - charged >= 4096 {
                charge((start - charged) as u64);
                charged = start;
            }
            if budget_spent() {
                return None;
            }
            if let Some(fs) = &self.first {
                // a pattern that cannot match the empty string cannot start at the end, or on a character outside its first set
                if start == t.len() {
                    break;
                }
                if !fs.has(t[start]) {
                    continue;
                }
            }
            match first {
                Some(Inst::Bol) if start != 0 => break, // `^` (no re.M) matches only at 0, and start only grows
                Some(Inst::BolM) if !(start == 0 || t[start - 1] == '\n') => continue,
                Some(i @ (Inst::Char(_) | Inst::CharI(_) | Inst::Class(_) | Inst::Any | Inst::AnyNl)) if !self.one(i, t, start) => continue,
                Some(Inst::SimpleStar { inner, min, .. }) if *min > 0 && !self.one(inner, t, start) => continue,
                _ => {}
            }
            if self.run_with(t, 0, start, &mut caps, &mut regs, false, must_advance && start == pos, &mut stack).is_some() {
                charge((start - charged) as u64 + 1);
                return Some(caps);
            }
        }
        charge((to + 1).saturating_sub(charged) as u64);
        None
    }

    /// `finditer`: every non-overlapping match, as Python walks them (an empty match is followed by a search that
    /// must advance).
    pub fn find_all(&self, t: &[char]) -> Vec<Vec<Option<usize>>> {
        let (mut out, mut pos, mut adv) = (vec![], 0usize, false);
        while let Some(c) = self.search_from(t, pos, adv) {
            let (s, e) = (c[0].unwrap(), c[1].unwrap());
            adv = e == s;
            pos = e;
            out.push(c);
        }
        out
    }

    /// `match` at `pos`.
    pub fn match_at(&self, t: &[char], pos: usize) -> Option<Vec<Option<usize>>> {
        self.match_at_ne(t, pos, false)
    }

    fn match_at_ne(&self, t: &[char], pos: usize, no_empty: bool) -> Option<Vec<Option<usize>>> {
        if let Some(shape) = self.shape {
            reset_steps(t.len());
            return if pos > t.len() { None } else { shape.at(t, pos) };
        }
        let mut caps = vec![None; 2 * (self.groups + 1)];
        let mut regs = vec![usize::MAX; self.regs];
        reset_steps(t.len());
        if self.run(t, 0, pos, &mut caps, &mut regs, false, no_empty).is_some() {
            Some(caps)
        } else {
            None
        }
    }

    /// Runs the program from `pc` at `pos` until `Match` (a sub-run stops at its own `Match`). Returns the end position.
    fn run(&self, t: &[char], pc0: usize, pos0: usize, caps: &mut Vec<Option<usize>>, regs: &mut Vec<usize>, sub: bool, no_empty: bool) -> Option<usize> {
        let mut stack: Vec<Frame> = vec![];
        self.run_with(t, pc0, pos0, caps, regs, sub, no_empty, &mut stack)
    }

    /// `run` with the caller's backtrack stack (`search_from` keeps one for the whole scan instead of allocating per start).
    #[allow(clippy::too_many_arguments)]
    fn run_with(&self, t: &[char], pc0: usize, pos0: usize, caps: &mut Vec<Option<usize>>, regs: &mut Vec<usize>, sub: bool, no_empty: bool, stack: &mut Vec<Frame>) -> Option<usize> {
        // frames below `base` belong to an enclosing run (a lookaround runs on its caller's stack and captures, in place)
        let base = stack.len();
        let (mut pc, mut pos) = (pc0, pos0);
        let n = t.len();
        macro_rules! fail {
            () => {{
                if spent() {
                    stack.truncate(base); // give up: this run and every enclosing one answer "no match"
                    return None;
                }
                loop {
                    if stack.len() == base {
                        return None;
                    }
                    match stack.pop().unwrap() {
                        Frame::Branch(p, q) => {
                            pc = p;
                            pos = q;
                            break;
                        }
                        Frame::Range { pc: p, lo, hi, down } => {
                            // `lo..=hi` are the positions not yet tried: greedy takes the highest next, lazy the lowest
                            pc = p;
                            if down {
                                pos = hi;
                                if hi > lo {
                                    stack.push(Frame::Range { pc: p, lo, hi: hi - 1, down });
                                }
                            } else {
                                pos = lo;
                                if lo < hi {
                                    stack.push(Frame::Range { pc: p, lo: lo + 1, hi, down });
                                }
                            }
                            break;
                        }
                        Frame::Cap(slot, old) => caps[slot] = old,
                        Frame::Reg(r, old) => regs[r] = old,
                    }
                }
                continue;
            }};
        }
        loop {
            match &self.prog[pc] {
                Inst::Match => {
                    if no_empty && !sub && pos == pos0 { fail!(); }
                    return Some(pos);
                }
                Inst::Char(_) | Inst::CharI(_) | Inst::Any | Inst::AnyNl | Inst::Class(_) => {
                    if self.one(&self.prog[pc], t, pos) {
                        pos += 1;
                        pc += 1;
                    } else {
                        fail!();
                    }
                }
                Inst::AddressOf => {
                    if crate::address_of::unary_amp(t, pos) { pos += 1; pc += 1 } else { fail!() }
                }
                Inst::Split(a, b) => {
                    stack.push(Frame::Branch(*b, pos));
                    pc = *a;
                }
                Inst::Jmp(a) => pc = *a,
                Inst::Save(slot) => {
                    stack.push(Frame::Cap(*slot, caps[*slot]));
                    caps[*slot] = Some(pos);
                    pc += 1;
                }
                Inst::Bol => {
                    if pos == 0 { pc += 1 } else { fail!() }
                }
                Inst::BolM => {
                    if pos == 0 || t[pos - 1] == '\n' { pc += 1 } else { fail!() }
                }
                Inst::Eol => {
                    if pos == n || (pos + 1 == n && t[pos] == '\n') { pc += 1 } else { fail!() }
                }
                Inst::EolM => {
                    if pos == n || t[pos] == '\n' { pc += 1 } else { fail!() }
                }
                Inst::TextStart => {
                    if pos == 0 { pc += 1 } else { fail!() }
                }
                Inst::TextEnd => {
                    if pos == n { pc += 1 } else { fail!() }
                }
                Inst::WordB | Inst::NotWordB => {
                    let before = pos > 0 && is_word(t[pos - 1]);
                    let after = pos < n && is_word(t[pos]);
                    let at = before != after;
                    if at == matches!(self.prog[pc], Inst::WordB) { pc += 1 } else { fail!() }
                }
                Inst::Backref(k, ci) => {
                    match (caps[2 * k], caps[2 * k + 1]) {
                        (Some(s), Some(e)) => {
                            let len = e - s;
                            let ok = pos + len <= n
                                && (0..len).all(|i| if *ci { lower(t[s + i]) == lower(t[pos + i]) } else { t[s + i] == t[pos + i] });
                            if ok { pos += len; pc += 1 } else { fail!() }
                        }
                        _ => fail!(),
                    }
                }
                Inst::Look { ahead, neg, width, end } => {
                    let (end, neg, at) = (*end, *neg, if *ahead { Some(pos) } else { pos.checked_sub(*width) });
                    let mark = stack.len();
                    let found = match at {
                        Some(p) => self.run_with(t, pc + 1, p, caps, regs, true, false, stack),
                        None => None,
                    };
                    if found.is_none() && budget_spent() {
                        // the lookaround gave up, which is not "nothing there": a negative one must not succeed on it
                        stack.truncate(base);
                        return None;
                    }
                    let ok = match found {
                        Some(e) => *ahead || e == pos,
                        None => false,
                    };
                    if found.is_some() {
                        if ok && !neg {
                            keep_captures(stack, mark, regs, true); // a positive lookaround keeps what it captured
                        } else {
                            undo_to(stack, mark, caps, regs); // anything else leaves no trace
                        }
                    }
                    if ok != neg {
                        pc = end;
                    } else {
                        fail!();
                    }
                }
                Inst::Atomic { end } => {
                    let (end, mark) = (*end, stack.len());
                    match self.run_with(t, pc + 1, pos, caps, regs, true, false, stack) {
                        Some(e) => {
                            keep_captures(stack, mark, regs, false);
                            pos = e;
                            pc = end;
                        }
                        None => fail!(),
                    }
                }
                Inst::CondGroup { group, no } => {
                    if caps.get(2 * group + 1).map_or(false, |c| c.is_some()) { pc += 1 } else { pc = *no }
                }
                Inst::Mark(r) => {
                    stack.push(Frame::Reg(*r, regs[*r]));
                    regs[*r] = pos;
                    pc += 1;
                }
                Inst::NoProgress { reg, exit } => {
                    if regs[*reg] == pos { pc = *exit } else { pc += 1 }
                }
                Inst::SimpleStar { inner, min, max, greedy } => {
                    let mut count = 0usize;
                    let mut p = pos;
                    let limit = if *greedy { *max } else { *min };
                    while count < limit && self.one(inner, t, p) {
                        count += 1;
                        p += 1;
                    }
                    if count < *min {
                        fail!();
                    }
                    if *greedy {
                        let lo = pos + *min;
                        if p > lo {
                            stack.push(Frame::Range { pc: pc + 1, lo, hi: p - 1, down: true });
                        }
                        pos = p;
                        pc += 1;
                    } else {
                        // lazy: continue at pos+min, and on failure try one more each time up to max
                        let start = pos + *min;
                        let mut room = 0usize;
                        let mut q = start;
                        let cap = if *max == usize::MAX { usize::MAX } else { *max - *min };
                        while room < cap && self.one(inner, t, q) {
                            room += 1;
                            q += 1;
                        }
                        if q > start {
                            stack.push(Frame::Range { pc: pc + 1, lo: start + 1, hi: q, down: false });
                        }
                        pos = start;
                        pc += 1;
                    }
                }
            }
            let _ = sub;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_required_texts_of_a_pattern_are_those_every_match_reads() {
        let of = |pattern: &str| {
            let chars: Vec<char> = pattern.chars().collect();
            Regex::new(&chars, MULTILINE).unwrap().needed.iter().map(|t| t.iter().collect::<String>()).collect::<Vec<_>>()
        };
        assert_eq!(of(r"^(?P<a>\w+) goto (?P<l>\w+);[\s\S]*?(?:else)?"), [" goto "]);
        assert_eq!(of(r"(?=[\s\S]*\bwhile\b)if \((?:ab|cd)\)(?!never)(?<=back)x{0,3}(?:yz)+"), ["while", "if (", "yz"]);
        assert_eq!(of(r"foo|bar"), Vec::<String>::new());
        assert_eq!(of(r"(?i)foo"), Vec::<String>::new());
    }

    #[test]
    fn a_search_without_a_required_text_gives_the_same_answer_and_takes_no_steps() {
        let text: Vec<char> = "a = b;\n".repeat(2000).chars().collect();
        let before = set_step_budget(50);
        let find = |pattern: &str| Regex::new(&pattern.chars().collect::<Vec<_>>(), MULTILINE).unwrap().search(&text, 0);
        assert!(find(r"^[\s\S]*?goto").is_none());
        assert!(!budget_spent());
        set_step_budget(before);
        // the last place the text stands bounds the starts, and a start right on it still matches
        let found = |pattern: &str, t: &str| {
            let t: Vec<char> = t.chars().collect();
            Regex::new(&pattern.chars().collect::<Vec<_>>(), 0).unwrap().search(&t, 0).map(|c| (c[0].unwrap(), c[1].unwrap()))
        };
        assert_eq!(found(r"\w*end", "x;end"), Some((2, 5)));
        assert_eq!(found(r";(?=[^;]*end)", "a;b end"), Some((1, 2)));
        assert_eq!(found(r"end;", "xx"), None);
    }

    #[test]
    fn a_run_of_one_optional_part_takes_what_it_did_in_far_fewer_steps() {
        let chars = |s: &str| s.chars().collect::<Vec<char>>();
        // (the same run with parts that capture is left as written: the whole match and the run must agree)
        for (part, after) in [(r"(?:a\n)", "b"), (r"(?:a+,?)", "a;"), (r"(?:x|xy)", "yz"), (r"(?:[a-z]\n)", r"\bq")] {
            let run = format!("({}){after}", format!("{part}?").repeat(4));
            let written = format!("({}){after}", format!("{}?", part.replacen("(?:", "(", 1)).repeat(4));
            let [nested, plain] = [&run, &written].map(|p| Regex::new(&chars(p), 0).unwrap());
            let pieces = ["a\n", "a", ",", "x", "y", "z", "b", ";", "q\n", "q"];
            for n in 0..1000usize {
                let text = chars(&[n % 10, n / 10 % 10, n / 100, n * 7 % 10, n * 3 % 10].map(|k| pieces[k]).concat());
                let found = |re: &Regex| re.search(&text, 0).map(|c| c[..4].to_vec());
                assert_eq!(found(&nested), found(&plain), "{run} on {text:?}");
            }
        }
        let before = set_step_budget(2_000);
        let slow = Regex::new(&chars(&format!("^{}end", r"(?:a\n)?".repeat(20))), 0).unwrap();
        assert!(slow.search(&chars(&"a\n".repeat(8)), 0).is_none());
        assert!(!budget_spent());
        set_step_budget(before);
    }

    #[test]
    fn a_classes_ascii_bits_agree_with_testing_each_character() {
        for pattern in [r"[^;{}\n]", r"[\s\S]", r"[^\W\d]", r"[A-Za-z_\x00-\x7f]", r"\D", r"[~-\u00ff]", r"[^ \t]"] {
            let regex = Regex::new(&pattern.chars().collect::<Vec<_>>(), 0).unwrap();
            for k in 0..regex.classes.len() {
                for c in 0..128u8 {
                    assert_eq!(regex.classes[k].ascii >> c & 1 == 1, regex.class_has_slow(k, char::from(c)), "{pattern} {c}");
                }
            }
        }
    }
    fn find(p: &str, f: u32, t: &str) -> Option<Vec<Option<usize>>> {
        let p: Vec<char> = p.chars().collect();
        Regex::new(&p, f).unwrap().search(&t.chars().collect::<Vec<_>>(), 0)
    }
    #[test]
    fn the_budget_is_per_thread_and_settable() {
        let text = "a".repeat(12);
        let before = set_step_budget(10);
        assert_eq!(before, STEP_BUDGET);
        assert!(find("(a+)+b", 0, &text).is_none());
        assert!(budget_spent());
        assert_eq!(set_step_budget(before), 10);
        assert!(find("(a+)+b", 0, &text).is_none());
        assert!(!budget_spent(), "twelve a's take a few thousand steps, well inside the default");
    }

    #[test]
    fn a_negative_lookahead_that_spends_the_budget_is_no_match() {
        // `(?!...)` finds its `b` only after backtracking over everything behind it: a run that gives up first must not
        // count as "no b", or a rule drops a declaration that is still used.
        let text = format!("ab{}", "x".repeat(200));
        let before = set_step_budget(50);
        assert!(find(r"a(?![\s\S]*b)", 0, &text).is_none());
        assert!(budget_spent());
        set_step_budget(before);
        assert!(find(r"a(?![\s\S]*b)", 0, &text).is_none());
        assert!(!budget_spent());
    }

    #[test]
    fn catastrophic_backtracking_gives_up_instead_of_running_for_minutes() {
        // (a+)+b over 40 a's is 2^40 backtracks in CPython; a repair hit this kind of pattern and stalled a whole deep search.
        let text = "a".repeat(40);
        let started = std::time::Instant::now();
        assert!(find("(a+)+b", 0, &text).is_none());
        assert!(budget_spent());
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        // the next call has its own budget, and ordinary patterns still match
        assert_eq!(find("a+", 0, &text).unwrap()[..2], [Some(0), Some(40)]);
        assert!(!budget_spent());
    }
    #[test]
    fn a_search_anchored_at_the_end_starts_where_a_match_can() {
        // the same matches as trying every start, with `$` before a last newline and an empty match
        for (pattern, text) in [
            (r"else\s*$", "if (a) { else x; } else\n  "), (r"else\s*$", "else { }"), (r"(?:->|\.)\s*$", "a->\n"),
            (r"\b(for|while)\s*$", "xfor"), (r"[ \t]*$", "ab  \n"), (r"x*$", "abc\n"), (r"(?<=;)\s*\w+\s*$", "a; bc "),
            (r"a\n?$", "ba\n"), (r"\)\s*\Z", "f(x) \n"), (r"(?&)\s*$", "p = & "),
        ] {
            let p: Vec<char> = pattern.chars().collect();
            let t: Vec<char> = text.chars().collect();
            let regex = Regex::new(&p, 0).unwrap();
            assert!(regex.tail.is_some(), "{pattern}");
            let every = (0..=t.len()).find_map(|start| regex.match_at(&t, start));
            assert_eq!(regex.search(&t, 0), every, "{pattern} on {text:?}");
        }
        assert!(Regex::new(&"a$|b".chars().collect::<Vec<_>>(), 0).unwrap().tail.is_none());
        assert!(Regex::new(&"a$".chars().collect::<Vec<_>>(), MULTILINE).unwrap().tail.is_none());
    }

    #[test]
    fn a_run_past_its_allowance_answers_nothing() {
        let text: Vec<char> = "a".repeat(5000).chars().collect();
        let regex = Regex::new(&"b".chars().collect::<Vec<_>>(), 0).unwrap();
        // the searches all say "no match"; with too little allowed that is not an answer, even when a panic was caught
        assert_eq!(within(100, || (0..10).filter(|_| regex.search(&text, 0).is_some()).count()), None);
        assert_eq!(within(100, || std::panic::catch_unwind(|| regex.search(&text, 0)).is_ok()), None);
        assert_eq!(within(1_000_000, || regex.search(&text, 0)), Some(None));
        // and the next run starts afresh
        assert_eq!(within(1_000_000, || 1), Some(1));
    }

    #[test]
    fn python_semantics() {
        assert_eq!(find("(a|ab)(c|bcd)(d*)", 0, "abcd").unwrap()[..2], [Some(0), Some(4)]);
        assert_eq!(find(r"(?<=a)b+?c", 0, "abbc").unwrap()[..2], [Some(1), Some(4)]);
        assert!(find(r"(?:a|b)*+c", 0, "abc").is_some());
        assert!(find(r"(\w+)\s+\1", 0, "hello hello").is_some());
        assert!(find(r"(\()?x(?(1)\))", 0, "x)").is_some());
        assert_eq!(find("^$", MULTILINE, "a\n\n").unwrap()[0], Some(2));
        assert!(find("(?i)abc", 0, "xABC").is_some());
        assert!(Regex::new(&"(?<=a+)b".chars().collect::<Vec<_>>(), 0).is_err());
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    /// Each shaped pattern answers exactly as the machine answers the same pattern wrapped so it is not recognised.
    #[test]
    fn shapes_answer_like_the_machine() {
        let pairs = [
            (r"[A-Za-z_]\w*", r"(?:[A-Za-z_]\w*)"),
            (r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*", r"(?:[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[[^\[\]]*\])*)"),
            (r"\b[A-Za-z_]\w*\b", r"(?:\b[A-Za-z_]\w*\b)"),
            (r"/\*.*?\*/", r"(?:/\*.*?\*/)"),
            (r"[(\[{)\]};]", r"(?:[(\[{)\]};])"),
            (r"(?<![\w.>])([A-Za-z_]\w*)\s*\(", r"(?:(?<![\w.>])([A-Za-z_]\w*)\s*\()"),
        ];
        let alphabet: Vec<char> = "ab_Z09 \t\n.->[]()*;éß\u{660}\u{2003}x/{}".chars().collect();
        let mut seed: u64 = 0x9e3779b97f4a7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for ((fast, slow), flags) in pairs.iter().flat_map(|p| [(*p, 0), (*p, DOTALL)]) {
            let fast: Vec<char> = fast.chars().collect();
            let slow: Vec<char> = slow.chars().collect();
            let (f, s) = (Regex::new(&fast, flags).unwrap(), Regex::new(&slow, flags).unwrap());
            assert!(f.shape.is_some() && s.shape.is_none());
            for _ in 0..20000 {
                let len = (next() % 24) as usize;
                let t: Vec<char> = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
                assert_eq!(f.find_all(&t), s.find_all(&t), "{:?}", t.iter().collect::<String>());
                for pos in 0..=t.len() {
                    assert_eq!(f.match_at(&t, pos), s.match_at(&t, pos), "{:?} at {pos}", t.iter().collect::<String>());
                    assert_eq!(f.search(&t, pos), s.search(&t, pos), "{:?} from {pos}", t.iter().collect::<String>());
                }
            }
        }
    }
}
