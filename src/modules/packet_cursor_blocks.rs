//! Rust-only repair: m2c's display-list words, stored through copies of a cursor, back to one `{ Gfx *_g = gfx++; .. }` a packet, with
//! each word as the SDK's macro writes it.
//!
//! ```text
//! v = *out;                                      gfx = *out;
//! *v = 0xFD100000; t = v + 8;                    { Gfx *_g = gfx++; _g->w0 = 0xFD100000; _g->w1 = texels; }
//! FIELD(v, s32 *, 4) = texels;                   { Gfx *_g = gfx++; _g->w0 = 0xF3000000;
//! FIELD(t, s32 *, 0) = 0xF3000000;                 _g->w1 = 0x07000000 | ((MIN(w * h - 1, 2047) & 0xFFF) << 12)
//! d = 0x800; if (c > 0) d = c + 0x7FF; ..    ->        | (CALC_DXT(w, 2) & 0xFFF); }
//! FIELD(t, s32 *, 4) = (l << 12) | r;            ..
//! *out = t + 8;                                  *out = gfx;
//! ```
//!
//! 1. The cursor is followed through its copies over the whole function: branches, loops (GCC's own second pointer beside the
//!    cursor too), `switch`, calls that take its address, tails that m2c writes once and jumps to. Every word has to land in a packet, both
//!    words of each packet have to be stored, and all ways into a place have to agree on where the cursor is; else the function is left alone.
//! 2. Words that a macro computes with branches are read as one value (`Known`) and written as the macro: gDPLoadBlock's texel count and
//!    dxt, gDPSetTile's mirror and mask fields, the clipped texture rectangle's corners and start. A macro is written only when the old
//!    and the new word are the same number for 400 picks of what they read.
//! 3. Arms that only choose the words of the packets after them get the packets, and a tail m2c wrote into both arms is written once.
//!
//! The first child has all three steps, the second only the first.
//!
//! Measured on six Nintendo 64 drawers (KMC GCC 2.7.2 `-O2 -mips3`, one of them SN 2.8.1), m2c's draft and the first child: a textured
//! billboard 13555 -> 718, from where the search reaches 0; a sprite drawer 49500 -> 9975 and its scaled twin 64319 -> 26517; a text
//! line 21730 -> 15095; a shard drawer 9164 -> 5199; a camera setup 6440 -> 2775. What is left in the sprite and text drawers is the file's
//! small helpers written out, not packets: with the helpers of the exact source, every packet of the sprite drawer gives the target's
//! instructions.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::RustRepairMeta;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 56,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "packet_cursor_blocks";
type Text = Vec<char>;

/// Where the cursor's copies stand at one point of the function, in bytes from where the last loop, join or load left it.
#[derive(Clone, Default, Debug)]
struct State {
    at: BTreeMap<String, i64>,
    /// Up to here the packets are written out.
    done: i64,
    /// Words stored to packets not written out yet.
    waiting: BTreeMap<i64, [Option<E>; 2]>,
    /// Words of the packets written out, while what they were made of keeps its value.
    wrote: BTreeMap<i64, E>,
    /// Stores of the cursor itself, made before the packets in front of it were whole.
    held: Vec<(i64, E)>,
}

impl State {
    /// The same with the cursor at 0, so that two ways to one place compare.
    fn from_here(mut self) -> State {
        let d = std::mem::take(&mut self.done);
        self.at.values_mut().for_each(|v| *v -= d);
        self.waiting = self.waiting.into_iter().map(|(k, w)| (k - d, w)).collect();
        self.wrote = self.wrote.into_iter().map(|(k, w)| (k - d, w)).collect();
        self.held.iter_mut().for_each(|h| h.0 -= d);
        self
    }

    fn settled(&self) -> bool {
        self.waiting.is_empty() && self.held.is_empty()
    }
}

/// The ways out of the loop or `switch` being walked.
#[derive(Clone, Default)]
struct Out {
    breaks: Vec<State>,
    continues: Vec<State>,
}

#[derive(Clone)]
struct Walk<'a> {
    cx: &'a Cx,
    /// The local that takes the cursor's value from memory or a parameter.
    root: String,
    /// Every local that only ever holds the cursor.
    copies: BTreeSet<String>,
    /// Locals whose address is taken.
    shown: Names,
    cursor: String,
    record: String,
    packets: usize,
    /// Locals made for words that change before their packet is whole.
    words: Vec<String>,
    taken: Names,
    out: Vec<Out>,
    labels: BTreeMap<String, Vec<State>>,
    passed: BTreeMap<String, State>,
    /// Constants stored as words: a call that passes one had it left in a register.
    constants: BTreeSet<i64>,
    /// (callee, arguments left) of calls that lost what a register still held.
    cut: BTreeMap<String, usize>,
}

fn bare_word(e: &E) -> &E {
    match e {
        E::Cast(t, a) if t.ptr > 0 || matches!(t.base.as_str(), "s32" | "u32" | "M2C_UNK") => match &**a {
            // a cast that widens a halfword, or takes a float's value, stays
            E::Cast(..) | E::Bin(..) | E::Num(..) | E::Un("&", _) => bare_word(a),
            _ => e,
        },
        e => e,
    }
}

fn unsigned(v: i64) -> i64 {
    v & 0xFFFF_FFFF
}

impl Walk<'_> {
    /// `(copy, bytes)` when `e` is one of the cursor's copies and a constant.
    fn place(&self, e: &E) -> Option<(String, i64)> {
        let l = self.cx.lin(e);
        match &l.t[..] {
            [(E::Id(n), 1)] if self.copies.contains(n) => Some((n.clone(), l.c)),
            _ => None,
        }
    }

    fn about(&self, e: &E) -> bool {
        let mut y = false;
        walk(e, &mut |x| y |= matches!(x, E::Id(n) if self.copies.contains(n)));
        y
    }

    /// The bytes from the cursor's start of the word `e` names, when it is a word of a packet.
    fn word(&self, e: &E, st: &State) -> Option<i64> {
        let (l, t) = self.cx.address(e)?;
        let [(E::Id(n), 1)] = &l.t[..] else { return None };
        let at = st.at.get(n)? + l.c;
        (self.copies.contains(n) && at % 4 == 0 && self.cx.unit.size(&t) == Some(4) && t.dims.is_empty()).then_some(at)
    }

    fn changes(&self, e: &E, names: &Names, memory: bool) -> bool {
        let mut y = memory && self.cx.loads(e);
        walk(e, &mut |x| {
            if let E::Id(n) = x {
                y |= names.contains(n) || memory && self.shown.contains(n);
            }
        });
        y
    }

    fn new_word(&mut self) -> String {
        let n = (1..).map(|k| format!("word_{k}")).find(|n| !self.taken.contains(n)).unwrap();
        self.taken.insert(n.clone());
        self.words.push(n.clone());
        n
    }

    /// Before a statement that gives a name in `names` (or memory) another value: what waits and reads it is kept in a local.
    fn keep(&mut self, st: &mut State, names: &Names, memory: bool, out: &mut Vec<S>) {
        let keys: Vec<(i64, usize)> = st.waiting.iter().flat_map(|(k, w)| (0..2).filter(|i| w[*i].is_some()).map(|i| (*k, i))).collect();
        for (k, i) in keys {
            let e = st.waiting[&k][i].clone().unwrap();
            if self.changes(&e, names, memory) {
                let n = self.new_word();
                out.push(asg(id(&n), e));
                st.waiting.get_mut(&k).unwrap()[i] = Some(id(&n));
            }
        }
        let gone: Vec<i64> = st.wrote.iter().filter(|(_, e)| self.changes(e, names, memory)).map(|x| *x.0).collect();
        gone.iter().for_each(|k| _ = st.wrote.remove(k));
    }

    /// The cursor `at` bytes from its start, where the packets up to `done` are written.
    fn value(&self, at: i64, done: i64) -> Option<E> {
        let k = at - done;
        (k % 8 == 0).then(|| if k == 0 { id(&self.cursor) } else { self.cx_sum(k / 8) })
    }

    fn cx_sum(&self, k: i64) -> E {
        bin(if k < 0 { "-" } else { "+" }, id(&self.cursor), num(k.abs()))
    }

    /// The packets that are whole and next.
    fn write(&mut self, st: &mut State, out: &mut Vec<S>) {
        while let Some([Some(_), Some(_)]) = st.waiting.get(&st.done) {
            let [Some(a), Some(b)] = st.waiting.remove(&st.done).unwrap() else { unreachable!() };
            let p = (0..).map(|k| if k == 0 { "_g".to_string() } else { format!("_g{k}") }).find(|n| *n != self.cursor && !self.taken.contains(n)).unwrap();
            let word = |e: &E| {
                let e = bare_word(e);
                match self.cx.ty(e) {
                    Some(t) if t.ptr > 0 || !t.dims.is_empty() => cast(Ty::of("u32"), e.clone()),
                    _ => e.clone(),
                }
            };
            let var = Var { ty: Ty::to(&self.record), name: p.clone(), init: Some(E::Post("++", Box::new(id(&self.cursor)))), storage: String::new() };
            let member = |m: &str| E::Mem(Box::new(id(&p)), m.into(), true);
            out.push(S::Block(vec![S::Decl(vec![var]), asg(member("w0"), word(&a)), asg(member("w1"), word(&b))]));
            self.packets += 1;
            st.wrote.insert(st.done, a);
            st.wrote.insert(st.done + 4, b);
            st.done += 8;
            self.release(st, out, false);
        }
    }

    /// Stores of the cursor whose place is reached, or all of them.
    fn release(&mut self, st: &mut State, out: &mut Vec<S>, all: bool) -> Option<()> {
        while let Some((at, _)) = st.held.first() {
            if *at != st.done && !all {
                break;
            }
            let (at, to) = st.held.remove(0);
            out.push(asg(to, self.value(at, st.done)?));
        }
        Some(())
    }

    /// `e` without the cursor's copies: each is the cursor, a word read back is what was stored.
    fn said(&mut self, e: E, st: &State) -> Option<E> {
        if !self.about(&e) {
            return Some(e);
        }
        if let Some(at) = self.word(&e, st) {
            let read = if at < st.done { st.wrote.get(&at).cloned() } else { st.waiting.get(&(at & !7)).and_then(|w| w[(at >> 2 & 1) as usize].clone()) };
            return read;
        }
        if let Some((n, c)) = self.place(&e) {
            return self.value(st.at.get(&n)? + c, st.done);
        }
        if let E::Un("&", a) = &e {
            return match &**a {
                E::Id(n) if *n == self.root && st.at.get(n) == Some(&st.done) && st.settled() => Some(un("&", id(&self.cursor))),
                _ => None,
            };
        }
        if let E::Id(_) = e {
            return None;
        }
        let e = if let E::Call(f, args) = e { E::Call(f.clone(), self.passed_on_purpose(&f, args, st)) } else { e };
        let mut fine = true;
        let e = map_kids(e, &mut |k| match self.said(k, st) {
            Some(k) => k,
            None => {
                fine = false;
                num(0)
            }
        });
        fine.then_some(e)
    }

    /// The arguments without the last ones that m2c found in registers: the cursor, the words of the packets, and a word read back from one.
    fn passed_on_purpose(&mut self, f: &E, mut args: Vec<E>, st: &State) -> Vec<E> {
        let E::Id(name) = f else { return args };
        let read_back: Vec<bool> = args.iter().map(|a| self.word(bare_word(a), st).is_some()).collect();
        let stale = |a: &E| matches!(bare_word(a), E::Num(v, _) if self.constants.contains(&unsigned(*v)) && unsigned(*v) >= 0xB000_0000) || self.place(a).is_some();
        let keep = (0..args.len()).rposition(|i| !stale(&args[i]) && !read_back[i]).map_or(0, |k| k + 1).max(1);
        if args.len() > keep && (keep..args.len()).any(|i| read_back[i] || matches!(bare_word(&args[i]), E::Num(..))) {
            args.truncate(keep);
            self.cut.insert(name.clone(), keep);
        }
        args
    }

    fn statement(&mut self, e: E, st: &mut State, out: &mut Vec<S>) -> Option<()> {
        let e = match e {
            E::Post(op, a) | E::Un(op @ ("++" | "--"), a) if matches!(op, "++" | "--") => E::Asg(if op == "++" { "+=" } else { "-=" }, a, Box::new(num(1))),
            e => e,
        };
        if let E::Asg(op, to, value) = &e {
            let value = match *op {
                "=" => (**value).clone(),
                op => bin(PLAIN.iter().find(|o| op.strip_suffix('=') == Some(o)).copied()?, (**to).clone(), (**value).clone()),
            };
            if let E::Id(n) = &**to {
                if self.copies.contains(n) {
                    if let Some((from, c)) = self.place(&value) {
                        st.at.insert(n.clone(), st.at.get(&from)? + c);
                        return Some(());
                    }
                    if *n != self.root || self.about(&value) || !st.settled() {
                        return None;
                    }
                    *st = State { at: [(n.clone(), 0)].into(), ..State::default() };
                    out.push(asg(id(&self.cursor), value));
                    return Some(());
                }
            }
            if let Some(at) = self.word(to, st) {
                let value = self.said(value, st)?;
                if !pure(&value) {
                    return None;
                }
                let part = &mut st.waiting.entry(at & !7).or_default()[(at >> 2 & 1) as usize];
                if at < st.done || part.is_some() {
                    return None;
                }
                *part = Some(value);
                self.write(st, out);
                return Some(());
            }
            // the cursor written back to where it came from: after the packets in front of it
            if *op == "=" && !self.about(to) {
                if let Some((n, c)) = self.place(&value) {
                    let at = st.at.get(&n)? + c;
                    if at > st.done {
                        st.held.push((at, (**to).clone()));
                        return Some(());
                    }
                }
            }
        }
        let calls = |e: &E| {
            let mut y = false;
            walk(e, &mut |x| y |= matches!(x, E::Call(..)));
            y
        };
        let given = {
            let mut y = false;
            walk(&e, &mut |x| y |= matches!(x, E::Un("&", a) if **a == id(&self.root)));
            y
        };
        if calls(&e) {
            self.release(st, out, true)?;
        }
        let e = self.said(e, st)?;
        let (names, memory) = writes(&[S::Expr(e.clone())]);
        self.keep(st, &names, memory, out);
        out.push(S::Expr(e));
        if given {
            *st = State { at: [(self.root.clone(), 0)].into(), ..State::default() };
        }
        Some(())
    }

    /// `p[0] = a; p += 8; p[1] = b;` at the end of an arm: a search moved the step over the second store, whose word is the packet's that
    /// was stepped over. What follows the arm starts at the stepped cursor, so nothing else fills that word.
    fn stepped_too_early(&mut self, st: &mut State, out: &mut Vec<S>) {
        let k = st.done;
        let whole = matches!(st.waiting.get(&k), Some([Some(_), None])) && matches!(st.waiting.get(&(k + 8)), Some([None, Some(_)]));
        if whole && st.waiting.len() == 2 && st.at.get(&self.root) == Some(&(k + 8)) {
            let late = st.waiting.remove(&(k + 8)).unwrap()[1].take();
            st.waiting.get_mut(&k).unwrap()[1] = late;
            self.write(st, out);
        }
    }

    /// One state from the several that meet; words that differ go through a local set on each way (`ends`: the end of each).
    fn join(&mut self, states: Vec<State>, mut ends: Vec<&mut Vec<S>>) -> Option<State> {
        let mut states: Vec<State> = states.into_iter().map(State::from_here).collect();
        let first = states.first()?.clone();
        let keys: Vec<(i64, [bool; 2])> = first.waiting.iter().map(|(k, w)| (*k, [w[0].is_some(), w[1].is_some()])).collect();
        for s in &states {
            if s.held != first.held || s.waiting.iter().map(|(k, w)| (*k, [w[0].is_some(), w[1].is_some()])).ne(keys.iter().cloned()) {
                return None;
            }
        }
        for (k, has) in keys {
            for i in (0..2).filter(|i| has[*i]) {
                if states.iter().any(|s| s.waiting[&k][i] != first.waiting[&k][i]) {
                    if ends.len() != states.len() {
                        return None;
                    }
                    let n = self.new_word();
                    for (s, end) in states.iter_mut().zip(ends.iter_mut()) {
                        let e = s.waiting.get_mut(&k).unwrap()[i].replace(id(&n)).unwrap();
                        end.push(asg(id(&n), bare_word(&e).clone()));
                    }
                }
            }
        }
        let (mut one, rest) = (states.remove(0), states);
        one.at.retain(|n, v| rest.iter().all(|s| s.at.get(n) == Some(v)));
        one.wrote.retain(|n, v| rest.iter().all(|s| s.wrote.get(n) == Some(v)));
        Some(one)
    }

    /// The names and memory a body changes, its packets and the cursor's copies left out.
    fn changed_by(&self, body: &[S]) -> (Names, bool) {
        let (mut names, mut memory) = (Names::new(), false);
        each_expr(body, &mut |e| match e {
            E::Call(..) => memory = true,
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => match &**a {
                E::Id(n) if self.copies.contains(n) => {}
                E::Id(n) => _ = names.insert(n.clone()),
                a => memory |= !self.cx.address(a).map_or(false, |(l, _)| matches!(&l.t[..], [(E::Id(n), 1)] if self.copies.contains(n))),
            },
            _ => {}
        });
        (names, memory)
    }

    /// A loop's body from `st`, walked until what it assumes at its head is what its end leaves.
    fn turn(&mut self, body: &[S], tail: &[S], st: State) -> Option<(Vec<S>, Vec<S>, State, Option<State>, Vec<State>)> {
        let mut head = st.from_here();
        if !head.settled() {
            return None;
        }
        head.wrote.clear();
        for _ in 0..head.at.len() + 2 {
            let mut w = self.clone();
            w.out.push(Out::default());
            let (mut new, end) = w.body(body, Some(head.clone()))?;
            let own = w.out.pop()?;
            let ways: Vec<State> = own.continues.into_iter().chain(end).collect();
            let (mut last, mut after) = (None, vec![]);
            if !ways.is_empty() {
                let ends = if ways.len() == 1 { vec![&mut new] } else { vec![] };
                let mut one = w.join(ways, ends)?;
                if !tail.is_empty() {
                    let (t, s) = w.body(tail, Some(one))?;
                    after = t;
                    one = s?.from_here();
                }
                if !one.settled() {
                    return None;
                }
                last = Some(one);
            }
            let stays: BTreeMap<String, i64> = head.at.iter().filter(|(n, v)| last.as_ref().map_or(true, |s| s.at.get(*n) == Some(v))).map(|(n, v)| (n.clone(), *v)).collect();
            if stays == head.at {
                *self = w;
                return Some((new, after, head, last, own.breaks));
            }
            head.at = stays;
        }
        None
    }

    fn body(&mut self, body: &[S], st: Option<State>) -> Option<(Vec<S>, Option<State>)> {
        let mut out = vec![];
        let mut st = st;
        for s in body {
            if let S::Label(l) = s {
                let mut ways = self.labels.remove(l).unwrap_or_default();
                ways.extend(st.take());
                if !ways.is_empty() {
                    let one = self.join(ways, vec![])?;
                    self.passed.insert(l.clone(), one.clone());
                    st = Some(one);
                }
                out.push(s.clone());
                continue;
            }
            if let (S::Case(_) | S::Default, Some(_)) = (s, &st) {
                return None;
            }
            let Some(mut now) = st.take() else {
                // nothing comes here
                if !matches!(s, S::Decl(_)) {
                    return None;
                }
                continue;
            };
            match s {
                S::Expr(e) => {
                    self.statement(e.clone(), &mut now, &mut out)?;
                    st = Some(now);
                }
                S::If(c, a, b) => {
                    let mut set = vec![];
                    self.statement(c.clone(), &mut now, &mut set)?;
                    let S::Expr(c) = set.pop()? else { return None };
                    out.extend(set);
                    let (mut names, mut memory) = self.changed_by(a);
                    let other = self.changed_by(b);
                    names.extend(other.0);
                    memory |= other.1;
                    self.keep(&mut now, &names, memory, &mut out);
                    let (mut a, mut x) = self.body(a, Some(now.clone()))?;
                    let (mut b, mut y) = self.body(b, Some(now))?;
                    if let (Some(x), Some(y)) = (&mut x, &mut y) {
                        self.stepped_too_early(x, &mut a);
                        self.stepped_too_early(y, &mut b);
                    }
                    st = match (x, y) {
                        (Some(x), Some(y)) => Some(self.join(vec![x, y], vec![&mut a, &mut b])?),
                        (x, y) => x.or(y),
                    };
                    match (a.is_empty(), b.is_empty()) {
                        (true, true) if pure(&c) => {}
                        (true, false) => out.push(S::If(not(&c), b, a)),
                        _ => out.push(S::If(c, a, b)),
                    }
                }
                S::Block(b) => {
                    let (b, x) = self.body(b, Some(now))?;
                    out.push(S::Block(b));
                    st = x;
                }
                S::Do(b, c) => {
                    let (b, _, _, last, breaks) = self.turn(b, &[], now)?;
                    let mut ways = breaks;
                    let mut c = c.clone();
                    if let Some(mut last) = last {
                        let mut set = vec![];
                        self.statement(c, &mut last, &mut set)?;
                        let (S::Expr(e), true) = (set.pop()?, set.is_empty()) else { return None };
                        c = e;
                        ways.push(last);
                    }
                    out.push(S::Do(b, c));
                    st = Some(self.join(ways, vec![])?);
                }
                S::While(c, b) | S::For(_, Some(c), _, b) => {
                    let (first, step) = if let S::For(i, _, n, _) = s { (i.clone(), n.clone()) } else { (None, None) };
                    let mut start = None;
                    if let Some(i) = first {
                        let mut set = vec![];
                        self.statement(i, &mut now, &mut set)?;
                        start = match set.pop() {
                            Some(S::Expr(e)) => Some(e),
                            _ => None,
                        };
                        out.extend(set);
                    }
                    let tail: Vec<S> = step.into_iter().map(S::Expr).collect();
                    let (b, after, mut head, _, breaks) = self.turn(b, &tail, now)?;
                    let mut set = vec![];
                    self.statement(c.clone(), &mut head, &mut set)?;
                    let (Some(S::Expr(c)), true) = (set.pop(), set.is_empty()) else { return None };
                    let step = match &after[..] {
                        [] => None,
                        [S::Expr(e)] => Some(e.clone()),
                        _ => return None,
                    };
                    out.push(if matches!(s, S::For(..)) { S::For(start, Some(c), step, b) } else { S::While(c, b) });
                    let mut ways = breaks;
                    ways.push(head);
                    st = Some(self.join(ways, vec![])?);
                }
                S::Loop(b) | S::For(None, None, None, b) => {
                    let (b, _, _, _, breaks) = self.turn(b, &[], now)?;
                    out.push(S::Loop(b));
                    st = if breaks.is_empty() { None } else { Some(self.join(breaks, vec![])?) };
                }
                S::Switch(c, b) => {
                    let mut set = vec![];
                    self.statement(c.clone(), &mut now, &mut set)?;
                    let S::Expr(c) = set.pop()? else { return None };
                    out.extend(set);
                    let (names, memory) = self.changed_by(b);
                    self.keep(&mut now, &names, memory, &mut out);
                    let (b, ways) = self.cases(b, now)?;
                    out.push(S::Switch(c, b));
                    st = if ways.is_empty() { None } else { Some(self.join(ways, vec![])?) };
                }
                S::Break => {
                    self.out.last_mut()?.breaks.push(now);
                    out.push(S::Break);
                }
                S::Continue => {
                    self.out.last_mut()?.continues.push(now);
                    out.push(S::Continue);
                }
                S::Goto(l) => {
                    if let Some(head) = self.passed.get(l) {
                        // back to a label already walked: with the copies where it had them
                        let now = now.from_here();
                        if !now.settled() || !head.settled() || head.at.iter().any(|(n, v)| now.at.get(n) != Some(v)) {
                            return None;
                        }
                    } else {
                        self.labels.entry(l.clone()).or_default().push(now);
                    }
                    out.push(s.clone());
                }
                S::Return(e) => {
                    self.release(&mut now, &mut out, true)?;
                    if !now.settled() {
                        return None;
                    }
                    let e = match e {
                        Some(e) => Some(self.said(e.clone(), &now)?),
                        None => None,
                    };
                    out.push(S::Return(e));
                }
                S::Decl(_) => {
                    out.push(s.clone());
                    st = Some(now);
                }
                _ => return None,
            }
        }
        Some((out, st))
    }

    fn cases(&mut self, body: &[S], from: State) -> Option<(Vec<S>, Vec<State>)> {
        self.out.push(Out::default());
        let (mut out, mut ways) = (vec![], vec![]);
        let mut st: Option<State> = None;
        let mut other = false;
        let mut k = 0;
        while k < body.len() {
            if let S::Case(_) | S::Default = &body[k] {
                other |= body[k] == S::Default;
                st = Some(match st {
                    Some(s) => self.join(vec![s, from.clone()], vec![])?,
                    None => from.clone(),
                });
                out.push(body[k].clone());
                k += 1;
                continue;
            }
            let end = body[k..].iter().position(|s| matches!(s, S::Case(_) | S::Default)).map_or(body.len(), |n| k + n);
            let (b, s) = self.body(&body[k..end], st.take())?;
            out.extend(b);
            st = s;
            k = end;
        }
        let own = self.out.pop()?;
        if !own.continues.is_empty() {
            self.out.last_mut()?.continues.extend(own.continues);
        }
        ways.extend(own.breaks);
        ways.extend(st);
        if !other {
            ways.push(from);
        }
        Some((out, ways))
    }
}

/// The locals that are only ever given `root`'s value, or another copy's, with a constant added.
fn copies(d: &Draft, root: &str) -> BTreeSet<String> {
    let mut from: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
    let mut sets = |n: &String, v: Option<E>| {
        let source = v.and_then(|v| match &d.cx.lin(&v).t[..] {
            [(E::Id(m), 1)] if d.cx.vars.contains_key(m) => Some(m.clone()),
            _ => None,
        });
        from.entry(n.clone()).or_default().push(source);
    };
    each_expr(&d.body, &mut |e| match e {
        E::Asg("=", a, v) => {
            if let E::Id(n) = &**a {
                sets(n, Some((**v).clone()));
            }
        }
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                sets(n, match *op { "+=" => Some(bin("+", (**a).clone(), (**v).clone())), "-=" => Some(bin("-", (**a).clone(), (**v).clone())), _ => None });
            }
        }
        E::Post(_, a) | E::Un("++" | "--", a) => {
            if let E::Id(n) = &**a {
                sets(n, Some((**a).clone()));
            }
        }
        _ => {}
    });
    let locals: Names = d.locals.iter().map(|v| v.name.clone()).collect();
    let mut all: BTreeSet<String> = from.keys().filter(|n| locals.contains(*n)).cloned().collect();
    all.insert(root.to_string());
    loop {
        let drop: Vec<String> = all.iter().filter(|n| *n != root && !from[*n].iter().all(|s| s.as_ref().map_or(false, |s| all.contains(s)))).cloned().collect();
        if drop.is_empty() {
            break;
        }
        drop.iter().for_each(|n| _ = all.remove(n));
    }
    // and of those, the ones that start at the root
    let mut out: BTreeSet<String> = [root.to_string()].into();
    loop {
        let more: Vec<String> = all.iter().filter(|n| !out.contains(*n) && from[*n].iter().flatten().any(|s| out.contains(s))).cloned().collect();
        if more.is_empty() {
            break;
        }
        out.extend(more);
    }
    out
}

/// `P = a; if (c) { ..; P = b; }` and `if (c) { ..; P = a; } else { ..; P = b; }` with P a word of a packet: one store of a
/// local that the arms set.
fn one_store(body: &mut Vec<S>, d: &Cx, taken: &mut Names, made: &mut Vec<String>) {
    let place = |s: Option<&S>| match s {
        Some(S::Expr(E::Asg("=", a, _))) => match &**a {
            E::Un("*", _) | E::Mem(..) | E::Index(..) => {
                let (l, t) = d.address(a)?;
                matches!(&l.t[..], [(E::Id(_), 1)]).then(|| (l, d.unit.size(&t)))
            }
            _ => None,
        },
        _ => None,
    };
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            one_store(b, d, taken, made);
        }
        k += 1;
        let Some(S::If(c, a, b)) = body.get(k) else { continue };
        let Some(p) = place(body.get(k - 1)) else { continue };
        let (E::Id(base), 1) = &p.0.t[0] else { continue };
        if !b.is_empty() || !pure(c) || place(a.last()).as_ref() != Some(&p) || writes(a).0.contains(base) {
            continue;
        }
        let name = (1..).map(|k| format!("word_{k}")).find(|n| !taken.contains(n)).unwrap();
        taken.insert(name.clone());
        made.push(name.clone());
        let S::Expr(E::Asg(_, to, v)) = body[k - 1].clone() else { continue };
        body[k - 1] = asg(id(&name), bare_word(&v).clone());
        let S::If(_, a, _) = &mut body[k] else { continue };
        let Some(S::Expr(E::Asg(_, _, w))) = a.pop() else { continue };
        a.push(asg(id(&name), bare_word(&w).clone()));
        body.insert(k + 1, asg((*to).clone(), id(&name)));
    }
}

/// `goto L;` where L labels the end of another arm: the statements themselves, then a jump to where they lead. `own_tails` does it for a
/// few statements that fall off the end; here the end can be a whole packet, and can jump on itself.
fn whole_arms(body: &mut Vec<S>) -> bool {
    fn run(b: &[S], l: &str, top: bool) -> Option<Vec<S>> {
        if let Some(k) = b.iter().position(|s| matches!(s, S::Label(x) if x == l)) {
            let run = b[k + 1..].to_vec();
            let mut plain = !top && !run.is_empty() && size(&run) <= 60;
            each(&run, &mut |s| plain &= matches!(s, S::Expr(_) | S::If(..) | S::Goto(_)));
            return plain.then_some(run);
        }
        b.iter().find_map(|s| match s {
            S::If(_, x, y) => run(x, l, false).or_else(|| run(y, l, false)),
            s => bodies(s).into_iter().find_map(|x| run(x, l, true)),
        })
    }
    fn put(b: &mut Vec<S>, l: &str, by: &[S]) {
        b.retain(|s| !matches!(s, S::Label(x) if x == l));
        let mut k = 0;
        while k < b.len() {
            if matches!(&b[k], S::Goto(g) if g == l) {
                b.splice(k..=k, by.iter().cloned());
                k += by.len();
                continue;
            }
            bodies_mut(&mut b[k]).into_iter().for_each(|x| put(x, l, by));
            k += 1;
        }
    }
    let mut any = false;
    for round in 0..12 {
        let mut labels = vec![];
        each(body, &mut |s| {
            if let S::Label(l) = s {
                labels.push(l.clone());
            }
        });
        let made = labels.iter().any(|l| {
            let Some(mut run) = run(body, l, true) else { return false };
            let mut jumps = 0;
            each(body, &mut |s| jumps += matches!(s, S::Goto(g) if g == l) as usize);
            if jumps == 0 || jumps * size(&run) > 240 {
                return false;
            }
            if !ends(&run) {
                let Some(Ok(on)) = exit(body, l, &format!("on_{round}_{l}"), false) else { return false };
                run.push(S::Goto(on));
            }
            put(body, l, &run);
            true
        });
        if !made {
            break;
        }
        any = true;
    }
    any
}

/// `if (c) { A; goto P; } B; P:` as `if (c) { A } else { B }`: `next` are the labels right after `body`.
pub fn arms_for_jumps(body: &mut Vec<S>, next: &[String]) {
    // a jump to what comes next anyway
    while matches!(body.last(), Some(S::Goto(l)) if next.contains(l)) {
        body.pop();
    }
    let mut k = 0;
    while k < body.len() {
        let to = match &body[k] {
            S::If(_, a, b) if b.is_empty() => match a.last() {
                Some(S::Goto(l)) => Some(l.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(l) = to {
            let end = if next.contains(&l) { Some(body.len()) } else { body.iter().position(|s| matches!(s, S::Label(x) if *x == l)).filter(|e| *e > k) };
            if let Some(end) = end {
                let rest: Vec<S> = body.drain(k + 1..end).collect();
                let S::If(_, a, b) = &mut body[k] else { unreachable!() };
                a.pop();
                *b = rest;
            }
        }
        let after: Vec<String> = {
            let mut l: Vec<String> = body[k + 1..].iter().map_while(|s| if let S::Label(l) = s { Some(l.clone()) } else { None }).collect();
            if k + 1 + l.len() == body.len() {
                l.extend(next.iter().cloned());
            }
            l
        };
        match &mut body[k] {
            S::If(_, a, b) => {
                arms_for_jumps(a, &after);
                arms_for_jumps(b, &after);
            }
            S::Block(b) => arms_for_jumps(b, &after),
            s => bodies_mut(s).into_iter().for_each(|b| arms_for_jumps(b, &[])),
        }
        k += 1;
    }
}

fn unused_labels(body: &mut Vec<S>) {
    let mut used = Names::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            used.insert(l.clone());
        }
    });
    fn go(b: &mut Vec<S>, used: &Names) {
        b.retain(|s| !matches!(s, S::Label(l) if !used.contains(l)));
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| go(x, used)));
    }
    go(body, &used);
}

/// The parentheses of the declaration `f(..);` and its commas.
fn declaration(source: &str, f: &str) -> Option<(usize, usize, Vec<usize>)> {
    let mut from = 0;
    while let Some(k) = source[from..].find(f) {
        let at = from + k;
        from = at + f.len();
        let before = source[..at].chars().next_back().map_or(false, |c| c.is_ascii_alphanumeric() || c == '_');
        let open = from;
        if before || !source[open..].starts_with('(') {
            continue;
        }
        let (mut depth, mut commas, mut close) = (0, vec![], None);
        for (i, c) in source[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                ',' if depth == 1 => commas.push(open + i),
                _ => {}
            }
        }
        let close = close?;
        if !source[close..].starts_with(");") {
            continue;
        }
        return Some((open, close, commas));
    }
    None
}

/// `f(M2C_BITWISE(s32, x))` with `x` a float: m2c saw the float's word in an integer register, which is how a float is passed there, and
/// declared the parameter `s32`. The parameter is an `f32`.
fn float_words(source: &str, header: &[char], name: &str) -> Option<Text> {
    const WORD: &str = "M2C_BITWISE(s32, ";
    const CALL: &str = "__m2c_bits(";
    if !source.contains(WORD) {
        return None;
    }
    let mut text = source.replace(WORD, CALL);
    let chars: Text = text.chars().collect();
    let d = load_up_to(&chars, header, name, 30000)?;
    let mut floats: BTreeMap<(String, usize), bool> = BTreeMap::new();
    each_expr(&d.body, &mut |e| {
        if let E::Call(f, args) = e {
            for (k, a) in args.iter().enumerate() {
                if let (E::Id(f), E::Call(g, x)) = (&**f, a) {
                    if **g == id("__m2c_bits") {
                        let float = x.len() == 1 && d.cx.ty(&x[0]).map_or(false, |t| t.ptr == 0 && t.base == "f32");
                        *floats.entry((f.clone(), k)).or_insert(true) &= float;
                    }
                }
            }
        }
    });
    let used = text.matches(CALL).count();
    let mut declared = vec![];
    for ((f, k), float) in &floats {
        let (open, close, commas) = declaration(&text, f)?;
        let from = if *k == 0 { open + 1 } else { commas.get(k - 1)? + 1 };
        let to = commas.get(*k).copied().unwrap_or(close);
        if !float || !matches!(text[from..to].trim(), "s32" | "M2C_UNK" | "f32") {
            return None;
        }
        text.replace_range(from..to, if *k == 0 { "f32" } else { " f32" });
        declared.push((f.clone(), *k));
    }
    // every one of them is such an argument
    let mut seen = 0;
    each_expr(&d.body, &mut |e| if let E::Call(_, args) = e {
        seen += args.iter().filter(|a| matches!(a, E::Call(g, _) if **g == id("__m2c_bits"))).count();
    });
    (seen == used && !declared.is_empty()).then(|| text.replace(CALL, "(").chars().collect())
}

/// The function with every packet written through one cursor, one block each, or None.
pub fn packets(source: &[char], header: &[char], name: &str) -> Option<Vec<Text>> {
    let text: String = source.iter().collect();
    if !text.contains("0x") {
        return None;
    }
    let given = float_words(&text, header, name);
    let source: &[char] = given.as_deref().unwrap_or(source);
    let d = load_up_to(source, header, name, 30000)?;
    let mut roots: Vec<String> = vec![];
    each_expr(&d.body, &mut |e| {
        if let E::Asg("=", a, v) = e {
            if let E::Id(n) = &**a {
                let local = d.locals.iter().any(|l| l.name == *n && l.ty.dims.is_empty() && (l.ty.ptr > 0 || matches!(l.ty.base.as_str(), "s32" | "u32")));
                let given = match &**v {
                    E::Id(p) => !d.locals.iter().any(|l| l.name == *p),
                    v => matches!(v, E::Un("*", _) | E::Mem(..) | E::Index(..) | E::Cast(..)) && d.cx.place_of(v).is_none(),
                };
                if local && given && !roots.contains(n) {
                    roots.push(n.clone());
                }
            }
        }
    });
    roots.iter().take(40).find_map(|root| through(&d, source, root).or_else(|| through(&counted_in_bytes(&d, &copies(&d, root))?, source, root)))
}

/// The words the block `{ Gfx *_g = gfx++; _g->w0 = ..; _g->w1 = ..; }` stores.
fn packet_words(s: &mut S) -> Option<[&mut E; 2]> {
    let S::Block(b) = s else { return None };
    match &mut b[..] {
        [S::Decl(_), S::Expr(E::Asg("=", a, x)), S::Expr(E::Asg("=", b, y))] if matches!((&**a, &**b), (E::Mem(_, m, true), E::Mem(_, n, true)) if m == "w0" && n == "w1") => Some([&mut **x, &mut **y]),
        _ => None,
    }
}

/// `e` without the casts that keep a value of 32 bits as it is.
fn bare(e: &E) -> E {
    match map_kids(e.clone(), &mut |k| bare(&k)) {
        E::Cast(t, a) if t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32" | "int") => *a,
        E::Num(v, _) => num(v),
        e => e,
    }
}

/// What locals hold at one point of a straight run, in terms of memory and the locals set before it.
type Known = BTreeMap<String, E>;

/// Whether the local holds all of the value it is given.
fn keeps(n: &str, v: &E, cx: &Cx) -> bool {
    let bits = |t: Option<Ty>| t.and_then(|t| Some((cx.unit.size(&t)? * 8, t.ptr == 0 && t.base.starts_with('u'))));
    // the value is one of `0 ..= 2^k - 1`
    fn below(e: &E, cx: &Cx, bits: &dyn Fn(Option<Ty>) -> Option<(i64, bool)>) -> i64 {
        let num = |e: &E| if let E::Num(v, _) = e { Some(*v) } else { None };
        match e {
            E::Num(v, _) if *v >= 0 => 64 - v.leading_zeros() as i64,
            E::Bin(">>", a, k) if num(k).is_some() => (below(a, cx, bits) - num(k).unwrap()).max(0),
            // the bias of a signed shift, on an arm a value from 0 up never takes
            E::Bin("+", a, k) if num(k).map_or(false, |k| k <= 7) => below(a, cx, bits),
            E::Bin("&", a, b) => below(a, cx, bits).min(below(b, cx, bits)),
            E::Bin("|", a, b) => below(a, cx, bits).max(below(b, cx, bits)),
            E::Tern(_, a, b) => below(a, cx, bits).max(below(b, cx, bits)),
            e => match bits(cx.ty(e)) {
                Some((n, true)) => n,
                _ => 64,
            },
        }
    }
    match bits(cx.name_type(n)) {
        Some((32, _)) => true,
        Some((own, unsigned)) => bits(cx.ty(v)) == Some((own, unsigned)) || below(v, cx, &bits) <= own - !unsigned as i64,
        None => false,
    }
}

fn learn(s: &S, known: &mut Known, cx: &Cx, shown: &Names) {
    let own = |e: &E, known: &Known| known.iter().fold(e.clone(), |e, (n, v)| subst(e, n, v));
    match s {
        S::Expr(E::Asg(op, a, v)) if pure(v) => {
            let E::Id(n) = &**a else { return known.clear() };
            let v = match *op {
                "=" => (**v).clone(),
                "|=" => bin("|", (**a).clone(), (**v).clone()),
                "+=" => bin("+", (**a).clone(), (**v).clone()),
                _ => return known.clear(),
            };
            let Some(ty) = cx.name_type(n).filter(|_| cx.is_local(n) && !shown.contains(n)) else { return known.clear() };
            let v = if keeps(n, &v, cx) { v } else { cast(ty, v) };
            let v = own(&v, known);
            known.retain(|_, v| !uses(v, n));
            known.remove(n);
            if !uses(&v, n) && show(&v).len() < 4000 {
                known.insert(n.clone(), v);
            }
        }
        S::If(c, a, b) if pure(c) => {
            let c = own(c, known);
            let (mut x, mut y) = (known.clone(), std::mem::take(known));
            a.iter().for_each(|s| learn(s, &mut x, cx, shown));
            b.iter().for_each(|s| learn(s, &mut y, cx, shown));
            for (n, v) in x {
                match y.remove(&n) {
                    Some(w) if w == v => _ = known.insert(n, v),
                    Some(w) => _ = known.insert(n, E::Tern(c.clone().into(), v.into(), w.into())),
                    None => {}
                }
            }
        }
        _ => known.clear(),
    }
}

/// What `e` is worth when each thing it reads holds a value picked from `seed`, and whether that is unsigned.
fn worth(e: &E, cx: &Cx, seed: u64) -> Option<(i64, bool)> {
    let wrap = |v: i64, unsigned: bool| if unsigned { v & 0xFFFF_FFFF } else { v as i32 as i64 };
    let narrow = |v: i64, t: &Ty| match (cx.unit.size(t), t.ptr == 0 && t.base.starts_with('u')) {
        (Some(1), u) => Some((if u { v as u8 as i64 } else { v as i8 as i64 }, false)),
        (Some(2), u) => Some((if u { v as u16 as i64 } else { v as i16 as i64 }, false)),
        (Some(4), u) => Some((wrap(v, u), u)),
        _ => None,
    };
    Some(match e {
        E::Num(v, _) => (*v, *v > i32::MAX as i64),
        E::Cast(t, a) if t.ptr == 0 && !t.is_float() && !cx.ty(a).map_or(false, |t| t.is_float()) => narrow(worth(a, cx, seed)?.0, t)?,
        E::Tern(c, a, b) => {
            // the arm not taken may divide by the 0 the test is for
            let (yes, no) = if worth(c, cx, seed)?.0 != 0 { (a, b) } else { (b, a) };
            let (v, u) = worth(yes, cx, seed)?;
            let u = u || worth(no, cx, seed).map_or(false, |w| w.1);
            (wrap(v, u), u)
        }
        E::Un(op @ ("-" | "~" | "!"), a) => {
            let (v, u) = worth(a, cx, seed)?;
            match *op {
                "-" => (wrap(-v, u), u),
                "~" => (wrap(!v, u), u),
                _ => ((v == 0) as i64, false),
            }
        }
        E::Bin(op, a, b) => {
            let ((x, p), (y, q)) = (worth(a, cx, seed)?, worth(b, cx, seed)?);
            if matches!(*op, "<<" | ">>") {
                return (0..32).contains(&y).then(|| (wrap(if *op == "<<" { x << y } else { x >> y }, p), p));
            }
            let u = p || q;
            let (x, y) = (wrap(x, u), wrap(y, u));
            let truth = |t: bool| Some((t as i64, false));
            let v = match *op {
                "+" => x + y,
                "-" => x - y,
                "*" => x.wrapping_mul(y),
                "/" if y != 0 => x / y,
                "%" if y != 0 => x % y,
                "&" => x & y,
                "|" => x | y,
                "^" => x ^ y,
                "<" => return truth(x < y),
                ">" => return truth(x > y),
                "<=" => return truth(x <= y),
                ">=" => return truth(x >= y),
                "==" => return truth(x == y),
                "!=" => return truth(x != y),
                "&&" => return truth(x != 0 && y != 0),
                "||" => return truth(x != 0 || y != 0),
                _ => return None,
            };
            (wrap(v, u), u)
        }
        E::Id(_) | E::Un("*", _) | E::Mem(..) | E::Index(..) | E::Cast(..) => {
            let mut v = seed ^ 0x9E37_79B9_7F4A_7C15;
            for b in show(e).bytes() {
                v = (v ^ b as u64).wrapping_mul(0x100_0000_01B3);
                v ^= v >> 29;
            }
            // small numbers of both signs as often as any
            let v = if v & 0x300 == 0 { v as i32 as i64 } else { (v >> 32) as i32 as i64 >> 16 };
            narrow(v, &cx.ty(e)?)?
        }
        _ => return None,
    })
}

/// Whether two words are the same number whatever is in the things they read, as far as 400 tries tell.
fn same_word(a: &E, b: &E, cx: &Cx) -> bool {
    (1..=400).all(|seed| match (worth(a, cx, seed), worth(b, cx, seed)) {
        (Some(a), Some(b)) => unsigned(a.0) == unsigned(b.0),
        _ => false,
    })
}

fn hex(v: i64) -> E {
    E::Num(v, format!("0x{v:X}"))
}

/// `_SHIFTL(v, low, wide)`, the SDK's way to a field: unsigned, cut, then shifted.
fn field(v: E, low: i64, wide: i64) -> E {
    let cut = bin("&", cast(Ty::of("u32"), v), hex((1 << wide) - 1));
    if low == 0 { cut } else { bin("<<", cut, num(low)) }
}

/// The four corners of the SDK's clipped texture rectangle, in one of its first two words: `MAX((s16) x, 0)` in 12 bits each, which
/// GCC makes `x & (~(s16) x >> 31) & 0xFFC`. The word with the macro's maximum, and the corners.
fn rectangle_word(word: &E, known: &Known, cx: &Cx) -> Option<(E, E, E)> {
    fn split(op: &str, e: &E, out: &mut Vec<E>) {
        match e {
            E::Bin(o, a, b) if *o == op => {
                split(op, a, out);
                split(op, b, out);
            }
            e => out.push(e.clone()),
        }
    }
    let mut parts = vec![];
    split("|", bare_word(word), &mut parts);
    let corner = |e: &E| {
        let mut all = vec![];
        split("&", e, &mut all);
        let shift = |e: &E| matches!(e, E::Bin(">>", _, k) if matches!(**k, E::Num(31, _)));
        let signs = all.iter().filter(|e| shift(e)).count();
        all.retain(|e| !shift(e) && !matches!(e, E::Num(..)));
        (signs == 1 && all.len() == 1).then(|| match all.remove(0) {
            // the callers of the macro shift: a multiplication is another tree to GCC's own loops
            E::Bin("*", v, k) if matches!(*k, E::Num(4, _)) => bin("<<", *v, num(2)),
            e => e,
        })
    };
    let (mut high, mut low, mut code) = (None, None, 0);
    for p in &parts {
        match p {
            E::Num(v, _) => code |= unsigned(*v),
            E::Bin("<<", a, k) if matches!(**k, E::Num(12, _)) => high = Some(corner(a)?),
            e => low = Some(corner(e)?),
        }
    }
    let (high, low) = (high?, low?);
    let clip = |e: &E| {
        let e = cast(Ty::of("s16"), e.clone());
        E::Tern(bin(">", e.clone(), num(0)).into(), e.into(), num(0).into())
    };
    let corners = [field(clip(&high), 12, 12), field(clip(&low), 0, 12)];
    let new = (code != 0).then(|| hex(code)).into_iter().chain(corners).reduce(|a, b| bin("|", a, b))?;
    let own = |e: &E| known.iter().fold(e.clone(), |e, (n, v)| subst(e, n, v));
    same_word(&own(word), &own(&new), cx).then_some((new, high, low))
}

/// The third word of the same macro, where the texture starts: `s - (x < 0 ? MIN(x * 1024 >> 7, 0) : 0)` and the same with t and y,
/// 16 bits each, for a corner left of or above the screen.
fn rectangle_start(word: &E, x: &E, y: &E, known: &Known, cx: &Cx) -> Option<E> {
    let own = |e: &E| known.iter().fold(e.clone(), |e, (n, v)| subst(e, n, v));
    let old = own(word);
    let mut starts = vec![num(0)];
    walk(&old, &mut |e| if let E::Bin("<<", s, k) = e {
        let mut plain = matches!(**k, E::Num(16, _));
        walk(s, &mut |e| plain &= !matches!(e, E::Bin("<", ..) | E::Tern(..)));
        if plain && !starts.contains(s) {
            starts.push((**s).clone());
        }
    });
    let short = |e: &E| cast(Ty::of("s16"), e.clone());
    let part = |s: &E, at: &E, test: E| {
        let step = bin(">>", bin("*", short(at), hex(0x400)), num(7));
        let least = E::Tern(bin("<", step.clone(), num(0)).into(), step.into(), num(0).into());
        bin("-", s.clone(), E::Tern(bin("<", test, num(0)).into(), least.into(), num(0).into()))
    };
    for s in &starts {
        for test in [y.clone(), short(y)] {
            let new = bin("|", field(part(s, x, short(x)), 16, 16), field(part(&num(0), y, test), 0, 16));
            if same_word(&old, &own(&new), cx) {
                return Some(new);
            }
        }
    }
    None
}

/// The words of gDPLoadBlock's last packet, `(MIN(texels - 1, 2047) << 12) | CALC_DXT(width, bytes)`, which m2c shows as the branches
/// both macros compile to: `d = 0x800; if (c > 0) d = c + 0x7FF; if (l >= 0x800) l = 0x7FF; if (c > 0) r = d / c; else r = d;`.
fn load_block_word(word: &E, known: &Known) -> Option<E> {
    let whole = bare(&known.iter().fold(word.clone(), |e, (n, v)| subst(e, n, v)));
    let mut parts = vec![];
    fn split(e: &E, out: &mut Vec<E>) {
        match e {
            E::Bin("|", a, b) => {
                split(a, out);
                split(b, out);
            }
            e => out.push(e.clone()),
        }
    }
    split(&whole, &mut parts);
    let is = |e: &E, v: i64| matches!(e, E::Num(n, _) if *n == v);
    let masked = |e: &E| match e {
        E::Bin("&", a, m) if is(m, 0xFFF) => Some((**a).clone()),
        _ => None,
    };
    let (mut tile, mut texels, mut ladder) = (None, None, None);
    for p in &parts {
        match p {
            E::Num(v, _) if v & 0x00FF_FFFF == 0 => tile = Some(*v),
            E::Bin("<<", a, k) if is(k, 12) => match masked(a)? {
                E::Tern(c, m, l) if is(&m, 0x7FF) && matches!(&*c, E::Bin(">=", a, k) if **a == *l && is(k, 0x800)) => texels = Some(*l),
                _ => return None,
            },
            E::Tern(..) => ladder = Some(p.clone()),
            _ => return None,
        }
    }
    let (3, Some(tile), Some(texels), Some(E::Tern(c, mut a, mut b))) = (parts.len(), tile, texels, ladder) else { return None };
    // the test that the row has a whole word, either way round
    let (words, more) = match &*c {
        E::Bin(op @ (">" | "!=" | "<=" | "=="), w, z) if is(z, 0) => ((**w).clone(), matches!(*op, ">" | "!=")),
        _ => return None,
    };
    if !more {
        std::mem::swap(&mut a, &mut b);
    }
    let (E::Bin("/", up, by), up_alone) = (masked(&a)?, masked(&b)?) else { return None };
    let start = match &up_alone {
        E::Tern(t, x, z) if is(z, 0x800) && matches!(&**t, E::Bin(">" | "!=", w, z) if **w == words && is(z, 0)) => matches!(&**x, E::Bin("+", w, k) if **w == words && is(k, 0x7FF)),
        _ => false,
    };
    if *by != words || *up != up_alone || !start {
        return None;
    }
    let (width, shift) = match &words {
        E::Bin(">>", w, k) => match (&**w, &**k) {
            (E::Tern(t, up, w), E::Num(k, _)) if matches!(&**t, E::Bin("<", a, z) if a == w && is(z, 0)) && matches!(&**up, E::Bin("+", a, n) if a == w && is(n, (1 << k) - 1)) => ((**w).clone(), *k),
            (E::Tern(..), _) => return None,
            (w, E::Num(k, _)) => (w.clone(), *k),
            _ => return None,
        },
        _ => return None,
    };
    let row = match shift {
        1..=3 => bin("/", bin("*", width, num(8 >> shift)), num(8)),
        4 => bin("/", width, num(16)),
        _ => return None,
    };
    let least = E::Tern(bin(">", num(1), row.clone()).into(), num(1).into(), row.into());
    let count = E::Tern(bin("<", texels.clone(), E::Num(0x7FF, "0x7FF".into())).into(), texels.into(), E::Num(0x7FF, "0x7FF".into()).into());
    let field = |e: E| bin("&", e, E::Num(0xFFF, "0xFFF".into()));
    let step = bin("/", bin("-", bin("+", E::Num(0x800, "0x800".into()), least.clone()), num(1)), least);
    Some(bin("|", bin("|", E::Num(tile, format!("0x{tile:08X}")), bin("<<", field(count), num(12))), field(step)))
}

/// The parts of a word that is made of `|`, a choice between two such words taken apart too: `c ? x | 1 : x | 2` is x and `c ? 1 : 2`.
fn or_parts(e: &E, all: &mut Vec<E>) {
    match e {
        E::Bin("|", a, b) => {
            or_parts(a, all);
            or_parts(b, all);
        }
        // `c ? x | 1 : x | 2`: `x | (c ? 1 : 2)`
        E::Tern(c, a, b) => {
            let (mut x, mut y) = (vec![], vec![]);
            or_parts(a, &mut x);
            or_parts(b, &mut y);
            x.retain(|e| match y.iter().position(|o| o == e) {
                Some(k) => {
                    y.remove(k);
                    all.push(e.clone());
                    false
                }
                None => true,
            });
            let one = |v: Vec<E>| match &v[..] {
                [] => num(0),
                [e] => e.clone(),
                _ => v.into_iter().reduce(|a, b| bin("|", a, b)).unwrap(),
            };
            if !x.is_empty() || !y.is_empty() {
                all.push(E::Tern(c.clone(), one(x).into(), one(y).into()));
            }
        }
        E::Bin("&", a, m) => match (&**a, &**m) {
            (E::Un("-", t), E::Num(m, _)) if matches!(&**t, E::Bin("!=" | "==", ..)) => all.push(E::Tern(t.clone(), num(*m).into(), num(0).into())),
            (E::Tern(c, a, b), E::Num(m, _)) => match (&**a, &**b) {
                (E::Num(a, _), E::Num(b, _)) => all.push(E::Tern(c.clone(), num(a & m).into(), num(b & m).into())),
                _ => all.push(e.clone()),
            },
            _ => all.push(e.clone()),
        },
        e => all.push(e.clone()),
    }
}
/// A word of several fields in the order the SDK's macros have: the constant, then the fields from the top down, each cut to its width
/// before it is shifted. m2c ends with the constant, and folds the cut of a field at the top into the shift.
fn macro_word(word: &E, halves: bool, cx: &Cx) -> Option<E> {
    // `(u16) (w * 2)` where m2c made the sum a halfword local: the field takes fewer bits of it anyway
    fn wide(e: E) -> E {
        match map_kids(e, &mut wide) {
            E::Cast(t, a) if t.ptr == 0 && t.base == "u16" && matches!(*a, E::Bin(..)) => *a,
            e => e,
        }
    }
    let widened = wide(word.clone());
    let word_now = if same_word(word, &widened, cx) { &widened } else { word };
    let mut parts = vec![];
    or_parts(bare_word(word_now), &mut parts);
    if parts.len() < 2 && !halves {
        return None;
    }
    let mut fields = vec![];
    let mut constant = 0;
    for p in parts {
        let part = match p {
            E::Num(v, _) => {
                constant |= unsigned(v);
                continue;
            }
            E::Bin("<<", v, k) => match *k {
                E::Num(16, _) if halves && !matches!(*v, E::Bin("&", ..)) => (16, field(*v, 16, 16)),
                E::Num(k, t) => (k, E::Bin("<<", v, E::Num(k, t).into())),
                _ => return None,
            },
            // `c ? v << 21 : 0`: the half's own `c ? v << 5 : 0`
            E::Tern(c, a, b) if halves => match (*a, *b) {
                (E::Bin("<<", v, k), E::Num(0, _)) if matches!(*k, E::Num(16.., _)) => {
                    let E::Num(k, _) = *k else { unreachable!() };
                    (16, field(E::Tern(c, if k == 16 { v } else { bin("<<", *v, num(k - 16)).into() }, num(0).into()), 16, 16))
                }
                (E::Bin("&", v, m), E::Num(0, _)) if matches!(*m, E::Num(0xFFFF, _)) => (0, field(E::Tern(c, v, num(0).into()), 0, 16)),
                _ => return None,
            },
            E::Bin("&", v, m) if halves && matches!(*m, E::Num(0xFFFF, _)) => (0, field(*v, 0, 16)),
            e => (0, e),
        };
        fields.push(part);
    }
    fields.sort_by_key(|f| -f.0);
    if fields.windows(2).any(|w| w[0].0 == w[1].0) {
        return None;
    }
    let start = (constant != 0).then(|| E::Num(constant, format!("0x{constant:08X}")));
    let new = start.into_iter().chain(fields.into_iter().map(|f| f.1)).reduce(|a, b| bin("|", a, b))?;
    (new != *word && same_word(word, &new, cx)).then_some(new)
}

/// The word that places a tile, `tile | cmt | maskt | cms | masks`, each part a constant or one of two under a test: m2c shows it as
/// `v = (-(s != 0) & 0x40000) | 0x07000000; if (h == 32) a = v | 0x14000; else a = v | 0x18000; if (t) a |= 0x100; ..`, and the SDK's
/// gDPSetTile holds one field per part.
fn tile_word(word: &E, known: &Known, settled: &Known) -> Option<E> {
    // the fields of the word, low bit and width
    const FIELDS: [(i64, i64); 9] = [(24, 3), (20, 4), (18, 2), (14, 4), (10, 4), (8, 2), (4, 4), (0, 4), (27, 5)];
    let whole = bare(&known.iter().chain(settled).fold(word.clone(), |e, (n, v)| subst(e, n, v)));
    let mut parts = vec![];
    or_parts(&whole, &mut parts);
    // bits the constants set already are no part's to pick
    let mut constant = parts.iter().fold(0, |c, p| if let E::Num(v, _) = p { c | unsigned(*v) } else { c });
    let mut fields = vec![];
    for p in &parts {
        match p {
            E::Num(..) => {}
            E::Tern(c, a, b) => {
                let (E::Num(a, _), E::Num(b, _)) = (&**a, &**b) else { return None };
                // `size == 32 ? 5 : 6`, as the macro's argument is written
                let (c, a, b) = match &**c {
                    E::Bin("!=", x, y) if !matches!(**y, E::Num(0, _)) => (bin("==", (**x).clone(), (**y).clone()), b & !constant, a & !constant),
                    c => (c.clone(), a & !constant, b & !constant),
                };
                let mut both = a & b;
                for (low, wide) in FIELDS {
                    let field = ((1 << wide) - 1) << low;
                    if (a ^ b) & field != 0 {
                        both &= !field;
                        let pick = E::Tern(c.clone().into(), num((a & field) >> low).into(), num((b & field) >> low).into());
                        fields.push((low, bin("<<", bin("&", pick, num((1 << wide) - 1)), num(low))));
                    }
                }
                constant |= both;
            }
            _ => return None,
        }
    }
    // one test per field, and the constant holds nothing of theirs
    fields.sort_by_key(|f| -f.0);
    if fields.len() < 2 || fields.windows(2).any(|w| w[0].0 == w[1].0) {
        return None;
    }
    let start = (constant != 0).then(|| E::Num(constant, format!("0x{constant:08X}")));
    start.into_iter().chain(fields.into_iter().map(|f| f.1)).reduce(|a, b| bin("|", a, b))
}

/// `if (c) { a = 1; T; } else { a = 2; T; }`, a tail that m2c wrote out twice: T once, after the branch. Only where the arms do nothing
/// but set locals apart from it: arms that each hold work of their own are the source's.
fn shared_tails(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(|b| shared_tails(b, cx));
        if let S::If(_, a, b) = &mut body[k] {
            let same = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
            let plain = |b: &[S]| b.iter().all(|s| matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if cx.is_local(n)) && pure(v)));
            let (x, y) = (a.len() - same, b.len() - same);
            if same > 0 && (x > 0 || y > 0) && plain(&a[..x]) && plain(&b[..y]) && !a[x..].iter().any(|s| matches!(s, S::Label(_))) {
                let tail = a.split_off(x);
                b.truncate(y);
                if a.is_empty() {
                    std::mem::swap(a, b);
                    let S::If(c, _, _) = &mut body[k] else { unreachable!() };
                    *c = not(c);
                }
                body.splice(k + 1..k + 1, tail);
            }
        }
        k += 1;
    }
}

/// `if (c) { a = 1; b = 2; } else { a = 3; b = 4; }` and then packets of a and b: the packets, whole, in each arm. GCC joins the ends of
/// arms that store alike, which m2c shows as locals the arms set. Two words at least: one alone is as well a macro's own choice.
fn packets_into_arms(body: &mut Vec<S>, cx: &Cx, shown: &Names) {
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(|b| packets_into_arms(b, cx, shown));
        k += 1;
        let S::If(_, a, b) = &body[k - 1] else { continue };
        let sets = |b: &[S]| {
            let mut out = vec![];
            for s in b {
                let S::Expr(E::Asg("=", a, v)) = s else { return None };
                let E::Id(n) = &**a else { return None };
                if !cx.is_local(n) || shown.contains(n) || !pure(v) || cx.loads(v) || out.iter().any(|(m, w): &(String, E)| m == n || uses(v, m) || uses(w, n)) {
                    return None;
                }
                out.push((n.clone(), (**v).clone()));
            }
            Some(out)
        };
        let (Some(x), Some(y)) = (sets(a), sets(b)) else { continue };
        let both: Vec<&String> = x.iter().map(|x| &x.0).filter(|n| y.iter().any(|y| y.0 == **n)).collect();
        let (mut found, mut end) = (BTreeSet::new(), k);
        for at in k..body.len() {
            let Some(words) = packet_words(&mut body[at]) else { break };
            for w in words {
                if let E::Id(n) = bare_word(w) {
                    if both.contains(&n) {
                        found.insert(n.clone());
                        end = at + 1;
                    }
                }
            }
        }
        if found.len() < 2 {
            continue;
        }
        let run: Vec<S> = body.drain(k..end).collect();
        let S::If(_, a, b) = &mut body[k - 1] else { unreachable!() };
        for (arm, sets) in [(a, x), (b, y)] {
            let mut run = run.clone();
            map_body(&mut run, &mut |e| sets.iter().fold(e, |e, (n, v)| subst(e, n, v)));
            arm.extend(run);
        }
    }
}

/// Locals set once to a value made of constants, and of parameters and locals of the same kind, that are never set again: the same
/// anywhere below.
fn settled_values(d: &Draft, shown: &Names) -> Known {
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut values = vec![];
    each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 1;
                if *op == "=" {
                    values.push((n.clone(), (**v).clone()));
                }
            }
        }
        E::Post(_, a) | E::Un("++" | "--", a) => {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 2;
            }
        }
        _ => {}
    });
    let once = |n: &String| !shown.contains(n) && match sets.get(n) {
        Some(k) => *k == 1 && d.cx.is_local(n) && !d.cx.func_params.contains(n),
        None => d.cx.func_params.contains(n),
    };
    let mut known = Known::new();
    for (n, v) in values {
        let mut fixed = once(&n) && !matches!(v, E::Id(_)) && pure(&v) && !d.cx.loads(&v) && keeps(&n, &v, &d.cx);
        walk(&v, &mut |e| if let E::Id(m) = e {
            fixed &= once(m);
        });
        if fixed {
            let v = known.iter().fold(v, |e, (n, v)| subst(e, n, v));
            known.insert(n, v);
        }
    }
    known
}

/// Every such word of the function, and what a word only takes from constants set just before it.
fn whole_words(body: &mut [S], cx: &Cx, shown: &Names, settled: &Known) {
    let (mut known, mut corner) = (Known::new(), None);
    for s in body {
        if let Some(words) = packet_words(s) {
            let code = |e: &E| {
                let mut code = 0;
                walk(e, &mut |e| if let E::Num(v, _) = e { code |= unsigned(*v) & 0xFF00_0000 });
                code >> 24
            };
            let first = code(&known.iter().fold(words[0].clone(), |e, (n, v)| subst(e, n, v)));
            if first == 0xE4 {
                if let (Some(a), Some(b)) = (rectangle_word(words[0], &known, cx), rectangle_word(words[1], &known, cx)) {
                    (*words[0], *words[1]) = (a.0, b.0);
                    corner = Some((b.1, b.2));
                    continue;
                }
            }
            if let (0xB4, Some((x, y))) = (first, corner.take()) {
                if let Some(v) = rectangle_start(words[1], &x, &y, &known, cx) {
                    *words[1] = v;
                    continue;
                }
            }
            // as the words were read, without the casts
            let pointers: Known = known.iter().map(|(n, v)| (n.clone(), bare(v))).collect();
            for w in words {
                let macros = load_block_word(w, &known).or_else(|| if first == 0xF5 { tile_word(w, &known, settled) } else { None });
                let old = known.iter().chain(settled).fold(w.clone(), |e, (n, v)| subst(e, n, v));
                if let Some(v) = macros.filter(|v| same_word(&old, &settled.iter().fold(v.clone(), |e, (n, v)| subst(e, n, v)), cx)) {
                    *w = named(v, &pointers, cx);
                } else {
                    for (n, v) in known.iter().filter(|(_, v)| matches!(v, E::Num(..))) {
                        *w = subst(w.clone(), n, v);
                    }
                }
            }
            continue;
        }
        bodies_mut(s).into_iter().for_each(|b| whole_words(b, cx, shown, settled));
        learn(s, &mut known, cx, shown);
    }
}

fn macro_words(body: &mut [S], cx: &Cx) {
    for s in body {
        if let Some(words) = packet_words(s) {
            // the two words of a texture rectangle that hold a pair of 16 bit numbers
            let pair = matches!(bare_word(words[0]), E::Num(v, _) if matches!(unsigned(*v) >> 24, 0xB3 | 0xB4));
            for w in words {
                if let Some(new) = macro_word(w, pair, cx) {
                    *w = new;
                }
            }
            continue;
        }
        bodies_mut(s).into_iter().for_each(|b| macro_words(b, cx));
    }
}

/// Drops the assignments to locals that nothing in the function reads any more. `drop_dead` reads loops only as `while (1)`: here they
/// are the draft's own, and what a `do` loop's next turn reads looked dead to it.
fn drop_unread(body: &mut Vec<S>, cx: &Cx, shown: &Names) {
    fn go(b: &mut Vec<S>, needed: &Names, may: &dyn Fn(&str) -> bool) {
        b.retain(|s| stays(s, needed, may));
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| go(x, needed, may)));
    }
    go(body, &needed(body, cx, shown), &|n| cx.is_local(n) && !shown.contains(n));
}

/// Whether a statement does something, when of the locals only the needed ones count.
fn stays(s: &S, needed: &Names, may: &dyn Fn(&str) -> bool) -> bool {
    match s {
        S::Expr(E::Asg(_, a, v)) if pure(v) => !matches!(&**a, E::Id(n) if may(n) && !needed.contains(n)),
        S::If(c, a, b) if pure(c) => a.iter().chain(b).any(|s| stays(s, needed, may)),
        _ => true,
    }
}

/// The names the function needs, from nothing up: a set counts only when its local is needed, a branch when something in it stays.
fn needed(body: &[S], cx: &Cx, shown: &Names) -> Names {
    fn need(b: &[S], needed: &mut Names, may: &dyn Fn(&str) -> bool) {
        for s in b {
            if !stays(s, needed, may) {
                continue;
            }
            for e in own(s) {
                let e = match (s, e) {
                    (S::Expr(_), E::Asg("=", a, v)) if matches!(**a, E::Id(_)) => &**v,
                    (_, e) => e,
                };
                walk(e, &mut |e| if let E::Id(n) = e {
                    needed.insert(n.clone());
                });
            }
            bodies(s).into_iter().for_each(|b| need(b, needed, may));
        }
    }
    let mut out = Names::new();
    loop {
        let before = out.len();
        need(body, &mut out, &|n| cx.is_local(n) && !shown.contains(n));
        if out.len() == before {
            return out;
        }
    }
}

/// Writes into a packet's words what locals hold there, for locals that nothing but packets reads: m2c's `t = p->w; u = t * 2;` in front
/// of a word is the macro's own argument.
fn words_from_locals(body: &mut Vec<S>, cx: &Cx, shown: &Names) {
    fn blank(b: &mut [S]) {
        for s in b {
            match packet_words(s) {
                Some(words) => words.into_iter().for_each(|w| *w = num(0)),
                None => bodies_mut(s).into_iter().for_each(|b| blank(b)),
            }
        }
    }
    fn go(b: &mut [S], cx: &Cx, shown: &Names, keep: &Names) {
        let mut known = Known::new();
        for s in b {
            if let Some(words) = packet_words(s) {
                let mut corners = false;
                walk(words[0], &mut |e| corners |= matches!(e, E::Num(v, _) if unsigned(*v) == 0xE400_0000));
                for w in words {
                    let new = known.iter().filter(|(n, _)| !keep.contains(*n)).fold(w.clone(), |e, (n, v)| subst(e, n, v));
                    if show(&new).len() < 1200 {
                        *w = new;
                    }
                }
                // what a later packet takes from here was a local of the source's, except the corners, which one macro writes to
                // two packets
                if !corners {
                    known.clear();
                }
                continue;
            }
            bodies_mut(s).into_iter().for_each(|b| go(b, cx, shown, keep));
            learn(s, &mut known, cx, shown);
        }
    }
    let mut rest = body.clone();
    blank(&mut rest);
    let mut keep = needed(&rest, cx, shown);
    // a pointer to a record is a local in the source too
    keep.extend(cx.vars.iter().filter(|(_, t)| t.ptr > 0).map(|(n, _)| n.clone()));
    go(body, cx, shown, &keep);
}

/// `e` with the pointers that locals hold named again, where the locals were written out to read it.
fn named(e: E, known: &Known, cx: &Cx) -> E {
    let e = map_kids(e, &mut |k| named(k, known, cx));
    match known.iter().find(|(n, v)| **v == e && cx.name_type(n).map_or(false, |t| t.ptr > 0) && !matches!(e, E::Id(_) | E::Num(..))) {
        Some((n, _)) => id(n),
        None => e,
    }
}

fn again(d: &Draft) -> Draft {
    let cx = Cx { unit: d.cx.unit.clone(), vars: d.cx.vars.clone(), func_params: d.cx.func_params.clone(), little: d.cx.little };
    Draft { cx, func: d.func.clone(), locals: d.locals.clone(), body: d.body.clone(), externs: vec![], above: vec![] }
}

/// m2c finds out late that a copy points to words, and still adds bytes to it: `s32 *p; *p = 0; q = p + 8;`.
fn counted_in_bytes(d: &Draft, copies: &BTreeSet<String>) -> Option<Draft> {
    let mut d = again(d);
    let mut wide: BTreeMap<String, Ty> = BTreeMap::new();
    for v in d.locals.iter_mut().filter(|v| copies.contains(&v.name) && v.ty.ptr > 0 && !(v.ty.ptr == 1 && matches!(v.ty.base.as_str(), "void" | "u8" | "s8" | "char"))) {
        wide.insert(v.name.clone(), std::mem::replace(&mut v.ty, Ty::to("void")));
    }
    if wide.is_empty() {
        return None;
    }
    d.cx.vars.extend(wide.keys().map(|n| (n.clone(), Ty::to("void"))));
    fn go(e: E, wide: &BTreeMap<String, Ty>) -> E {
        match map_kids(e, &mut |k| go(k, wide)) {
            E::Un("*", p) => match &*p {
                E::Id(n) if wide.contains_key(n) => un("*", cast(wide[n].clone(), *p)),
                _ => E::Un("*", p),
            },
            e => e,
        }
    }
    map_body(&mut d.body, &mut |e| go(e, &wide));
    Some(d)
}

fn through(d: &Draft, source: &[char], root: &str) -> Option<Vec<Text>> {
    let mut copies = copies(d, root);
    let mut stores = 0;
    let mut constants = BTreeSet::new();
    each_expr(&d.body, &mut |e| {
        if let E::Asg("=", a, v) = e {
            if let Some((l, t)) = d.cx.address(a) {
                if matches!(&l.t[..], [(E::Id(n), 1)] if copies.contains(n)) && d.cx.unit.size(&t) == Some(4) {
                    if let E::Num(v, _) = bare_word(v) {
                        constants.insert(unsigned(*v));
                    }
                    stores += 1;
                }
            }
        }
    });
    // two packets at least, with a command each
    if stores < 4 || constants.iter().filter(|v| **v >= 0x0100_0000).count() < 2 {
        return None;
    }
    let mut d = again(d);
    let mut taken: Names = lex(source)?.into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    taken.extend(d.cx.unit.globals.keys().cloned());
    taken.extend(d.cx.unit.typedefs.keys().cloned());
    taken.extend(d.cx.unit.records.keys().cloned());
    let fresh = |all: &[&str], taken: &mut Names| {
        let n = all.iter().map(|n| n.to_string()).chain((2..).map(|k| format!("{}{k}", all[0]))).find(|n| !taken.contains(n)).unwrap();
        taken.insert(n.clone());
        n
    };
    let cursor = fresh(&["gfx", "gfx_cursor"], &mut taken);
    let record = fresh(&["Gfx", "GfxPacket"], &mut taken);
    let mut made = vec![];
    if whole_arms(&mut d.body) {
        arms_for_jumps(&mut d.body, &[]);
        unused_labels(&mut d.body);
    }
    one_store(&mut d.body, &d.cx, &mut taken, &mut made);
    for n in &made {
        d.cx.vars.insert(n.clone(), Ty::of("s32"));
        d.locals.push(Var { ty: Ty::of("s32"), name: n.clone(), init: None, storage: String::new() });
    }
    copies.retain(|n| d.cx.vars.contains_key(n));
    let shown = addressed(&d.body);
    if copies.iter().any(|n| n != root && shown.contains(n)) {
        return None;
    }
    let mut w = Walk {
        cx: &d.cx,
        root: root.to_string(),
        copies,
        shown,
        cursor: cursor.clone(),
        record: record.clone(),
        packets: 0,
        words: vec![],
        taken,
        out: vec![],
        labels: BTreeMap::new(),
        passed: BTreeMap::new(),
        constants,
        cut: BTreeMap::new(),
    };
    let (mut body, end) = w.body(&d.body, Some(State::default()))?;
    if let Some(mut end) = end {
        w.release(&mut end, &mut body, true)?;
        if !end.settled() {
            return None;
        }
    }
    if w.packets < 2 {
        return None;
    }
    let (words, cut, copies) = (w.words, w.cut, w.copies);
    d.body = body;
    d.locals.retain(|v| !copies.contains(&v.name));
    d.locals.insert(0, Var { ty: Ty::to(&record), name: cursor, init: None, storage: String::new() });
    d.locals.extend(words.into_iter().map(|name| Var { ty: Ty::of("s32"), name, init: None, storage: String::new() }));
    d.above.push(format!("typedef struct {{\n    u32 w0;\n    u32 w1;\n}} {record};\n"));
    let plain = finish(source, &d, &cut);
    let shown = addressed(&d.body);
    shared_tails(&mut d.body, &d.cx);
    packets_into_arms(&mut d.body, &d.cx, &shown);
    let settled = settled_values(&d, &shown);
    whole_words(&mut d.body, &d.cx, &shown, &settled);
    words_from_locals(&mut d.body, &d.cx, &shown);
    macro_words(&mut d.body, &d.cx);
    drop_unread(&mut d.body, &d.cx, &shown);
    let written = finish(source, &d, &cut);
    let mut all = if written == plain { vec![] } else { vec![written] };
    all.push(plain);
    Some(all)
}

fn finish(source: &[char], d: &Draft, cut: &BTreeMap<String, usize>) -> Text {
    let mut out: String = render(source, d).into_iter().collect();
    for (f, n) in cut {
        if let Some((_, close, commas)) = declaration(&out, f) {
            if let Some(from) = commas.get(n - 1) {
                out.replace_range(*from..close, "");
            }
        }
    }
    m2c_spelling(source, out).chars().collect()
}

/// `*(s32 *)(a + b)` as the draft has it, where the tree prints a space after the cast: 77 rules look for m2c's own spelling.
fn m2c_spelling(source: &[char], text: String) -> String {
    let before: String = source.iter().collect();
    ["s32", "u32", "s16", "u16", "s8", "u8", "f32"].iter().fold(text, |text, t| {
        let own = format!("*({t} *)(");
        if before.contains(&own) { text.replace(&format!("*({t} *) ("), &own) } else { text }
    })
}

trait PlaceOf {
    fn place_of(&self, e: &E) -> Option<String>;
}

impl PlaceOf for Cx {
    /// The local that `e` is, with a constant added.
    fn place_of(&self, e: &E) -> Option<String> {
        match &self.lin(e).t[..] {
            [(E::Id(n), 1)] if self.vars.contains_key(n) && !self.func_params.contains(n) => Some(n.clone()),
            _ => None,
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], _asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    packets(source, header, &name).into_iter().flatten().map(|t| (super::cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packet_cursor_blocks.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef signed int s32;\ntypedef unsigned int u32;\ntypedef signed short s16;\ntypedef unsigned short u16;\ntypedef signed char s8;\ntypedef unsigned char u8;\ntypedef float f32;\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr) ((s8 *) (expr) + (offset)))\n";

    /// The bodies of the children, with single spaces.
    fn bodies_of(above: &str, locals: &str, body: &str) -> Vec<String> {
        let text = |t: &str| t.chars().collect::<Text>();
        let source = format!("{above}void f(void **out, s32 a, s32 b, void *p) {{\n{locals}\n{body}\n}}\n");
        let found = variants(&text(&format!("{HEAD}{source}")), &text("f"), &[], &[]);
        found.into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    fn packet(a: &str, b: &str) -> String {
        format!("{{ Gfx *_g = gfx++; _g->w0 = {a}; _g->w1 = {b}; }}")
    }

    #[test]
    fn follows_the_cursor_into_arms_and_loops() {
        let found = bodies_of("", "void *v; void *t; void *u; s32 i;", "v = *out; M2C_FIELD(v, s32 *, 0) = 0xE7000000; t = v + 8; M2C_FIELD(v, s32 *, 4) = 0; if (a) { M2C_FIELD(t, s32 *, 0) = 0xFA000000; M2C_FIELD(t, s32 *, 4) = b; t += 8; } i = 0; do { M2C_FIELD(t, s32 *, 4) = i; u = t; t += 8; *(s32 *) u = 0xBF000000; i += 1; } while (i < b); *out = t;");
        assert!(!found.is_empty());
        for f in &found {
            assert!(f.contains(&packet("0xE7000000", "0")) && f.contains(&packet("0xFA000000", "b")) && f.contains(&packet("0xBF000000", "i")), "{f}");
            assert!(f.contains("*out = gfx;") && f.contains("i += 1;") && f.contains("while (i < b);"), "{f}");
        }
    }

    #[test]
    fn a_word_that_no_packet_has_leaves_the_function_alone() {
        // the second packet's second word is never stored
        assert!(bodies_of("", "void *v; void *t;", "v = *out; M2C_FIELD(v, s32 *, 0) = 0xE7000000; M2C_FIELD(v, s32 *, 4) = 0; t = v + 8; M2C_FIELD(t, s32 *, 0) = 0xFA000000; *out = t + 8; M2C_FIELD(p, s32 *, 0) = 1;").is_empty());
        // the arms leave the cursor in different packets of one half
        assert!(bodies_of("", "void *v;", "v = *out; if (a) { M2C_FIELD(v, s32 *, 0) = 0xE7000000; M2C_FIELD(v, s32 *, 4) = 0; v += 8; } else { v += 4; } M2C_FIELD(v, s32 *, 0) = 0xFA000000; M2C_FIELD(v, s32 *, 4) = b; *out = v + 8;").is_empty());
    }

    #[test]
    fn a_word_read_back_as_a_last_argument_goes() {
        let packets = "v = *out; M2C_FIELD(v, s32 *, 0) = 0xE7000000; M2C_FIELD(v, s32 *, 4) = 0; t = v + 8; M2C_FIELD(t, s32 *, 0) = 0x01020040; M2C_FIELD(t, void **, 4) = p; *out = t + 8;";
        let found = bodies_of("s32 flush(void *, s32, void *);\n", "void *v; void *t;", &format!("{packets} flush(p, a, M2C_FIELD(t, void **, 4));"));
        assert!(!found.is_empty() && found.iter().all(|f| f.contains("flush(p, a);")), "{found:?}");
        // the packet's argument itself is no word read back
        let found = bodies_of("s32 flush(void *, s32, void *);\n", "void *v; void *t;", &format!("{packets} flush(p, a, p);"));
        assert!(!found.is_empty() && found.iter().all(|f| f.contains("flush(p, a, p);")), "{found:?}");
    }

    const LOAD: &str = "v = *out; M2C_FIELD(v, s32 *, 0) = 0xE6000000; M2C_FIELD(v, s32 *, 4) = 0; w = M2C_FIELD(p, u16 *, 0); c = w >> 1; d = 0x800; if (c > 0) { d = c + 0x7FF; } l = w * M2C_FIELD(p, u16 *, 2) - 1; if (l >= 0x800) { l = 0x7FF; } if (c > 0) { r = (d / c) & 0xFFF; } else { r = d & 0xFFF; } M2C_FIELD(v, s32 *, 8) = 0xF3000000; M2C_FIELD(v, s32 *, 0xC) = ((l & 0xFFF) << 0xC) | 0x07000000 | r;";

    #[test]
    fn the_ladder_of_a_block_load_is_one_word() {
        let found = bodies_of("", "void *v; u16 w; s32 c; s32 d; s32 l; s32 r;", &format!("{LOAD} *out = v + 0x10;"));
        assert_eq!(found.len(), 2);
        assert!(found[0].contains("(1 > M2C_FIELD(p, u16 *, 0) * 4 / 8 ? 1 : M2C_FIELD(p, u16 *, 0) * 4 / 8)"), "{}", found[0]);
        assert!(!found[0].contains("0x800;") && !found[0].contains("if ("), "{}", found[0]);
        assert!(found[1].contains("if (l >= 0x800)"), "{}", found[1]);
    }

    #[test]
    fn what_the_next_turn_of_a_loop_reads_stays() {
        let found = bodies_of("", "void *v; void *s; u16 w; s32 c; s32 d; s32 l; s32 r; u8 k;", &format!("{LOAD} v += 0x10; s = p + 1; k = *(u8 *) p; do {{ a += k; k = *(u8 *) s; s += 1; }} while (k != 0); M2C_FIELD(p, s32 *, 4) = a; *out = v;"));
        assert!(found[0].contains("a += k; k = *(u8 *) s; s += 1; } while (k != 0);"), "{}", found[0]);
    }

    #[test]
    fn a_tile_word_has_one_choice_a_field() {
        let found = bodies_of("", "void *v; s32 m; s32 w;", "m = -(a != 0); v = *out; M2C_FIELD(v, s32 *, 0) = 0xE6000000; M2C_FIELD(v, s32 *, 4) = 0; if (M2C_FIELD(p, u16 *, 2) == 0x20) { w = (m & 0x40000) | 0x14000; } else { w = (m & 0x40000) | 0x18000; } if (b != 0) { w |= 0x100; } M2C_FIELD(v, s32 *, 8) = 0xF5100000; M2C_FIELD(v, s32 *, 0xC) = w; *out = v + 0x10;");
        assert!(found[0].contains("_g->w1 = (((a != 0 ? 1 : 0) & 3) << 0x12) | (((M2C_FIELD(p, u16 *, 2) == 0x20 ? 5 : 6) & 0xF) << 0xE) | (((b != 0 ? 1 : 0) & 3) << 8);"), "{}", found[0]);
    }

    #[test]
    fn a_rectangle_is_cut_at_zero_by_the_macro() {
        let corner = |x: &str| format!("(({x} * 4) & ((s32) ~(s16) ({x} * 4) >> 0x1F) & 0xFFC)");
        let start = |x: &str| format!("t = (s32) ({x} << 0x12) >> 0xD; ");
        let body = |last: &str| format!("v = *out; M2C_FIELD(v, s32 *, 0) = ({} << 0xC) | ({} | 0xE4000000); M2C_FIELD(v, s32 *, 4) = ({} << 0xC) | {}; if (a & 0x2000) {{ {} h = (t & -(t < 1)) * -0x10000; }} else {{ h = 0; }} if (b & {last}) {{ {} h |= -(t & -(t < 1)) & 0xFFFF; }} M2C_FIELD(v, s32 *, 8) = 0xB4000000; M2C_FIELD(v, s32 *, 0xC) = h; M2C_FIELD(v, s32 *, 0x10) = 0xB3000000; M2C_FIELD(v, s32 *, 0x14) = 0x04000400; *out = v + 0x18;", corner("x"), corner("y"), corner("a"), corner("b"), start("a"), start("b"));
        let found = bodies_of("extern s32 x;\nextern s32 y;\n", "void *v; s32 t; s32 h;", &body("0x20000000"));
        assert!(found[0].contains("_g->w0 = 0xE4000000 | (((u32) ((s16) (x << 2) > 0 ? (s16) (x << 2) : 0) & 0xFFF) << 0xC)"), "{}", found[0]);
        assert!(found[0].contains("(b << 2 < 0 ?") && found[0].contains("(s16) (a << 2) * 0x400"), "{}", found[0]);
        // a test of another bit is not the corner's sign
        let other = bodies_of("extern s32 x;\nextern s32 y;\n", "void *v; s32 t; s32 h;", &body("0x10000"));
        assert!(!other[0].contains("0x400)"), "{}", other[0]);
    }

    #[test]
    fn arms_that_choose_words_get_the_packets() {
        let load = LOAD.strip_prefix("v = *out;").unwrap();
        let found = bodies_of("", "void *v; s32 m; s32 n; u16 w; s32 c; s32 d; s32 l; s32 r;", &format!("v = *out; if (a) {{ m = 0xFCFFD3FF; n = 0xFFA4FE7F; }} else {{ m = 0xFCFFFFFF; n = 0xFFFCF279; }} M2C_FIELD(v, s32 *, 0) = m; M2C_FIELD(v, s32 *, 4) = n; v += 8; {load} *out = v + 0x10;"));
        assert!(found[0].contains(&format!("if (a) {{ {} }} else {{ {} }}", packet("0xFCFFD3FF", "0xFFA4FE7F"), packet("0xFCFFFFFF", "0xFFFCF279"))), "{}", found[0]);
        assert!(found[1].contains(&packet("m", "n")), "{}", found[1]);
    }

    #[test]
    fn a_float_passed_as_its_word_is_a_float_parameter() {
        let found = bodies_of("void g(void *, s32);\n", "void *v; f32 x;", "v = *out; x = M2C_FIELD(p, f32 *, 8); g(p, M2C_BITWISE(s32, x)); M2C_FIELD(v, s32 *, 0) = 0xE7000000; M2C_FIELD(v, s32 *, 4) = 0; M2C_FIELD(v, s32 *, 8) = 0xFA000000; M2C_FIELD(v, s32 *, 0xC) = b; *out = v + 0x10;");
        assert!(found[0].contains("void g(void *, f32);") && found[0].contains("g(p, x);"), "{}", found[0]);
    }
}
