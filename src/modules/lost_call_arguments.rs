//! Rust-only repair: the arguments a draft's calls lack, worked out from the target's registers and stack words at the `jal`.
//!
//! ```c
//! if (M2C_FIELD(p, u32 *, 4) & 1) {
//!     draw(p->sprite, x, y, 0x400, 1, 0, a);       ->  draw(p->sprite, x, y, 0x400, 0x400, (flags >> 1) & 1,
//! } else {                                                  (flags & 1) ? 1 : 0, 0, a);
//!     draw(p->sprite, x, y, 0x400, 0, 0, a);
//! }
//! ```
//!
//! m2c reads a call's stack arguments from the block the call is in: a word stored before a branch is lost, and a callee
//! whose prototype was guessed with fewer parameters loses the rest wherever they are. In 60 N64 games 3,003 of 69,068 open
//! functions have a callee called with fewer arguments than the target stores. Here the whole function is run on values
//! (constants, symbols, parameters, loads and sums of those, joined over the ways into each block), so that at every `jal`
//! the four argument registers and the words from `0x10($sp)` have one. The draft's arguments are lined up with them in
//! order, each naming the values the target keeps in registers; the ones left over are written in, with those names.
//!
//! Calls in both arms of an `if` that the target makes once are one call, the constant they differ in chosen by the test.
//!
//! Rule capability considered: none can carry it. A rule sees the listing as text; the value of a stack word needs the
//! instructions run and the register it comes from given the name the draft has for it.
use super::c_tree::{bodies_mut, each, each_expr, fold, id, map_body, map_kids, num, read, rewritten, un, walk, Ty, Unit, E, S};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lost_call_arguments",
    families: &["lost_call_arguments"],
    needs: &["source", "name", "asm", "header", "flags"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "lost_call_arguments";
const WORDS: i64 = 16;
const DEEP: usize = 9;
const CHOICES: usize = 4;
const ROUNDS: usize = 24;
const CHILDREN: usize = 5;

/// What a register or a frame word holds.
#[derive(Clone, Debug, PartialEq)]
enum V {
    Num(i64),
    Sym(String, i64),
    /// The upper half of a symbol's address, on its way to `Sym`.
    High(String, i64),
    /// The word of the caller's argument list.
    Param(i64),
    Frame(i64),
    Load(String, Box<V>, i64),
    Un(&'static str, Box<V>),
    Bin(&'static str, Box<V>, Box<V>),
    /// What the nth call returns.
    Ret(usize, bool),
    /// Something an instruction (or a block's start) left in a place, by where and what.
    Some(usize, String),
    /// The ways into a block left different values; the constants among them.
    Join(usize, String, Vec<i64>),
}

type Regs = BTreeMap<String, V>;

#[derive(Clone, Debug, PartialEq, Default)]
struct State {
    regs: Regs,
    words: BTreeMap<i64, V>,
    /// Frame words stored since the last call.
    fresh: BTreeSet<i64>,
    /// Registers and frame words last written from a float register.
    single: BTreeSet<String>,
}

struct Ins {
    op: String,
    args: Vec<String>,
}

struct Block {
    from: usize,
    to: usize,
    /// Where it goes, and whether the delay slot runs on that way.
    next: Vec<(usize, bool)>,
}

struct Listing {
    ins: Vec<Ins>,
    blocks: Vec<Block>,
    frame: i64,
    /// Frame words read or whose address is taken: no outgoing arguments.
    own: BTreeSet<i64>,
}

struct Call {
    callee: String,
    regs: Regs,
    words: BTreeMap<i64, V>,
    fresh: BTreeSet<i64>,
    single: BTreeSet<String>,
    float: [bool; 2],
}

fn number(t: &str) -> Option<i64> {
    let (neg, d) = t.strip_prefix('-').map_or((false, t), |d| (true, d));
    let v = match d.strip_prefix("0x").or(d.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok()?,
        None => d.parse().ok()?,
    };
    Some(if neg { -v } else { v })
}

/// `(0x42340000 >> 16)`, `0x4234`.
fn half(t: &str) -> Option<i64> {
    let t = t.trim_start_matches('(').trim_end_matches(')');
    match t.split_once(">>") {
        Some((a, b)) => Some((number(a.trim())? >> number(b.trim())?) & 0xFFFF),
        None => match t.split_once('&') {
            Some((a, b)) => Some(number(a.trim())? & number(b.trim())?),
            None => number(t),
        },
    }
}

fn symbol(t: &str, part: &str) -> Option<(String, i64)> {
    let inner = t.strip_prefix(part)?.strip_prefix('(')?;
    let inner = &inner[..inner.find(')')?];
    match inner.split_once(" + ").or(inner.split_once('+')) {
        Some((s, k)) => Some((s.trim().to_string(), number(k.trim())?)),
        None => match inner.split_once(" - ") {
            Some((s, k)) => Some((s.trim().to_string(), -number(k.trim())?)),
            None => Some((inner.trim().to_string(), 0)),
        },
    }
}

fn place(t: &str) -> Option<(&str, &str)> {
    let at = t.rfind('(')?;
    Some((&t[..at], t[at + 1..].strip_suffix(')')?))
}

fn is_load(op: &str) -> bool {
    matches!(op, "lb" | "lbu" | "lh" | "lhu" | "lw" | "lwc1" | "ldc1" | "ld" | "lwu" | "l.s" | "l.d")
}

fn is_store(op: &str) -> bool {
    matches!(op, "sb" | "sh" | "sw" | "swc1" | "sdc1" | "sd" | "swl" | "swr" | "sdl" | "sdr" | "s.s" | "s.d")
}

fn listing(asm: &[char]) -> Option<Listing> {
    let text: String = asm.iter().collect();
    let (mut ins, mut labels): (Vec<Ins>, BTreeMap<String, usize>) = (vec![], BTreeMap::new());
    for line in text.lines() {
        let mut t = line.trim().to_string();
        while let (Some(a), Some(b)) = (t.find("/*"), t.find("*/")) {
            if b < a {
                break;
            }
            t.replace_range(a..b + 2, " ");
        }
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(name) = t.strip_suffix(':') {
            labels.insert(name.to_string(), ins.len());
            continue;
        }
        let (op, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        if op.starts_with('.') || matches!(op, "glabel" | "jlabel" | "alabel" | "endlabel" | "nonmatching" | "dlabel" | "enddlabel") {
            if matches!(op, "glabel" | "jlabel" | "alabel") {
                labels.insert(rest.split(',').next()?.trim().to_string(), ins.len());
            }
            continue;
        }
        let args = if rest.trim().is_empty() { vec![] } else { rest.split(',').map(|x| x.trim().to_string()).collect() };
        ins.push(Ins { op: op.to_string(), args });
    }
    let jumps = |i: &Ins| i.op == "j" || i.op == "jr" || i.op.starts_with('b') && i.op != "break";
    let mut heads: BTreeSet<usize> = labels.values().copied().filter(|k| *k < ins.len()).collect();
    heads.insert(0);
    for (k, i) in ins.iter().enumerate() {
        if jumps(i) && k + 2 < ins.len() {
            heads.insert(k + 2);
        }
    }
    // (a label on a delay slot: rare, and what follows is no straight block)
    if heads.iter().any(|h| *h > 0 && jumps(&ins[*h - 1])) {
        return None;
    }
    let starts: Vec<usize> = heads.into_iter().collect();
    let index = |at: usize| starts.iter().position(|s| *s == at);
    let mut blocks = vec![];
    for (n, from) in starts.iter().enumerate() {
        let to = starts.get(n + 1).copied().unwrap_or(ins.len());
        let mut next = vec![];
        let last = (*from..to).rev().take(2).find(|k| jumps(&ins[*k]));
        match last {
            Some(k) => {
                let i = &ins[k];
                let likely = i.op.ends_with('l') && i.op != "bal" && !matches!(i.op.as_str(), "bgezal" | "bltzal");
                if i.op != "jr" {
                    if let Some(at) = i.args.last().and_then(|l| labels.get(l)).and_then(|at| index(*at)) {
                        next.push((at, true));
                    }
                }
                if !matches!(i.op.as_str(), "j" | "jr" | "b") && n + 1 < starts.len() {
                    next.push((n + 1, !likely));
                }
            }
            None if n + 1 < starts.len() => next.push((n + 1, true)),
            None => {}
        }
        blocks.push(Block { from: *from, to, next });
    }
    let frame = ins.iter().find(|i| i.op == "addiu" && i.args.len() == 3 && i.args[0] == "$sp" && i.args[1] == "$sp");
    let frame = frame.and_then(|i| number(&i.args[2])).map_or(0, |k| -k);
    let mut own = BTreeSet::new();
    for i in &ins {
        if is_load(&i.op) || matches!(i.op.as_str(), "lwl" | "lwr") {
            if let Some((k, "$sp")) = i.args.get(1).and_then(|a| place(a)) {
                own.extend(number(k));
            }
        } else if i.op == "addiu" && i.args.len() == 3 && i.args[1] == "$sp" && i.args[0] != "$sp" {
            own.extend(number(&i.args[2]));
        }
    }
    Some(Listing { ins, blocks, frame, own })
}

fn depth(v: &V) -> usize {
    match v {
        V::Load(_, a, _) | V::Un(_, a) => 1 + depth(a),
        V::Bin(_, a, b) => 1 + depth(a).max(depth(b)),
        _ => 1,
    }
}

fn add(a: V, b: V) -> V {
    match (a, b) {
        (V::Num(a), V::Num(b)) => V::Num((a + b) as i32 as i64),
        (V::Sym(s, k), V::Num(n)) | (V::Num(n), V::Sym(s, k)) => V::Sym(s, k + n),
        (V::Frame(k), V::Num(n)) | (V::Num(n), V::Frame(k)) => V::Frame(k + n),
        (x, V::Num(0)) | (V::Num(0), x) => x,
        (V::Bin("+", x, k), V::Num(n)) if matches!(*k, V::Num(_)) => add(*x, add(*k, V::Num(n))),
        (V::Num(n), x) => V::Bin("+", Box::new(x), Box::new(V::Num(n))),
        (a, b) => V::Bin("+", Box::new(a), Box::new(b)),
    }
}

fn two(op: &'static str, a: V, b: V) -> V {
    if let (V::Num(x), V::Num(y)) = (&a, &b) {
        let known = match op {
            "-" => Some(x - y),
            "&" => Some(x & y),
            "|" => Some(x | y),
            "^" => Some(x ^ y),
            "<<" if (0..32).contains(y) => Some(x << y),
            _ => None,
        };
        if let Some(v) = known {
            return V::Num(v as i32 as i64);
        }
    }
    V::Bin(op, Box::new(a), Box::new(b))
}

impl Listing {
    fn get(&self, s: &State, r: &str, block: usize) -> V {
        if r == "$zero" {
            return V::Num(0);
        }
        if r == "$sp" {
            return V::Frame(0);
        }
        s.regs.get(r).cloned().unwrap_or_else(|| V::Some(self.ins.len() + block, r.to_string()))
    }

    /// The address a load or store goes to: a value and an offset from it.
    fn address(&self, s: &State, arg: &str, block: usize) -> Option<(V, i64)> {
        let (off, base) = place(arg)?;
        if let Some((name, k)) = symbol(arg, "%lo").or_else(|| symbol(arg, "%gp_rel")) {
            return Some((
                match self.get(s, base, block) {
                    V::Bin("+", a, b) => match (*a, *b) {
                        (V::High(..), x) | (x, V::High(..)) => add(V::Sym(name, k), x),
                        _ => return None,
                    },
                    _ => V::Sym(name, k),
                },
                0,
            ));
        }
        let off = number(off)?;
        Some(match self.get(s, base, block) {
            V::Sym(n, k) => (V::Sym(n, k + off), 0),
            V::Frame(k) => (V::Frame(k + off), 0),
            V::Bin("+", a, k) if matches!(*k, V::Num(_)) => match *k {
                V::Num(n) => (*a, n + off),
                _ => return None,
            },
            v => (v, off),
        })
    }

    fn step(&self, at: usize, s: &mut State, block: usize, calls: usize) {
        let i = &self.ins[at];
        let a = &i.args;
        let op = i.op.as_str();
        if a.is_empty() || op.starts_with('b') || matches!(op, "j" | "jr" | "jal" | "jalr" | "nop") || op.starts_with("c.") {
            return;
        }
        if is_store(op) {
            if let Some((V::Frame(k), _)) = a.get(1).and_then(|x| self.address(s, x, block)) {
                let v = if matches!(op, "sw" | "swc1" | "s.s") { self.get(s, &a[0], block) } else { V::Some(at, "word".into()) };
                let word = format!("word {k}");
                if matches!(op, "swc1" | "s.s") && !matches!(v, V::Un("s32", _)) {
                    s.single.insert(word);
                } else {
                    s.single.remove(&word);
                }
                s.words.insert(k, v);
                s.fresh.insert(k);
            }
            return;
        }
        let r = |k: usize| self.get(s, a.get(k).map_or("", |x| x.as_str()), block);
        let n = |k: usize| a.get(k).and_then(|x| number(x));
        let one = |op: &'static str, v: V| V::Un(op, Box::new(v));
        let (lo, hi) = ("lo", "hi");
        let new: Option<V> = match (op, a.len()) {
            ("lui", 2) => match symbol(&a[1], "%hi") {
                Some((n, k)) => Some(V::High(n, k)),
                None => half(&a[1]).map(|v| V::Num(((v << 16) as i32) as i64)),
            },
            ("addiu" | "daddiu" | "addi", 3) => match symbol(&a[2], "%lo").or_else(|| symbol(&a[2], "%gp_rel")) {
                Some((name, k)) => match r(1) {
                    V::Bin("+", x, y) => match (*x, *y) {
                        (V::High(..), v) | (v, V::High(..)) => Some(add(V::Sym(name, k), v)),
                        _ => None,
                    },
                    _ => Some(V::Sym(name, k)),
                },
                None => half(&a[2]).map(|k| add(r(1), V::Num(k))),
            },
            ("ori", 3) => half(&a[2]).map(|k| if a[1] == "$zero" { V::Num(k) } else { two("|", r(1), V::Num(k)) }),
            ("andi", 3) => half(&a[2]).map(|k| two("&", r(1), V::Num(k))),
            ("xori", 3) => half(&a[2]).map(|k| two("^", r(1), V::Num(k))),
            ("li", 2) => n(1).map(V::Num),
            ("move" | "mov.s", 2) => Some(r(1)),
            ("mtc1", 2) => {
                let v = r(0);
                s.regs.insert(a[1].clone(), v);
                return;
            }
            ("mfc1", 2) => Some(r(1)),
            ("addu" | "daddu" | "add", 3) => Some(add(r(1), r(2))),
            ("or", 3) if a[2] == "$zero" => Some(r(1)),
            ("or", 3) if a[1] == "$zero" => Some(r(2)),
            ("or", 3) => Some(two("|", r(1), r(2))),
            ("and", 3) => Some(two("&", r(1), r(2))),
            ("xor", 3) => Some(two("^", r(1), r(2))),
            ("subu" | "sub", 3) if a[1] == "$zero" => Some(one("-", r(2))),
            ("negu" | "neg.s", 2) => Some(one("-", r(1))),
            ("subu" | "sub" | "sub.s", 3) => Some(two("-", r(1), r(2))),
            ("add.s", 3) => Some(V::Bin("+", Box::new(r(1)), Box::new(r(2)))),
            ("mul.s", 3) => Some(two("*", r(1), r(2))),
            ("div.s", 3) => Some(two("/", r(1), r(2))),
            ("sll", 3) => n(2).map(|k| two("<<", r(1), V::Num(k))),
            ("srl", 3) => n(2).map(|k| two(">>>", r(1), V::Num(k))),
            ("sra", 3) => n(2).map(|k| match r(1) {
                V::Bin("<<", x, y) if *y == V::Num(k) && k == 16 => V::Un("s16", x),
                V::Bin("<<", x, y) if *y == V::Num(k) && k == 24 => V::Un("s8", x),
                v => two(">>", v, V::Num(k)),
            }),
            ("cvt.s.w", 2) => Some(one("f32", r(1))),
            ("trunc.w.s", 2) => Some(one("s32", r(1))),
            ("mult" | "multu", 2) => {
                let v = two("*", r(0), r(1));
                s.regs.insert(lo.into(), v);
                s.regs.insert(hi.into(), V::Some(at, hi.into()));
                return;
            }
            ("div", 2 | 3) => {
                let (x, y) = (r(a.len() - 2), r(a.len() - 1));
                s.regs.insert(lo.into(), two("/", x.clone(), y.clone()));
                s.regs.insert(hi.into(), two("%", x, y));
                return;
            }
            ("divu", _) => {
                s.regs.insert(lo.into(), V::Some(at, lo.into()));
                s.regs.insert(hi.into(), V::Some(at, hi.into()));
                return;
            }
            ("mflo", 1) => Some(s.regs.get(lo).cloned().unwrap_or(V::Some(at, lo.into()))),
            ("mfhi", 1) => Some(s.regs.get(hi).cloned().unwrap_or(V::Some(at, hi.into()))),
            (l, 2) if is_load(l) => self.address(s, &a[1], block).map(|(base, off)| match base {
                V::Frame(k) if k >= self.frame && matches!(l, "lw" | "lwc1") => s.words.get(&k).cloned().unwrap_or(V::Param((k - self.frame) / 4)),
                V::Frame(k) if matches!(l, "lw" | "lwc1") => s.words.get(&k).cloned().unwrap_or(V::Some(at, l.into())),
                V::Frame(_) => V::Some(at, l.into()),
                base => V::Load(l.trim_end_matches('u').to_string() + if l.ends_with('u') { "u" } else { "" }, Box::new(base), off),
            }),
            _ => None,
        };
        let _ = calls;
        if a[0] == "$sp" {
            return;
        }
        let new = new.filter(|v| depth(v) <= DEEP).unwrap_or_else(|| V::Some(at, a[0].clone()));
        // (`mtc1 $a0, $f2`, `ctc1`: the first operand is read)
        if op != "ctc1" {
            if op == "mfc1" && !matches!(new, V::Un("s32", _)) {
                s.single.insert(a[0].clone());
            } else {
                s.single.remove(&a[0]);
            }
            s.regs.insert(a[0].clone(), new);
        }
    }

    /// One block's instructions on `s`; the delay slot of its jump last, apart, when `slot` says so.
    fn run(&self, block: usize, s: &mut State, with_slot: bool, mut seen: impl FnMut(usize, &State)) {
        let b = &self.blocks[block];
        let mut k = b.from;
        while k < b.to {
            let op = self.ins[k].op.as_str();
            if matches!(op, "jal" | "jalr" | "bal") {
                if k + 1 < b.to {
                    self.step(k + 1, s, block, k);
                }
                seen(k, s);
                s.regs.retain(|r, _| r.starts_with("$s") || r.starts_with("$fs") || r == "$fp");
                s.regs.insert("$v0".into(), V::Ret(k, false));
                s.regs.insert("$fv0".into(), V::Ret(k, true));
                s.fresh.clear();
                k += 2;
                continue;
            }
            let jump = op == "j" || op == "jr" || op.starts_with('b') && op != "break";
            if jump {
                if with_slot && k + 1 < b.to {
                    self.step(k + 1, s, block, k);
                }
                return;
            }
            self.step(k, s, block, k);
            k += 1;
        }
    }

    fn joined(&self, at: usize, a: &State, b: &State) -> State {
        let numbers = |v: &V| match v {
            V::Num(n) => vec![*n],
            V::Join(_, _, n) => n.clone(),
            _ => vec![],
        };
        let one = |key: &str, x: &V, y: &V| {
            if x == y {
                return x.clone();
            }
            let mut n = numbers(x);
            for k in numbers(y) {
                if !n.contains(&k) {
                    n.push(k);
                }
            }
            n.sort_unstable();
            n.truncate(CHOICES);
            V::Join(at, key.to_string(), n)
        };
        let mut out = State::default();
        for (r, x) in &a.regs {
            if let Some(y) = b.regs.get(r) {
                out.regs.insert(r.clone(), one(r, x, y));
            }
        }
        for (k, x) in &a.words {
            if let Some(y) = b.words.get(k) {
                out.words.insert(*k, one(&format!("word {k}"), x, y));
            }
        }
        out.fresh = a.fresh.intersection(&b.fresh).copied().collect();
        out.single = a.single.union(&b.single).cloned().collect();
        out
    }

    /// What the registers and the frame hold at every `jal`, in the listing's order.
    fn calls(&self, float: usize) -> Option<Vec<Call>> {
        let mut entry: Vec<Option<State>> = vec![None; self.blocks.len()];
        let mut first = State::default();
        for k in 0..4 {
            first.regs.insert(format!("$a{k}"), V::Param(k));
        }
        for (k, r) in ["$fa0", "$fa1"].iter().enumerate().take(float) {
            first.regs.insert(r.to_string(), V::Param(k as i64));
        }
        // each way out of a block, as last worked out
        let mut left: BTreeMap<(usize, usize), State> = BTreeMap::new();
        let mut settled = false;
        for _ in 0..ROUNDS {
            settled = true;
            for (n, b) in self.blocks.iter().enumerate() {
                let mut new = (n == 0).then(|| first.clone());
                for ((from, to), s) in &left {
                    if self.blocks[*from].next[*to].0 == n {
                        new = Some(match new {
                            Some(t) => self.joined(n, &t, s),
                            None => s.clone(),
                        });
                    }
                }
                let Some(mut new) = new else { continue };
                if let Some(old) = &entry[n] {
                    // what was a join stays one: a later round only takes away
                    for (r, v) in &old.regs {
                        if let (V::Join(at, _, k), Some(x)) = (v, new.regs.get_mut(r)) {
                            if *at == n {
                                *x = V::Join(n, r.clone(), k.clone());
                            }
                        }
                    }
                    for (r, v) in &old.words {
                        if let (V::Join(at, key, k), Some(x)) = (v, new.words.get_mut(r)) {
                            if *at == n {
                                *x = V::Join(n, key.clone(), k.clone());
                            }
                        }
                    }
                }
                if entry[n].as_ref() == Some(&new) {
                    continue;
                }
                settled = false;
                for (k, (_, slot)) in b.next.iter().enumerate() {
                    let mut s = new.clone();
                    self.run(n, &mut s, *slot, |_, _| {});
                    left.insert((n, k), s);
                }
                entry[n] = Some(new);
            }
            if settled {
                break;
            }
        }
        if !settled {
            return None;
        }
        let mut out = vec![];
        for n in 0..self.blocks.len() {
            // (a `switch` case is reached through a table no branch names)
            let mut s = entry[n].clone().unwrap_or_default();
            self.run(n, &mut s, true, |k, s| {
                let i = &self.ins[k];
                let callee = if i.op == "jal" { i.args[0].clone() } else { String::new() };
                let set = |r: &str| {
                    // since the last call or the block's start
                    let from = (self.blocks[n].from..k).rev().find(|j| *j + 1 < k && self.ins[*j].op == "jal").map_or(self.blocks[n].from, |j| j + 2);
                    (from..=(k + 1).min(self.ins.len() - 1)).any(|j| j != k && (self.ins[j].args.first().map(String::as_str) == Some(r) && !is_store(&self.ins[j].op) || self.ins[j].op == "mtc1" && self.ins[j].args[1] == r))
                };
                out.push((k, Call { callee, regs: s.regs.clone(), words: s.words.clone(), fresh: s.fresh.clone(), single: s.single.clone(), float: [set("$fa0"), set("$fa1")] }));
            });
        }
        out.sort_by_key(|c| c.0);
        Some(out.into_iter().map(|c| c.1).collect())
    }

    /// The arguments of a call the target gives words on the stack to.
    fn given(&self, c: &Call) -> Vec<(V, bool)> {
        let stack: Vec<(V, bool)> = (0..WORDS)
            .map(|k| 0x10 + 4 * k)
            .take_while(|k| *k < self.frame && c.fresh.contains(k) && !self.own.contains(k))
            .map(|k| (c.words[&k].clone(), c.single.contains(&format!("word {k}"))))
            .collect();
        if stack.is_empty() {
            return vec![];
        }
        let reg = |r: &str| c.regs.get(r).cloned().unwrap_or(V::Some(usize::MAX, r.into()));
        let mut out: Vec<(V, bool)> = vec![];
        for k in 0..4 {
            if k < 2 && c.float[k] && (k == 0 || out[0].1) {
                out.push((reg(["$fa0", "$fa1"][k]), true));
            } else {
                let r = format!("$a{k}");
                out.push((reg(&r), c.single.contains(&r)));
            }
        }
        out.extend(stack);
        out
    }
}

/// What the draft calls the values it has.
struct Names {
    known: Vec<(V, E)>,
    params: Vec<(i64, String, Ty)>,
    locals: BTreeMap<String, Ty>,
}

fn bare(e: &E) -> &E {
    match e {
        E::Cast(_, a) => bare(a),
        e => e,
    }
}

/// Whether a value is a float, where that shows.
fn floating(v: &V, names: &Names, unit: &Unit) -> Option<bool> {
    match v {
        V::Param(k) => names.params.iter().find(|p| p.0 == *k).map(|p| unit.plain(&p.2).is_float()),
        V::Load(op, ..) if op == "lwc1" => Some(true),
        V::Sym(..) | V::High(..) | V::Frame(_) => Some(false),
        V::Un("f32", _) => Some(true),
        V::Un("-", a) | V::Bin(_, a, _) => floating(a, names, unit),
        V::Un(..) => Some(false),
        V::Ret(_, f) => Some(*f),
        _ => None,
    }
}

/// How well a draft's argument agrees with a value: `None` when they are two different things.
fn agree(v: &V, e: &E, names: &Names, unit: &Unit) -> Option<i32> {
    let n = alike(v, e, names, unit)?;
    let E::Id(name) = e else { return Some(n) };
    match (names.locals.get(name).map(|t| unit.plain(t).is_float()), floating(v, names, unit)) {
        (Some(a), Some(b)) if a != b => if matches!(v, V::Param(_)) { None } else { Some(0) },
        (Some(true), Some(true)) => Some(n + 1),
        _ => Some(n),
    }
}

fn alike(v: &V, e: &E, names: &Names, unit: &Unit) -> Option<i32> {
    let b = bare(e);
    if let Some(n) = fold(b, unit) {
        return match v {
            V::Num(k) => (*k as i32 == n as i32).then_some(4),
            V::Join(_, _, k) => (k.is_empty() || k.contains(&n)).then_some(if k.is_empty() { 0 } else { 3 }),
            V::Some(..) | V::Ret(..) => Some(0),
            _ => None,
        };
    }
    if let E::Tern(_, x, y) = b {
        if let (Some(x), Some(y)) = (fold(x, unit), fold(y, unit)) {
            return match v {
                V::Join(_, _, k) => (k.contains(&x) && k.contains(&y)).then_some(5),
                V::Num(_) | V::Param(_) | V::Sym(..) | V::Frame(_) => None,
                _ => Some(0),
            };
        }
    }
    match (v, b) {
        (V::Num(k), E::Flt(t)) => {
            let f: f32 = t.trim_end_matches(['f', 'F']).parse().ok()?;
            (f.to_bits() as i32 == *k as i32).then_some(4)
        }
        (V::Num(_), E::Id(n)) => names.locals.contains_key(n).then_some(1),
        (V::Num(_), _) => None,
        (V::Param(k), E::Id(n)) => match names.params.iter().find(|p| p.1 == *n) {
            Some(p) => (p.0 == *k).then_some(4),
            None => Some(1),
        },
        (V::Param(_), _) => Some(0),
        (V::Sym(s, _), e) => {
            let mut named = false;
            let mut other = false;
            walk(e, &mut |x| {
                if let E::Id(n) = x {
                    named |= n == s;
                    other |= unit.globals.contains_key(n) && n != s;
                }
            });
            if named { Some(4) } else if other { None } else { Some(0) }
        }
        (V::Load(_, base, _), e) => match &**base {
            V::Sym(..) if !matches!(e, E::Id(n) if names.locals.contains_key(n)) => agree(base, e, names, unit),
            _ => match e {
                E::Id(_) => Some(1),
                E::Str(_) => None,
                _ => Some(2),
            },
        },
        (V::Frame(_), E::Un("&", _)) => Some(3),
        (V::Frame(_), E::Id(n)) => Some(if names.locals.get(n).is_some_and(|t| !t.dims.is_empty()) { 3 } else { 1 }),
        (V::Frame(_), _) => Some(0),
        (_, E::Str(_)) => None,
        (V::Bin(..) | V::Un(..), E::Id(_)) => Some(1),
        (V::Bin(..) | V::Un(..), _) => Some(2),
        (_, E::Id(n)) => if unit.globals.contains_key(n) && !names.locals.contains_key(n) { Some(0) } else { Some(2) },
        _ => Some(0),
    }
}

/// The places in the target's list the draft's arguments stand for, in order.
fn lined_up(given: &[(V, bool)], args: &[E], names: &Names, unit: &Unit) -> Option<Vec<usize>> {
    let (n, m) = (args.len(), given.len());
    // best[i][j]: the first i arguments within the first j words
    let mut best: Vec<Vec<Option<i32>>> = vec![vec![None; m + 1]; n + 1];
    best[0] = vec![Some(0); m + 1];
    for i in 1..=n {
        for j in i..=m {
            let taken = best[i - 1][j - 1].and_then(|s| Some(s + agree(&given[j - 1].0, &args[i - 1], names, unit)?));
            best[i][j] = match (best[i][j - 1], taken) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
    }
    best[n][m]?;
    let (mut i, mut j) = (n, m);
    let mut out = vec![];
    while i > 0 {
        // the earliest place that does as well
        while j > i && best[i][j - 1] == best[i][j] {
            j -= 1;
        }
        out.push(j - 1);
        i -= 1;
        j -= 1;
    }
    out.reverse();
    Some(out)
}

/// The names a draft's expression gives to the values a value is made of.
fn learn(v: &V, e: &E, names: &mut Names) {
    let b = bare(e);
    if !matches!(v, V::Num(_) | V::Sym(..) | V::High(..) | V::Param(_) | V::Frame(_)) {
        if let E::Id(n) = b {
            if names.locals.contains_key(n) || names.params.iter().any(|p| p.1 == *n) {
                if !names.known.iter().any(|(k, _)| k == v) {
                    names.known.push((v.clone(), b.clone()));
                }
                return;
            }
        }
    }
    match (v, b) {
        (V::Load(_, base, off), E::Un("*", a)) => {
            let (at, k) = split(a);
            if k == *off {
                learn(base, at, names);
            }
        }
        (V::Load(_, base, _), E::Mem(a, _, true)) => learn(base, a, names),
        (V::Un(_, x), E::Un("-", y)) => learn(x, y, names),
        (V::Un("f32" | "s32", x), y) => learn(x, y, names),
        (V::Bin(o, x, y), E::Bin(p, a, c)) if o.trim_end_matches('>') == p.trim_end_matches('>') => {
            learn(x, a, names);
            learn(y, c, names);
        }
        _ => {}
    }
}

/// `(s8 *) p + 4` as `p` and 4.
fn split(e: &E) -> (&E, i64) {
    match bare(e) {
        E::Bin("+", a, k) => match bare(k) {
            E::Num(n, _) => (bare(a), *n),
            _ => (bare(e), 0),
        },
        e => (e, 0),
    }
}

fn cast(t: Ty, e: E) -> E {
    E::Cast(t, Box::new(e))
}

struct Made {
    e: E,
    ty: &'static str,
    /// Symbols read that nothing declares, with a type.
    wants: Vec<(String, &'static str)>,
}

/// A value in the draft's own names.
fn spelled(v: &V, float: bool, names: &Names, unit: &Unit, call: &Call) -> Option<Made> {
    let plain = |e: E, ty: &'static str| Some(Made { e, ty, wants: vec![] });
    if let Some((_, e)) = names.known.iter().find(|(k, _)| k == v) {
        let f = matches!(e, E::Id(n) if names.locals.get(n).is_some_and(|t| unit.plain(t).is_float()));
        return plain(e.clone(), if f { "f32" } else { "s32" });
    }
    let inner = |x: &V, f: bool| spelled(x, f, names, unit, call);
    match v {
        V::Num(k) if float => {
            let f = f32::from_bits(*k as u32);
            (f.is_finite() && (f == 0.0 || f.abs() > 1e-6 && f.abs() < 1e9)).then(|| Made { e: E::Flt(format!("{f:?}f")), ty: "f32", wants: vec![] })
        }
        V::Num(k) => plain(num(*k), "s32"),
        V::Param(k) => {
            let p = names.params.iter().find(|p| p.0 == *k)?;
            plain(id(&p.1), if unit.plain(&p.2).is_float() { "f32" } else if p.2.is_ptr() { "void *" } else { "s32" })
        }
        V::Sym(s, k) => {
            let mut wants = vec![];
            let array = match unit.globals.get(s) {
                Some(t) => !t.dims.is_empty() || t.func.is_some(),
                None => {
                    wants.push((s.clone(), "u8"));
                    false
                }
            };
            let at = if array { id(s) } else { un("&", id(s)) };
            let e = if *k == 0 { at } else { E::Bin("+", Box::new(cast(Ty::to("u8"), at)), Box::new(num(*k))) };
            Some(Made { e, ty: "void *", wants })
        }
        V::Frame(k) => {
            // m2c names a frame word by its offset
            let name = format!("sp{k:X}");
            let t = names.locals.get(&name)?;
            plain(if t.dims.is_empty() { un("&", id(&name)) } else { id(&name) }, "void *")
        }
        V::Load(op, base, off) => {
            let (ty, signed): (&'static str, &'static str) = match op.as_str() {
                "lb" => ("s8", "s32"),
                "lbu" => ("u8", "s32"),
                "lh" => ("s16", "s32"),
                "lhu" => ("u16", "s32"),
                "lw" => ("s32", "s32"),
                "lwc1" => ("f32", "f32"),
                _ => return None,
            };
            if let V::Sym(s, 0) = &**base {
                if let (0, Some(t)) = (*off, unit.globals.get(s)) {
                    let p = unit.plain(t);
                    let same = if ty == "s32" { unit.size(&p) == Some(4) && !p.is_float() } else { p.base == ty && p.ptr == 0 };
                    if p.dims.is_empty() && p.func.is_none() && same && unit.record(&p).is_none() {
                        return plain(id(s), if p.ptr > 0 { "void *" } else { signed });
                    }
                }
                if *off == 0 && !unit.globals.contains_key(s) {
                    return Some(Made { e: id(s), ty: signed, wants: vec![(s.clone(), ty)] });
                }
            }
            let b = inner(base, false)?;
            let at = if *off == 0 { b.e } else { E::Bin("+", Box::new(cast(Ty::to("u8"), b.e)), Box::new(num(*off))) };
            Some(Made { e: un("*", cast(Ty::to(ty), at)), ty: signed, wants: b.wants })
        }
        V::Un(op, x) => {
            let b = inner(x, float && *op == "-")?;
            match *op {
                "-" => Some(Made { e: un("-", b.e), ty: b.ty, wants: b.wants }),
                "f32" => Some(Made { e: cast(Ty::of("f32"), b.e), ty: "f32", wants: b.wants }),
                t => Some(Made { e: cast(Ty::of(t), b.e), ty: "s32", wants: b.wants }),
            }
        }
        V::Bin(op, x, y) => {
            let (a, b) = (inner(x, false)?, inner(y, false)?);
            let f = a.ty == "f32" || b.ty == "f32";
            let (a, b) = if f { (inner(x, true)?, inner(y, true)?) } else { (a, b) };
            let mut wants = a.wants;
            wants.extend(b.wants);
            // addresses are summed as bytes
            let left = if !f && *op == "+" && a.ty == "void *" { cast(Ty::to("u8"), a.e) } else { a.e };
            let (op, left) = match *op {
                ">>>" => (">>", cast(Ty::of("u32"), left)),
                op => (op, left),
            };
            Some(Made { e: E::Bin(op, Box::new(left), Box::new(b.e)), ty: if f { "f32" } else if a.ty == "void *" { "void *" } else { "s32" }, wants })
        }
        // a saved register: m2c names its local after it
        v => {
            let held: Vec<&String> = call.regs.iter().filter(|(r, x)| *x == v && (r.starts_with("$s") || r.starts_with("$fs") || *r == "$fp")).map(|(r, _)| r).collect();
            let [r] = held.as_slice() else { return None };
            let r = r.trim_start_matches('$');
            let named: Vec<(&String, &Ty)> = names
                .locals
                .iter()
                .filter(|(n, _)| n.strip_prefix("temp_").or(n.strip_prefix("var_")).is_some_and(|n| n == r || n.strip_prefix(r).is_some_and(|k| k.strip_prefix('_').is_some_and(|k| k.parse::<u32>().is_ok()))))
                .collect();
            let [(n, t)] = named.as_slice() else { return None };
            plain(id(n), if unit.plain(t).is_float() { "f32" } else if t.is_ptr() { "void *" } else { "s32" })
        }
    }
}

/// Two calls in the arms of an `if`, alike but for constants, as one that chooses them.
fn merged(body: &mut Vec<S>, callee: &str, unit: &Unit) -> usize {
    let mut n = 0;
    for s in body.iter_mut() {
        let one = match s {
            S::If(c, a, b) => match (a.as_slice(), b.as_slice()) {
                ([S::Expr(E::Call(f, x))], [S::Expr(E::Call(g, y))]) if f == g && matches!(&**f, E::Id(n) if n == callee) && x.len() == y.len() => {
                    let args: Option<Vec<E>> = x
                        .iter()
                        .zip(y)
                        .map(|(x, y)| if x == y { Some(x.clone()) } else { fold(x, unit).and(fold(y, unit)).map(|_| E::Tern(Box::new(c.clone()), Box::new(x.clone()), Box::new(y.clone()))) })
                        .collect();
                    args.map(|args| S::Expr(E::Call(f.clone(), args)))
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(one) = one {
            *s = one;
            n += 1;
        } else {
            for b in bodies_mut(s) {
                n += merged(b, callee, unit);
            }
        }
    }
    n
}

fn called(body: &[S], callee: &str) -> Vec<Vec<E>> {
    let mut out = vec![];
    each_expr(body, &mut |e| {
        if let E::Call(f, args) = e {
            if matches!(&**f, E::Id(n) if n == callee) {
                out.push(args.clone());
            }
        }
    });
    out
}

/// The calls of `callee`, in the order `called` finds them, with the arguments `args` has.
fn filled(e: E, callee: &str, args: &mut std::vec::IntoIter<Vec<E>>) -> E {
    match e {
        E::Call(f, old) if matches!(&*f, E::Id(n) if n == callee) => {
            // (none has another inside: checked before)
            E::Call(f, args.next().unwrap_or(old))
        }
        e => map_kids(e, &mut |k| filled(k, callee, args)),
    }
}

fn listed(params: &str) -> Vec<String> {
    let inner = params.trim().trim_start_matches('(').trim_end_matches(')');
    let (mut out, mut depth, mut from) = (vec![], 0, 0);
    for (k, c) in inner.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(inner[from..k].trim().to_string());
                from = k + 1;
            }
            _ => {}
        }
    }
    let last = inner[from..].trim();
    if !last.is_empty() && last != "void" {
        out.push(last.to_string());
    }
    out
}

struct Fix {
    body: Vec<S>,
    /// The span of the callee's declaration and what it becomes, or a new one.
    edit: Option<(usize, usize, String)>,
    above: String,
}

/// The function with every call of `callee` given the arguments the target gives it.
#[allow(clippy::too_many_arguments)]
fn fixed(l: &Listing, calls: &[Call], callee: &str, body: &[S], names: &mut Names, unit: &Unit) -> Option<Fix> {
    let sites: Vec<&Call> = calls.iter().filter(|c| c.callee == callee).collect();
    let mut given: Vec<Vec<(V, bool)>> = sites.iter().map(|c| l.given(c)).collect();
    let most = given.iter().map(Vec::len).max()?;
    if most < 5 || given.iter().any(|g| g.len() != most) {
        return None;
    }
    // (a zero is stored from `$zero` whatever its type: one call that uses a float register tells for all)
    for k in 0..most {
        if given.iter().any(|g| g[k].1) {
            given.iter_mut().for_each(|g| g[k].1 = true);
        }
    }
    let mut body = body.to_vec();
    let mut args = called(&body, callee);
    if args.is_empty() || args.iter().all(|a| a.len() >= most) {
        return None;
    }
    if args.len() > sites.len() {
        merged(&mut body, callee, unit);
        args = called(&body, callee);
    }
    let count = args.first()?.len();
    if args.len() != sites.len() || count >= most || args.iter().any(|a| a.len() != count) {
        return None;
    }
    let mut nested = false;
    args.iter().flatten().for_each(|a| walk(a, &mut |e| nested |= matches!(e, E::Call(..) | E::Asg(..) | E::Post(..))));
    if nested {
        return None;
    }
    // One place for each of the draft's arguments, whichever call.
    let mut at: Option<(i32, Vec<usize>)> = None;
    for (g, a) in given.iter().zip(&args) {
        let Some(p) = lined_up(g, a, names, unit) else { continue };
        let score = given.iter().zip(&args).map(|(g, a)| p.iter().zip(a).map(|(k, e)| agree(&g[*k].0, e, names, unit)).sum::<Option<i32>>()).sum::<Option<i32>>();
        if let Some(s) = score {
            if at.as_ref().is_none_or(|(b, _)| s > *b) {
                at = Some((s, p));
            }
        }
    }
    let (_, at) = at?;
    for (g, a) in given.iter().zip(&args) {
        for (k, e) in at.iter().zip(a) {
            learn(&g[*k].0, e, names);
        }
    }
    let lost: Vec<usize> = (0..most).filter(|k| !at.contains(k)).collect();
    let mut kinds: BTreeMap<usize, &'static str> = BTreeMap::new();
    let mut wants: Vec<(String, &'static str)> = vec![];
    let mut new: Vec<Vec<E>> = vec![];
    for ((g, a), site) in given.iter().zip(&args).zip(&sites) {
        let mut row: Vec<Option<E>> = vec![None; most];
        for (k, e) in at.iter().zip(a) {
            row[*k] = Some(e.clone());
        }
        for &k in &lost {
            let made = spelled(&g[k].0, g[k].1, names, unit, site)?;
            let kind = kinds.entry(k).or_insert(made.ty);
            if *kind != made.ty {
                // a number is any kind of word
                if (*kind == "f32") != (made.ty == "f32") {
                    return None;
                }
                *kind = "s32";
            }
            for w in made.wants {
                if !wants.contains(&w) {
                    wants.push(w);
                }
            }
            row[k] = Some(made.e);
        }
        new.push(row.into_iter().collect::<Option<Vec<E>>>()?);
    }
    let floats = kinds.values().any(|k| *k == "f32");
    let mut above: String = wants.iter().filter(|w| w.1 != "s32" || !unit.globals.contains_key(&w.0)).map(|(n, t)| format!("extern {t} {n};\n")).collect();
    // the prototype
    let declared = unit.globals.get(callee);
    let params = declared.and_then(|t| t.func.as_ref()).map(|p| listed(p));
    let top = unit.tops.iter().rfind(|t| t.vars.iter().any(|v| v.name == callee));
    let ret = |t: &Ty| {
        let r = Ty { func: None, ..t.clone() }.declare("");
        r.trim().to_string()
    };
    let mut edit = None;
    let open = declared.is_none() || params.as_ref().is_some_and(|p| p.is_empty()) && declared.is_some_and(|t| !t.func.as_ref().unwrap().contains("void"));
    if !open || floats {
        let old: Vec<String> = match &params {
            Some(p) if p.len() == count => p.clone(),
            _ if open => args[0]
                .iter()
                .map(|e| {
                    let mut float = matches!(bare(e), E::Flt(_));
                    if let E::Id(n) = e {
                        float |= names.locals.get(n).is_some_and(|t| unit.plain(t).is_float());
                    }
                    if float { "f32".to_string() } else { "s32".to_string() }
                })
                .collect(),
            _ => return None,
        };
        let mut row: Vec<String> = vec![String::new(); most];
        for (k, t) in at.iter().zip(old) {
            row[*k] = t;
        }
        for (k, t) in &kinds {
            row[*k] = t.to_string();
        }
        let text = format!("({})", row.join(", "));
        match (declared, top) {
            (Some(t), Some(top)) if top.vars.len() == 1 => edit = Some((top.start, top.end, format!("{} {callee}{text};", ret(t)))),
            (None, None) => above.push_str(&format!("s32 {callee}{text};\n")),
            _ => return None,
        }
    }
    let mut rows = new.into_iter();
    map_body(&mut body, &mut |e| filled(e, callee, &mut rows));
    Some(Fix { body, edit, above })
}

pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], flags: &[String]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    // EABI passes eight words in registers.
    if flags.iter().any(|f| f.contains("eabi") || f.contains("5900") || f.contains("allegrex")) {
        return vec![];
    }
    let Some(l) = listing(asm).filter(|l| l.frame > 0x18 - 8 && l.ins.iter().any(|i| i.op == "jal")) else {
        return vec![];
    };
    let Some((unit, func)) = read(source, header, &name) else {
        return vec![];
    };
    let mut params = vec![];
    let mut word = 0;
    for p in &func.params {
        let wide = unit.size(&p.ty) == Some(8) && p.ty.dims.is_empty();
        word += if wide { word % 2 } else { 0 };
        params.push((word, p.name.clone(), p.ty.clone()));
        word += if wide { 2 } else { 1 };
    }
    let float = params.iter().take(2).take_while(|p| unit.plain(&p.2).is_float()).count();
    let mut locals = BTreeMap::new();
    let mut twice = BTreeSet::new();
    each(&func.body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars {
                if locals.insert(v.name.clone(), v.ty.clone()).is_some() {
                    twice.insert(v.name.clone());
                }
            }
        }
    });
    locals.retain(|n, _| !twice.contains(n));
    let mut names = Names { known: vec![], params, locals };
    let Some(calls) = l.calls(float) else {
        return vec![];
    };
    // What the draft calls the results, and what it passes where the counts agree.
    let mut order: Vec<String> = vec![];
    for c in &calls {
        if !c.callee.is_empty() && !order.contains(&c.callee) {
            order.push(c.callee.clone());
        }
    }
    let at: Vec<usize> = (0..l.ins.len()).filter(|k| matches!(l.ins[*k].op.as_str(), "jal" | "jalr" | "bal")).collect();
    for callee in &order {
        let mine: Vec<usize> = (0..calls.len()).filter(|k| calls[*k].callee == *callee).collect();
        let mut results: Vec<Option<String>> = vec![];
        each_expr(&func.body, &mut |e| {
            if let E::Asg("=", x, y) = e {
                if let (E::Id(x), E::Call(f, _)) = (&**x, bare(y)) {
                    if matches!(&**f, E::Id(n) if n == callee) {
                        results.push(Some(x.clone()));
                    }
                }
            }
        });
        if results.len() == mine.len() && called(&func.body, callee).len() == mine.len() && at.len() == calls.len() {
            for (k, x) in mine.iter().zip(results) {
                let x = x.unwrap();
                if names.locals.contains_key(&x) {
                    names.known.push((V::Ret(at[*k], names.locals.get(&x).is_some_and(|t| unit.plain(t).is_float())), id(&x)));
                }
            }
        }
    }
    let child = |callees: &[&String], names: &mut Names| -> Option<(usize, Vec<char>)> {
        let mut body = func.body.clone();
        let mut edits: Vec<(usize, usize, String)> = vec![];
        let mut above = String::new();
        let mut n = 0;
        for callee in callees {
            if let Some(f) = fixed(&l, &calls, callee, &body, names, &unit) {
                body = f.body;
                edits.extend(f.edit);
                for line in f.above.lines() {
                    if !above.contains(line) {
                        above.push_str(line);
                        above.push('\n');
                    }
                }
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        let after = rewritten(source, &unit, &func, &body);
        let mut out = after[..func.start].to_vec();
        out.extend(above.chars());
        out.extend_from_slice(&after[func.start..]);
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        for (from, to, text) in edits {
            out.splice(from..to, text.chars());
        }
        Some((n, out))
    };
    let mut out = vec![];
    let every: Vec<&String> = order.iter().collect();
    let Some((n, all)) = child(&every, &mut names) else {
        return vec![];
    };
    out.push((cs(FAMILY), all));
    if n > 1 {
        for callee in &order {
            if out.len() < CHILDREN {
                out.extend(child(&[callee], &mut names).map(|(_, t)| (cs(FAMILY), t)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lost_call_arguments.variants" => {
            let flags: Vec<String> = a.get(4).map(|f| items(f).into_iter().map(|w| text(w).into_iter().collect()).collect()).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &flags);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm), &[], &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn words_stored_before_a_branch_come_back() {
        let source = "s32 draw(s32, s32, s32, s32, s32, s32, s32);\nvoid f(u8 *p, s32 x, s32 y) {\n    if (*(u32 *) (p + 4) & 1) {\n        draw(*(s32 *) (p + 0x18), x, y, 0x400, 1, 0, 0xFF);\n    } else {\n        draw(*(s32 *) (p + 0x18), x, y, 0x400, 0, 0, 0xFF);\n    }\n}\n";
        let asm = "glabel f\n  addiu $sp, $sp, -0x38\n  sw $ra, 0x30($sp)\n  addiu $t0, $zero, 0x400\n  sw $t0, 0x10($sp)\n  lw $v0, 0x4($a0)\n  srl $v0, $v0, 1\n  andi $v0, $v0, 0x1\n  sw $v0, 0x14($sp)\n  lw $v0, 0x4($a0)\n  andi $v0, $v0, 0x1\n  beqz $v0, .L1\n  addiu $t1, $zero, 0x1\n  j .L2\n  sw $t1, 0x18($sp)\n.L1:\n  sw $zero, 0x18($sp)\n.L2:\n  addiu $t2, $zero, 0xFF\n  sw $zero, 0x1C($sp)\n  sw $t2, 0x20($sp)\n  lw $a0, 0x18($a0)\n  jal draw\n  addiu $a3, $zero, 0x400\n  lw $ra, 0x30($sp)\n  jr $ra\n  addiu $sp, $sp, 0x38\n";
        let out = children(source, asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s32 draw(s32, s32, s32, s32, s32, s32, s32, s32, s32);"), "{}", out[0]);
        assert!(out[0].contains("draw(*(s32 *) (p + 0x18), x, y, 0x400, 0x400, ((u32) *(s32 *) ((u8 *) p + 4) >> 1) & 1, "), "{}", out[0]);
        assert!(out[0].contains("? 1 : 0, 0, 0xFF);") && !out[0].contains("else"), "{}", out[0]);
    }

    const LOADED: &str = "glabel f\n  addiu $sp, $sp, -0x20\n  addu $a0, $zero, $zero\n  lui $at, %hi(D_LEVEL)\n  lwc1 $fv0, %lo(D_LEVEL)($at)\n  lui $a3, (0x42340000 >> 16)\n  addu $a2, $a0, $zero\n  sw $ra, 0x18($sp)\n  addu $a1, $a0, $zero\n  jal g\n  swc1 $fv0, 0x10($sp)\n  lw $ra, 0x18($sp)\n  jr $ra\n  addiu $sp, $sp, 0x20\n";

    #[test]
    fn a_float_word_needs_a_prototype() {
        let out = children("s32 g();\nextern f32 D_LEVEL;\nvoid f(void) {\n    g(0, 0, 0, 0x42340000);\n}\n", LOADED);
        assert!(out[0].contains("s32 g(s32, s32, s32, s32, f32);") && out[0].contains("g(0, 0, 0, 0x42340000, D_LEVEL);"), "{}", out[0]);
        // undeclared: declared
        let out = children("void f(void) {\n    g(0, 0, 0, 0x42340000);\n}\n", LOADED);
        assert!(out[0].contains("extern f32 D_LEVEL;\ns32 g(s32, s32, s32, s32, f32);\nvoid f("), "{}", out[0]);
    }

    #[test]
    fn a_constant_from_a_float_register_is_a_float() {
        let asm = "glabel f\n  addiu $sp, $sp, -0x28\n  sw $ra, 0x20($sp)\n  lui $at, (0x42000000 >> 16)\n  mtc1 $at, $fs0\n  lui $at, (0x40800000 >> 16)\n  mtc1 $at, $fv0\n  addu $a0, $zero, $zero\n  addiu $a1, $zero, 0x2\n  mfc1 $a2, $fs0\n  addiu $a3, $zero, 0x3\n  jal g\n  swc1 $fv0, 0x10($sp)\n  lw $ra, 0x20($sp)\n  jr $ra\n  addiu $sp, $sp, 0x28\n";
        let out = children("s32 g(s32, s32, s32);\nvoid f(void) {\n    g(0, 2, 3);\n}\n", asm);
        assert!(out[0].contains("s32 g(s32, s32, f32, s32, f32);") && out[0].contains("g(0, 2, 32.0f, 3, 4.0f);"), "{}", out[0]);
    }

    #[test]
    fn an_argument_lost_from_the_middle_is_the_parameter_it_passes_on() {
        let asm = "glabel f\n  addiu $sp, $sp, -0x20\n  lw $v0, 0x34($sp)\n  sw $ra, 0x18($sp)\n  lwc1 $fv0, 0x0($a3)\n  neg.s $fv1, $fv0\n  lwc1 $fv0, 0x30($sp)\n  mfc1 $a3, $fv1\n  addu $a1, $v0, $zero\n  jal g\n  swc1 $fv0, 0x10($sp)\n  lw $ra, 0x18($sp)\n  jr $ra\n  addiu $sp, $sp, 0x20\n";
        let out = children("s32 g(s32, void *, f32);\nvoid f(s32 a, void *b, void *c, f32 *d, f32 e, void *h) {\n    f32 t;\n    t = -*d;\n    g(a, h, t);\n}\n", asm);
        assert!(out[0].contains("s32 g(s32, void *, void *, f32, f32);") && out[0].contains("g(a, h, c, t, e);"), "{}", out[0]);
    }

    #[test]
    fn a_call_that_has_them_all_or_a_value_without_a_name_is_left() {
        assert!(children("s32 g();\nextern f32 D_LEVEL;\nvoid f(void) {\n    g(0, 0, 0, 0x42340000, D_LEVEL);\n}\n", LOADED).is_empty());
        // one of its words is what `h` returned, which the draft drops
        let asm = LOADED.replace("  addu $a0, $zero, $zero\n", "  jal h\n  nop\n  sw $v0, 0x10($sp)\n  addu $a0, $zero, $zero\n").replace("  swc1 $fv0, 0x10($sp)\n", "  nop\n");
        assert!(children("s32 g();\nvoid f(void) {\n    h();\n    g(0, 0, 0, 0x42340000);\n}\n", &asm).is_empty());
        // a frame word that is read again is the function's own
        let asm = LOADED.replace("  lw $ra, 0x18($sp)\n", "  lwc1 $fv0, 0x10($sp)\n  lw $ra, 0x18($sp)\n");
        assert!(children("s32 g();\nvoid f(void) {\n    g(0, 0, 0, 0x42340000);\n}\n", &asm).is_empty());
        assert!(variants(&cs("void f(void) {\n    g(0, 0, 0, 0x42340000);\n}\n"), &cs("f"), &cs(LOADED), &[], &["-mabi=eabi".to_string()]).is_empty());
    }
}
