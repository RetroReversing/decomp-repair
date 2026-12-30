//! goto_tail_path_values: m2c's cross-jumped tail, reached by `goto` from arms that parked a constant in a join local,
//! written back as the tail itself at every place with the constant in it.
//!
//! ```text
//!     if (k != 1) {                              if (k != 1) {
//!         v = 0xC350;                                if (k != 0) {
//!         if (k != 0) {                              } else {
//!         } else {                        ->             p->next = a + 0xC350;
//!             goto shared;                           }
//!         }                                      } else {
//!     } else {                                       p->next = a + 0x186A0;
//!         v = 0x186A0;                           }
//!     shared:
//!         p->next = a + v;
//!     }
//! ```
//!
//! GCC's cross-jumping merges the copies again; written apart, the compare tree can become the `switch` it was (a
//! second child here) and the constants stay in their blocks. The copy keeps the program's meaning by construction: a
//! `goto` is only replaced when falling off the copy reaches the statement the tail itself falls to (or the tail ends
//! in a `return`/`break` that means the same there, or one can be appended), and a local is only replaced by a value
//! that is a constant or a function's or object's address on every path to that place. A value that can't be followed
//! stays in its local, and a tail that no copy puts a value into is not copied at all. `goto_join_value_inline` takes only a `break;` tail and only the assignments right before the
//! `goto`.
//!
//! Not a JSON rule: where a `goto` falls to depends on the blocks around both places.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "goto_tail_path_values";
const SWITCHED: &str = "goto_tail_path_values_switch";
const COUNTED: &str = "parked_flag_counted_for";
/// The statements a `goto` skips moved into the other arm first, so that a copy of the tail at the `goto` falls where the
/// tail does (1798552611-1746: two nested `!=` ladders cross-jumped into one store-call-store tail).
const SUNK: &str = "goto_tail_sunk";
/// A longer tail is a second copy of the function, not a cross-jumped one.
const MAX_TAIL: usize = 14;
const MAX_GOTOS: usize = 12;
/// One label of a state machine gathers a `goto` from nearly every arm (15 in a 280-instruction save screen).
const MAX_SITES: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_tail_path_values",
    families: &[FAMILY, SWITCHED, COUNTED, SUNK],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Block,
    If,
    Loop,
    DoLoop,
    Switch,
    Label,
    Case,
    Goto,
    Simple,
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    start: usize,
    end: usize,
    parent: usize,
    children: Vec<usize>,
}

struct Tree<'a> {
    clean: &'a [char],
    nodes: Vec<Node>,
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl<'a> Tree<'a> {
    fn blank_until(&self, mut i: usize, end: usize) -> usize {
        while i < end && self.clean[i].is_whitespace() {
            i += 1;
        }
        i
    }

    fn keyword(&self, i: usize, end: usize, k: &str) -> bool {
        let n = k.len();
        i + n <= end && self.clean[i..i + n].iter().copied().eq(k.chars()) && (i + n == end || !word(self.clean[i + n]))
    }

    fn push(&mut self, kind: Kind, start: usize, parent: usize) -> usize {
        self.nodes.push(Node { kind, start, end: start, parent, children: vec![] });
        let id = self.nodes.len() - 1;
        if id != parent {
            self.nodes[parent].children.push(id);
        }
        id
    }

    /// The end (past the `;`) of a plain statement at `i`.
    fn statement_end(&self, mut i: usize, end: usize) -> Option<usize> {
        let mut depth = 0i64;
        while i < end {
            match self.clean[i] {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ';' if depth == 0 => return Some(i + 1),
                _ => {}
            }
            if depth < 0 {
                return None;
            }
            i += 1;
        }
        None
    }

    fn paren_end(&self, i: usize, end: usize) -> Option<usize> {
        let i = self.blank_until(i, end);
        if i >= end || self.clean[i] != '(' {
            return None;
        }
        close_paren(self.clean, i)
    }

    /// One statement at `i` under `parent`; its end.
    fn statement(&mut self, i: usize, end: usize, parent: usize, depth: usize) -> Option<usize> {
        if depth > 120 {
            return None;
        }
        let i = self.blank_until(i, end);
        if i >= end {
            return None;
        }
        if self.clean[i] == '{' {
            let shut = close(self.clean, i, '{', '}')? - 1;
            let id = self.push(Kind::Block, i, parent);
            let mut at = self.blank_until(i + 1, shut);
            while at < shut {
                at = self.statement(at, shut, id, depth + 1)?;
                at = self.blank_until(at, shut);
            }
            self.nodes[id].end = shut + 1;
            return Some(shut + 1);
        }
        if self.keyword(i, end, "if") {
            let id = self.push(Kind::If, i, parent);
            let cond = self.paren_end(i + 2, end)?;
            let mut at = self.statement(cond, end, id, depth + 1)?;
            let other = self.blank_until(at, end);
            if self.keyword(other, end, "else") {
                at = self.statement(other + 4, end, id, depth + 1)?;
            }
            self.nodes[id].end = at;
            return Some(at);
        }
        for (k, kind) in [("while", Kind::Loop), ("for", Kind::Loop), ("switch", Kind::Switch)] {
            if self.keyword(i, end, k) {
                let id = self.push(kind, i, parent);
                let cond = self.paren_end(i + k.len(), end)?;
                let at = self.statement(cond, end, id, depth + 1)?;
                self.nodes[id].end = at;
                return Some(at);
            }
        }
        if self.keyword(i, end, "do") {
            let id = self.push(Kind::DoLoop, i, parent);
            let at = self.statement(i + 2, end, id, depth + 1)?;
            let w = self.blank_until(at, end);
            if !self.keyword(w, end, "while") {
                return None;
            }
            let at = self.statement_end(self.paren_end(w + 5, end)?, end)?;
            self.nodes[id].end = at;
            return Some(at);
        }
        let mut stop = i;
        while stop < end && word(self.clean[stop]) {
            stop += 1;
        }
        let name: String = self.clean[i..stop].iter().collect();
        if name == "case" || name == "default" {
            let colon = (stop..end).find(|&p| self.clean[p] == ':')?;
            let id = self.push(Kind::Case, i, parent);
            self.nodes[id].end = colon + 1;
            return Some(colon + 1);
        }
        let after = self.blank_until(stop, end);
        if stop > i && after < end && self.clean[after] == ':' && self.clean.get(after + 1) != Some(&':') {
            let id = self.push(Kind::Label, i, parent);
            self.nodes[id].end = after + 1;
            return Some(after + 1);
        }
        let at = self.statement_end(i, end)?;
        let id = self.push(if name == "goto" { Kind::Goto } else { Kind::Simple }, i, parent);
        self.nodes[id].end = at;
        Some(at)
    }

    fn text(&self, id: usize) -> String {
        self.clean[self.nodes[id].start..self.nodes[id].end].iter().collect()
    }

    fn position(&self, id: usize) -> usize {
        let p = self.nodes[id].parent;
        self.nodes[p].children.iter().position(|&c| c == id).unwrap_or(0)
    }

    /// The innermost loop or switch around `id` (`loops`: loops only).
    fn around(&self, id: usize, loops: bool) -> Option<usize> {
        let mut at = id;
        while at != 0 {
            at = self.nodes[at].parent;
            match self.nodes[at].kind {
                Kind::Loop | Kind::DoLoop => return Some(at),
                Kind::Switch if !loops => return Some(at),
                _ => {}
            }
        }
        None
    }

    /// Where control goes once `id` has run to its end.
    fn next(&self, id: usize) -> Next {
        if id == 0 {
            return Next::End;
        }
        let parent = self.nodes[id].parent;
        match self.nodes[parent].kind {
            Kind::Block => {
                for &sibling in &self.nodes[parent].children[self.position(id) + 1..] {
                    match self.nodes[sibling].kind {
                        Kind::Label | Kind::Case => continue,
                        _ => return self.arrive(sibling),
                    }
                }
                self.next(parent)
            }
            Kind::Loop | Kind::DoLoop => Next::Again(parent),
            _ => self.next(parent),
        }
    }

    /// Where control is once it reaches the start of `id`: jumps are followed to what they mean.
    fn arrive(&self, id: usize) -> Next {
        let text = self.text(id);
        if self.nodes[id].kind == Kind::Simple {
            if re(r"^return\b").match_at(&cs(&text), 0).is_some() {
                return Next::Return(text.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            if re(r"^break\s*;").match_at(&cs(&text), 0).is_some() {
                if let Some(b) = self.around(id, false) {
                    return self.next(b);
                }
            }
        }
        if text.trim() == ";" {
            return self.next(id);
        }
        Next::At(id)
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
enum Next {
    At(usize),
    Again(usize),
    Return(String),
    End,
}

/// How a tail's last statement leaves it.
enum Leave {
    Return,
    Break,
    Falls(Next),
}

struct Body<'a> {
    source: &'a [char],
    tree: Tree<'a>,
    /// Locals and parameters declared anywhere in the function.
    declared: BTreeSet<String>,
    /// Declared in a block below the function's own: not visible everywhere.
    nested: BTreeSet<String>,
    /// The function pointer locals.
    callees: BTreeSet<String>,
    /// What stands before each local's and parameter's name in its declaration.
    types: BTreeMap<String, String>,
    /// Locals and parameters whose address is taken: a store through the pointer changes them unseen.
    taken: BTreeSet<String>,
}

/// Whether every place `uses` reads `name` passes the value on as it is: assigned over, an argument, returned, or
/// tested for equality.
fn handed_on(name: &str, uses: &[String]) -> bool {
    let word = re(&format!(r"(?<![\w.>]){name}\b"));
    uses.iter().all(|text| {
        let t = cs(text);
        finditer(&word, &t, 0, t.len()).iter().all(|m| {
            let before: String = t[..m[0].unwrap()].iter().collect();
            let before = before.trim_end();
            let after: String = t[m[1].unwrap()..].iter().collect();
            let after = after.trim_start();
            let written = after.starts_with('=') && !after.starts_with("==");
            let opened = before.is_empty()
                || before.ends_with(['(', ',', '='])
                || before.ends_with("return")
                || re(r"\(\s*(?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\**\s*\)$").search(&cs(before), 0).is_some();
            written || opened && (after.starts_with([')', ',', ';']) || after.starts_with("==") || after.starts_with("!="))
        })
    })
}

fn words(text: &str) -> BTreeSet<String> {
    let t = cs(text);
    finditer(&re(IDENT), &t, 0, t.len()).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect()
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(text), 0).is_some()
}

fn writes(text: &str, name: &str) -> bool {
    let pattern = format!(r"(?<![\w.>]){name}\s*(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%&|^])=)|(?:\+\+|--)\s*{name}\b|(?&)\s*{name}\b(?!\s*(?:\[|\.|->))");
    re(&pattern).search(&cs(text), 0).is_some()
}

impl<'a> Body<'a> {
    fn constant(&self, value: &str) -> bool {
        let v = cs(value);
        let literal = r"(?:\(\s*[A-Za-z_]\w*\s*\**\s*\)\s*)?-?\s*(?:0[xX][0-9a-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE]-?\d+)?)[uUlLfF]*";
        if re(&format!(r"^(?:{literal})$")).match_at(&v, 0).is_some() {
            return true;
        }
        if re(r"^&\s*[A-Za-z_]\w*$").match_at(&v, 0).is_some() {
            let name = value.trim_start_matches('&').trim();
            return !self.declared.contains(name);
        }
        // a function's name: called or prototyped somewhere in the file, never a local
        if re(r"^[A-Za-z_]\w*$").match_at(&v, 0).is_some() && !self.declared.contains(value) {
            let file: Text = self.source.to_vec();
            return re(&format!(r"\b{value}\s*\(")).search(&file, 0).is_some() || value.starts_with("func_");
        }
        false
    }

    fn has_label(&self, id: usize) -> bool {
        let node = &self.tree.nodes[id];
        node.kind == Kind::Label || node.children.iter().any(|&c| self.has_label(c))
    }
    /// Whether `value` written where `statements` read the local `name` means what the local meant there.
    fn suits(&self, name: &str, value: &str, statements: &[usize]) -> bool {
        if self.taken.contains(name) {
            return false;
        }
        if self.callees.contains(name) {
            return true;
        }
        let Some(kind) = self.types.get(name) else { return false };
        let pointer = kind.contains('*');
        let base = words(kind).into_iter().find(|w| !matches!(w.as_str(), "register" | "const" | "volatile" | "static" | "struct" | "union" | "signed" | "unsigned"));
        let base = base.unwrap_or_else(|| "int".into());
        let unsigned = !pointer && (mentions(kind, "unsigned") || matches!(base.as_str(), "u32" | "u64"));
        let float = !pointer && matches!(base.as_str(), "f32" | "f64" | "float" | "double");
        let v = cs(value);
        let literal = re(r"^(?:\(\s*([A-Za-z_]\w*)\s*\**\s*\)\s*)?(-?)\s*(0[xX][0-9a-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE]-?\d+)?)([uUlLfF]*)$");
        let uses: Vec<String> = statements.iter().map(|&s| self.tree.text(s)).collect();
        if let Some(m) = literal.match_at(&v, 0) {
            let group = |i: usize| -> String { m[2 * i].zip(m[2 * i + 1]).map_or(String::new(), |(a, b)| v[a..b].iter().collect()) };
            let (cast, minus, digits, suffix) = (group(1), group(2), group(3), group(4));
            let hex = digits.starts_with("0x") || digits.starts_with("0X");
            let real = !hex && digits.contains(['.', 'e', 'E']) || suffix.contains(['f', 'F']);
            if float {
                // `v / 2` in a float local is not `1 / 2`, and a double literal would widen the arithmetic
                return real && (suffix.contains(['f', 'F']) || matches!(base.as_str(), "f64" | "double"));
            }
            if real || matches!(cast.as_str(), "f32" | "f64" | "float" | "double") {
                return false;
            }
            let number = if hex { i128::from_str_radix(&digits[2..], 16) } else { digits.parse() };
            let Ok(mut number) = number else { return false };
            if minus == "-" {
                number = -number;
            }
            let word = matches!(base.as_str(), "s32" | "int" | "M2C_UNK" | "M2C_UNK32");
            // bits past `s32` (an id like `0xF00D0005`) are the same word wherever it is only handed on
            if hex && word && !pointer && number > i128::from(i32::MAX) && number <= i128::from(u32::MAX) && minus.is_empty() {
                return handed_on(name, &uses);
            }
            let (low, high) = match base.as_str() {
                _ if pointer => (0, i128::from(u32::MAX)),
                "u8" => (0, 255),
                "s8" | "char" => (if unsigned { 0 } else { -128 }, 127),
                "u16" => (0, 0xFFFF),
                "s16" | "short" => (if unsigned { 0 } else { -0x8000 }, 0x7FFF),
                "s32" | "int" | "long" | "M2C_UNK" | "M2C_UNK32" | "u32" => (if unsigned { 0 } else { i128::from(i32::MIN) }, i128::from(i32::MAX)),
                _ => (0, 127),
            };
            // an unsigned local makes its comparisons and divisions unsigned; the literal would not
            // beside a `U` literal the comparison is unsigned whatever stands on this side
            let ordered = format!(r"(?<![\w.>]){name}\s*(?:<=|>=|<(?![=<])|>(?![=>])|/|%)(?!\s*(?:0[xX][0-9a-fA-F]+|\d+)[uU])|(?:(?<!-)>|<|/|%)=?\s*{name}\b");
            return (low..=high).contains(&number) && !(unsigned && matches!(base.as_str(), "u32" | "int" | "long") && uses.iter().any(|t| re(&ordered).search(&cs(t), 0).is_some()));
        }
        // an address: only where it is handed over whole, since its type is not the local's
        if !(pointer || matches!(base.as_str(), "s32" | "u32" | "int" | "M2C_UNK" | "M2C_UNK32")) {
            return false;
        }
        handed_on(name, &uses)
    }
    /// Whether `value` is a global function pointer that the callee local `name` can be replaced by.
    fn loadable(&self, name: &str, value: &str) -> bool {
        if !self.callees.contains(name) || self.declared.contains(value) || !re(&format!(r"^{IDENT}$")).match_at(&cs(value), 0).is_some() {
            return false;
        }
        let file: Text = self.source.to_vec();
        re(&format!(r"\(\s*\*\s*{value}\s*\)\s*\(")).search(&file, 0).is_some()
    }

    /// Whether the call of the callee local `name` in `statements` can read the global at the call instead: nothing before
    /// it there calls or stores through anything.
    fn call_is_first(&self, statements: &[usize], name: &str) -> bool {
        let call = re(&format!(r"^{name}\s*\("));
        for &s in statements {
            let text = self.tree.text(s);
            if call.match_at(&cs(&text), 0).is_some() {
                return true;
            }
            if !harmless(&text) {
                return false;
            }
        }
        false
    }

    /// The value `name` has when `id` has just run, if `id` alone decides it: `None` when it never writes `name`,
    /// `Some(None)` when it may write it with a value that can't be told.
    fn leaves(&self, id: usize, name: &str) -> Option<Option<String>> {
        let text = self.tree.text(id);
        if !writes(&text, name) {
            return None;
        }
        let node = &self.tree.nodes[id];
        match node.kind {
            Kind::Simple => {
                let t = cs(&text);
                let set = re(&format!(r"^(?:{name})\s*=(?!=)\s*([^;=]+?)\s*;$"));
                Some(set.match_at(&t, 0).map(|m| t[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>()).filter(|v| self.constant(v) || self.loadable(name, v)))
            }
            Kind::Block => {
                for &child in node.children.iter().rev() {
                    if matches!(self.tree.nodes[child].kind, Kind::Label | Kind::Case | Kind::Goto) {
                        return Some(None);
                    }
                    // a label inside is a way in that skips what was set before it
                    if self.has_label(child) {
                        return Some(None);
                    }
                    if let Some(value) = self.leaves(child, name) {
                        return Some(value);
                    }
                    if self.callees.contains(name) && !harmless(&self.tree.text(child)) {
                        return Some(None);
                    }
                }
                Some(None)
            }
            Kind::If if node.children.len() == 2 => {
                let a = self.leaves(node.children[0], name);
                let b = self.leaves(node.children[1], name);
                match (a, b) {
                    (Some(Some(a)), Some(Some(b))) if a == b => Some(Some(a)),
                    _ => Some(None),
                }
            }
            _ => Some(None),
        }
    }

    /// Every path through `id` that goes on past it runs one of `sets`.
    fn always(&self, id: usize, sets: &[usize]) -> bool {
        let node = &self.tree.nodes[id];
        match node.kind {
            Kind::Simple => sets.contains(&id) || re(r"^return\b").match_at(&cs(&self.tree.text(id)), 0).is_some(),
            Kind::Block => node.children.iter().any(|&c| self.always(c, sets)),
            Kind::If => node.children.len() == 2 && node.children.iter().all(|&c| self.always(c, sets)),
            _ => false,
        }
    }

    fn declares(&self, id: usize) -> bool {
        let text: String = self.source[self.tree.nodes[id].start..self.tree.nodes[id].end].iter().collect();
        self.tree.nodes[id].kind == Kind::Simple && words(&text).iter().any(|w| {
            self.declared.contains(w) && re(&format!(r"^(?!return\b){IDENT}\b[\sA-Za-z_0-9*]*(?<=[\s*]){w}\s*(?:\[[^\]]*\]\s*)*(?:=[^;]*)?;$")).match_at(&cs(&text), 0).is_some()
        })
    }

    /// The constant `name` holds on every path that reaches the start of `id`.
    fn reaching(&self, id: usize, name: &str) -> Option<String> {
        let mut at = id;
        loop {
            if at == 0 {
                return None;
            }
            let parent = self.tree.nodes[at].parent;
            if self.tree.nodes[parent].kind == Kind::Block {
                for &before in self.tree.nodes[parent].children[..self.tree.position(at)].iter().rev() {
                    if matches!(self.tree.nodes[before].kind, Kind::Label | Kind::Case) {
                        return None;
                    }
                    if self.has_label(before) {
                        return None;
                    }
                    if let Some(value) = self.leaves(before, name) {
                        return value;
                    }
                    if self.callees.contains(name) && !harmless(&self.tree.text(before)) {
                        return None;
                    }
                }
            } else {
                let node = &self.tree.nodes[parent];
                match node.kind {
                    Kind::If | Kind::Switch => {
                        let head: String = self.tree.clean[node.start..self.tree.nodes[node.children[0]].start].iter().collect();
                        if writes(&head, name) || (self.callees.contains(name) && calls(&head)) {
                            return None;
                        }
                    }
                    // an earlier turn of the loop may have left another value
                    _ => {
                        if writes(&self.tree.text(parent), name) {
                            return None;
                        }
                    }
                }
            }
            at = parent;
        }
    }
}

/// Whether `text` calls something.
fn calls(text: &str) -> bool {
    re(&format!(r"(?!(?:if|while|for|switch|return|sizeof)\b)\b{IDENT}\s*\(|\)\s*\(")).search(&cs(text), 0).is_some()
}

/// A plain assignment to a named variable that calls nothing: it cannot change a function pointer global the function reads.
fn harmless(text: &str) -> bool {
    re(&format!(r"^{IDENT}\s*=(?!=)[^;]*;$")).match_at(&cs(text), 0).is_some() && !calls(text) && !text.contains("++") && !text.contains("--")
}

/// The arms of the `if` chain `id` that fall out of it: `None` when it has no final `else` or an arm is not a block.
fn falling_arms(tree: &Tree, id: usize, out: &mut Vec<usize>) -> Option<()> {
    let node = &tree.nodes[id];
    if node.kind != Kind::If || node.children.len() != 2 {
        return None;
    }
    for (k, &arm) in node.children.iter().enumerate() {
        match tree.nodes[arm].kind {
            Kind::If if k == 1 => falling_arms(tree, arm, out)?,
            Kind::Block => {
                let last = tree.nodes[arm].children.last().map(|&c| (tree.nodes[c].kind, tree.text(c)));
                match last {
                    Some((Kind::Goto, _)) => return None,
                    Some((_, t)) if re(r"^return\b").match_at(&cs(&t), 0).is_some() => {}
                    _ => out.push(arm),
                }
            }
            _ => return None,
        }
    }
    Some(())
}

/// The statements after the function's last `if` chain, run by every arm that does not return, written at the end of each
/// of those arms with the arm's values in them. They end in a `return`, so each path runs what it ran.
fn tail_into_arms(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = parse(source, &part.clean, part.opening, part.end)?;
    let tree = &body.tree;
    let top = &tree.nodes[0].children;
    let at = top.iter().rposition(|&c| tree.nodes[c].kind == Kind::If)?;
    let statements = top[at + 1..].to_vec();
    if statements.len() < 2 || statements.len() > MAX_TAIL || statements.iter().any(|&s| tree.nodes[s].kind != Kind::Simple) {
        return None;
    }
    let texts: Vec<String> = statements.iter().map(|&s| tree.text(s)).collect();
    if !re(r"^return\b").match_at(&cs(texts.last()?), 0).is_some() || !texts.iter().any(|t| calls(t)) {
        return None;
    }
    let mut arms = vec![];
    falling_arms(tree, top[at], &mut arms)?;
    if arms.len() < 2 || arms.len() > MAX_GOTOS {
        return None;
    }
    let used = words(&texts.join(" "));
    if used.iter().any(|w| body.nested.contains(w)) {
        return None;
    }
    let locals: Vec<&String> = used.iter().filter(|w| body.declared.contains(*w)).collect();
    let mut edits: Vec<Edit> = vec![];
    let mut substituted: BTreeSet<String> = BTreeSet::new();
    for &arm in &arms {
        let known: Vec<(String, String)> = locals
            .iter()
            .filter(|l| !body.callees.contains(l.as_str()) || body.call_is_first(&statements, l))
            .filter_map(|l| body.leaves(arm, l).flatten().map(|v| ((*l).clone(), v)))
            .filter(|(l, v)| body.suits(l, v, &statements))
            .collect();
        // an arm that gives the tail nothing of its own is no sign that the tail was written there
        if known.is_empty() {
            return None;
        }
        substituted.extend(known.iter().map(|k| k.0.clone()));
        let shut = tree.nodes[arm].end - 1;
        let line = source[..shut].iter().rposition(|&c| c == '\n').map(|p| p + 1)?;
        let indent = indent_of(source, shut);
        let inner = format!("{indent}    ");
        let text = copy(&body, &statements, &known, &inner);
        edits.push((line, line, cs(&format!("{inner}{text}\n"))));
    }
    let first = tree.nodes[statements[0]].start;
    let first_line = source[..first].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let last = tree.nodes[*statements.last()?].end;
    let last = if source.get(last) == Some(&'\n') { last + 1 } else { last };
    edits.push((first_line, last, vec![]));
    edits.sort_by_key(|e| e.0);
    Some(drop_dead(&edit(source, &edits), name, &substituted))
}

/// [`calls`] without m2c's macros, which access memory and call nothing.
fn calls_a_function(text: &str) -> bool {
    re(r"\b(?!(?:if|while|for|switch|return|sizeof)\b|M2C_)[A-Za-z_]\w*\s*\(|\(\s*\*\s*[A-Za-z_]\w*\s*\)\s*\(").search(&cs(text), 0).is_some()
}

/// The statements after the function's last `switch`, up to the first call among them, written before every `break` of its
/// own (and at its end), the locals they read left as they are: the arms only set what the tail reads, the sign that the
/// tail was written in each (1798543308-fa1f). With a `default` and no other `break` of the switch, every path that
/// reached the tail runs one copy, and no other path did.
fn tail_into_cases(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = parse(source, &part.clean, part.opening, part.end)?;
    let tree = &body.tree;
    let top = &tree.nodes[0].children;
    let at = top.iter().rposition(|&c| tree.nodes[c].kind == Kind::Switch)?;
    let switch = top[at];
    let mut statements = vec![];
    for &s in &top[at + 1..] {
        if tree.nodes[s].kind != Kind::Simple || body.declares(s) || re(r"^(?:return|break|continue)\b").match_at(&cs(&tree.text(s)), 0).is_some() {
            return None;
        }
        statements.push(s);
        if calls_a_function(&tree.text(s)) {
            break;
        }
    }
    let last = *statements.last()?;
    if statements.len() < 2 || statements.len() > MAX_TAIL || !calls_a_function(&tree.text(last)) {
        return None;
    }
    let block = *tree.nodes[switch].children.first()?;
    let arms = &tree.nodes[block].children;
    if tree.nodes[block].kind != Kind::Block || !arms.iter().any(|&c| tree.nodes[c].kind == Kind::Case && tree.text(c).starts_with("default")) {
        return None;
    }
    let breaks = |id: usize| tree.nodes[id].kind == Kind::Simple && re(r"^break\s*;").match_at(&cs(&tree.text(id)), 0).is_some();
    // every `case` and every `break` that leaves this switch is a statement of its block
    let inside = |id: usize| tree.nodes[block].start < tree.nodes[id].start && tree.nodes[id].end <= tree.nodes[block].end;
    if (1..tree.nodes.len()).any(|i| inside(i) && tree.nodes[i].parent != block && (breaks(i) && tree.around(i, false) == Some(switch) || tree.nodes[i].kind == Kind::Case)) {
        return None;
    }
    let used = words(&statements.iter().map(|&s| tree.text(s)).collect::<Vec<_>>().join(" "));
    if used.iter().any(|w| body.nested.contains(w)) {
        return None;
    }
    let locals: Vec<&String> = used.iter().filter(|w| body.declared.contains(*w)).collect();
    // where a copy goes: (its place, whether it follows the arm's last statement), with whether the arm sets a local
    let mut places: Vec<(usize, bool)> = vec![];
    let mut sets = false;
    let mut open = false;
    for &c in arms {
        let text = tree.text(c);
        if breaks(c) {
            if open {
                if !sets {
                    return None;
                }
                places.push((tree.nodes[c].start, false));
            }
            (sets, open) = (false, false);
        } else if tree.nodes[c].kind != Kind::Case {
            sets |= locals.iter().any(|l| writes(&text, l));
            open = falls(tree, c);
            sets &= open;
        } else {
            open = true;
        }
    }
    if open {
        if !sets {
            return None;
        }
        places.push((tree.nodes[block].end - 1, true));
    }
    if places.len() < 2 || places.len() > MAX_GOTOS {
        return None;
    }
    let line = |at: usize| source[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let mut edits: Vec<Edit> = vec![];
    for &(place, at_end) in &places {
        if !source[line(place)..place].iter().all(|c| c.is_whitespace()) {
            return None;
        }
        let mut indent = indent_of(source, place);
        if at_end {
            indent.push_str("    ");
        }
        let text = copy(&body, &statements, &[], &indent);
        edits.push((line(place), line(place), cs(&format!("{indent}{text}\n"))));
    }
    let (first, mut end) = (line(tree.nodes[statements[0]].start), tree.nodes[last].end);
    if source.get(end) == Some(&'\n') {
        end += 1;
    }
    edits.push((first, end, vec![]));
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// The tail after the label `label`: its statements (labels among them left out) and how it is left.
fn tail_of(body: &Body, label: usize) -> Option<(Vec<usize>, Leave)> {
    let tree = &body.tree;
    let parent = tree.nodes[label].parent;
    if tree.nodes[parent].kind != Kind::Block {
        return None;
    }
    let mut statements = vec![];
    for &s in &tree.nodes[parent].children[tree.position(label) + 1..] {
        let node = &tree.nodes[s];
        match node.kind {
            // a label or a `case` the tail falls through changes nothing it runs
            Kind::Label | Kind::Case => continue,
            _ => {}
        }
        let text = tree.text(s);
        // no label or case inside a statement that is copied, and no declaration
        if re(&format!(r"(?:[{{}};]|\)|\belse)\s*(?:case\b|default\b|{IDENT}\s*:(?!:))")).search(&cs(&text), 0).is_some() {
            return None;
        }
        statements.push(s);
        if statements.len() > MAX_TAIL {
            return None;
        }
        if node.kind == Kind::Goto {
            return None;
        }
        if re(r"^return\b").match_at(&cs(&text), 0).is_some() {
            return Some((statements, Leave::Return));
        }
        if re(r"^break\s*;").match_at(&cs(&text), 0).is_some() {
            return Some((statements, Leave::Break));
        }
    }
    let last = match statements.last() {
        Some(&l) => l,
        None => return None,
    };
    let leave = Leave::Falls(tree.next(last));
    Some((statements, leave))
}

/// What must follow the copy at `site` for control to go where the tail sends it: `None` when it can't.
fn closing(body: &Body, label: usize, statements: &[usize], leave: &Leave, site: usize) -> Option<String> {
    let tree = &body.tree;
    let jumps = statements.iter().any(|&s| re(r"\b(?:break|continue)\b").search(&cs(&tree.text(s)), 0).is_some());
    // `break` and `continue` in the copy must mean what they meant after the label
    if jumps && (tree.around(site, false) != tree.around(label, false) || tree.around(site, true) != tree.around(label, true)) {
        return None;
    }
    match leave {
        Leave::Return | Leave::Break => Some(String::new()),
        Leave::Falls(wanted) => {
            let falls = tree.next(site);
            if falls == *wanted {
                return Some(String::new());
            }
            match wanted {
                Next::Return(text) => Some(text.clone()),
                Next::End if re(&format!(r"\bvoid\s+{IDENT}\s*\(")).search(tree.clean, 0).is_some() => Some("return;".into()),
                _ => {
                    let around = tree.around(site, false)?;
                    (tree.next(around) == *wanted).then(|| "break;".into())
                }
            }
        }
    }
}

/// The statements' source with each of `values` in place, one per line at `indent`.
fn copy(body: &Body, statements: &[usize], values: &[(String, String)], indent: &str) -> String {
    let mut out = vec![];
    // a value goes in up to the first statement that writes the local again
    let mut live: Vec<(String, String)> = values.to_vec();
    for &s in statements {
        let node = &body.tree.nodes[s];
        let mut text: String = body.source[node.start..node.end].iter().collect();
        let clean = body.tree.text(s);
        live.retain(|(name, _)| {
            let set_first = node.kind == Kind::Simple && re(&format!(r"^{name}\s*=(?!=)")).match_at(&cs(&clean), 0).is_some();
            !(set_first && !mentions(clean.split_once('=').map(|p| p.1).unwrap_or(""), name)) && (node.kind == Kind::Simple || !writes(&clean, name))
        });
        for (name, value) in &live {
            let chars = cs(&text);
            let mut masked = super::csource::blank(&chars);
            masked.truncate(chars.len());
            let target = re(&format!(r"(?<![\w.>&]){name}\b(?!\s*(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%&|^])=))"));
            let edits: Vec<Edit> = finditer(&target, &masked, 0, masked.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(value))).collect();
            text = edit(&chars, &edits).iter().collect();
        }
        live.retain(|(name, _)| !writes(&clean, name));
        out.push(text);
    }
    let lead = format!("\n{indent}");
    out.join(&lead)
}

fn indent_of(source: &[char], at: usize) -> String {
    let start = source[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    source[start..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

fn parse<'a>(source: &'a [char], clean: &'a [char], opening: usize, end: usize) -> Option<Body<'a>> {
    let mut tree = Tree { clean, nodes: vec![] };
    tree.push(Kind::Block, opening, 0);
    let shut = close(clean, opening, '{', '}')? - 1;
    let mut at = tree.blank_until(opening + 1, shut);
    while at < shut {
        at = tree.statement(at, shut, 0, 0)?;
        at = tree.blank_until(at, shut);
    }
    tree.nodes[0].end = shut + 1;
    let _ = end;
    let declaration = re(&format!(r"^(?:(?:register|volatile|const|static|unsigned|signed|struct|union)\s+)*(?!return\b|goto\b|case\b|else\b){IDENT}\b[\s*]*(?<=[\s*])({IDENT})\s*(?:\[[^\]]*\]\s*)*(?:=[^;]*)?;$"));
    let (mut declared, mut nested) = (BTreeSet::new(), BTreeSet::new());
    let mut types = BTreeMap::new();
    for (id, node) in tree.nodes.iter().enumerate() {
        if node.kind != Kind::Simple {
            continue;
        }
        let text = cs(&tree.text(id));
        if let Some(m) = declaration.match_at(&text, 0) {
            let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            if node.parent != 0 {
                nested.insert(name.clone());
            }
            types.insert(name.clone(), text[..m[2].unwrap()].iter().collect::<String>());
            declared.insert(name);
        }
    }
    let pointer = re(&format!(r"^{IDENT}[\s*]*\(\s*\*\s*({IDENT})\s*\)\s*\([^()]*\)\s*;$"));
    let mut callees = BTreeSet::new();
    for (id, node) in tree.nodes.iter().enumerate() {
        if node.kind == Kind::Simple && node.parent == 0 {
            let text = cs(&tree.text(id));
            if let Some(m) = pointer.match_at(&text, 0) {
                let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
                declared.insert(name.clone());
                callees.insert(name);
            }
        }
    }
    // the parameters
    let head_start = clean[..opening].iter().rposition(|&c| c == '(').unwrap_or(opening);
    let head: String = clean[head_start..opening].iter().collect();
    declared.extend(words(&head));
    for parameter in head.trim().trim_start_matches('(').trim_end_matches(')').split(',') {
        let parameter = parameter.trim();
        let name = parameter.rsplit(|c: char| !word(c)).next().unwrap_or("");
        if !name.is_empty() && name.len() < parameter.len() {
            types.insert(name.to_string(), parameter[..parameter.len() - name.len()].to_string());
        }
    }
    let inside: String = clean[opening..shut].iter().collect();
    let inside = cs(&inside);
    let address = re(&format!(r"(?&)\s*\(?\s*({IDENT})\b"));
    let taken = finditer(&address, &inside, 0, inside.len()).iter().map(|m| inside[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect();
    Some(Body { source, tree, declared, nested, callees, types, taken })
}

/// `if (c) { ..; goto L; } S.. ; K` where `L:` ends what `K` does: `if (c) { .. } else { S.. K }`, the label and the `goto`
/// gone (the label stays while another `goto` needs it). Taken for the nearest `goto` before the label that ends an `if`
/// without `else`.
fn skip_as_else(source: &[char], name: &[char], label_name: &str) -> Option<Text> {
    let part = view(source, name)?;
    let body = parse(source, &part.clean, part.opening, part.end)?;
    let tree = &body.tree;
    let (label, gotos) = sites(&body, part.opening, part.end, label_name)?;
    let g = *gotos.iter().filter(|&&g| g < label).last()?;
    let only = gotos.len() == 1;
    let holder = tree.nodes[label].parent;
    if tree.nodes[holder].kind != Kind::Block {
        return None;
    }
    let arm = tree.nodes[g].parent;
    if tree.nodes[arm].kind != Kind::Block || tree.nodes[arm].children.last() != Some(&g) {
        return None;
    }
    let test = tree.nodes[arm].parent;
    if tree.nodes[test].kind != Kind::If || tree.nodes[test].children != [arm] {
        return None;
    }
    let outer = tree.nodes[test].parent;
    if tree.nodes[outer].kind != Kind::Block {
        return None;
    }
    // `if (c) { ..; goto L; } S..; L: rest`, all in one block: `S..` is the `else`, and nothing is copied
    if holder == outer {
        return forward_else(source, &body, test, g, label, only);
    }
    // the sibling of the `if` that holds the label: everything from the `if` to it is what the `goto` skips
    let mut at = label;
    while at != 0 && tree.nodes[at].parent != outer {
        at = tree.nodes[at].parent;
    }
    if at == 0 {
        return None;
    }
    // what runs from the label: nothing (it ends its block), or a plain tail that then falls where the skipped run does
    let tail = if tree.nodes[holder].children.last() == Some(&label) {
        None
    } else {
        Some(tail_of(&body, label)?)
    };
    let (from, to) = (tree.position(test) + 1, tree.position(at));
    let falls = match &tail {
        None => tree.next(label),
        Some((statements, Leave::Falls(next))) => {
            if statements.iter().any(|&s| re(r"\b(?:break|continue)\b").search(&cs(&tree.text(s)), 0).is_some()) {
                return None;
            }
            next.clone()
        }
        Some(_) => return None,
    };
    if to < from || falls != tree.next(at) {
        return None;
    }
    let skipped = &tree.nodes[outer].children[from..=to];
    // no declaration may move into the new block
    if skipped.iter().any(|&s| tree.nodes[s].kind == Kind::Case || body.declares(s)) {
        return None;
    }
    let indent = indent_of(source, tree.nodes[test].start);
    let (first, last) = (tree.nodes[skipped[0]].start, tree.nodes[skipped[skipped.len() - 1]].end);
    let line = |at: usize| source[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let own_line = |start: usize, end: usize| {
        let from = line(start);
        if source[from..start].iter().all(|c| c.is_whitespace()) && source.get(end) == Some(&'\n') { (from, end + 1) } else { (start, end) }
    };
    let (goto_from, goto_to) = own_line(tree.nodes[g].start, tree.nodes[g].end);
    let (label_from, label_to) = own_line(tree.nodes[label].start, tree.nodes[label].end);
    let dropped = if only { vec![(label_from - first, label_to - first, vec![])] } else { vec![] };
    let inner: String = edit(&source[first..last], &dropped).iter().collect();
    let mut substituted: BTreeSet<String> = BTreeSet::new();
    let goto_edit = match &tail {
        None => (goto_from, goto_to, vec![]),
        Some((statements, _)) => {
            let used = words(&statements.iter().map(|&s| tree.text(s)).collect::<Vec<_>>().join(" "));
            if used.iter().any(|w| body.nested.contains(w)) {
                return None;
            }
            let known: Vec<(String, String)> = used.iter().filter(|w| body.declared.contains(*w)).filter_map(|l| body.reaching(g, l).map(|v| (l.clone(), v))).filter(|(l, v)| body.suits(l, v, statements)).collect();
            if only {
                substituted.extend(known.iter().map(|k| k.0.clone()));
            }
            let inner = indent_of(source, tree.nodes[g].start);
            (tree.nodes[g].start, tree.nodes[g].end, cs(&copy(&body, statements, &known, &inner)))
        }
    };
    let edits = vec![
        goto_edit,
        (tree.nodes[test].end, last, cs(&format!(" else {{\n{indent}    {inner}\n{indent}}}"))),
    ];
    Some(drop_dead(&edit(source, &edits), name, &substituted))
}

/// The `goto` at the end of `test`'s arm skips the statements between `test` and the label beside it: they are its `else`.
fn forward_else(source: &[char], body: &Body, test: usize, g: usize, label: usize, only: bool) -> Option<Text> {
    let tree = &body.tree;
    let outer = tree.nodes[test].parent;
    let (from, to) = (tree.position(test) + 1, tree.position(label));
    if to <= from {
        return None;
    }
    let skipped = &tree.nodes[outer].children[from..to];
    if skipped.iter().any(|&s| matches!(tree.nodes[s].kind, Kind::Case | Kind::Label) || body.declares(s)) {
        return None;
    }
    let indent = indent_of(source, tree.nodes[test].start);
    let (first, last) = (tree.nodes[skipped[0]].start, tree.nodes[skipped[skipped.len() - 1]].end);
    let inner: String = source[first..last].iter().collect();
    let mut edits = vec![];
    for id in if only { vec![g, label] } else { vec![g] } {
        let (start, end) = (tree.nodes[id].start, tree.nodes[id].end);
        let line = source[..start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        let own = source[line..start].iter().all(|c| c.is_whitespace()) && source.get(end) == Some(&'\n');
        edits.push(if own { (line, end + 1, vec![]) } else { (start, end, vec![]) });
    }
    edits.push((tree.nodes[test].end, last, cs(&format!(" else {{\n{indent}    {inner}\n{indent}}}"))));
    Some(edit(source, &edits))
}

/// The one label of that name and the `goto`s to it, when nothing else mentions it.
fn sites(body: &Body, opening: usize, end: usize, label_name: &str) -> Option<(usize, Vec<usize>)> {
    let tree = &body.tree;
    let jump = re(&format!(r"^goto\s+{label_name}\s*;$"));
    let labels: Vec<usize> = (1..tree.nodes.len()).filter(|&i| tree.nodes[i].kind == Kind::Label && tree.text(i).trim_end_matches(':').trim() == label_name).collect();
    let &[label] = labels.as_slice() else { return None };
    let gotos: Vec<usize> = (1..tree.nodes.len()).filter(|&i| tree.nodes[i].kind == Kind::Goto && jump.match_at(&cs(&tree.text(i)), 0).is_some()).collect();
    // every mention of the label is one of these (`&&label` or a goto in a macro would be left behind)
    let all = finditer(&re(&format!(r"\b{label_name}\b")), tree.clean, opening, end).len();
    (!gotos.is_empty() && gotos.len() <= MAX_SITES && all == gotos.len() + 1).then_some((label, gotos))
}

/// The function with `label`'s tail written at every `goto` to it and at the label itself.
fn write_back(source: &[char], name: &[char], label_name: &str, need_value: bool, plain: bool) -> Option<Text> {
    let part = view(source, name)?;
    let body = parse(source, &part.clean, part.opening, part.end)?;
    let tree = &body.tree;
    let (label, gotos) = sites(&body, part.opening, part.end, label_name)?;
    let (statements, leave) = tail_of(&body, label)?;
    let tail_text: String = statements.iter().map(|&s| tree.text(s)).collect::<Vec<_>>().join(" ");
    let used = words(&tail_text);
    if used.iter().any(|w| body.nested.contains(w)) {
        return None;
    }
    // the locals the tail only reads before anything in it writes them: the candidates for a value
    let locals: Vec<&String> = used.iter().filter(|w| body.declared.contains(*w)).collect();
    let usable = |l: &str| !body.callees.contains(l) || body.call_is_first(&statements, l);
    let values = |site: usize| -> Vec<(String, String)> { locals.iter().filter(|l| usable(l)).filter_map(|l| body.reaching(site, l).map(|v| ((*l).clone(), v))).filter(|(l, v)| body.suits(l, v, &statements)).collect() };
    let mut edits: Vec<Edit> = vec![];
    let mut substituted: BTreeSet<String> = BTreeSet::new();
    for &g in &gotos {
        if statements.iter().any(|&s| tree.nodes[s].start <= tree.nodes[g].start && tree.nodes[g].end <= tree.nodes[s].end) {
            return None;
        }
        let tail_close = closing(&body, label, &statements, &leave, g)?;
        let known = values(g);
        substituted.extend(known.iter().map(|k| k.0.clone()));
        let node = &tree.nodes[g];
        let braced = tree.nodes[node.parent].kind == Kind::Block;
        let indent = indent_of(source, node.start);
        let inner = if braced { indent.clone() } else { format!("{indent}    ") };
        let mut text = copy(&body, &statements, &known, &inner);
        if !tail_close.is_empty() {
            text = format!("{text}\n{inner}{tail_close}");
        }
        if !braced {
            text = format!("{{\n{inner}{text}\n{indent}}}");
        }
        edits.push((node.start, node.end, cs(&text)));
    }
    // where the tail stands: its own values, up to the first label other gotos still reach
    let known = values(label);
    let parent = tree.nodes[label].parent;
    let first_other = tree.nodes[parent].children[tree.position(label) + 1..].iter().copied().find(|&c| matches!(tree.nodes[c].kind, Kind::Label | Kind::Case));
    let here: Vec<usize> = statements.iter().copied().filter(|&s| first_other.is_none_or(|l| tree.nodes[s].start < tree.nodes[l].start)).collect();
    substituted.extend(known.iter().map(|k| k.0.clone()));
    let label_start = tree.nodes[label].start;
    let line_start = source[..label_start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let alone = source[line_start..label_start].iter().all(|c| c.is_whitespace()) && source.get(tree.nodes[label].end).is_some_and(|c| *c == '\n');
    if alone {
        edits.push((line_start, tree.nodes[label].end + 1, vec![]));
    } else {
        edits.push((label_start, tree.nodes[label].end, vec![]));
    }
    for &s in &here {
        let node = &tree.nodes[s];
        let text = copy(&body, &here[..=here.iter().position(|&h| h == s)?], &known, "\u{0}");
        let text = text.rsplit("\n\u{0}").next()?.to_string();
        edits.push((node.start, node.end, cs(&text)));
    }
    // a tail that takes no value into any copy is plain duplication, which cross-jumping leaves no sign of: without this
    // the module offered a child on a fifth of all saved drafts
    let lone_return = statements.len() == 1 && matches!(leave, Leave::Return);
    if !plain && substituted.is_empty() && (need_value || !lone_return) && !parked(&body, &statements, &gotos) {
        return None;
    }
    let out = edit(source, &edits);
    Some(drop_dead(&out, name, &substituted))
}

/// A tail that begins by storing a join local in a global, reached only by `goto`s that each follow an assignment to that
/// local: m2c's `v = K; goto L; .. L: G = v;` where the values are not constants on every path. The copies give each arm
/// its own store, which the compiler merges again with the value in the jump's delay slot.
fn parked(body: &Body, statements: &[usize], gotos: &[usize]) -> bool {
    let tree = &body.tree;
    let Some(&first) = statements.first() else { return false };
    let text = cs(&tree.text(first));
    let Some(m) = re(&format!(r"^({IDENT})\s*=(?!=)\s*({IDENT})\s*;$")).match_at(&text, 0) else { return false };
    let group = |i: usize| -> String { text[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].iter().collect() };
    let (global, local) = (group(1), group(2));
    !body.declared.contains(&global)
        && body.declared.contains(&local)
        && gotos.iter().all(|&g| {
            let parent = tree.nodes[g].parent;
            tree.nodes[parent].kind == Kind::Block
                && tree.position(g) > 0
                && writes(&tree.text(tree.nodes[parent].children[tree.position(g) - 1]), &local)
        })
}

/// Constant assignments to a local nothing reads any more go, and its declaration with them.
fn drop_dead(source: &[char], name: &[char], locals: &BTreeSet<String>) -> Text {
    let mut current = source.to_vec();
    for local in locals {
        let Some(part) = view(&current, name) else { break };
        let Some(body) = parse(&current, &part.clean, part.opening, part.end) else { break };
        let tree = &body.tree;
        let set = re(&format!(r"^{local}\s*=(?!=)\s*([^;=]+?)\s*;$"));
        let declaration = re(&format!(r"^(?:register\s+)?(?:(?:unsigned|signed|struct)\s+)?{IDENT}\b[\s*]*(?<=[\s*]){local}\s*;$"));
        let pointer = re(&format!(r"^{IDENT}[\s*]*\(\s*\*\s*{local}\s*\)\s*\([^()]*\)\s*;$"));
        let mut edits: Vec<Edit> = vec![];
        let mut accounted = 0;
        let mut declared_here = false;
        for id in 1..tree.nodes.len() {
            let node = &tree.nodes[id];
            if node.kind != Kind::Simple {
                continue;
            }
            let text = cs(&tree.text(id));
            let is_set = set.match_at(&text, 0).is_some_and(|m| {
                let value: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
                body.constant(&value) || body.loadable(local, &value)
            });
            let is_declaration = declaration.match_at(&text, 0).is_some() || pointer.match_at(&text, 0).is_some();
            if !is_set && !is_declaration {
                continue;
            }
            declared_here |= is_declaration;
            accounted += 1;
            let line_start = current[..node.start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
            let own_line = current[line_start..node.start].iter().all(|c| c.is_whitespace()) && current.get(node.end) == Some(&'\n');
            if tree.nodes[node.parent].kind != Kind::Block {
                // `if (c) v = 1;`: an empty statement keeps the `if`
                edits.push((node.start, node.end, cs(";")));
            } else if own_line {
                edits.push((line_start, node.end + 1, vec![]));
            } else {
                edits.push((node.start, node.end, vec![]));
            }
        }
        let mentions = finditer(&re(&format!(r"(?<![\w.>]){local}\b")), tree.clean, part.opening, part.end).len();
        if declared_here && mentions == accounted {
            current = edit(&current, &edits);
        }
    }
    current
}

/// Whether `child` has done away with a function pointer local of `source`.
fn called_directly(source: &[char], child: &[char], name: &[char]) -> bool {
    let callees = |text: &[char]| -> usize {
        let Some(part) = view(text, name) else { return 0 };
        parse(text, &part.clean, part.opening, part.end).map_or(0, |b| b.callees.len())
    };
    callees(child) < callees(source)
}

fn labels_of(source: &[char], name: &[char]) -> Vec<String> {
    let Some(part) = view(source, name) else { return vec![] };
    let jumps = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let mut out: Vec<String> = vec![];
    for m in finditer(&jumps, &part.clean, part.opening, part.end) {
        let label: String = part.clean[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// m2c's rotated counted loop, `i = 0; top: ..; i += 1; ..; v = i < N; ..; j += K; if (v == 0) { return; } goto top;`
/// (the compare written on every path, its result parked in `v`), as `for (i = 0; i < N; i++, j += K)`. Taken only when
/// the step is a statement of the loop's own, nothing reads `i` after it but that compare, the loop ends the function
/// and no `continue`, `break` or other `goto` is in it: the body then runs for the same values in the same order.
fn counted_for(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(body) = parse(source, &part.clean, part.opening, part.end) else { return vec![] };
    let tree = &body.tree;
    if re(&format!(r"\bvoid\s+{}\s*\(", name.iter().collect::<String>())).search(tree.clean, 0).is_none() {
        return vec![];
    }
    let top = tree.nodes[0].children.clone();
    let Some(&last) = top.last() else { return vec![] };
    let flat = |id: usize| tree.text(id).split_whitespace().collect::<Vec<_>>().join(" ");
    // the loop: where it starts among the function's statements, the statements of one turn, and the text it takes
    let (begin, turn) = if tree.nodes[last].kind == Kind::Goto {
        let label = flat(last).trim_start_matches("goto").trim_end_matches(';').trim().to_string();
        let Some((target, gotos)) = sites(&body, part.opening, part.end, &label) else { return vec![] };
        if gotos.len() != 1 || tree.nodes[target].parent != 0 {
            return vec![];
        }
        let at = tree.position(target);
        (at, top[at + 1..top.len() - 1].to_vec())
    } else {
        let head = flat(last);
        let endless = re(r"^(?:while \( ?1 ?\)|for \( ?; ?; ?\)) ?\{");
        if tree.nodes[last].kind != Kind::Loop || endless.match_at(&cs(&head), 0).is_none() {
            return vec![];
        }
        let block = tree.nodes[last].children[0];
        (top.len() - 1, tree.nodes[block].children.clone())
    };
    // the exit test and the steps beside it
    let step = re(r"^([A-Za-z_]\w*) ?(?:\+\+|\+= ?(0[xX][0-9a-fA-F]+|\d+)) ?;$");
    let leave = re(r"^if \( ?(.+?) ?\) ?(?:\{ ?return ?; ?\}|return ?;)$");
    let Some(test_at) = turn.iter().rposition(|&s| tree.nodes[s].kind == Kind::If && leave.match_at(&cs(&flat(s)), 0).is_some()) else { return vec![] };
    // a step after the test did not run on the last turn, and in the `for` it does: only a local nothing reads later
    let dead = |s: usize| {
        let text = cs(&flat(s));
        step.match_at(&text, 0).is_some_and(|m| {
            let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
            body.types.get(&name).is_some_and(|t| !t.contains("static")) && !body.taken.contains(&name)
        })
    };
    if turn[test_at + 1..].iter().any(|&s| !dead(s)) {
        return vec![];
    }
    let test = cs(&flat(turn[test_at]));
    let Some(m) = leave.match_at(&test, 0) else { return vec![] };
    let condition: String = test[m[2].unwrap()..m[3].unwrap()].iter().collect();
    let direct = re(r"^(?:! ?\( ?([A-Za-z_]\w*) ?< ?(\d+) ?\)|([A-Za-z_]\w*) ?>= ?(\d+))$");
    let parked = re(r"^(?:! ?([A-Za-z_]\w*)|([A-Za-z_]\w*) ?== ?0)$");
    let grab = |text: &[char], m: &[Option<usize>], a: usize, b: usize| -> Option<String> {
        let g = |n: usize| Some(text[(*m.get(2 * n)?)?..(*m.get(2 * n + 1)?)?].iter().collect::<String>());
        g(a).or_else(|| g(b))
    };
    let c = cs(&condition);
    let (flag, counter, bound) = if let Some(m) = direct.match_at(&c, 0) {
        let (Some(i), Some(n)) = (grab(&c, &m, 1, 3), grab(&c, &m, 2, 4)) else { return vec![] };
        (None, i, n)
    } else if let Some(m) = parked.match_at(&c, 0) {
        let Some(v) = grab(&c, &m, 1, 2) else { return vec![] };
        let set = re(&format!(r"^{v} ?= ?\(?([A-Za-z_]\w*) ?< ?(\d+)\)? ?;$"));
        let mut seen: Option<(String, String)> = None;
        for id in 1..tree.nodes.len() {
            if tree.nodes[id].kind != Kind::Simple {
                continue;
            }
            let text = cs(&flat(id));
            if let Some(m) = set.match_at(&text, 0) {
                let (Some(i), Some(n)) = (grab(&text, &m, 1, 1), grab(&text, &m, 2, 2)) else { return vec![] };
                if seen.as_ref().is_some_and(|s| *s != (i.clone(), n.clone())) {
                    return vec![];
                }
                seen = Some((i, n));
            }
        }
        let Some((i, n)) = seen else { return vec![] };
        (Some(v), i, n)
    } else {
        return vec![];
    };
    if bound.parse::<u64>().is_ok_and(|n| n == 0) || !body.declared.contains(&counter) {
        return vec![];
    }
    let increment = re(&format!(r"^{counter} ?(?:\+\+|\+= ?1) ?;$"));
    let steps_at: Vec<usize> = (0..turn.len()).filter(|&k| increment.match_at(&cs(&flat(turn[k])), 0).is_some()).collect();
    let &[stepped] = steps_at.as_slice() else { return vec![] };
    if stepped >= test_at {
        return vec![];
    }
    // every mention of the flag is its assignment (set on the way to the test) or the test
    let flag_set = flag.as_ref().map(|v| re(&format!(r"^{v} ?= ?\(?{counter} ?< ?{bound}\)? ?;$")));
    let inside = |id: usize, outer: usize| tree.nodes[outer].start <= tree.nodes[id].start && tree.nodes[id].end <= tree.nodes[outer].end;
    let mut sets: Vec<usize> = vec![];
    if let Some(set) = &flag_set {
        sets = (1..tree.nodes.len()).filter(|&id| tree.nodes[id].kind == Kind::Simple && set.match_at(&cs(&flat(id)), 0).is_some()).collect();
        let v = flag.as_deref().unwrap_or("");
        let count = finditer(&re(&format!(r"(?<![\w.>]){v}\b")), tree.clean, part.opening, part.end).len();
        // declaration, the assignments, the test; each assignment after the step, and one on every path to the test
        if count != sets.len() + 2
            || sets.iter().any(|&id| !turn[stepped + 1..test_at].iter().any(|&s| inside(id, s)))
            || !turn[stepped + 1..test_at].iter().any(|&s| body.always(s, &sets))
        {
            return vec![];
        }
    }
    // the turn as a whole: nothing jumps about, and nothing reads the counter after its step
    for id in 1..tree.nodes.len() {
        if !turn.iter().any(|&s| inside(id, s)) {
            continue;
        }
        if tree.nodes[id].kind == Kind::Goto {
            return vec![];
        }
        // a `break` or `continue` of the loop's own would mean something else in a `for`
        let text = cs(&flat(id));
        let jump = re(r"^(?:(continue)|break) ?;$").match_at(&text, 0);
        if let Some(m) = jump.filter(|_| tree.nodes[id].kind == Kind::Simple) {
            if !tree.around(id, m[2].is_some()).is_some_and(|b| turn.iter().any(|&s| inside(b, s))) {
                return vec![];
            }
        }
    }
    for (k, &s) in turn.iter().enumerate() {
        if k == stepped {
            continue;
        }
        let mut text = tree.text(s);
        for &id in sets.iter().filter(|&&id| inside(id, s)) {
            text = text.replacen(&tree.text(id), ";", 1);
        }
        if k == test_at && flag.is_none() {
            continue;
        }
        if k > stepped && mentions(&text, &counter) || k < stepped && writes(&text, &counter) {
            return vec![];
        }
    }
    // `i = 0;` before the loop, with only other constants set in between
    let zero = re(&format!(r"^{counter} ?= ?0 ?;$"));
    let constant_set = re(r"^[A-Za-z_]\w* ?= ?(?:0[xX][0-9a-fA-F]+|\d+) ?;$");
    let mut initial = None;
    for &s in top[..begin].iter().rev() {
        let text = cs(&flat(s));
        if zero.match_at(&text, 0).is_some() {
            initial = Some(s);
            break;
        }
        if constant_set.match_at(&text, 0).is_none() || mentions(&flat(s), &counter) {
            break;
        }
    }
    let Some(initial) = initial else { return vec![] };
    let trailing: Vec<usize> = (0..turn.len()).filter(|&k| k != stepped && k != test_at && step.match_at(&cs(&flat(turn[k])), 0).is_some() && (k > test_at || turn[k + 1..test_at].iter().all(|&s| step.match_at(&cs(&flat(s)), 0).is_some()))).collect();
    let line = |at: usize| source[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
    let own_line = |start: usize, end: usize| {
        let from = line(start);
        if source[from..start].iter().all(|c| c.is_whitespace()) && source.get(end) == Some(&'\n') { (from, end + 1) } else { (start, end) }
    };
    let indent = indent_of(source, tree.nodes[initial].start);
    let mut out = vec![];
    for in_header in [true, false] {
        if !in_header && trailing.is_empty() {
            continue;
        }
        let mut lines = vec![];
        for (k, &s) in turn.iter().enumerate() {
            if k == stepped || k == test_at || in_header && trailing.contains(&k) || sets.contains(&s) {
                continue;
            }
            let node = &tree.nodes[s];
            let mut edits: Vec<Edit> = vec![];
            for &id in sets.iter().filter(|&&id| inside(id, s)) {
                let (a, b) = own_line(tree.nodes[id].start, tree.nodes[id].end);
                let b = if tree.nodes[tree.nodes[id].parent].kind == Kind::Block { b } else { return vec![] };
                edits.push((a - node.start, b - node.start, vec![]));
            }
            let text: String = edit(&source[node.start..node.end], &edits).iter().collect();
            let text = re_sub_empty_else(&text);
            lines.push(text);
        }
        let mut header = format!("{counter}++");
        if in_header {
            for &k in &trailing {
                header.push_str(&format!(", {}", flat(turn[k]).trim_end_matches(';').trim_end()));
            }
        }
        let inner = format!("\n{indent}    ");
        let loop_text = format!("for ({counter} = 0; {counter} < {bound}; {header}) {{{inner}{}\n{indent}}}", lines.join(&inner));
        let (mut from, to) = (tree.nodes[top[begin]].start, tree.nodes[last].end);
        let mut loop_text = loop_text;
        // a label stands at the margin: the loop goes where the statements stand
        if source[line(from)..from].iter().all(|c| c.is_whitespace()) {
            from = line(from);
            loop_text = format!("{indent}{loop_text}");
        }
        let (a, b) = own_line(tree.nodes[initial].start, tree.nodes[initial].end);
        let mut edits: Vec<Edit> = vec![(a, b, vec![]), (from, to, cs(&loop_text))];
        if let Some(v) = &flag {
            let declaration = re(&format!(r"^[A-Za-z_]\w* {v} ?;$"));
            for &s in &top {
                if declaration.match_at(&cs(&flat(s)), 0).is_some() {
                    let (a, b) = own_line(tree.nodes[s].start, tree.nodes[s].end);
                    edits.push((a, b, vec![]));
                }
            }
        }
        let child = edit(source, &edits);
        if in_header {
            // a second counter that only ever held `i * stride` is that product
            let folded = trailing.iter().filter_map(|&k| {
                let text = flat(turn[k]);
                let (other, stride) = text.trim_end_matches(';').split_once("+=")?;
                fold_stride(&child, &counter, other.trim(), stride.trim())
            });
            let folded: Vec<Text> = folded.collect();
            out.push(child);
            out.extend(folded);
        } else {
            out.push(child);
        }
    }
    out
}

/// `for (i = 0; ..; i++, j += K)` with `j` set to 0 before it and read only inside it: each `j` is `i * K`.
fn fold_stride(source: &[char], counter: &str, other: &str, stride: &str) -> Option<Text> {
    let text: String = source.iter().collect();
    let step = format!(", {other} += {stride}");
    let set = re(&format!(r"\n[ \t]*{other} ?= ?0 ?;(?=\n)"));
    let declaration = re(&format!(r"\n[ \t]*[A-Za-z_]\w* {other} ?;(?=\n)"));
    if !text.contains(&step) || set.search(source, 0).is_none() || declaration.search(source, 0).is_none() {
        return None;
    }
    let mut current = cs(&text.replacen(&step, "", 1));
    for pattern in [&set, &declaration] {
        let m = pattern.search(&current, 0)?;
        current = edit(&current, &[(m[0]?, m[1]?, vec![])]);
    }
    let start = re(&format!(r"\bfor \({counter} = 0; ")).search(&current, 0)?[0]?;
    let open = start + current[start..].iter().position(|&c| c == '{')?;
    let shut = close(&current, open, '{', '}')?;
    let masked = super::csource::blank(&current);
    let reads = finditer(&re(&format!(r"(?<![\w.>&]){other}\b(?!\s*(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%&|^])=))")), &masked, 0, masked.len());
    let all = finditer(&re(&format!(r"(?<![\w.>]){other}\b")), &masked, 0, masked.len());
    if reads.len() != all.len() || reads.iter().any(|m| m[0].is_none_or(|a| a < open || a >= shut)) {
        return None;
    }
    let product = cs(&format!("({counter} * {stride})"));
    let edits: Vec<Edit> = reads.iter().filter_map(|m| Some((m[0]?, m[1]?, product.clone()))).collect();
    Some(edit(&current, &edits))
}

/// `} else { }` left where an arm only parked the compare.
fn re_sub_empty_else(text: &str) -> String {
    let t = cs(text);
    let empty = re(r"\s*\belse\s*\{\s*\}");
    let edits: Vec<Edit> = finditer(&empty, &t, 0, t.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), vec![])).collect();
    edit(&t, &edits).iter().collect()
}

/// Whether control can reach the end of the statement `id`.
fn falls(tree: &Tree, id: usize) -> bool {
    let node = &tree.nodes[id];
    match node.kind {
        Kind::Goto => false,
        Kind::Simple => !re(r"^(?:return\b|break\s*;|continue\s*;)").match_at(&cs(&tree.text(id)), 0).is_some(),
        Kind::Block => node.children.last().is_none_or(|&c| falls(tree, c)),
        Kind::If => node.children.len() < 2 || node.children.iter().any(|&c| falls(tree, c)),
        _ => true,
    }
}

/// The statements after an `if` around the `goto` `g`, which the arm holding `g` never reaches, moved to the end of the
/// other arm (made an `else` when there is none). Every path runs what it ran: only the other arm got to them.
fn sink_one(source: &[char], body: &Body, g: usize) -> Option<Text> {
    let tree = &body.tree;
    let mut x = g;
    loop {
        if x == 0 {
            return None;
        }
        let p = tree.nodes[x].parent;
        match tree.nodes[p].kind {
            Kind::Block => {
                let rest = &tree.nodes[p].children[tree.position(x) + 1..];
                if rest.is_empty() {
                    x = p;
                    continue;
                }
                if tree.nodes[x].kind != Kind::If || rest.iter().any(|&s| tree.nodes[s].kind == Kind::Case || body.declares(s)) {
                    return None;
                }
                let arms = &tree.nodes[x].children;
                let holds = |a: usize| tree.nodes[a].start <= tree.nodes[g].start && tree.nodes[g].end <= tree.nodes[a].end;
                let at = arms.iter().position(|&a| holds(a))?;
                // a block's own local of a moved statement's name would be read there in its place
                if falls(tree, arms[at]) || rest.iter().any(|&s| words(&tree.text(s)).iter().any(|w| body.nested.contains(w))) {
                    return None;
                }
                let line = |at: usize| source[..at].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                let (mut first, mut last) = (tree.nodes[rest[0]].start, tree.nodes[rest[rest.len() - 1]].end);
                let moved: String = source[first..last].iter().collect();
                if source[line(first)..first].iter().all(|c| c.is_whitespace()) && source.get(last) == Some(&'\n') {
                    first = line(first);
                    last += 1;
                }
                let indent = indent_of(source, tree.nodes[x].start);
                let into = match arms.get(1 - at) {
                    None => (tree.nodes[x].end, tree.nodes[x].end, cs(&format!(" else {{\n{indent}    {moved}\n{indent}}}"))),
                    Some(&other) if tree.nodes[other].kind == Kind::Block && falls(tree, other) => {
                        let shut = tree.nodes[other].end - 1;
                        let at = line(shut);
                        if !source[at..shut].iter().all(|c| c.is_whitespace()) {
                            return None;
                        }
                        (at, at, cs(&format!("{indent}    {moved}\n")))
                    }
                    Some(_) => return None,
                };
                return Some(edit(source, &[into, (first, last, vec![])]));
            }
            Kind::If => x = p,
            _ => return None,
        }
    }
}

/// `source` with statements sunk until a copy of `label_name`'s tail falls right at every `goto`.
fn sink(source: &[char], name: &[char], label_name: &str) -> Option<Text> {
    let mut current = source.to_vec();
    for _ in 0..8 {
        let part = view(&current, name)?;
        let body = parse(&current, &part.clean, part.opening, part.end)?;
        let (label, gotos) = sites(&body, part.opening, part.end, label_name)?;
        let (statements, leave) = tail_of(&body, label)?;
        let Some(&g) = gotos.iter().find(|&&g| closing(&body, label, &statements, &leave, g).is_none()) else { return Some(current) };
        current = sink_one(&current, &body, g)?;
    }
    None
}

/// Whether some `goto` sits under two tests of one local against constants: m2c's ladder for a `switch`, whose arms it
/// cross-jumped. Without this sign a tail copied with its locals as they are compiles to what it compiled to.
fn in_compare_tree(source: &[char], name: &[char]) -> bool {
    let Some(part) = view(source, name) else { return false };
    let Some(body) = parse(source, &part.clean, part.opening, part.end) else { return false };
    let tree = &body.tree;
    let test = re(&format!(r"^if\s*\(\s*({IDENT})\s*(?:==|!=|<=|>=|<|>)\s*-?(?:0[xX][0-9a-fA-F]+|\d+)\s*\)"));
    (1..tree.nodes.len()).filter(|&i| tree.nodes[i].kind == Kind::Goto).any(|g| {
        let mut seen: Vec<String> = vec![];
        let mut at = g;
        while at != 0 {
            at = tree.nodes[at].parent;
            if tree.nodes[at].kind != Kind::If {
                continue;
            }
            let text = cs(&tree.text(at));
            if let Some(m) = test.match_at(&text, 0) {
                let tested: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
                if body.declared.contains(&tested) {
                    if seen.contains(&tested) {
                        return true;
                    }
                    seen.push(tested);
                }
            }
        }
        false
    })
}

/// Every label written back, sinking where a copy would fall elsewhere; `None` when nothing had to be sunk (the other
/// children have that) or nothing could be written back.
fn sunk(source: &[char], name: &[char]) -> Option<Text> {
    if !in_compare_tree(source, name) {
        return None;
    }
    let mut all = source.to_vec();
    let mut moved = false;
    for _ in 0..8 {
        let next = labels_of(&all, name).iter().find_map(|l| {
            let ready = sink(&all, name, l)?;
            let needed = ready != all;
            write_back(&ready, name, l, false, true).map(|t| (t, needed))
        });
        let Some((next, needed)) = next else { break };
        if next.len() > source.len() * 3 {
            break;
        }
        all = next;
        moved |= needed;
    }
    moved.then_some(all)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut children: Vec<Text> = vec![];
    // every label whose tail can be written back, together, then each alone
    let mut all = source.to_vec();
    let mut resolved = 0;
    for _ in 0..8 {
        let labels = labels_of(&all, name);
        let Some(next) = labels.iter().find_map(|l| write_back(&all, name, l, resolved == 0, false)).or_else(|| labels.iter().find_map(|l| skip_as_else(&all, name, l))) else { break };
        if next.len() > source.len() * 3 {
            break;
        }
        all = next;
        resolved += 1;
    }
    if resolved > 0 {
        children.push(all);
    }
    if resolved > 1 {
        children.extend(labels_of(source, name).iter().take(8).filter_map(|l| write_back(source, name, l, true, false)));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for loop_child in counted_for(source, name) {
        out.push((cs(COUNTED), loop_child));
    }
    // the loop on top of everything resolved, read as a `switch` when it can be
    let switched = |child: &[char]| super::embedded_if_tree_switch::variants(child, name).and_then(|v| v.into_iter().next()).map(|v| v.1);
    if let Some(first) = children.first() {
        let best = switched(first).unwrap_or_else(|| first.clone());
        for loop_child in counted_for(&best, name) {
            out.push((cs(COUNTED), loop_child));
        }
    }
    children.extend(tail_into_arms(source, name));
    children.extend(tail_into_cases(source, name));
    for child in children {
        if out.iter().any(|(_, t)| *t == child) {
            continue;
        }
        out.push((cs(FAMILY), child.clone()));
        // A callee local written back as its function: the copies alone rarely score better, so also offered with the
        // returns shared and with each arm's locals made its own, the step that usually follows
        if called_directly(source, &child, name) {
            for next in super::shared_return_repairs::variants(&child, name).unwrap_or_default().into_iter().take(4) {
                out.push((cs(FAMILY), next.1));
            }
            if let Some(next) = super::join_tail_arm_split_repairs::rename_variants(&child, name).ok().and_then(|v| v.into_iter().next()) {
                out.push((cs(FAMILY), next.1));
            }
        }
        // With each arm's constant in place the compare tree around them may read as the `switch` it was.
        if let Some(read) = switched(&child) {
            out.push((cs(SWITCHED), read));
        }
    }
    if let Some(child) = sunk(source, name) {
        // the ladder around the copies is what reads as a `switch`, and the copies alone score no better
        if let Some(read) = switched(&child) {
            out.push((cs(SUNK), read));
        }
        out.push((cs(SUNK), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_tail_path_values.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const LADDER: &str = "void f(P *p, s32 a) {\n    s32 v;\n    if (k != 1) {\n        v = 0xC350;\n        if (k != 0) {\n        } else {\n            goto shared;\n        }\n    } else {\n        v = 0x186A0;\nshared:\n        p->next = a + v;\n    }\n    done(p);\n}\n";

    #[test]
    fn a_tail_takes_the_function_pointer_each_path_loaded() {
        let src = "extern void (*A)(void);\nextern void (*B)(void);\nextern u16 m;\ns32 f(s32 k) {\n    void (*p)(void);\n    u16 v;\n\n    if (k & 1) {\n        v = 7;\n        p = A;\n    } else {\n        v = 9;\n        p = B;\n    }\n    m = v;\n    p();\n    return 1;\n}\n";
        let t = texts(src);
        assert!(t[0].contains("m = 7;") && t[0].contains("A();") && t[0].contains("B();") && !t[0].contains("p()"), "{}", t[0]);
        // a call before the load's use could change the global
        let called = src.replace("m = v;\n", "g();\n    m = v;\n");
        assert!(texts(&called).iter().all(|t| !t.contains("A();")));
    }

    #[test]
    fn a_tail_that_gets_no_value_is_not_copied() {
        assert!(texts("void f(s32 a) {\n    if (a != 0) {\n        goto shared;\n    }\n    g();\nshared:\n    h(a);\n}\n").iter().all(|t| t.matches("h(a)").count() < 2));
    }

    #[test]
    fn a_parked_store_is_copied_through_the_case_it_falls_into() {
        let src = "u8 f(s32 k, s32 r) {\n    u8 s;\n    u8 v;\n    switch (k) {\n    case 0:\n        v = g(0);\nL:\n        State = v;\n    default:\n        s = r;\n        break;\n    case 1:\n        v = g(1);\n        goto L;\n    }\n    return s;\n}\n";
        let c = texts(src).remove(0);
        assert!(!c.contains("goto") && c.matches("State = v;").count() == 2 && c.matches("s = r;").count() == 2, "{c}");
        // the same tail storing through a local's member is no parked store, and nothing says to copy it
        let member = src.replace("State = v;", "p->state = v;");
        assert!(texts(&member).iter().all(|t| t.matches("p->state = v;").count() < 2));
    }

    #[test]
    fn the_tail_after_a_switch_goes_into_its_arms() {
        let src = "void f(s32 k) {\n    s32 v;\n    switch (k) {\n    case 1:\n    case 2:\n        v = 2;\n        break;\n    default:\n        v = 1;\n        break;\n    }\n    G = v;\n    M2C_FIELD(p, s32 *, 4) = v;\n    go();\n    H = 0;\n}\n";
        let c = texts(src).remove(0);
        assert_eq!((c.matches("G = v;").count(), c.matches("go();").count(), c.matches("H = 0;").count()), (2, 2, 1), "{c}");
        assert!(c.contains("go();\n        break;") && c.find("H = 0;") > c.rfind("break;"), "{c}");
        let none = |s: String| texts(&s).iter().all(|c| c.matches("go();").count() < 2);
        // no `default`: a value no arm takes ran the tail too
        assert!(none(src.replace("default:", "case 3:")));
        // a `break` under a test would skip the copy
        assert!(none(src.replace("v = 2;\n", "v = 2;\n        if (j) {\n            break;\n        }\n")));
        // an arm that sets nothing the tail reads is no sign of it
        assert!(none(src.replace("v = 1;", "a();")));
        // an arm that returns gets no copy, and the others still do
        let left = texts(&src.replace("    default:", "    case 4:\n        return;\n    default:")).remove(0);
        assert_eq!(left.matches("go();").count(), 2, "{left}");
        // a fall into the next arm runs one copy, at that arm's `break`
        let through = texts(&src.replace("v = 2;\n        break;\n", "v = 2;\n")).iter().all(|c| c.matches("go();").count() < 2);
        assert!(through);
    }

    #[test]
    fn copies_the_tail_with_each_arms_value() {
        let t = texts(LADDER);
        let c = &t[0];
        assert!(c.contains("p->next = a + 0xC350;") && c.contains("p->next = a + 0x186A0;"), "{c}");
        assert!(!c.contains("shared") && !c.contains("s32 v;") && !c.contains("v = "), "{c}");
        assert_eq!(c.matches("done(p);").count(), 1, "{c}");
    }

    #[test]
    fn a_goto_that_would_fall_elsewhere_is_left() {
        let src = LADDER.replace("            goto shared;\n        }\n", "            goto shared;\n        }\n        other(p);\n");
        let plain = |src: &str| variants(&cs(src), &cs("f")).iter().any(|(f, _)| f.iter().collect::<String>() == FAMILY);
        assert!(!plain(&src), "{:?}", texts(&src));
    }

    #[test]
    fn statements_a_goto_skips_are_sunk_into_the_other_arm() {
        // a ladder on one local cross-jumped its tail: each `goto` would fall into statements of the other arms
        let ladder = "void f(s32 k) {\n    s32 m;\n    s32 v;\n    m = k % 3;\n    if (k & 1) {\n        if (m != 0) {\n            if (m != 1) {\n                v = *p;\n            } else {\n                v = *q;\n                goto put;\n            }\n            goto last;\n        }\n        b();\n    } else {\n        v = 5;\nput:\n        g(v);\nlast:\n        h(v);\n    }\n    d();\n}\n";
        let c: String = sunk(&cs(ladder), &cs("f")).expect("a child").iter().collect();
        assert!(!c.contains("goto") && !c.contains("put:") && !c.contains("last:"), "{c}");
        assert_eq!((c.matches("b();").count(), c.matches("d();").count(), c.matches("g(").count(), c.matches("h(").count()), (1, 1, 2, 3), "{c}");
        assert_eq!(c.matches('{').count(), c.matches('}').count(), "{c}");
        // `b()` belongs to the outer test's other arm
        assert!(c.contains("} else {\n            b();") || c.contains("} else {\n                b();"), "{c}");
        // one test of the local is no ladder
        assert!(sunk(&cs(&ladder.replace("if (m != 1)", "if (n != 1)")), &cs("f")).is_none());
        // a declaration among the skipped statements keeps them where they are
        assert!(sunk(&cs(&ladder.replace("        b();\n", "        s32 z;\n        b();\n")), &cs("f")).is_none());
    }

    #[test]
    fn a_value_that_is_not_constant_stays_in_its_local() {
        let src = LADDER.replace("v = 0xC350;", "v = *q;");
        let c = texts(&src).remove(0);
        assert!(c.contains("p->next = a + v;") && c.contains("v = *q;") && c.contains("s32 v;") && c.contains("p->next = a + 0x186A0;"), "{c}");
    }

    #[test]
    fn a_return_is_appended_where_the_tail_fell_to_one() {
        let src = "s32 f(s32 k) {\n    s32 v;\n    if (k == 0) {\n        v = 1;\n        goto L;\n    }\n    if (k == 2) {\n        v = 3;\nL:\n        g(v);\n    }\n    return 0;\n}\n";
        let c = texts(src).remove(0);
        assert!(c.contains("g(1);\n        return 0;") && c.contains("g(3);") && !c.contains("goto"), "{c}");
    }

    #[test]
    fn switch_arms_get_their_break() {
        let src = "void f(s32 k) {\n    s32 v;\n    switch (k) {\n    case 0:\n        v = 6;\n        if (g(0)) {\nL:\n            h(v);\n        } else {\n            v = 2;\n        }\n        break;\n    case 1:\n        v = 7;\n        if (g(1)) {\n            goto L;\n        }\n        break;\n    }\n}\n";
        let c = texts(src).remove(0);
        assert!(c.contains("h(6);") && c.contains("h(7);") && !c.contains("goto"), "{c}");
        assert_eq!(c.matches("g(1)").count(), 1, "{c}");
    }

    #[test]
    fn a_local_read_later_keeps_its_assignment() {
        let src = LADDER.replace("done(p);", "done(v);");
        let c = texts(&src).remove(0);
        assert!(c.contains("p->next = a + 0xC350;") && c.contains("v = 0xC350;") && c.contains("v = 0x186A0;") && c.contains("done(v);"), "{c}");
    }

    #[test]
    fn a_goto_to_the_end_of_the_next_if_becomes_an_else() {
        let src = "void f(s32 k) {\n    if (k) {\n        a();\n        goto end;\n    }\n    if (j) {\n        b();\n    } else {\n        c();\nend:\n    }\n    d();\n}\n";
        let c = texts(src).remove(0);
        assert!(!c.contains("goto") && !c.contains("end:") && c.contains("} else {\n        if (j) {"), "{c}");
        assert_eq!((c.matches("d();").count(), c.matches('{').count()), (1, c.matches('}').count()), "{c}");
        assert!(texts(&src.replace("c();\nend:\n", "end:\n        c();\n")).iter().all(|c| !c.contains("if (k) {\n        a();\n    } else")));
    }

    #[test]
    fn a_goto_that_skips_the_next_if_takes_the_tail_and_an_else() {
        let src = "void f(s32 k) {\n    s32 v;\n    if (k) {\n        v = a();\n        goto put;\n    }\n    if (j) {\n        b();\n    } else {\n        v = 2;\nput:\n        g(v);\n    }\n    d();\n}\n";
        let c = texts(src).remove(0);
        assert!(!c.contains("goto") && !c.contains("put:") && c.contains("v = a();\n        g(v);\n    } else {"), "{c}");
        assert_eq!((c.matches("d();").count(), c.matches('{').count()), (1, c.matches('}').count()), "{c}");
    }

    #[test]
    fn a_goto_over_a_few_statements_becomes_an_else() {
        let src = "void f(s32 k) {\nhead:\n    if (k) {\n        a();\n        goto step;\n    }\n    b();\nstep:\n    k--;\n    goto head;\n}\n";
        let c = texts(src).remove(0);
        assert!(!c.contains("step") && c.contains("} else {\n        b();\n    }\n    k--;"), "{c}");
    }

    #[test]
    fn a_parked_flag_loop_becomes_a_for() {
        let src = "void f(void) {\n    s32 i;\n    s32 j;\n    s32 v;\n    i = 0;\n    j = 0;\ntop:\n    i += 1;\n    if (on(j)) {\n        v = i < 4;\n        if (hit(j)) {\n            return;\n        }\n    } else {\n        v = i < 4;\n    }\n    j += 8;\n    if (v == 0) {\n        return;\n    }\n    goto top;\n}\n";
        let c = texts(src).remove(0);
        assert!(c.contains("for (i = 0; i < 4; i++, j += 8) {") && !c.contains("v =") && !c.contains("s32 v") && !c.contains("goto") && !c.contains("else"), "{c}");
        assert!(texts(&src.replace("hit(j)", "hit(i)")).is_empty());
        // a path that reaches the test without setting the flag tests an older value
        assert!(texts(&src.replace("    } else {\n        v = i < 4;\n    }\n", "    }\n")).is_empty());
        let folded = texts(&src).into_iter().find(|c| c.contains("on((i * 8))")).expect("the offset is the counter's product");
        assert!(!folded.contains("j"), "{folded}");
    }

    #[test]
    fn several_gotos_that_skip_become_nested_elses() {
        let src = "void f(s32 k) {\n    s32 v;\n    if (k == 1) {\n        v = 0;\n        goto put;\n    }\n    a();\n    if (k == 2) {\n        v = 0;\n        goto put;\n    }\n    if (k < 4) {\n        v = 1;\nput:\n        g(v);\n    }\n}\n";
        let c = texts(src).remove(0);
        assert!(!c.contains("goto") && !c.contains("put:") && c.matches("g(0);").count() == 2 && c.contains("g(1);"), "{c}");
        assert_eq!((c.matches("a();").count(), c.matches('{').count()), (1, c.matches('}').count()), "{c}");
    }

    #[test]
    fn a_loop_that_rewrites_the_local_hides_the_value() {
        let src = "void f(s32 n) {\n    s32 v;\n    v = 1;\n    while (n--) {\n        if (n == 3) {\n            goto L;\n        }\n        v = n;\n    }\n    return;\nL:\n    g(v);\n}\n";
        assert!(texts(src).iter().all(|c| !c.contains("g(1)")), "{:?}", texts(src));
    }


    #[test]
    fn declines_where_the_value_in_place_of_the_local_means_something_else() {
        let tail = |local: &str, extra: &str, a: &str, b: &str, call: &str| {
            format!("void f(s32 k) {{\n    {local} v;\n{extra}    if (k != 1) {{\n        v = {a};\n        goto shared;\n    }} else {{\n        v = {b};\nshared:\n        g({call});\n    }}\n}}\n")
        };
        let gone = |src: &str, value: &str| variants(&cs(src), &cs("f")).iter().all(|(_, t)| !t.iter().collect::<String>().contains(value));
        assert!(!gone(&tail("s32", "", "0x10", "0x20", "v"), "g(0x10)"));
        assert!(gone(&tail("s32", "    q = &v;\n", "0x10", "0x20", "v"), "g(0x10)"));
        assert!(gone(&tail("u8", "", "0x186A0", "0x20", "v"), "g(0x186A0)"));
        assert!(gone(&tail("f32", "", "1", "2", "v / 2"), "1 / 2"));
        assert!(gone(&tail("u32", "", "5", "6", "v > k"), "5 > k"));
        assert!(!gone(&tail("u32", "", "5", "6", "v < 4U"), "5 < 4U"));
        assert!(!gone(&tail("M2C_UNK", "", "0xF00D0005", "0x20", "v, 0"), "g(0xF00D0005, 0)"));
        assert!(gone(&tail("M2C_UNK", "", "0xF00D0005", "0x20", "v >> 4"), "0xF00D0005 >> 4"));
        assert!(!gone(&tail("s32", "", "&D_1", "&D_2", "v"), "g(&D_1)"));
        assert!(gone(&tail("s32", "", "&D_1", "&D_2", "v + 4"), "&D_1"  ) || gone(&tail("s32", "", "&D_1", "&D_2", "v + 4"), "&D_1 + 4"));
        assert!(gone(&tail("s32", "", "&D_1", "&D_2", "v->x"), "&D_1->x"));
    }

    #[test]
    fn a_step_of_a_global_after_the_exit_test_is_no_for_header() {
        let src = "void f(void) {\n    s32 i;\n    s32 v;\n    i = 0;\ntop:\n    g(i);\n    i += 1;\n    v = i < 4;\n    if (v == 0) {\n        return;\n    }\n    D_count += 1;\n    goto top;\n}\n";
        let counted = |src: &str| variants(&cs(src), &cs("f")).iter().filter(|(f, _)| f.iter().collect::<String>() == COUNTED).count();
        assert_eq!(counted(src), 0);
        assert!(counted(&src.replace("    s32 v;\n", "    s32 v;\n    s32 j;\n").replace("D_count += 1", "j += 4")) > 0);
    }
}
