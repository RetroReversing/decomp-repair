//! goto_carrier_tail_packets: m2c's cross-jumped display-list tails written back into every arm, as `Gfx` packets on the
//! global cursor.
//!
//! ```text
//! case 0:                                  case 0:
//!     v = 0x10;                                { Gfx *_g = (Gfx *)(gCur++); _g->words.w0 = 0xE2; _g->words.w1 = 0x10; }
//! tail:                             ->         break;
//!     t = gCur; gCur = t + 8;              case 1:
//!     M2C_FIELD(t, s32 *, 0) = 0xE2;           { ... _g->words.w1 = 0x20; }
//!     M2C_FIELD(t, s32 *, 4) = v;              break;
//!     break;
//! case 1:
//!     v = 0x20;
//!     goto tail;
//! ```
//!
//! GCC's jump2 merges the identical packet writes that end several arms, and m2c draws the merge as a label, `goto`s and
//! locals that carry each arm's words to it. The source wrote the packets in each arm. Three edits, together one child
//! (each alone scored worse than the draft on a 273-instruction KMC GCC 2.7.2 render-mode setter, which went
//! 19470 -> 0): every `goto` becomes the statements its label runs, up to the `break` or `return`; a local that only
//! ever holds literals is carried into the arms that set it and replaced by the literal; and each run of word stores
//! through the cursor becomes one two-word struct store per packet. The struct store matters: it lets GCC keep the
//! loaded cursor across the packet where `s32 *` stores reload it. A JSON rule cannot say this: it needs the label
//! graph and the value each path gives a carrier. Proposals; the byte judge decides.
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::view;
use super::pattern_repairs::close;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_carrier_tail_packets",
    families: &["goto_carrier_tail_packets"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "goto_carrier_tail_packets";
/// Statements a rewrite may produce: copying tails into tails grows fast.
const MAX_NODES: usize = 3000;
const MAX_SOURCE: usize = 80_000;
const GFX: &str = "typedef union { struct { unsigned int w0; unsigned int w1; } words; long long force_structure_alignment; } Gfx;";

#[derive(Clone, Debug)]
enum Node {
    Simple(String),
    Case(String),
    Label(String),
    Goto(String),
    Break,
    Return(String),
    If(String, Vec<Node>, Option<Vec<Node>>),
    Switch(String, Vec<Node>),
    /// A loop or a bare block, kept as it was written.
    Kept(String),
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(word)
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest.trim()),
        None => (1, s),
    };
    let s = s.trim_end_matches(['u', 'U', 'l', 'L']);
    let v = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => s.parse().ok()?,
    };
    Some(sign * v)
}

/// The positions of `name` as a whole word, member names excluded.
fn uses(text: &str, name: &str) -> Vec<usize> {
    text.match_indices(name)
        .map(|(i, _)| i)
        .filter(|&i| {
            let before = &text[..i];
            !before.ends_with(word)
                && !before.ends_with('.')
                && !before.ends_with("->")
                && !text[i + name.len()..].starts_with(word)
        })
        .collect()
}

fn replace_word(text: &str, name: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for i in uses(text, name) {
        out.push_str(&text[last..i]);
        out.push_str(with);
        last = i + name.len();
    }
    out.push_str(&text[last..]);
    out
}

/// `lhs = rhs;` with a plain `=`.
fn assignment(s: &str) -> Option<(&str, &str)> {
    let body = s.strip_suffix(';')?;
    let mut depth = 0i32;
    let b = body.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                if b.get(i + 1) == Some(&b'=') || i == 0 || b"=!<>+-*/%&|^".contains(&b[i - 1]) {
                    return None;
                }
                return Some((body[..i].trim(), body[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

// ---- parsing and printing ----

fn convert(a: &Arena, src: &[char], list: usize, out: &mut Vec<Node>) -> Option<()> {
    for &s in &a.lists[list] {
        let st = &a.sts[s];
        let text: String = src[st.start..st.end].iter().collect::<String>().trim().to_string();
        let node = match st.kind {
            "case" => Node::Case(text),
            "label" => Node::Label(st.name.as_ref()?.iter().collect()),
            "goto" => Node::Goto(st.target.as_ref()?.iter().collect()),
            "jump" if text.starts_with("break") => Node::Break,
            "if" => {
                let (from, to) = st.cond?;
                let cond: String = src[from..to].iter().collect();
                let mut then = Vec::new();
                convert(a, src, st.then.as_ref()?.list, &mut then)?;
                let other = match &st.other {
                    Some(part) => {
                        let mut v = Vec::new();
                        convert(a, src, part.list, &mut v)?;
                        Some(v)
                    }
                    None => None,
                };
                Node::If(cond.trim().to_string(), then, other)
            }
            "switch" => {
                let (from, to) = st.cond?;
                let cond: String = src[from..to].iter().collect();
                let mut body = Vec::new();
                convert(a, src, st.body.as_ref()?.list, &mut body)?;
                Node::Switch(cond.trim().to_string(), body)
            }
            "do" | "while" | "for" | "block" => {
                if text.contains("goto ") || text.contains(":\n") && !text.contains("case ") {
                    return None;
                }
                Node::Kept(text)
            }
            _ if text == "return;" || text.starts_with("return ") || text.starts_with("return(") => Node::Return(text),
            _ => Node::Simple(text),
        };
        out.push(node);
    }
    Some(())
}

fn print(nodes: &[Node], depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    for n in nodes {
        match n {
            Node::Simple(t) | Node::Return(t) | Node::Kept(t) => out.push_str(&format!("{pad}{t}\n")),
            Node::Case(t) => out.push_str(&format!("{}{t}\n", "    ".repeat(depth.saturating_sub(1)))),
            Node::Label(l) => out.push_str(&format!("{l}:;\n")),
            Node::Goto(l) => out.push_str(&format!("{pad}goto {l};\n")),
            Node::Break => out.push_str(&format!("{pad}break;\n")),
            Node::If(cond, then, other) => {
                out.push_str(&format!("{pad}if ({cond}) {{\n"));
                print(then, depth + 1, out);
                let mut other = other.as_deref();
                loop {
                    match other {
                        Some([Node::If(c, t, o)]) => {
                            out.push_str(&format!("{pad}}} else if ({c}) {{\n"));
                            print(t, depth + 1, out);
                            other = o.as_deref();
                        }
                        Some(body) => {
                            out.push_str(&format!("{pad}}} else {{\n"));
                            print(body, depth + 1, out);
                            break;
                        }
                        None => break,
                    }
                }
                out.push_str(&format!("{pad}}}\n"));
            }
            Node::Switch(cond, body) => {
                out.push_str(&format!("{pad}switch ({cond}) {{\n"));
                print(body, depth + 1, out);
                out.push_str(&format!("{pad}}}\n"));
            }
        }
    }
}

// ---- gotos written out ----

/// The lists that hold `label`, outermost first: (list, index of the statement holding the next one, or the label).
fn trail<'a>(list: &'a [Node], label: &str, out: &mut Vec<(&'a [Node], usize, bool)>) -> bool {
    for (i, n) in list.iter().enumerate() {
        let (inner, switch): (Vec<&[Node]>, bool) = match n {
            Node::Label(l) if l == label => {
                out.push((list, i, false));
                return true;
            }
            Node::If(_, t, o) => (std::iter::once(t.as_slice()).chain(o.as_deref()).collect(), false),
            Node::Switch(_, b) => (vec![b.as_slice()], true),
            _ => continue,
        };
        for part in inner {
            out.push((list, i, switch));
            if trail(part, label, out) {
                return true;
            }
            out.pop();
        }
    }
    false
}

/// The number of the innermost switch around the end of a trail (switches counted by address).
fn switch_of(t: &[(&[Node], usize, bool)]) -> Option<*const Node> {
    t.iter().rev().find(|x| x.2).map(|x| &x.0[x.1] as *const Node)
}

struct Paths<'a> {
    root: &'a [Node],
    nodes: usize,
}

impl<'a> Paths<'a> {
    /// What runs from `label` on, ending in `break;` or a `return`; None when it leaves by falling into another case.
    fn path(&mut self, label: &str, from: Option<*const Node>, seen: &mut Vec<String>) -> Option<Vec<Node>> {
        if seen.iter().any(|s| s == label) {
            return None;
        }
        let mut t = Vec::new();
        if !trail(self.root, label, &mut t) {
            return None;
        }
        let switch = switch_of(&t);
        seen.push(label.to_string());
        let mut out = Vec::new();
        let mut ended = false;
        'up: for (list, i, is_switch) in t.iter().rev() {
            if *is_switch {
                // Falling off the end of a switch runs what follows it, which the goto's site does not reach by `break`.
                return None;
            }
            for n in &list[i + 1..] {
                match n {
                    Node::Label(_) => {}
                    Node::Case(_) => return None,
                    Node::Goto(next) => {
                        out.extend(self.path(next, switch, seen)?);
                        ended = true;
                        break 'up;
                    }
                    Node::Break => {
                        out.push(Node::Break);
                        ended = true;
                        break 'up;
                    }
                    Node::Return(_) => {
                        out.push(n.clone());
                        ended = true;
                        break 'up;
                    }
                    _ => out.push(self.expand_one(n, switch, seen)?),
                }
            }
        }
        seen.pop();
        if !ended {
            out.push(Node::Return("return;".into()));
        }
        // A `break` leaves the label's switch, so the site must stand in the same one.
        if matches!(out.last(), Some(Node::Break)) && switch != from {
            return None;
        }
        self.nodes += out.len();
        (self.nodes <= MAX_NODES).then_some(out)
    }

    fn expand_one(&mut self, n: &Node, switch: Option<*const Node>, seen: &mut Vec<String>) -> Option<Node> {
        Some(match n {
            Node::If(c, t, o) => Node::If(
                c.clone(),
                self.expand(t, switch, seen)?,
                match o {
                    Some(o) => Some(self.expand(o, switch, seen)?),
                    None => None,
                },
            ),
            _ => n.clone(),
        })
    }

    fn expand(&mut self, list: &[Node], switch: Option<*const Node>, seen: &mut Vec<String>) -> Option<Vec<Node>> {
        let mut out = Vec::new();
        let mut dead = false;
        for n in list {
            match n {
                Node::Label(_) => {
                    dead = false;
                    continue;
                }
                Node::Case(_) => dead = false,
                _ if dead => continue,
                _ => {}
            }
            match n {
                Node::Goto(l) => {
                    out.extend(self.path(l, switch, seen)?);
                    dead = true;
                }
                Node::Switch(c, body) => {
                    out.push(Node::Switch(c.clone(), self.expand(body, Some(n as *const Node), seen)?));
                }
                _ => {
                    if matches!(n, Node::Break | Node::Return(_)) {
                        dead = true;
                    }
                    out.push(self.expand_one(n, switch, seen)?);
                }
            }
        }
        Some(out)
    }
}

// ---- carriers ----

fn each<'a>(nodes: &'a [Node], f: &mut dyn FnMut(&'a str)) {
    for n in nodes {
        match n {
            Node::Simple(t) | Node::Return(t) | Node::Kept(t) | Node::Case(t) => f(t),
            Node::If(c, t, o) => {
                f(c);
                each(t, f);
                if let Some(o) = o {
                    each(o, f);
                }
            }
            Node::Switch(c, b) => {
                f(c);
                each(b, f);
            }
            _ => {}
        }
    }
}

/// `s32 v;` and the like: (name, the declaration is a pointer).
fn declared(statement: &str) -> Option<(&str, bool)> {
    let body = statement.strip_suffix(';')?;
    let (ty, name) = body.rsplit_once([' ', '*'])?;
    let ty = ty.trim_end_matches(['*', ' ']);
    if !is_ident(name) || !ty.split_whitespace().all(is_ident) || ty.is_empty() || matches!(ty, "return" | "goto") {
        return None;
    }
    Some((name, body[..body.len() - name.len()].trim_end().ends_with('*')))
}

/// Locals whose every write is `name = literal;`: the words m2c carries from an arm to a shared tail.
fn carriers(body: &[Node]) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = body
        .iter()
        .filter_map(|n| match n {
            Node::Simple(t) => declared(t).filter(|d| !d.1).map(|d| d.0.to_string()),
            _ => None,
        })
        .collect();
    let mut texts = Vec::new();
    each(body, &mut |t| texts.push(t));
    names.retain(|name| {
        texts.iter().all(|t| {
            uses(t, name).into_iter().all(|i| {
                let after = t[i + name.len()..].trim_start();
                let writes = after.starts_with('=') && !after.starts_with("==")
                    || ["+=", "-=", "*=", "/=", "|=", "&=", "^=", "<<=", ">>=", "++", "--"].iter().any(|op| after.starts_with(op));
                let addressed = t[..i].ends_with('&') && !t[..i].ends_with("&&") || t[..i].ends_with("++") || t[..i].ends_with("--");
                !addressed && (!writes || i == 0 && assignment(t).is_some_and(|(_, r)| number(r).is_some()))
            })
        })
    });
    names
}

fn sets_carrier(n: &Node, names: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if let Node::If(..) = n {
        each(std::slice::from_ref(n), &mut |t| {
            if let Some((l, _)) = assignment(t) {
                if names.contains(l) {
                    found.insert(l.to_string());
                }
            }
        });
    }
    found
}

fn append(list: &mut Vec<Node>, rest: &[Node]) {
    if matches!(list.last(), Some(Node::Break | Node::Return(_))) {
        return;
    }
    if let Some(Node::If(_, t, o)) = list.last_mut() {
        append(t, rest);
        append(o.get_or_insert_with(Vec::new), rest);
        return;
    }
    list.extend_from_slice(rest);
}

/// Move what follows an `if` that sets carriers into each of its arms, so each arm stores its own words.
fn push_into_arms(list: &mut Vec<Node>, names: &BTreeSet<String>, budget: &mut usize) -> Option<()> {
    let mut i = 0;
    while i < list.len() {
        let set = sets_carrier(&list[i], names);
        if !set.is_empty() {
            let end = (i + 1..list.len())
                .find(|&k| matches!(list[k], Node::Break | Node::Return(_) | Node::Case(_)))
                .map_or(list.len(), |k| if matches!(list[k], Node::Case(_)) { k } else { k + 1 });
            // Only as far as the last statement that reads one of them: what follows is the same on every path.
            let reads = |n: &Node| {
                let mut read = false;
                each(std::slice::from_ref(n), &mut |t| {
                    read |= set.iter().any(|v| !uses(t, v).is_empty() && assignment(t).is_none_or(|(l, _)| l != v));
                });
                read
            };
            if let Some(last) = (i + 1..end).rev().find(|&k| reads(&list[k])) {
                let exits = matches!(list[end - 1], Node::Break | Node::Return(_));
                // A tail read right up to the exit takes the exit with it.
                let stop = if exits && last + 2 == end { end } else { last + 1 };
                let rest: Vec<Node> = list.drain(i + 1..stop).collect();
                *budget += rest.len() * 4;
                if *budget > MAX_NODES {
                    return None;
                }
                if let Node::If(_, t, o) = &mut list[i] {
                    append(t, &rest);
                    append(o.get_or_insert_with(Vec::new), &rest);
                }
            }
        }
        match &mut list[i] {
            Node::If(_, t, o) => {
                push_into_arms(t, names, budget)?;
                if let Some(o) = o {
                    push_into_arms(o, names, budget)?;
                }
            }
            Node::Switch(_, b) => push_into_arms(b, names, budget)?,
            _ => {}
        }
        i += 1;
    }
    Some(())
}

fn substitute(list: &mut [Node], names: &BTreeSet<String>, env: &mut BTreeMap<String, String>) {
    let apply = |t: &mut String, env: &BTreeMap<String, String>| {
        for (n, v) in env {
            if assignment(t).is_none_or(|(l, _)| l != n) && !uses(t, n).is_empty() {
                *t = replace_word(t, n, v);
            }
        }
    };
    for n in list {
        match n {
            Node::Simple(t) => {
                apply(t, env);
                if let Some((l, r)) = assignment(t) {
                    if names.contains(l) {
                        env.insert(l.to_string(), r.to_string());
                    }
                }
            }
            Node::Return(t) | Node::Kept(t) => apply(t, env),
            Node::Case(_) | Node::Label(_) => env.clear(),
            Node::If(c, t, o) => {
                apply(c, env);
                let mut left = env.clone();
                substitute(t, names, &mut left);
                let mut right = env.clone();
                if let Some(o) = o {
                    substitute(o, names, &mut right);
                }
                left.retain(|k, v| right.get(k) == Some(v));
                *env = left;
            }
            Node::Switch(c, b) => {
                apply(c, env);
                substitute(b, names, &mut BTreeMap::new());
                env.clear();
            }
            _ => {}
        }
    }
}

fn drop_statements(list: &mut Vec<Node>, gone: &dyn Fn(&str) -> bool) {
    list.retain(|n| !matches!(n, Node::Simple(t) if gone(t)));
    for n in list {
        match n {
            Node::If(_, t, o) => {
                drop_statements(t, gone);
                if let Some(o) = o {
                    drop_statements(o, gone);
                }
            }
            Node::Switch(_, b) => drop_statements(b, gone),
            _ => {}
        }
    }
}

/// A `break;` that ends every leaf of an `if` chain is written once after the chain, as the source had it.
fn hoist_breaks(list: &mut Vec<Node>) {
    let mut i = 0;
    while i < list.len() {
        match &mut list[i] {
            Node::If(_, t, o) => {
                hoist_breaks(t);
                if let Some(o) = o {
                    hoist_breaks(o);
                }
                if matches!(t.last(), Some(Node::Break)) && matches!(o.as_ref().and_then(|o| o.last()), Some(Node::Break)) {
                    t.pop();
                    if let Some(o) = o {
                        o.pop();
                    }
                    if !matches!(list.get(i + 1), Some(Node::Break)) {
                        list.insert(i + 1, Node::Break);
                    }
                }
            }
            Node::Switch(_, b) => hoist_breaks(b),
            _ => {}
        }
        i += 1;
    }
}

/// Carriers no longer read lose their assignments and declarations.
fn drop_dead(body: &mut Vec<Node>, names: &BTreeSet<String>) {
    let mut dead = BTreeSet::new();
    for name in names {
        let mut read = false;
        each(body, &mut |t| {
            let written = assignment(t).is_some_and(|(l, _)| l == name);
            read |= !uses(t, name).is_empty() && !written && declared(t).is_none_or(|d| d.0 != name);
        });
        if !read {
            dead.insert(name.clone());
        }
    }
    drop_statements(body, &|t| {
        assignment(t).is_some_and(|(l, _)| dead.contains(l)) || declared(t).is_some_and(|d| dead.contains(d.0))
    });
}

// ---- packets ----

struct Run {
    /// How far the cursor has stepped from its value where the run began.
    at: i64,
    temps: BTreeMap<String, i64>,
    words: BTreeMap<i64, String>,
    /// Statements of the run that are not the cursor's, written ahead of the packets.
    others: Vec<Node>,
    taken: Vec<Node>,
}

impl Run {
    fn new() -> Run {
        Run { at: 0, temps: BTreeMap::new(), words: BTreeMap::new(), others: Vec::new(), taken: Vec::new() }
    }

    fn whole(&self) -> bool {
        !self.words.is_empty()
            && self.words.len() % 2 == 0
            && self.words.keys().enumerate().all(|(i, &k)| k == 4 * i as i64)
    }

    fn flush(&mut self, cursor: &str, out: &mut Vec<Node>, made: &mut usize) {
        let run = std::mem::replace(self, Run::new());
        if !run.whole() {
            out.extend(run.taken);
            return;
        }
        out.extend(run.others);
        let words: Vec<String> = run.words.into_values().collect();
        for pair in words.chunks(2) {
            out.push(Node::Simple(format!(
                "{{ Gfx *_g = (Gfx *)({cursor}++); _g->words.w0 = {}; _g->words.w1 = {}; }}",
                pair[0], pair[1]
            )));
            *made += 1;
        }
    }

    /// Take `statement` into the run; false when it is not one of the cursor's.
    fn take(&mut self, statement: &str, cursor: &str, out: &mut Vec<Node>, made: &mut usize) -> bool {
        if let Some(k) = statement.strip_suffix(';').and_then(|t| t.strip_prefix(cursor)).map(str::trim).and_then(|t| t.strip_prefix("+=")).and_then(number) {
            self.at += k;
            return true;
        }
        let Some((left, right)) = assignment(statement) else { return false };
        // `M2C_FIELD(t, s32 *, off) = word;`
        if let Some(args) = left.strip_prefix("M2C_FIELD(").and_then(|a| a.strip_suffix(')')) {
            let parts: Vec<&str> = args.split(',').map(str::trim).collect();
            let [base, ty, off] = parts[..] else { return false };
            let Some(off) = number(off) else { return false };
            if !matches!(ty, "s32 *" | "u32 *") || !uses(right, cursor).is_empty() {
                return false;
            }
            let at = if base == cursor {
                // m2c prints a store through the cursor at its offset from where the run began, even after the steps.
                if off < 0 { self.at + off } else { off }
            } else {
                match self.temps.get(base) {
                    Some(&t) => t + off,
                    None => return false,
                }
            };
            return self.words.insert(at, right.to_string()).is_none();
        }
        let (name, add) = match right.split_once('+') {
            Some((n, k)) => match number(k) {
                Some(k) => (n.trim(), k),
                None => return false,
            },
            None => (right, 0),
        };
        let value = if name == cursor { Some(self.at) } else { self.temps.get(name).copied() };
        let Some(value) = value else { return false };
        if left == cursor {
            self.at = value + add;
            true
        } else if is_ident(left) {
            if name == cursor && add == 0 && self.whole() {
                self.flush(cursor, out, made);
                self.temps.insert(left.to_string(), 0);
            } else {
                self.temps.insert(left.to_string(), value + add);
            }
            true
        } else {
            false
        }
    }
}

fn packets(list: &[Node], cursor: &str, made: &mut usize) -> Vec<Node> {
    let mut out = Vec::new();
    let mut run = Run::new();
    for n in list {
        if let Node::Simple(t) = n {
            if run.take(t, cursor, &mut out, made) {
                run.taken.push(n.clone());
                continue;
            }
            // A plain write of a local that leaves the cursor alone stays inside the run.
            if !run.words.is_empty() && uses(t, cursor).is_empty() && assignment(t).is_some_and(|(l, _)| is_ident(l)) {
                run.others.push(n.clone());
                run.taken.push(n.clone());
                continue;
            }
        }
        run.flush(cursor, &mut out, made);
        out.push(match n {
            Node::If(c, t, o) => Node::If(c.clone(), packets(t, cursor, made), o.as_ref().map(|o| packets(o, cursor, made))),
            Node::Switch(c, b) => Node::Switch(c.clone(), packets(b, cursor, made)),
            _ => n.clone(),
        });
    }
    run.flush(cursor, &mut out, made);
    out
}

/// The cursor and its declaration line: a global pointer that `M2C_FIELD` stores go through, directly or by a copy.
fn cursor(head: &str, body: &[Node]) -> Option<(String, String)> {
    let mut texts = Vec::new();
    each(body, &mut |t| texts.push(t));
    for line in head.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("extern ").and_then(|r| r.strip_suffix(';')) else { continue };
        let Some((ty, name)) = rest.rsplit_once('*') else { continue };
        let name = name.trim();
        if !is_ident(name) || !matches!(ty.trim(), "void" | "s32" | "u32" | "Gfx" | "u8" | "s8") {
            continue;
        }
        let stepped = texts.iter().any(|t| {
            t.strip_prefix(name).map(str::trim_start).is_some_and(|r| r.starts_with("+="))
                || assignment(t).is_some_and(|(l, r)| r == name && is_ident(l) || l == name && r.contains('+'))
        });
        // A `void *` or byte cursor steps in bytes; a word pointer's arithmetic would mean other offsets.
        if stepped && matches!(ty.trim(), "void" | "u8" | "s8") {
            return Some((name.to_string(), line.to_string()));
        }
    }
    None
}

fn declarations_dropped(body: &mut Vec<Node>) {
    let mut unused = BTreeSet::new();
    for n in body.iter() {
        let Node::Simple(t) = n else { continue };
        let Some((name, _)) = declared(t) else { continue };
        let mut count = 0;
        each(body, &mut |t| count += uses(t, name).len());
        if count == 1 {
            unused.insert(t.clone());
        }
    }
    body.retain(|n| !matches!(n, Node::Simple(t) if unused.contains(t)));
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    build(source, name).unwrap_or_default()
}

fn build(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    if source.len() > MAX_SOURCE {
        return None;
    }
    let part = view(source, name)?;
    let clean = part.clean.clone();
    let open = part.opening;
    // The index of the body's closing brace.
    let end = close(&clean, open, '{', '}')?.checked_sub(1)?;
    let inner = &clean[open + 1..end];
    let joined: String = inner.iter().collect();
    if !joined.contains("goto ") || !joined.contains("M2C_FIELD") {
        return None;
    }
    let mut arena = Arena::empty();
    // The blanked text has no comments, which the statement parser would read as code.
    let list = arena.parse(&clean, open + 1, end).ok()?;
    let mut body = Vec::new();
    convert(&arena, &clean, list, &mut body)?;
    let head: String = source[..open + 1].iter().collect();
    let tail: String = source[end..].iter().collect();
    let (cursor, declaration) = cursor(&head, &body)?;

    let mut paths = Paths { root: &body, nodes: 0 };
    let expanded = paths.expand(&body, None, &mut Vec::new())?;
    let names = carriers(&expanded);
    let mut pushed = expanded.clone();
    let mut budget = 0;
    push_into_arms(&mut pushed, &names, &mut budget)?;
    substitute(&mut pushed, &names, &mut BTreeMap::new());
    drop_dead(&mut pushed, &names);

    let mut out: Vec<(Text, Text)> = Vec::new();
    for tree in [pushed, expanded] {
        let mut tree = tree;
        hoist_breaks(&mut tree);
        let mut made = 0;
        let mut tree = packets(&tree, &cursor, &mut made);
        if made == 0 {
            continue;
        }
        declarations_dropped(&mut tree);
        // Arithmetic left on the cursor counts bytes and would change meaning on a `Gfx *`.
        let mut left = false;
        each(&tree, &mut |t| {
            left |= !t.starts_with("{ Gfx *_g") && !uses(t, &cursor).is_empty();
        });
        if left {
            continue;
        }
        let mut printed = String::from("\n");
        print(&tree, 1, &mut printed);
        let typed = if head.contains("} Gfx;") { format!("extern Gfx *{cursor};") } else { format!("{GFX}\nextern Gfx *{cursor};") };
        let child = cs(&format!("{}{printed}{tail}", head.replacen(&declaration, &typed, 1)));
        if !out.iter().any(|(_, c)| *c == child) {
            out.push((cs(FAMILY), child));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "goto_carrier_tail_packets.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern void *gCur;\nextern s32 gMode;\n\nvoid func(s32 arg0) {\n    s32 var_a1;\n    void *temp_v0;\n    void *temp_v1;\n\n    switch (arg0) {\n    case 0:\n        var_a1 = 0x10;\nblock_7:\n        gCur += 8;\n        M2C_FIELD(gCur, s32 *, 0) = 0xE2;\n        M2C_FIELD(gCur, s32 *, 4) = var_a1;\n        break;\n    case 1:\n        if (gMode != 0) {\n            temp_v0 = gCur;\n            gCur = temp_v0 + 8;\n            M2C_FIELD(temp_v0, s32 *, 0) = 0xE3;\n            M2C_FIELD(temp_v0, s32 *, 4) = 0;\n        }\n        if (gMode & 4) {\n            var_a1 = 0x20;\n        } else {\n            var_a1 = 0x30;\n        }\n        goto block_7;\n    }\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_tail_into_every_arm_as_packets() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 2);
        let c = &found[0];
        assert!(c.contains("extern Gfx *gCur;"), "{c}");
        assert!(!c.contains("goto") && !c.contains("block_7") && !c.contains("var_a1") && !c.contains("temp_v0"), "{c}");
        for w in ["0x10", "0x20", "0x30"] {
            assert!(c.contains(&format!("{{ Gfx *_g = (Gfx *)(gCur++); _g->words.w0 = 0xE2; _g->words.w1 = {w}; }}")), "{c}");
        }
        assert!(c.contains("_g->words.w0 = 0xE3; _g->words.w1 = 0; }"), "{c}");
        assert!(found[1].contains("_g->words.w1 = var_a1; }"), "{}", found[1]);
    }

    #[test]
    fn not_without_a_goto_or_when_a_path_falls_into_another_case() {
        assert!(children(&SOURCE.replace("        goto block_7;\n", "        break;\n")).is_empty());
        assert!(children(&SOURCE.replace("var_a1;\n        break;\n    case 1:", "var_a1;\n    case 1:")).is_empty());
        assert!(children(&SOURCE.replace("extern void *gCur;", "")).is_empty());
    }
}
