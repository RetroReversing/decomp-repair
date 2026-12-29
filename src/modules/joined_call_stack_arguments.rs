//! Rust-only repair: the fifth and later arguments m2c dropped from calls GCC cross-jumped into one, read from the target
//! on each way into the shared `jal` and written at each call.
//!
//! ```text
//! if (a == 5) {                                 if (a == 5) {
//!     x = p; y = sp18;                              r = f(p, sp18, sp4C, arg4);
//!     goto block_17;                    ->      }
//! }                                             else if (b == 5) {
//! if (b == 5) {                                     r = f(q, sp28, sp4C, sp38);
//!     x = q; y = sp28;                          }
//! block_17:
//!     r = f(x, y);
//! }
//! ```
//!
//! A call m2c has no signature for gets the four register arguments, and the words stored at `0x10($sp)` and on are lost.
//! `loaded_stack_arguments` reads a straight call's; here each arm stores its own before it jumps to the shared `jal`, so
//! the call has to be written per arm in the same child (`join_tail_carried_values` does that part). Each way into the
//! `jal` is run from the head of its block: a stored value is a frame slot (`sp4C`), the address of a local, one of the
//! caller's own parameters (in a saved register, its home slot or the caller's stack), a constant, or a named word.
//! A call whose first argument is a symbol's word goes with the ways that load that symbol's word into `$a0`: a `switch`
//! writes its cases in another order than the target's blocks. The others are paired in order; the child is made only when
//! they are as many, and every value has a name.
//!
//! When the lost arguments are members of the symbols the first ones come from (`f(D_10, 0, 5, 0, *((u8 *) &D_10 + 5), 4)`),
//! a second child declares all those symbols as one record and reads the members, and writes the value of a local that only
//! ever holds one constant (`x = 0; f(D, 0, 5, x); return x;`) and of one that only carries the first argument where they
//! are read: a scalar's address and its value are two
//! loads GCC doesn't share, so the arguments alone score worse.
use std::collections::{BTreeMap, BTreeSet};

use super::integer_repair_support::{calls, edit, split_args, view, View, IDENT};
use super::pattern_repairs::{re, slice, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "joined_call_stack_arguments",
    families: &["joined_call_stack_arguments"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "joined_call_stack_arguments";
const LIMIT: usize = 8;
const MOST: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Val {
    Param(i64),
    Slot(i64),
    Address(i64),
    Number(i64),
    Symbol(String, i64),
    /// (load, symbol, offset)
    Word(String, String, i64),
    /// (frame slot, negated, how far into the conversion): a float of the frame on its way into a halfword argument
    Float(i64, bool, Stage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Loaded,
    Truncated,
    Shifted,
    Halfword,
}

struct Ins {
    op: String,
    args: Vec<String>,
}

#[derive(Default)]
struct Listing {
    ins: Vec<Ins>,
    labels: BTreeMap<String, usize>,
    /// where a label stands
    heads: Vec<bool>,
    frame: i64,
    /// registers set once to a parameter and only restored after, and frame slots stored once from one
    kept: BTreeMap<String, Val>,
    homes: BTreeMap<i64, Val>,
}

fn number(t: &str) -> Option<i64> {
    let (neg, d) = t.strip_prefix('-').map_or((false, t), |d| (true, d));
    let v = match d.strip_prefix("0x").or(d.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => d.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `0x10($sp)` as (offset, base); `%lo(S)($v0)` has no number.
fn place(t: &str) -> Option<(String, String)> {
    let at = t.rfind('(')?;
    Some((t[..at].to_string(), t[at + 1..].trim_end_matches(')').to_string()))
}

fn low(t: &str) -> Option<(String, i64)> {
    let inner = t.strip_prefix("%lo(").or(t.strip_prefix("%hi("))?.strip_suffix(')')?;
    match inner.split_once('+') {
        Some((s, k)) => Some((s.trim().to_string(), number(k.trim())?)),
        None => Some((inner.trim().to_string(), 0)),
    }
}

fn jumps(op: &str) -> bool {
    matches!(op, "j" | "b")
}

fn listing(asm: &[char]) -> Listing {
    let mut l = Listing::default();
    let comment = re(r"/\*.*?\*/");
    let mut head = false;
    for line in st(&super::csource::sub(&comment, asm, &[' '])).lines() {
        let t = line.trim();
        if let Some(name) = t.strip_suffix(':') {
            l.labels.insert(name.to_string(), l.ins.len());
            head = true;
            continue;
        }
        if t.is_empty() || t.starts_with('.') || ["glabel", "endlabel", "nonmatching", "jlabel", "dlabel", "enddlabel"].iter().any(|p| t.starts_with(p)) {
            if let Some(name) = t.strip_prefix("jlabel").or(t.strip_prefix("glabel")) {
                l.labels.insert(name.trim().to_string(), l.ins.len());
                head = true;
            }
            continue;
        }
        let (op, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let args = if rest.trim().is_empty() { vec![] } else { rest.split(',').map(|x| x.trim().to_string()).collect() };
        l.ins.push(Ins { op: op.to_string(), args });
        l.heads.push(head);
        head = false;
    }
    for i in &l.ins {
        if i.op == "addiu" && i.args.len() == 3 && i.args[0] == "$sp" && i.args[1] == "$sp" {
            l.frame = -number(&i.args[2]).unwrap_or(0);
            break;
        }
    }
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut stores: BTreeMap<i64, usize> = BTreeMap::new();
    for i in &l.ins {
        if let Some(d) = i.args.first() {
            let restore = i.op == "lw" && i.args.get(1).is_some_and(|a| a.ends_with("($sp)"));
            if i.op == "sw" {
                if let Some((k, b)) = i.args.get(1).and_then(|a| place(a)) {
                    if let (Some(k), true) = (number(&k), b == "$sp") {
                        *stores.entry(k).or_default() += 1;
                    }
                }
            } else if !i.op.starts_with('b') && !i.op.starts_with('s') && !(restore && (d.starts_with("$s") || d == "$fp")) || ["sll", "sra", "srl", "slt", "slti", "sltu", "sltiu", "subu", "sub"].contains(&i.op.as_str()) {
                *sets.entry(d.clone()).or_default() += 1;
            }
        }
    }
    // the parameters, before the first call or jump
    let mut regs: BTreeMap<String, Val> = (0..4).map(|k| (format!("$a{k}"), Val::Param(k))).collect();
    for i in &l.ins {
        if i.op == "jal" || i.op == "jalr" || i.op.starts_with('b') || i.op == "j" {
            break;
        }
        if i.op == "sw" {
            if let (Some(v), Some((k, b))) = (regs.get(&i.args[0]), place(&i.args[1])) {
                if let (Some(k), true) = (number(&k), b == "$sp") {
                    if stores.get(&k) == Some(&1) {
                        l.homes.insert(k, v.clone());
                    }
                }
            }
            continue;
        }
        let copied = copy(i).and_then(|s| regs.get(&s).cloned());
        if let Some(d) = i.args.first() {
            match copied {
                Some(v) => {
                    if (d.starts_with("$s") || d == "$fp") && sets.get(d) == Some(&1) {
                        l.kept.insert(d.clone(), v.clone());
                    }
                    regs.insert(d.clone(), v);
                }
                None => {
                    regs.remove(d);
                }
            }
        }
    }
    l
}

fn copy(i: &Ins) -> Option<String> {
    let a = &i.args;
    match (i.op.as_str(), a.len()) {
        ("move", 2) => Some(a[1].clone()),
        ("addu" | "or" | "daddu", 3) if a[2] == "$zero" => Some(a[1].clone()),
        ("addu" | "or" | "daddu", 3) if a[1] == "$zero" => Some(a[2].clone()),
        _ => None,
    }
}

/// The first argument at a `jal`, and the words at `0x10($sp)` and on.
type Words = (Option<Val>, Vec<Option<Val>>);
type Regs = BTreeMap<String, Val>;
type Stored = BTreeMap<i64, Option<Val>>;

impl Listing {
    fn value(&self, regs: &Regs, r: &str) -> Option<Val> {
        if r == "$zero" {
            return Some(Val::Number(0));
        }
        regs.get(r).or(self.kept.get(r)).cloned()
    }

    fn step(&self, at: usize, regs: &mut Regs, stored: &mut Stored) {
        let i = &self.ins[at];
        let a = &i.args;
        if i.op == "sw" || i.op == "swc1" {
            if let Some((k, b)) = a.get(1).and_then(|x| place(x)) {
                if let (Some(k), true) = (number(&k), b == "$sp") {
                    // a slot written again: what was read from it before is no longer its name's value
                    for word in stored.values_mut() {
                        if matches!(word, Some(Val::Float(from, ..)) if *from == k) {
                            *word = None;
                        }
                    }
                    regs.retain(|_, v| !matches!(v, Val::Float(from, ..) if *from == k));
                    stored.insert(k, if i.op == "sw" { self.value(regs, &a[0]) } else { None });
                }
            }
            return;
        }
        if i.op == "jal" || i.op == "jalr" {
            return;
        }
        if a.is_empty() || i.op.starts_with('b') || i.op == "j" || matches!(i.op.as_str(), "sb" | "sh" | "sd" | "sdc1" | "jr") {
            return;
        }
        if i.op == "mtc1" && a.len() == 2 {
            regs.remove(&a[1]);
            return;
        }
        let new = if let Some(s) = copy(i) {
            self.value(regs, &s)
        } else if let Some(v) = self.converted(i, regs) {
            Some(v)
        } else {
            match (i.op.as_str(), a.len()) {
                ("addiu", 3) => match (a[1].as_str(), number(&a[2]), low(&a[2])) {
                    ("$sp", Some(k), _) => Some(Val::Address(k)),
                    ("$zero", Some(k), _) => Some(Val::Number(k)),
                    (_, _, Some((s, k))) => Some(Val::Symbol(s, k)),
                    (r, Some(k), _) => match self.value(regs, r) {
                        Some(Val::Symbol(s, n)) => Some(Val::Symbol(s, n + k)),
                        _ => None,
                    },
                    _ => None,
                },
                ("ori", 3) if a[1] == "$zero" => number(&a[2]).map(Val::Number),
                ("lui", 2) => low(&a[1]).map(|(s, k)| Val::Symbol(s, k)),
                ("lw" | "lh" | "lhu" | "lb" | "lbu", 2) => place(&a[1]).and_then(|(k, b)| {
                    if let Some((s, n)) = low(&k) {
                        return Some(Val::Word(i.op.clone(), s, n));
                    }
                    let k = number(&k)?;
                    if b == "$sp" {
                        return (i.op == "lw").then(|| self.homes.get(&k).cloned().filter(|_| k >= self.frame).unwrap_or(Val::Slot(k)));
                    }
                    match self.value(regs, &b)? {
                        Val::Symbol(s, n) => Some(Val::Word(i.op.clone(), s, n + k)),
                        _ => None,
                    }
                }),
                _ => None,
            }
        };
        match new {
            Some(v) => regs.insert(a[0].clone(), v),
            None => regs.remove(&a[0]),
        };
    }

    /// A step of `lwc1; neg.s; trunc.w.s; mfc1; sll 16; sra 16`: a float local passed as a halfword.
    fn converted(&self, i: &Ins, regs: &Regs) -> Option<Val> {
        let a = &i.args;
        let from = |k: usize| a.get(k).and_then(|r| regs.get(r)).cloned();
        match (i.op.as_str(), a.len()) {
            ("lwc1", 2) => {
                let (k, b) = place(&a[1])?;
                let k = number(&k).filter(|&k| b == "$sp" && k < self.frame)?;
                Some(Val::Float(k, false, Stage::Loaded))
            }
            ("neg.s", 2) => match from(1)? {
                Val::Float(k, neg, Stage::Loaded) => Some(Val::Float(k, !neg, Stage::Loaded)),
                _ => None,
            },
            ("trunc.w.s", 2) => match from(1)? {
                Val::Float(k, neg, Stage::Loaded) => Some(Val::Float(k, neg, Stage::Truncated)),
                _ => None,
            },
            ("mfc1", 2) => from(1),
            ("sll" | "sra", 3) if number(&a[2]) == Some(16) => match (i.op.as_str(), from(1)?) {
                ("sll", Val::Float(k, neg, Stage::Truncated)) => Some(Val::Float(k, neg, Stage::Shifted)),
                ("sra", Val::Float(k, neg, Stage::Shifted)) => Some(Val::Float(k, neg, Stage::Halfword)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The head of the straight code that ends at `at`: the last label before it, or the code after a jump.
    fn head(&self, at: usize) -> usize {
        let mut k = at;
        while k > 0 {
            if self.heads[k] || (k >= 2 && (jumps(&self.ins[k - 2].op) || self.ins[k - 2].op == "jr")) {
                return k;
            }
            k -= 1;
        }
        0
    }

    /// The words at `0x10($sp)` and on after the instructions of `trace` and the delay slot of the `jal` they lead to.
    fn words(&self, trace: &[usize], jal: usize) -> Words {
        let (mut regs, mut stored) = (Regs::new(), Stored::new());
        let mut k = 0;
        while k < trace.len() {
            let op = self.ins[trace[k]].op.as_str();
            if op == "jal" || op == "jalr" {
                if let Some(&slot) = trace.get(k + 1) {
                    self.step(slot, &mut regs, &mut stored);
                }
                regs.retain(|r, _| r.starts_with("$s") || r == "$fp");
                stored.clear();
                k += 2;
                continue;
            }
            self.step(trace[k], &mut regs, &mut stored);
            k += 1;
        }
        if jal + 1 < self.ins.len() {
            self.step(jal + 1, &mut regs, &mut stored);
        }
        (regs.get("$a0").cloned(), (0..MOST as i64).map_while(|k| stored.get(&(0x10 + 4 * k)).cloned()).collect())
    }

    /// The jumps to the block that starts at `top`, as the jump's place, and the code before it when that runs into it.
    fn into(&self, top: usize) -> Vec<(usize, Vec<usize>, usize)> {
        let mut out = vec![];
        for (name, &at) in &self.labels {
            for (k, i) in self.ins.iter().enumerate() {
                if at == top && (jumps(&i.op) || i.op.starts_with('b')) && i.args.last() == Some(name) && k + 1 < self.ins.len() {
                    let head = self.head(k);
                    out.push((k, (head..k).chain([k + 1]).collect(), head));
                }
            }
        }
        if top > 0 && !(top >= 2 && (jumps(&self.ins[top - 2].op) || self.ins[top - 2].op == "jr")) {
            let head = self.head(top - 1);
            out.push((top - 1, (head..top).collect(), head));
        }
        out
    }

    /// Every way into a `jal callee`, no further back than its stack words need: where it comes from, and the words.
    fn ways(&self, callee: &str) -> Vec<(usize, Words)> {
        let mut out = vec![];
        for jal in (0..self.ins.len()).filter(|&k| self.ins[k].op == "jal" && self.ins[k].args.first().map(String::as_str) == Some(callee)) {
            let top = self.head(jal);
            let mut open = vec![(jal, (top..jal).collect::<Vec<usize>>(), top, vec![top])];
            let mut steps = 0;
            while let Some((from, trace, top, seen)) = open.pop() {
                steps += 1;
                let words = self.words(&trace, jal);
                let known = !words.1.is_empty() && words.1.iter().all(Option::is_some);
                let more = if known || steps > 64 || seen.len() > 6 { vec![] } else { self.into(top) };
                if more.is_empty() {
                    out.push((from, words));
                    continue;
                }
                let split = more.len() > 1;
                for (k, before, head) in more {
                    if !seen.contains(&head) {
                        let all = before.into_iter().chain(trace.iter().copied()).collect();
                        open.push((if split { k } else { from }, all, head, seen.iter().copied().chain([head]).collect()));
                    }
                }
            }
        }
        out.sort_by_key(|w| w.0);
        out
    }
}

/// The locals of the function: name -> (type, is an array).
fn locals(part: &View) -> BTreeMap<String, (String, bool)> {
    let decl = re(&format!(r"(?<=[;{{}}])\s*((?:struct\s+|unsigned\s+)?{IDENT}(?:\s*\*+\s*|\s+))({IDENT})\s*(\[)?[^;=(]*[;=]"));
    let body = slice(&part.clean, part.opening, part.end);
    let mut out = BTreeMap::new();
    for m in decl.find_all(body) {
        out.insert(st(&body[m[4].unwrap()..m[5].unwrap()]), (st(&body[m[2].unwrap()..m[3].unwrap()]).trim().to_string(), m[6].is_some()));
    }
    out
}

/// The parameters in order: (type, name).
fn parameters(part: &View, name: &[char]) -> Option<Vec<(String, String)>> {
    let head = slice(&part.clean, 0, part.opening);
    let m = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*\Z", st(name))).search(head, 0)?;
    let list = &head[m[2]?..m[3]?];
    split_args(list)
        .into_iter()
        .map(|(a, b)| {
            let one = st(&list[a..b]).trim().to_string();
            let c = cs(&one);
            let n = re(&format!(r"({IDENT})\s*(?:\[\s*\w*\s*\])?\Z")).search(&c, 0)?;
            Some((st(&c[..n[2]?]).trim().to_string(), st(&c[n[2]?..n[3]?])))
        })
        .collect()
}

/// `value` in C, and the type a prototype takes for it.
fn named(value: &Val, l: &Listing, vars: &BTreeMap<String, (String, bool)>, params: &[(String, String)]) -> Option<(String, String)> {
    let param = |k: i64| params.get(usize::try_from(k).ok()?).map(|p| (p.1.clone(), p.0.clone()));
    let slot = |k: i64| {
        let found = [format!("sp{k:X}"), format!("sp{k:x}")].into_iter().find(|n| vars.contains_key(n))?;
        Some((found.clone(), vars[&found].clone()))
    };
    // no float or 64-bit parameter before it: one register or word each
    let plain = |k: i64| !params.iter().take(k as usize + 1).any(|p| matches!(p.0.as_str(), "f64" | "s64" | "u64" | "double"));
    match value {
        Val::Param(k) if plain(*k) => param(*k),
        Val::Param(_) => None,
        Val::Slot(k) if *k >= l.frame => plain((k - l.frame) / 4).then(|| param((k - l.frame) / 4)).flatten(),
        Val::Slot(k) => match slot(*k) {
            Some((n, (ty, false))) => Some((n, ty)),
            Some((n, (_, true))) => Some((format!("*(s32 *) {n}"), "s32".into())),
            None => match l.homes.get(k)? {
                Val::Param(p) if plain(*p) => param(*p),
                _ => None,
            },
        },
        Val::Address(k) => {
            let (n, (ty, array)) = slot(*k)?;
            Some((if array { n } else { format!("&{n}") }, format!("{ty} *")))
        }
        Val::Number(k) => Some((if (0..10).contains(k) || *k < 0 { k.to_string() } else { format!("0x{k:X}") }, "s32".into())),
        Val::Float(k, neg, stage) => {
            let (n, (ty, array)) = slot(*k)?;
            if array || !matches!(ty.as_str(), "f32" | "float") {
                return None;
            }
            let sign = if *neg { "-" } else { "" };
            match stage {
                Stage::Truncated => Some((format!("(s32) {sign}{n}"), "s32".into())),
                Stage::Halfword => Some((format!("(s16) (s32) {sign}{n}"), "s16".into())),
                _ => None,
            }
        }
        Val::Symbol(s, 0) => Some((format!("&{s}"), "void *".into())),
        Val::Symbol(s, k) => Some((format!("(u8 *) &{s} + 0x{k:X}"), "void *".into())),
        Val::Word(op, s, k) => {
            let ty = match op.as_str() {
                "lw" => "s32",
                "lh" => "s16",
                "lhu" => "u16",
                "lb" => "s8",
                _ => "u8",
            };
            Some((if *k == 0 { format!("*({ty} *) &{s}") } else { format!("*({ty} *) ((u8 *) &{s} + 0x{k:X})") }, "s32".into()))
        }
    }
}

/// The way of each call, by the symbol whose word is its first argument; none when a call or a way has no such symbol, or
/// a symbol's ways pass different words and aren't as many as its calls.
fn by_first_argument(part: &View, sites: &[(usize, usize)], ways: &[(usize, Words)]) -> Option<Vec<(usize, Words)>> {
    let mut groups: BTreeMap<&str, Vec<&(usize, Words)>> = BTreeMap::new();
    for w in ways {
        let Some(Val::Word(_, s, 0)) = &w.1 .0 else { return None };
        groups.entry(s).or_default().push(w);
    }
    let mut calls_of: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (k, &(a, b)) in sites.iter().enumerate() {
        let text = first_argument(part, a, b)?;
        let mut named = groups.keys().filter(|s| re(&format!(r"\b{s}\b")).search(&text, 0).is_some());
        let s = *named.next()?;
        if named.next().is_some() {
            return None;
        }
        calls_of.entry(s).or_default().push(k);
    }
    let mut out: Vec<Option<(usize, Words)>> = vec![None; sites.len()];
    for (s, of) in calls_of {
        let mut found = groups[s].clone();
        if found.len() != of.len() {
            // the same words on several ways: a block entered from more than one place
            let mut kinds: Vec<&(usize, Words)> = vec![];
            for w in found {
                if !kinds.iter().any(|k| k.1 .1 == w.1 .1) {
                    kinds.push(w);
                }
            }
            found = kinds;
        }
        if found.len() == 1 {
            found = vec![found[0]; of.len()];
        }
        if found.len() != of.len() {
            return None;
        }
        for (k, w) in of.into_iter().zip(found) {
            out[k] = Some(w.clone());
        }
    }
    out.into_iter().collect()
}

/// The first argument of the call whose arguments are `a..b`, a local's last value before it in its place.
fn first_argument(part: &View, a: usize, b: usize) -> Option<Text> {
    let args = slice(&part.clean, a, b);
    let &(x, y) = split_args(args).first()?;
    let text = st(&args[x..y]).trim().to_string();
    if re(&format!(r"\A{IDENT}\Z")).search(&cs(&text), 0).is_none() {
        return Some(cs(&text));
    }
    let set = re(&format!(r"(?<![\w.>])\b{text}\s*=(?!=)([^;]*);"));
    let before = slice(&part.clean, part.opening, a);
    match set.find_all(before).last() {
        Some(m) => Some(before[m[2]?..m[3]?].to_vec()),
        None => Some(cs(&text)),
    }
}

/// How a symbol's word is read: the C type for a load.
fn load_type(op: &str) -> Option<(&'static str, i64)> {
    Some(match op {
        "lw" => ("s32", 4),
        "lh" => ("s16", 2),
        "lhu" => ("u16", 2),
        "lb" => ("s8", 1),
        "lbu" => ("u8", 1),
        _ => return None,
    })
}

/// The symbols whose word is the first argument of `callee` and whose members are its lost ones, declared as one record.
fn one_record(source: &[char], name: &[char], callee: &str, l: &Listing) -> Option<Text> {
    let mut members: BTreeMap<i64, String> = BTreeMap::new();
    let mut symbols: BTreeSet<String> = BTreeSet::new();
    let mut inner = false;
    for (_, (first, words)) in l.ways(callee) {
        let Some(Val::Word(op, s, 0)) = first else { return None };
        members.insert(0, op);
        for w in words.into_iter().flatten() {
            if let Val::Word(op, t, k) = w {
                if t == s && k > 0 {
                    inner = true;
                    if members.insert(k, op.clone()).is_some_and(|o| o != op) {
                        return None;
                    }
                }
            }
        }
        symbols.insert(s);
    }
    if !inner || symbols.len() < 2 {
        return None;
    }
    let part = view(source, name)?;
    let record = format!("Rec_{callee}_first");
    if re(&format!(r"\b{record}\b")).search(&part.clean, 0).is_some() {
        return None;
    }
    let mut edits: Vec<Edit> = vec![];
    for s in &symbols {
        let decl = re(&format!(r"(?m)^extern\s+({IDENT}(?:\s*\*)*)\s*\b{s}\s*(\[\s*\w*\s*\])?\s*;[ \t]*\n?"));
        let d = decl.search(&part.clean[..part.opening], 0)?;
        let (kind, array) = (st(&part.clean[d[2]?..d[3]?]), d[4].is_some());
        edits.push((d[0]?, d[1]?, vec![]));
        // the members its own record names
        if !array {
            let body = re(&format!(r"(?s)struct\s*\w*\s*\{{([^{{}}]*)\}}\s*{}\s*;", kind.trim()));
            if let Some(m) = body.search(&part.clean[..part.opening], 0) {
                let text = &part.clean[m[2]?..m[3]?];
                for f in re(r"\b(s32|u32|s16|u16|s8|u8|f32)\s+m([0-9A-Fa-f]+)\s*;").find_all(text) {
                    let at = i64::from_str_radix(&st(&text[f[4]?..f[5]?]), 16).ok()?;
                    let op = match st(&text[f[2]?..f[3]?]).as_str() {
                        "s32" => "lw",
                        "s16" => "lh",
                        "u16" => "lhu",
                        "s8" => "lb",
                        "u8" => "lbu",
                        _ => return None,
                    };
                    if members.insert(at, op.into()).is_some_and(|o| o != op) {
                        return None;
                    }
                }
            }
        }
        let uses = re(&format!(r"\*\((\w+) \*\) \(\(u8 \*\) &{s} \+ 0x([0-9A-F]+)\)|(?<![\w.>])({s})\b(\s*\[\s*0\s*\])?(\s*(?:\.|\[|=(?!=)))?"));
        let from = part.opening;
        for m in uses.find_all(&part.clean[from..part.end]) {
            let (x, y) = (from + m[0]?, from + m[1]?);
            if let Some(k) = m[4] {
                edits.push((x, y, cs(&format!("{s}.m{}", st(&part.clean[from + k..from + m[5]?])))));
                continue;
            }
            let before = part.clean[..x].iter().rev().find(|c| !c.is_whitespace());
            let tail = m[10].map(|k| st(&part.clean[from + k..from + m[11].unwrap()]).trim().to_string());
            match tail.as_deref() {
                Some(".") if m[8].is_none() => continue,
                None if before != Some(&'&') => edits.push((x, y, cs(&format!("{s}.m0")))),
                _ => return None,
            }
        }
    }
    let mut fields = String::new();
    let mut at = 0;
    for (k, op) in &members {
        let (ty, size) = load_type(op)?;
        if *k < at || k % size != 0 {
            return None;
        }
        if *k > at {
            fields.push_str(&format!("char pad{at:X}[{}]; ", k - at));
        }
        fields.push_str(&format!("{ty} m{k:X}; "));
        at = k + size;
    }
    let line = part.clean[..part.opening].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let externs: String = symbols.iter().map(|s| format!("extern {record} {s};\n")).collect();
    edits.push((line, line, cs(&format!("typedef struct {{ {fields}}} {record};\n{externs}"))));
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// Locals that only ever hold one constant, written as it: `x = 0; f(D, x); .. return x;` (a path that never set it has
/// nothing better to pass).
fn constant_locals(source: &[char], name: &[char], callee: &str) -> Option<Text> {
    let mut text = source.to_vec();
    let part = view(source, name)?;
    let mut tried = BTreeSet::new();
    for (a, b) in calls(&part, &cs(callee)) {
        let args = slice(&part.clean, a, b);
        tried.extend(split_args(args).into_iter().map(|(x, y)| st(&args[x..y]).trim().to_string()));
    }
    let known = locals(&part);
    for v in tried.iter().filter(|v| known.get(*v).is_some_and(|k| !k.1)) {
        let part = view(&text, name)?;
        let set = re(&format!(r"(?<![\w.>])\b{v}\s*=(?!=)\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*;"));
        let body = slice(&part.clean, part.opening, part.end);
        let sets = set.find_all(body);
        let Some(value) = sets.first().map(|m| st(&body[m[2].unwrap()..m[3].unwrap()])) else { continue };
        let decl = re(&format!(r"(?m)^[ \t]*(?:[su](?:8|16|32)|M2C_UNK|int)\s+{v}\s*;[ \t]*\n")).find_all(body);
        if decl.len() != 1 || sets.iter().any(|m| st(&body[m[2].unwrap()..m[3].unwrap()]) != value) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut plain = true;
        for m in re(&format!(r"(?<![\w.>])\b{v}\b")).find_all(body) {
            let (x, y) = (m[0].unwrap(), m[1].unwrap());
            if x >= decl[0][0].unwrap() && y <= decl[0][1].unwrap() {
                continue;
            }
            if let Some(s) = sets.iter().find(|s| s[0] == Some(x)) {
                let end = s[1].unwrap();
                // alone on its line: the line goes; the whole body of an `if` stays an empty statement
                let start = body[..x].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
                let own = body[start..x].iter().all(|c| c.is_whitespace()) && body.get(end) == Some(&'\n');
                let before = body[..x].iter().rev().find(|c| !c.is_whitespace());
                if own && matches!(before, Some('{' | '}' | ';' | ':')) {
                    edits.push((part.opening + start, part.opening + end + 1, vec![]));
                } else {
                    edits.push((part.opening + x, part.opening + end, cs(";")));
                }
                continue;
            }
            let before: String = st(&body[..x]).trim_end().to_string();
            let after = st(&body[y..(y + 8).min(body.len())]).trim_start().to_string();
            let changed = after.starts_with("++") || after.starts_with("--") || before.ends_with("++") || before.ends_with("--") || before.ends_with('&');
            let assigned = re(r"\A(?:[-+*/%&|^]|<<|>>)?=(?!=)").search(&cs(&after), 0).is_some();
            if changed || assigned {
                plain = false;
                break;
            }
            edits.push((part.opening + x, part.opening + y, cs(&value)));
        }
        if plain {
            edits.push((part.opening + decl[0][0].unwrap(), part.opening + decl[0][1].unwrap(), vec![]));
            edits.sort_by_key(|e| e.0);
            text = edit(&text, &edits);
        }
    }
    Some(text)
}

/// `x = E; f(x, ..)` as `f(E, ..)`, when that is all the local is for.
fn carried_first(source: &[char], name: &[char], callee: &str) -> Option<Text> {
    let part = view(source, name)?;
    let body = slice(&part.clean, part.opening, part.end);
    let pairs = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;=]*);(\s*)({callee}\s*\(\s*)\1(?=\s*[,)])")).find_all(body);
    let text = |m: &[Option<usize>], k: usize| st(&body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
    let known = locals(&part);
    let mut edits: Vec<Edit> = vec![];
    for v in pairs.iter().map(|m| text(m, 1)).collect::<BTreeSet<String>>().iter().filter(|v| known.contains_key(*v)) {
        let own: Vec<&Vec<Option<usize>>> = pairs.iter().filter(|m| text(m, 1) == **v).collect();
        let Some(decl) = re(&format!(r"(?m)^[ \t]*[\w ]+?[ *]+{v}\s*;[ \t]*\n")).search(body, 0) else { continue };
        let mentions = re(&format!(r"(?<![\w.>]){v}\b")).find_all(body).len();
        if mentions != 1 + 2 * own.len() {
            continue;
        }
        edits.push((part.opening + decl[0]?, part.opening + decl[1]?, vec![]));
        for m in own {
            edits.push((part.opening + m[0]?, part.opening + m[1]?, cs(&format!("{}{}", text(m, 4), text(m, 2).trim()))));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

/// Every call of `callee` with its lost arguments, and its prototype widened.
fn widened(source: &[char], name: &[char], callee: &str, l: &Listing) -> Option<Text> {
    let part = view(source, name)?;
    let sites = calls(&part, &cs(callee));
    let mut ways = l.ways(callee);
    if let Some(paired) = by_first_argument(&part, &sites, &ways) {
        ways = paired;
    } else if ways.len() < sites.len() && ways.windows(2).all(|w| w[0].1 .1 == w[1].1 .1) && !ways.is_empty() {
        // the words are the same on every way
        ways = vec![ways[0].clone(); sites.len()];
    }
    if sites.is_empty() || sites.len() != ways.len() {
        return None;
    }
    let (vars, params) = (locals(&part), parameters(&part, name)?);
    let mut edits: Vec<Edit> = vec![];
    let mut kinds: Vec<String> = vec![];
    let mut symbols: BTreeSet<String> = BTreeSet::new();
    let most = ways.iter().map(|w| w.1 .1.len()).min()?;
    for ((a, b), (_, (_, words))) in sites.iter().zip(&ways) {
        let have = split_args(slice(&part.clean, *a, *b)).len();
        if have == 4 + most {
            continue;
        }
        // another count: an argument of two words, or a struct
        if have != 4 {
            return None;
        }
        let mut more = String::new();
        for (k, w) in words[..most].iter().enumerate() {
            let (text, ty) = named(w.as_ref()?, l, &vars, &params)?;
            more.push_str(&format!(", {text}"));
            if let Some(Val::Symbol(s, _) | Val::Word(_, s, _)) = w {
                symbols.insert(s.clone());
            }
            if kinds.len() == k {
                kinds.push(ty);
            }
        }
        edits.push((*b, *b, cs(&more)));
    }
    // a prototype in this file that names four parameters
    let proto = re(&format!(r"(?m)^[^\n;{{}}()=]*\b{callee}\s*\(([^;{{}}]*)\)\s*;"));
    if let Some(m) = proto.search(&part.clean, 0) {
        let (x, y) = (m[2]?, m[3]?);
        let count = split_args(slice(&part.clean, x, y)).len();
        if re(r"64\b|double|Time\b").search(slice(&part.clean, x, y), 0).is_some() {
            return None;
        }
        if count == 4 && kinds.len() == most && !slice(&part.clean, x, y).ends_with(&['.', '.', '.']) {
            edits.push((y, y, cs(&format!(", {}", kinds.join(", ")))));
        }
    }
    if edits.is_empty() {
        return None;
    }
    // a symbol the draft never names
    let line = part.clean[..part.opening].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let missing: String = symbols.iter().filter(|s| re(&format!(r"\b{s}\b")).search(&part.clean, 0).is_none()).map(|s| format!("extern u8 {s}[];\n")).collect();
    if !missing.is_empty() {
        edits.push((line, line, cs(&missing)));
    }
    edits.sort_by_key(|e| e.0);
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    let l = listing(asm);
    let mut callees: Vec<String> = l.ins.iter().filter(|i| i.op == "jal").filter_map(|i| i.args.first().cloned()).collect();
    callees.sort();
    callees.dedup();
    if !l.ins.iter().any(|i| i.op == "sw" && i.args.get(1).is_some_and(|a| a == "0x10($sp)")) {
        return vec![];
    }
    callees.retain(|c| l.ways(c).iter().all(|w| !w.1 .1.is_empty() && w.1 .1.iter().all(Option::is_some)));
    let mut out: Vec<Text> = vec![];
    if callees.is_empty() {
        return vec![];
    }
    let mut starts = vec![source.to_vec()];
    starts.extend(super::join_tail_carried_values::variants(source, name).into_iter().take(3).map(|v| v.1));
    for start in &starts {
        let mut all = start.clone();
        let mut hits = 0;
        for c in &callees {
            if let Some(t) = widened(&all, name, c, &l) {
                if let Some(typed) = one_record(&t, name, c, &l) {
                    let plain = constant_locals(&typed, name, c).unwrap_or_else(|| typed.clone());
                    for x in carried_first(&plain, name, c).into_iter().chain([plain, typed]) {
                        if !out.contains(&x) {
                            out.push(x);
                        }
                    }
                }
                all = t;
                hits += 1;
            }
        }
        if hits > 0 && !out.contains(&all) {
            out.push(all);
        }
        if hits > 1 {
            for t in callees.iter().filter_map(|c| widened(start, name, c, &l)) {
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    out.truncate(LIMIT);
    out.into_iter().map(|t| (FAMILY, t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "joined_call_stack_arguments.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 g(s32, s32, s32, s32);\nvoid h(u8 *);\ns32 f(s32 arg0, s32 arg1, s32 arg2, s32 arg3, s32 arg4) {\n    u8 sp20[0x10];\n    s32 var_a0;\n    s32 var_v0;\n\n    var_v0 = 0;\n    if (arg0 == 5) {\n        var_a0 = arg1;\n        goto block_3;\n    }\n    if (arg0 == 6) {\n        h(sp20);\n        var_a0 = arg0;\nblock_3:\n        var_v0 = g(var_a0, 1, 2, 3);\n    }\n    return var_v0;\n}\n";
    const ASM: &str = "glabel f\n    /* 0 80000000 27BDFFC0 */  addiu $sp, $sp, -0x40\n    sw $s0, 0x30($sp)\n    addu $s0, $a0, $zero\n    sw $a2, 0x48($sp)\n    addiu $v0, $zero, 0x5\n    bne $s0, $v0, .L2\n     addu $a0, $a1, $zero\n    lw $t0, 0x50($sp)\n    sw $t0, 0x10($sp)\n    addiu $t0, $zero, 0x20\n    j .L3\n     sw $t0, 0x14($sp)\n.L2:\n    addiu $v0, $zero, 0x6\n    bne $s0, $v0, .L4\n     addu $v0, $zero, $zero\n    jal h\n     addiu $a0, $sp, 0x20\n    addu $a0, $s0, $zero\n    lw $t0, 0x48($sp)\n    addiu $v0, $sp, 0x20\n    sw $t0, 0x10($sp)\n    sw $v0, 0x14($sp)\n.L3:\n    addiu $a1, $zero, 0x1\n    jal g\n     addiu $a2, $zero, 0x2\n.L4:\n    lw $s0, 0x30($sp)\n    jr $ra\n     addiu $sp, $sp, 0x40\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn each_arm_passes_the_words_it_stores() {
        let out = run(SOURCE, ASM);
        assert!(!out.is_empty());
        let t = &out[0];
        assert!(t.contains("g(arg1, 1, 2, 3, arg4, 0x20)") && t.contains("g(arg0, 1, 2, 3, arg2, sp20)"), "{t}");
        assert!(t.contains("s32 g(s32, s32, s32, s32, s32, s32);"), "{t}");
    }

    #[test]
    fn a_symbol_the_draft_never_names_is_declared_and_other_counts_are_left_alone() {
        let asm = ASM.replace("addiu $v0, $sp, 0x20\n", "lui $v0, %hi(D_80001230)\n    addiu $v0, $v0, %lo(D_80001230)\n");
        let out = run(SOURCE, &asm);
        assert!(out[0].contains("extern u8 D_80001230[];\ns32 f(") && out[0].contains("g(arg0, 1, 2, 3, arg2, &D_80001230)"), "{}", out[0]);
        assert!(run(&SOURCE.replace("g(var_a0, 1, 2, 3)", "g(var_a0, 1, 2, 3, 4)"), ASM).is_empty());
    }

    const CASES: &str = "typedef struct { s32 m0; char pad4[1]; u8 m5; } Old;\nextern Old D_10;\nextern s32 D_20;\nextern s32 D_30[];\ns32 g();\ns32 f(s32 arg0) {\n    s32 var_a0;\n    s32 var_a3;\n\n    switch (arg0) {\n    case 1:\n        g(D_10.m0, 0, 1, 0, D_10.m5, 4);\n        var_a3 = 0;\n        var_a0 = D_30[0];\n        g(var_a0, 0, 5, var_a3);\n        break;\n    case 2:\n        var_a0 = D_20;\n        var_a3 = 0;\n        g(var_a0, 0, 5, var_a3);\n        break;\n    case 3:\n        var_a0 = D_10.m0;\n        g(var_a0, 0, 5, var_a3);\n        break;\n    }\n    return var_a3;\n}\n";

    fn cases_asm() -> String {
        let arm = |s: &str, k: &str| format!("lui $v0, %hi({s})\n    lw $a0, %lo({s})($v0)\n    addiu $v0, $v0, %lo({s})\n    lbu $v1, {k}($v0)\n    addiu $v0, $zero, 0x4\n    sw $v0, 0x14($sp)\n    j .L9\n     sw $v1, 0x10($sp)\n");
        format!(
            "glabel f\n    addiu $sp, $sp, -0x40\n.L1:\n    {}.L2:\n    {}.L3:\n    lui $v0, %hi(D_10)\n    lw $a0, %lo(D_10)($v0)\n    addiu $v0, $v0, %lo(D_10)\n    lbu $v1, 0x5($v0)\n    addiu $v0, $zero, 0x4\n    sw $v0, 0x14($sp)\n    jal g\n     sw $v1, 0x10($sp)\n.L4:\n    {}.L9:\n    jal g\n     addu $a1, $zero, $zero\n    jr $ra\n     addiu $sp, $sp, 0x40\n",
            arm("D_20", "0x5"),
            arm("D_10", "0x5"),
            arm("D_30", "0x6")
        )
    }

    #[test]
    fn calls_go_with_the_way_that_loads_their_symbol_and_the_symbols_are_one_record() {
        let out = run(CASES, &cases_asm());
        let t = &out[0];
        assert!(t.contains("typedef struct { s32 m0; char pad4[1]; u8 m5; u8 m6; } Rec_g_first;") && t.contains("extern Rec_g_first D_30;"), "{t}");
        assert!(t.contains("        g(D_30.m0, 0, 5, 0, D_30.m6, 4);") && t.contains("g(D_20.m0, 0, 5, 0, D_20.m5, 4);"), "{t}");
        assert!(t.contains("g(D_10.m0, 0, 1, 0, D_10.m5, 4);") && t.contains("return 0;") && !t.contains("var_a3"), "{t}");
        assert!(!t.contains("var_a0") && out[1].contains("var_a0 = D_30.m0;\n        g(var_a0, 0, 5, 0, D_30.m6, 4);"), "{}", out[1]);
        assert!(out[2].contains("return var_a3;"), "{}", out[2]);
        // a local that holds two values stays; so does a symbol whose address is used
        let two = run(&CASES.replace("var_a0 = D_20;\n        var_a3 = 0;", "var_a0 = D_20;\n        var_a3 = 1;"), &cases_asm());
        assert!(two[0].contains("return var_a3;"), "{}", two[0]);
        let kept = run(&CASES.replace("return var_a3;", "return *(&D_20 + var_a3);"), &cases_asm());
        assert!(!kept.is_empty() && kept.iter().all(|t| !t.contains("Rec_g_first")), "{kept:?}");
    }

    #[test]
    fn a_float_local_converted_on_the_way() {
        let source = "s32 g(s32, s32, s32, s32);\nvoid f(s32 arg0) {\n    f32 sp28;\n\n    if (arg0 == 5) {\n        g(1, 1, 2, 3);\n    } else {\n        g(2, 1, 2, 3);\n    }\n}\n";
        let asm = "glabel f\n    addiu $sp, $sp, -0x40\n    addiu $v0, $zero, 0x5\n    bne $a0, $v0, .L2\n     nop\n    lwc1 $f2, 0x28($sp)\n    neg.s $f2, $f2\n    trunc.w.s $f0, $f2\n    mfc1 $v0, $f0\n    sll $v0, $v0, 16\n    sra $v0, $v0, 16\n    addiu $a0, $zero, 0x1\n    j .L3\n     sw $v0, 0x10($sp)\n.L2:\n    lwc1 $f0, 0x28($sp)\n    trunc.w.s $f0, $f0\n    mfc1 $v0, $f0\n    addiu $a0, $zero, 0x2\n    sw $v0, 0x10($sp)\n.L3:\n    jal g\n     nop\n    jr $ra\n     addiu $sp, $sp, 0x40\n";
        let out = run(source, asm).join("");
        assert!(out.contains("(s16) (s32) -sp28)") && out.contains("(s32) sp28)"), "{out}");
        // the slot is written after it was read: its name no longer holds the word
        let changed = asm.replace("    addiu $a0, $zero, 0x1\n", "    swc1 $f4, 0x28($sp)\n");
        assert!(!run(source, &changed).join("").contains("-sp28"));
    }

    #[test]
    fn a_value_without_a_name_or_a_call_with_no_stack_words_is_left_alone() {
        assert!(run(SOURCE, &ASM.replace("lw $t0, 0x48($sp)", "lw $t0, 0x4($s0)")).is_empty());
        assert!(run(SOURCE, &ASM.replace("sw $t0, 0x10($sp)", "nop")).is_empty());
    }
}
