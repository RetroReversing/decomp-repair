//! Rust-only repair: m2c's display-list words stored through copies of a cursor that lives in the frame, one block a
//! packet with a store of two words, jumped-to tails written out and packets both arms end with written once.
//!
//! ```text
//! s32 *sp10;  ... call(&sp10);                     typedef struct { s32 w0; s32 w1; } __Packet;
//! t = sp10;                                        { __Packet *__pkt = (__Packet *) sp10;
//! sp10 = t + 8;                                      sp10 = (s32 *) (__pkt + 1);
//! FIELD(t, s32 *, 0) = A;                            __pkt->w0 = A;
//! v = P;                                  ->         v = P;
//! if (c) { v = Q; }                                  if (c) { v = Q; }
//! FIELD(t, void **, 4) = v;                          __pkt->w1 = (s32) v; }
//! sp10 = (s8 *) t + 0x10;                          { __Packet *__pkt = (__Packet *) sp10; ..
//! FIELD(t, s32 *, 8) = B; ..                         __pkt->w0 = B; .. }
//! ```
//!
//! A cursor whose address is passed on is stored to its slot at every step, so the target has one store a packet and the
//! scheduler mixes the packets' words. Which packet a word belongs to is the sum of the steps along the copies. That
//! every word up to the last step is there exactly once is checked; else the function is left alone. The words are
//! members of a record: a plain `s32` store may alias the slot, and GCC then loads the cursor again.
//!
//! On a 307-instruction Nintendo 64 object drawer (KMC GCC 2.7.2 `-O2`) the draft is 10805, the packets with their tails
//! copied 6715, and with the three packets and the call that both arms of an `if` end with written once after it 1635,
//! from where `field_macro_member_access` reaches 0.
//!
//! A global cursor (`global_cursor_packets_across_arms`) read once into a copy and stored back at every step is the same
//! run, and goes on into both arms of an `if` when they store through the copy: the entry's whole packets are closed before
//! the `if`, a begun one is finished in each arm, and so are words stored after the join through a pointer the arms set.
//! Twelve packets of a 158-instruction screen fade hang on one read that way: 20 -> 0, which no order of the stores gives.
//!
//! A run may also start from a value loaded from a table and never stored to the cursor by itself (`t = T[i]; ..; G = t + 8;`).
//! The original has that store: flow.c drops it when the first packet's step follows it, so it is written next to it, after
//! everything else that stands between the words (one place earlier it leaves two more instructions).
//!
//! A cursor in a register (`interleaved_step_packets`) is stepped as `p = cur++; q = cur++;` with the words filled in later,
//! in the scheduler's order, and constants waiting in locals. The constants are put in the words and a second child sets the
//! flags between the packets after them. A sprite list drawer (SN GCC 2.8.1 `-O2 -mgas`): 650 -> 0 in one child. The second
//! word of a sync, 0 in every macro that makes one, may be missing.
//!
//! A JSON rule cannot say it: the offsets are sums along copies and no word may be left over. `joined_packet_tails` and
//! `goto_carrier_tail_packets` want a global cursor, `gbi_cursor_chain_packets` one in a register.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::{cs, goto_paths_written_out, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Text = Vec<char>;

const FAMILY: &str = "slot_cursor_packets";
const REGISTER: &str = "interleaved_step_packets";
const GLOBAL: &str = "global_cursor_packets_across_arms";
const RECORD: &str = "__Packet";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GLOBAL, REGISTER],
    needs: &["source", "name", "header"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub(super) fn sets(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// Everything a statement and the ones in it write by name.
pub(super) fn assigned(s: &S) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each_expr(std::slice::from_ref(s), &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) => {
            if let E::Id(n) = &**a {
                out.insert(n.clone());
            }
        }
        _ => {}
    });
    out
}

fn mentions(s: &S, names: &BTreeSet<String>) -> bool {
    let mut y = false;
    each_expr(std::slice::from_ref(s), &mut |e| y |= matches!(e, E::Id(n) if names.contains(n)));
    y
}

pub(super) fn effects(e: &E) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    y
}

pub(super) fn leaves(s: &S) -> bool {
    let mut y = false;
    each(std::slice::from_ref(s), &mut |x| y |= matches!(x, S::Goto(_) | S::Label(_) | S::Return(_) | S::Break | S::Continue | S::Case(_) | S::Default));
    y
}

struct Word {
    value: E,
    event: usize,
}

/// The packets written off one value of the cursor.
#[derive(Default)]
struct Run {
    copies: BTreeMap<String, i64>,
    at: i64,
    words: BTreeMap<i64, Word>,
    others: Vec<(usize, S)>,
    constants: BTreeMap<String, E>,
    events: usize,
    /// what the cursor starts from when the run is not written off the cursor's own value
    load: Option<E>,
}

struct Packets<'a> {
    unit: &'a Unit,
    cursor: &'a str,
    cursor_type: Ty,
    locals: BTreeMap<String, Ty>,
    /// m2c adds bytes to a pointer it could not type, and a later pass typed it: `t + 8` is one packet then
    bytes: bool,
    made: usize,
    copies: BTreeSet<String>,
    /// statements between the words that no word reads go after the packets
    late: bool,
}

impl Packets<'_> {
    fn typed(&self, e: &E) -> Option<Ty> {
        match e {
            E::Id(n) => self.locals.get(n).cloned(),
            E::Cast(t, _) => Some(t.clone()),
            E::Bin("+" | "-", a, _) => self.typed(a),
            _ => None,
        }
    }

    /// How far `e` is from the run's first word, in bytes.
    fn address(&self, run: &Run, e: &E) -> Option<i64> {
        match e {
            E::Id(n) if n == self.cursor => Some(run.at),
            E::Id(n) => run.copies.get(n).copied(),
            E::Cast(t, a) if t.ptr > 0 => self.address(run, a),
            E::Bin(op @ ("+" | "-"), a, k) => {
                let base = self.address(run, a)?;
                let k = fold(k, self.unit)?;
                let explicit = matches!(&**a, E::Cast(..));
                let step = if self.bytes && !explicit { 1 } else { self.typed(a)?.inner().and_then(|t| self.unit.size(&t)).unwrap_or(1).max(1) };
                Some(if *op == "+" { base + k * step } else { base - k * step })
            }
            _ => None,
        }
    }

    /// The place a store goes to, when it is one of the run's words.
    fn place(&self, run: &Run, e: &E) -> Option<i64> {
        match e {
            E::Un("*", p) => self.address(run, p),
            E::Index(p, k) => Some(self.address(run, p)? + fold(k, self.unit)? * self.unit.size(&self.typed(p)?.inner()?)?),
            E::Mem(p, m, true) => {
                let record = self.unit.record(&self.typed(p)?.inner()?)?;
                Some(self.address(run, p)? + record.members.iter().find(|x| x.name == *m)?.at)
            }
            _ => None,
        }
    }

    fn constant(&self, n: &str, v: &E) -> bool {
        self.locals.contains_key(n) && (matches!(v, E::Num(..)) || matches!(v, E::Un("&", a) if matches!(**a, E::Id(_))))
    }

    /// `cursor++` over a record of two words.
    fn steps(&self, v: &E) -> bool {
        let eight = || self.locals.get(self.cursor).and_then(|t| t.inner()).and_then(|t| self.unit.size(&t)) == Some(8);
        matches!(v, E::Post("++", a) if matches!(&**a, E::Id(n) if n == self.cursor)) && eight()
    }

    fn known(&self, run: &Run) -> BTreeSet<String> {
        run.copies.keys().cloned().chain([self.cursor.to_string()]).collect()
    }

    /// Takes a statement into the run; `Some(false)` when the run ends before it, `None` when it can't be read.
    fn take(&mut self, run: &mut Run, s: &S) -> Option<bool> {
        let event = run.events;
        if let Some((n, v)) = sets(s) {
            if self.steps(v) {
                self.copies.insert(n.to_string());
                run.copies.insert(n.to_string(), run.at);
                run.at += 8;
                return Some(true);
            }
            if let Some(at) = self.address(run, v) {
                if n == self.cursor {
                    if at < 0 {
                        return Some(false);
                    }
                    run.at = at;
                } else if !self.locals.contains_key(n) {
                    return Some(false);
                } else {
                    self.copies.insert(n.to_string());
                    run.copies.insert(n.to_string(), at);
                }
                return Some(true);
            }
            if n == self.cursor {
                return Some(false);
            }
        }
        let known = self.known(run);
        if let S::Expr(E::Asg("=", a, v)) = s {
            if let Some(at) = self.place(run, a) {
                let mut value = (**v).clone();
                for (n, by) in &run.constants {
                    value = subst(value, n, by);
                }
                if at < 0 || at % 4 != 0 || known.iter().any(|n| uses(&value, n)) || run.words.insert(at, Word { value, event }).is_some() {
                    return None;
                }
                run.events += 1;
                return Some(true);
            }
        }
        if mentions(s, &known) || leaves(s) {
            return Some(false);
        }
        // a call may go on with the cursor through its address
        let mut calls = false;
        each_expr(std::slice::from_ref(s), &mut |e| calls |= matches!(e, E::Call(..)));
        if calls {
            return Some(false);
        }
        for n in assigned(s) {
            run.copies.remove(&n);
            run.constants.remove(&n);
        }
        if let Some((n, v)) = sets(s) {
            if self.constant(n, v) {
                run.constants.insert(n.to_string(), v.clone());
            }
        }
        run.others.push((event, s.clone()));
        run.events += 1;
        Some(true)
    }

    fn block(&mut self, inside: Vec<S>) -> S {
        self.made += 1;
        let packet = Ty::to(RECORD);
        let first = Var { name: "__pkt".into(), ty: packet.clone(), init: Some(cast(packet, id(self.cursor))), storage: String::new() };
        let step = asg(id(self.cursor), E::Cast(self.cursor_type.clone(), Box::new(bin("+", id("__pkt"), num(1)))));
        S::Block([vec![S::Decl(vec![first]), step], inside].concat())
    }

    /// The run's packets in order, with the statements between their words where they stood.
    fn close(&mut self, mut run: Run, out: &mut Vec<S>) -> Option<()> {
        let count = run.at / 8;
        // the second word of a sync is 0 in every macro that makes one; a draft that lost its store has the first only
        for p in 0..count {
            let sync = run.words.get(&(p * 8)).filter(|w| matches!(w.value, E::Num(v, _) if matches!((v as u32) >> 24, 0xE6..=0xE9))).map(|w| w.event);
            if let (Some(event), false) = (sync, run.words.contains_key(&(p * 8 + 4))) {
                run.words.insert(p * 8 + 4, Word { value: num(0), event });
            }
        }
        if run.at % 8 != 0 || run.at < 0 || run.words.len() as i64 != count * 2 || !(0..count * 2).all(|k| run.words.contains_key(&(k * 4))) {
            return None;
        }
        if let Some(from) = &run.load {
            // the store of the loaded cursor stands next to the first packet's step, where flow.c drops it
            for (event, s) in &run.others {
                let written = assigned(s);
                let named = matches!(s, S::Expr(E::Asg(_, a, _)) if matches!(**a, E::Id(_)));
                let read = |e: &E| written.iter().any(|n| uses(e, n));
                if !named || read(from) || run.words.values().any(|w| w.event < *event && read(&w.value)) {
                    return None;
                }
            }
            out.extend(run.others.drain(..).map(|(_, s)| s));
            out.push(asg(id(self.cursor), E::Cast(self.cursor_type.clone(), Box::new(from.clone()))));
        }
        let pair = |p: i64| (&run.words[&(p * 8)], &run.words[&(p * 8 + 4)]);
        let store = |member: &str, w: &Word| {
            let plain = matches!(w.value, E::Num(..) | E::Cast(Ty { ptr: 0, .. }, _)) || member == "w0";
            let value = if plain { w.value.clone() } else { cast(Ty::of("s32"), w.value.clone()) };
            asg(E::Mem(Box::new(id("__pkt")), member.into(), true), value)
        };
        // each other statement goes before the first packet that is not whole yet
        let mut ahead: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for (k, (event, s)) in run.others.iter().enumerate() {
            let written = assigned(s);
            let free = self.late && sets(s).is_some_and(|(n, v)| self.locals.contains_key(n) && !effects(v)) && !run.words.values().any(|w| written.iter().any(|n| uses(&w.value, n)));
            let slot = if free { count } else { (0..count).find(|&p| pair(p).0.event.max(pair(p).1.event) > *event).unwrap_or(count) };
            for p in slot..count {
                for w in [pair(p).0, pair(p).1] {
                    // a word stored before the statement but written after it now must not read what it sets
                    if w.event < *event && p > slot && written.iter().any(|n| uses(&w.value, n)) {
                        return None;
                    }
                }
            }
            ahead.entry(slot).or_default().push(k);
        }
        for p in 0..=count {
            let mine = ahead.remove(&p).unwrap_or_default();
            if p == count {
                out.extend(mine.into_iter().map(|k| run.others[k].1.clone()));
                break;
            }
            let (a, b) = pair(p);
            let first = a.event.min(b.event);
            out.extend(mine.iter().filter(|&&k| run.others[k].0 < first).map(|&k| run.others[k].1.clone()));
            let inside: Vec<S> = mine.iter().filter(|&&k| run.others[k].0 > first).map(|&k| run.others[k].1.clone()).collect();
            let (w0, w1) = (store("w0", a), store("w1", b));
            let stores = if inside.is_empty() || a.event < b.event { [vec![w0], inside, vec![w1]].concat() } else { [vec![w1], inside, vec![w0]].concat() };
            out.push(self.block(stores));
        }
        Some(())
    }

    /// `cur[-2] = a; cur[-1] = b;`: the packet before the cursor written anew, as a step back and a packet.
    fn rewound(&self, body: &mut Vec<S>) {
        for s in body.iter_mut() {
            // `cur += 8;` is a step like the others
            if let S::Expr(E::Asg("+=", n, k)) = s {
                if matches!(&**n, E::Id(n) if n == self.cursor) {
                    *s = asg(id(self.cursor), bin("+", id(self.cursor), (**k).clone()));
                }
            }
            for b in bodies_mut(s) {
                self.rewound(b);
            }
        }
        let own = BTreeSet::from([self.cursor.to_string()]);
        let from = Run::default();
        let word = |s: &S| match s {
            S::Expr(E::Asg("=", a, v)) if !uses(v, self.cursor) => self.place(&from, a),
            _ => None,
        };
        let Some(first) = body.iter().position(|s| matches!(word(s), Some(-8 | -4))) else { return };
        let Some(n) = body[first + 1..].iter().position(|s| mentions(s, &own) || leaves(s) || !matches!(s, S::Expr(_))) else { return };
        let last = first + 1 + n;
        let (Some(a), Some(b)) = (word(&body[first]), word(&body[last])) else { return };
        if (a, b) != (-8, -4) && (a, b) != (-4, -8) {
            return;
        }
        let by = |op, k| asg(id(self.cursor), E::Cast(self.cursor_type.clone(), Box::new(bin(op, cast(Ty::to("s8"), id(self.cursor)), num(k)))));
        for (k, at) in [(first, a + 8), (last, b + 8)] {
            if let S::Expr(E::Asg(_, place, _)) = &mut body[k] {
                **place = un("*", cast(Ty::to("s32"), bin("+", cast(Ty::to("s8"), id(self.cursor)), num(at))));
            }
        }
        body.insert(last + 1, by("+", 8));
        body.insert(first, by("-", 8));
    }

    fn list(&mut self, body: &[S]) -> Option<Vec<S>> {
        self.list_from(body, None)
    }

    /// `body` after the packets of a run whose copies its words may still go through.
    fn list_from(&mut self, body: &[S], mut open: Option<Run>) -> Option<Vec<S>> {
        let mut out = vec![];
        // the constants that locals hold where a run may start
        let mut held: BTreeMap<String, E> = open.as_ref().map(|r| r.constants.clone()).unwrap_or_default();
        let mut rest: VecDeque<S> = body.to_vec().into();
        while let Some(s) = rest.pop_front() {
            // `G = t;` of a copy that is where the cursor is now keeps the cursor
            let kept = match (&open, &s) {
                (Some(run), S::Expr(E::Asg("=", a, v))) if self.place(run, a).is_none() => match (sets(&s), &**v) {
                    (Some((n, _)), _) if n == self.cursor || self.locals.contains_key(n) => None,
                    (_, E::Id(n)) if run.copies.get(n) == Some(&run.at) && !run.copies.keys().any(|n| uses(a, n)) => Some(asg((**a).clone(), id(self.cursor))),
                    _ => None,
                },
                _ => None,
            };
            let s = &kept.unwrap_or(s);
            if let Some(run) = &open {
                held = run.constants.clone();
            }
            // the arms of an `if` go on from the packets before it
            let goes_on = matches!((&open, s), (Some(run), S::If(c, ..)) if mentions(s, &run.copies.keys().cloned().collect()) && !run.copies.keys().any(|n| uses(c, n)));
            if goes_on {
                let mut run = open.take()?;
                // a packet with one word stored so far goes into the arms, which store the other
                let whole = (0..run.at / 8).find(|p| !(run.words.contains_key(&(p * 8)) && run.words.contains_key(&(p * 8 + 4)))).unwrap_or(run.at / 8) * 8;
                let begun: BTreeMap<i64, Word> = run.words.split_off(&whole);
                let set_later = |w: &Word| run.others.iter().any(|(event, s)| *event > w.event && assigned(s).iter().any(|n| uses(&w.value, n)));
                if begun.values().any(set_later) {
                    return None;
                }
                let begun: Vec<(i64, E)> = begun.into_iter().map(|(at, w)| (at - whole, w.value)).collect();
                let ahead = run.at - whole;
                run.at = whole;
                let copies: BTreeMap<String, i64> = run.copies.iter().map(|(n, at)| (n.clone(), at - whole)).collect();
                let constants = run.constants.clone();
                self.close(run, &mut out)?;
                let mut s = s.clone();
                // a word stored after the join belongs to a packet that each arm began
                let names: BTreeSet<String> = copies.keys().cloned().collect();
                let plain = rest.iter().take_while(|s| matches!(s, S::Expr(e) if !matches!(e, E::Call(..))) && !sets(s).is_some_and(|(n, _)| names.contains(n))).count();
                if let Some(last) = rest.iter().take(plain).rposition(|s| mentions(s, &names)) {
                    let after: Vec<S> = rest.drain(..=last).collect();
                    bodies_mut(&mut s).into_iter().for_each(|b| b.extend(after.iter().cloned()));
                }
                for b in bodies_mut(&mut s) {
                    let words = begun.iter().map(|(at, value)| (*at, Word { value: value.clone(), event: 0 })).collect();
                    let next = Run { copies: copies.clone(), constants: constants.clone(), at: ahead, words, others: vec![], events: 1, load: None };
                    *b = self.list_from(&std::mem::take(b), Some(next))?;
                }
                out.push(s);
                continue;
            }
            for again in [false, true] {
                if let Some(mut run) = open.take() {
                    if self.take(&mut run, s)? {
                        open = Some(run);
                        break;
                    }
                    self.close(run, &mut out)?;
                }
                // a copy of the cursor or a step starts a run; a word stored through the cursor itself does too
                let mut fresh = Run { constants: held.clone(), ..Run::default() };
                // `t = TABLE[i];` with the words through it and then `cursor = t + 8;`
                let loaded = sets(s).filter(|(n, v)| self.locals.get(*n).is_some_and(|t| t.is_ptr()) && *n != self.cursor && !effects(v) && !matches!(v, E::Num(..))).filter(|(n, _)| {
                    let own = BTreeSet::from([self.cursor.to_string()]);
                    let probe = Run { copies: BTreeMap::from([(n.to_string(), 0)]), ..Run::default() };
                    let steps = |s: &S| sets(s).is_some_and(|(c, v)| c == self.cursor && self.address(&probe, v).is_some_and(|at| at >= 8));
                    let before = rest.iter().take_while(|s| matches!(s, S::Expr(e) if !matches!(e, E::Call(..))) && !mentions(s, &own) && sets(s).is_none_or(|(m, _)| m != *n)).count();
                    rest.get(before).is_some_and(steps)
                });
                if let (Some((n, v)), false, true) = (loaded, again, !self.address(&fresh, sets(s).map_or(&E::Num(0, String::new()), |x| x.1)).is_some()) {
                    fresh.copies.insert(n.to_string(), 0);
                    fresh.load = Some(v.clone());
                    self.copies.insert(n.to_string());
                    open = Some(fresh);
                    break;
                }
                let starts = match s {
                    S::Expr(E::Asg("=", a, v)) => match &**a {
                        E::Id(n) => (n == self.cursor || self.locals.contains_key(n)) && self.address(&fresh, v).is_some_and(|at| at >= 0) || self.steps(v),
                        a => self.place(&fresh, a).is_some(),
                    },
                    _ => false,
                };
                if starts && !again {
                    if self.late {
                        // a flag set just before the packets as well
                        for at in (out.len().saturating_sub(8)..out.len()).rev() {
                            let flag = sets(&out[at]).filter(|(n, v)| self.locals.contains_key(*n) && matches!(v, E::Num(..))).map(|(n, _)| BTreeSet::from([n.to_string()]));
                            if flag.is_some_and(|n| !out[at + 1..].iter().any(|s| mentions(s, &n))) {
                                fresh.others.insert(0, (0, out.remove(at)));
                            }
                        }
                        fresh.events = usize::from(!fresh.others.is_empty());
                    }
                    if !self.take(&mut fresh, s)? {
                        return None;
                    }
                    open = Some(fresh);
                    break;
                }
                for n in assigned(s) {
                    held.remove(&n);
                }
                let one = match s {
                    S::Do(b, E::Num(0, _)) if b.len() == 1 => &b[0],
                    s => s,
                };
                if let Some((n, v)) = sets(one).filter(|(n, v)| self.constant(n, v)) {
                    held.insert(n.to_string(), v.clone());
                }
                let mut s = s.clone();
                for b in bodies_mut(&mut s) {
                    *b = self.list(&std::mem::take(b))?;
                }
                out.push(s);
                break;
            }
        }
        if let Some(run) = open {
            self.close(run, &mut out)?;
        }
        Some(out)
    }
}

/// The pointers that every way through `arm` sets from the cursor.
fn begun(arm: &[S], cursor: &str) -> BTreeSet<String> {
    let from = |v: &E| match v {
        E::Post("++", c) => matches!(&**c, E::Id(n) if n == cursor),
        E::Cast(_, c) => matches!(&**c, E::Id(n) if n == cursor),
        E::Id(n) => n == cursor,
        _ => false,
    };
    let mut out = BTreeSet::new();
    for s in arm {
        match s {
            S::If(_, a, b) => out.extend(begun(a, cursor).intersection(&begun(b, cursor)).cloned()),
            s => out.extend(sets(s).filter(|(_, v)| from(v)).map(|(n, _)| n.to_string())),
        }
    }
    out
}

/// Words stored after an `if` through pointers that all its arms took from the cursor, stored in each arm.
fn sunk(body: &mut Vec<S>, cursor: &str) {
    let mut out: Vec<S> = vec![];
    let mut rest: VecDeque<S> = std::mem::take(body).into();
    while let Some(mut s) = rest.pop_front() {
        // a fence round steps of the cursor
        if let S::Do(b, E::Num(0, _)) = &s {
            let mut inside = false;
            each_expr(b, &mut |e| inside |= matches!(e, E::Post("++", c) if matches!(&**c, E::Id(n) if n == cursor)));
            if inside && !b.iter().any(|s| leaves(s) || matches!(s, S::Decl(_))) {
                for s in b.clone().into_iter().rev() {
                    rest.push_front(s);
                }
                continue;
            }
        }
        if let S::If(_, a, b) = &mut s {
            let both: BTreeSet<String> = begun(a, cursor).intersection(&begun(b, cursor)).cloned().collect();
            let plain: Vec<S> = rest.iter().take_while(|s| matches!(s, S::Expr(e) if !matches!(e, E::Call(..))) && !sets(s).is_some_and(|(n, _)| both.contains(n))).cloned().collect();
            if plain.iter().any(|s| mentions(s, &both)) {
                // what the statements that move take from the cursor themselves goes with them
                let first = plain.iter().rposition(|s| mentions(s, &both)).unwrap_or(0);
                let all: BTreeSet<String> = both.union(&begun(&plain[..first], cursor)).cloned().collect();
                let last = plain.iter().rposition(|s| mentions(s, &all)).unwrap_or(first);
                for t in rest.drain(..=last) {
                    a.push(t.clone());
                    b.push(t);
                }
            }
        }
        for b in bodies_mut(&mut s) {
            sunk(b, cursor);
        }
        out.push(s);
    }
    *body = out;
}

fn is_packet(s: &S) -> bool {
    matches!(s, S::Block(b) if matches!(b.first(), Some(S::Decl(v)) if v.len() == 1 && v[0].name == "__pkt"))
}

/// The packets, and calls after them, that both arms of an `if` end with, once after it.
pub(super) fn shared_ends(body: &mut Vec<S>, moved: &mut usize) {
    let mut out = vec![];
    for mut s in std::mem::take(body) {
        for b in bodies_mut(&mut s) {
            shared_ends(b, moved);
        }
        let mut after = vec![];
        if let S::If(_, a, b) = &mut s {
            let same = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y && (is_packet(x) || matches!(x, S::Expr(_)))).count().min(a.len().max(1) - 1).min(b.len().max(1) - 1);
            if a[a.len() - same..].iter().any(is_packet) {
                after = a.split_off(a.len() - same);
                b.truncate(b.len() - same);
                *moved += 1;
            }
        }
        out.push(s);
        out.extend(after);
    }
    *body = out;
}

/// Settings of locals nothing reads any more, and their declarations, dropped.
pub(super) fn unread(body: &mut Vec<S>, names: &BTreeSet<String>) {
    let mut read = BTreeSet::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            read.insert(n.clone());
        }
    });
    fn written(body: &[S], counts: &mut BTreeMap<String, usize>) {
        each(body, &mut |s| {
            if let Some((n, v)) = sets(s) {
                if !effects(v) {
                    *counts.entry(n.to_string()).or_default() += 1;
                }
            }
        });
    }
    let (mut stores, mut all) = (BTreeMap::new(), BTreeMap::new());
    written(body, &mut stores);
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *all.entry(n.clone()).or_insert(0usize) += 1;
        }
    });
    let dead: BTreeSet<String> = names.iter().filter(|n| all.get(*n).copied().unwrap_or(0) == stores.get(*n).copied().unwrap_or(0)).cloned().collect();
    fn drop_dead(body: &mut Vec<S>, dead: &BTreeSet<String>) {
        body.retain(|s| !sets(s).is_some_and(|(n, _)| dead.contains(n)));
        for s in body.iter_mut() {
            if let S::Decl(v) = s {
                v.retain(|v| !dead.contains(&v.name));
            }
            for b in bodies_mut(s) {
                drop_dead(b, dead);
            }
        }
        body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()) && !matches!(s, S::Do(b, E::Num(0, _)) if b.is_empty()));
    }
    drop_dead(body, &dead);
}

/// `*(T *) ((s8 *) p + K)` in m2c's spelling, which other repairs read.
pub(super) fn as_fields(body: &mut Vec<S>, text: &str) {
    if !text.contains("define M2C_FIELD") {
        return;
    }
    fn one(e: E) -> E {
        let e = map_kids(e, &mut one);
        if let E::Un("*", p) = &e {
            if let E::Cast(t, a) = &**p {
                if let E::Bin("+", b, k) = &**a {
                    if let E::Cast(c, b) = &**b {
                        if *c == Ty::to("s8") {
                            return E::Id(format!("M2C_FIELD({}, {}, {})", show(b), t.declare("").trim(), show(k)));
                        }
                    }
                }
            }
        }
        e
    }
    map_body(body, &mut one);
}

fn written(source: &[char], func: &Func, opening: usize, body: &[S]) -> Text {
    let mut t: String = source[..func.start].iter().collect();
    t.push_str(&format!("typedef struct {{ s32 w0; s32 w1; }} {RECORD};\n"));
    t.extend(&source[func.start..opening]);
    t.push_str("{\n");
    let declared = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    print(&body[..declared], 1, &mut t);
    if declared > 0 {
        t.push('\n');
    }
    print(&body[declared..], 1, &mut t);
    t.push('}');
    t.extend(&source[func.end..]);
    cs(&t)
}

fn packets(source: &[char], name: &str, header: &[char], out: &mut Vec<(Text, Text)>) -> Option<()> {
    let part = view(source, &cs(name))?;
    let (unit, func) = read(source, header, name)?;
    let mut locals: BTreeMap<String, Ty> = BTreeMap::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            locals.extend(v.iter().map(|v| (v.name.clone(), v.ty.clone())));
        }
    });
    let mut passed = BTreeSet::new();
    each_expr(&func.body, &mut |e| {
        if let E::Un("&", a) = e {
            if let E::Id(n) = &**a {
                passed.insert(n.clone());
            }
        }
    });
    // a cursor in the frame, or a global that the function moves
    let mut cursors: Vec<(String, Ty, &str)> = locals.iter().filter(|(n, t)| t.is_ptr() && passed.contains(*n)).map(|(n, t)| (n.clone(), t.clone(), FAMILY)).collect();
    let mut stepped: Vec<String> = vec![];
    each_expr(&func.body, &mut |e| {
        if let E::Asg("=", a, _) = e {
            if let E::Id(n) = &**a {
                if !locals.contains_key(n) && !func.params.iter().any(|p| p.name == *n) && !stepped.contains(n) {
                    stepped.push(n.clone());
                }
            }
        }
    });
    cursors.extend(stepped.into_iter().filter_map(|n| {
        let ty = unit.globals.get(&n).or_else(|| unit.given.get(&n)).filter(|t| t.is_ptr())?.clone();
        Some((n, ty, GLOBAL))
    }));
    // or a local in a register, `p = cursor++` a packet
    let mut posted: Vec<String> = vec![];
    each_expr(&func.body, &mut |e| {
        if let E::Asg("=", _, v) = e {
            if let E::Post("++", a) = &**v {
                if let E::Id(n) = &**a {
                    if !posted.contains(n) {
                        posted.push(n.clone());
                    }
                }
            }
        }
    });
    cursors.extend(posted.into_iter().filter(|n| !passed.contains(n)).filter_map(|n| Some((n.clone(), locals.get(&n).filter(|t| t.is_ptr())?.clone(), REGISTER))));
    for (cursor, ty, family, late) in cursors.iter().flat_map(|(c, t, f)| [false, true].map(|late| (c, t, f, late))) {
        let read = [true, false].into_iter().find_map(|bytes| {
            let mut sunken = func.body.clone();
            sunk(&mut sunken, cursor);
            let mut known = locals.clone();
            known.insert(cursor.clone(), ty.clone());
            let mut p = Packets { unit: &unit, cursor, cursor_type: ty.clone(), locals: known, bytes, made: 0, copies: BTreeSet::new(), late };
            p.rewound(&mut sunken);
            let body = p.list(&sunken)?;
            (p.made > 1).then_some((body, p.copies))
        });
        let Some((mut body, copies)) = read else { continue };
        unread(&mut body, &locals.keys().filter(|n| *n != cursor).cloned().collect());
        // a copy of the cursor that is still read had another use
        let mut left = false;
        each_expr(&body, &mut |e| left |= matches!(e, E::Id(n) if copies.contains(n)));
        if left {
            continue;
        }
        as_fields(&mut body, &source.iter().collect::<String>());
        let mut once = body.clone();
        let mut moved = 0;
        shared_ends(&mut once, &mut moved);
        for body in [&once, &body].into_iter().skip(usize::from(moved == 0)) {
            let child = (cs(family), written(source, &func, part.opening, body));
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    Some(())
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    let text: String = source.iter().collect();
    // a word that starts with a command's byte
    let command = |w: &str| w.len() >= 8 && w.as_bytes()[..8].iter().all(u8::is_ascii_hexdigit) && matches!(w.as_bytes()[0], b'B' | b'D' | b'E' | b'F' | b'0');
    if !text.split("0x").skip(1).any(command) || text.contains(RECORD) {
        return vec![];
    }
    let mut out = vec![];
    if text.contains("goto ") {
        for (_, paths) in goto_paths_written_out::variants(source, name).unwrap_or_default().into_iter().take(3) {
            packets(&paths, &n, header, &mut out);
        }
    } else {
        packets(source, &n, header, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_cursor_packets.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(body: &str) -> Vec<String> {
        let source = format!("extern s32 A;\nextern s32 B;\nvoid g(void *);\nvoid f(s32 **out, s32 c) {{\n    s32 *sp10;\n    s32 *t;\n    s32 *u;\n    s32 *v;\n    void *p;\n{body}    g(&sp10);\n    *out = sp10;\n}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_once("\n\n").map_or(String::new(), |x| x.1.split_whitespace().collect::<Vec<_>>().join(" "))).collect()
    }
    const NEW: &str = "{ __Packet *__pkt = (__Packet *) sp10; sp10 = (s32 *) (__pkt + 1); ";

    #[test]
    fn words_go_to_their_packets_by_the_sum_of_the_steps() {
        let found = texts("    sp10 = *out;\n    t = sp10;\n    sp10 = t + 8;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n    u = (s8 *) t + 0x10;\n    *(s32 *)((s8 *) t + 4) = 0;\n    *(s32 *)((s8 *) u + 4) = 7;\n    *(s32 *)((s8 *) t + 8) = 0xFB000000;\n    p = &A;\n    if (c) {\n        p = &B;\n    }\n    *(void **)((s8 *) t + 0xC) = p;\n    sp10 = u;\n    sp10 = u + 8;\n    *(s32 *)((s8 *) t + 0x10) = 0x06000000;\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].contains(&format!("sp10 = *out; {NEW}__pkt->w0 = 0xE7000000; __pkt->w1 = 0; }} {NEW}__pkt->w0 = 0xFB000000; p = &A; if (c) {{ p = &B; }} __pkt->w1 = (s32) p; }} {NEW}__pkt->w0 = 0x06000000; __pkt->w1 = 7; }} g(&sp10);")), "{}", found[0]);
    }

    #[test]
    fn copies_the_tail_and_writes_equal_ends_once() {
        let found = texts("    sp10 = *out;\n    if (c == 1) {\n        t = sp10;\n        sp10 = t + 8;\n        p = &A;\n        goto tail;\n    }\n    if (c == 2) {\n        t = sp10;\n        sp10 = t + 8;\n        p = &B;\ntail:\n        *(s32 *)((s8 *) t + 0) = 0x06000000;\n        *(void **)((s8 *) t + 4) = p;\n    } else {\n        if (c == 3) {\n            c = 1;\n            u = sp10;\n            sp10 = u + 8;\n            *(s32 *)((s8 *) u + 0) = 0xE7000000;\n            *(s32 *)((s8 *) u + 4) = 0;\n        } else {\n            c = 2;\n            v = sp10;\n            sp10 = v + 8;\n            *(s32 *)((s8 *) v + 0) = 0xE7000000;\n            *(s32 *)((s8 *) v + 4) = 0;\n        }\n    }\n");
        assert!(found.len() >= 2);
        assert!(found[0].contains("w1 = (s32) &A;") && found[0].contains("w1 = (s32) &B;"), "{}", found[0]);
        assert_eq!(found[0].matches("0xE7000000").count(), 1);
        assert_eq!(found[1].matches("0xE7000000").count(), 2);
    }

    #[test]
    fn a_step_in_place_counts_and_a_global_keeps_the_cursor_not_its_copy() {
        let found = squeezed("extern void *G;\nextern void *H;\nvoid f(s32 a) {\n    void *t;\n    void *u;\n    *(s32 *) ((s8 *) G + 0) = a;\n    *(s32 *) ((s8 *) G + 4) = 0xF1000000;\n    G += 8;\n    t = G;\n    u = t + 8;\n    G = u;\n    *(s32 *) ((s8 *) t + 0) = 0xE7000000;\n    *(s32 *) ((s8 *) t + 4) = 0;\n    H = u;\n}\n");
        assert!(found.iter().any(|(_, t)| t.contains("__pkt->w0 = a; __pkt->w1 = 0xF1000000; }") && t.ends_with("__pkt->w0 = 0xE7000000; __pkt->w1 = 0; } H = G; }")), "{found:?}");
    }

    #[test]
    fn the_packet_before_the_cursor_written_anew_is_a_step_back() {
        let two = "    sp10 = *out;\n    t = sp10;\n    sp10 = t + 8;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n    *(s32 *)((s8 *) t + 4) = 0;\n    if (c) {\n        *(s32 *)((s8 *) sp10 - 8) = c | 0xF2000000;\n        c = c * 2;\n        *(s32 *)((s8 *) sp10 - 4) = c;\n    }\n    g(0);\n    u = sp10;\n    sp10 = u + 8;\n    *(s32 *)((s8 *) u + 0) = 0xE6000000;\n    *(s32 *)((s8 *) u + 4) = 0;\n";
        let found = texts(two);
        assert!(found.iter().any(|t| t.contains(&format!("if (c) {{ sp10 = (s32 *) ((s8 *) sp10 - 8); {NEW}__pkt->w0 = c | 0xF2000000; c = c * 2; __pkt->w1 = (s32) c; }} }} g(0);"))), "{found:?}");
        // one word of it alone is no packet
        assert!(texts(&two.replace("        *(s32 *)((s8 *) sp10 - 4) = c;\n", "")).is_empty());
    }

    #[test]
    fn a_missing_word_or_a_copy_used_elsewhere_declines() {
        assert!(texts("    sp10 = *out;\n    t = sp10;\n    sp10 = t + 8;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n").is_empty());
        assert!(texts("    sp10 = *out;\n    t = sp10;\n    sp10 = t + 0x10;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n    *(s32 *)((s8 *) t + 4) = 0;\n    *(s32 *)((s8 *) t + 8) = 0xE7000000;\n    *(s32 *)((s8 *) t + 0xC) = 0;\n    g(t);\n").is_empty());
    }

    const RUN: &str = "extern void *G;\nvoid f(s32 a, s32 b) {\n    void *t;\n    s32 v;\n    t = G;\n    G = t + 8;\n    *(s32 *) ((s8 *) t + 0) = 0xE7000000;\n    *(s32 *) ((s8 *) t + 4) = 0;\n    G = t + 0x10;\n    *(s32 *) ((s8 *) t + 8) = 0xFA000000;\n    if (a) {\n        v = b;\n        *(s32 *) ((s8 *) t + 0xC) = 1;\n    } else {\n        v = 2;\n        *(s32 *) ((s8 *) t + 0xC) = 3;\n    }\n    G = t + 0x18;\n    *(s32 *) ((s8 *) t + 0x14) = v;\n    *(s32 *) ((s8 *) t + 0x10) = 0xF7000000;\n}\n";

    fn squeezed(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))).collect()
    }

    #[test]
    fn a_global_cursors_run_goes_on_into_both_arms() {
        let found = squeezed(RUN);
        assert_eq!(found[0].0, GLOBAL);
        let body = &found[0].1;
        assert!(!body.contains(" t = ") && !body.contains(" t +"), "{body}");
        // the packet begun before the `if` is whole in each arm, and so is the one stored after it
        let (before, arms) = body.split_once("if (a)").unwrap();
        assert_eq!(before.matches("__pkt->w0").count(), 1);
        let (one, other) = arms.split_once("else").unwrap();
        assert!(one.contains("__pkt->w0 = 0xFA000000; v = b; __pkt->w1 = 1; }") && one.contains("__pkt->w0 = 0xF7000000;"), "{one}");
        assert!(other.contains("__pkt->w0 = 0xFA000000; v = 2; __pkt->w1 = 3; }") && other.contains("__pkt->w0 = 0xF7000000; __pkt->w1 = 2; }"), "{other}");
        // a word that is never stored
        assert!(squeezed(&RUN.replace("    *(s32 *) ((s8 *) t + 0x14) = v;\n", "")).is_empty());
    }

    #[test]
    fn interleaved_pointers_become_a_packet_each() {
        let found = squeezed("typedef struct { u32 w0; u32 w1; } Cmd;\nvoid f(Cmd *dl, s32 a) {\n    Cmd *c;\n    Cmd *p;\n    Cmd *q;\n    s32 on;\n    c = g(a);\n    on = 0;\n    p = c++;\n    q = c++;\n    p->w0 = 0xE7000000;\n    q->w0 = 0xFA000000;\n    q->w1 = a;\n    h(c, on);\n}\n");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, REGISTER);
        let packets = "{ __Packet *__pkt = (__Packet *) c; c = (Cmd *) (__pkt + 1); __pkt->w0 = 0xE7000000; __pkt->w1 = 0; } { __Packet *__pkt = (__Packet *) c; c = (Cmd *) (__pkt + 1); __pkt->w0 = 0xFA000000; __pkt->w1 = (s32) a; }";
        assert!(found[0].1.contains(&format!("c = g(a); on = 0; {packets} h(c, on);")), "{}", found[0].1);
        assert!(found[1].1.contains(&format!("c = g(a); {packets} on = 0; h(c, on);")), "{}", found[1].1);
    }

    #[test]
    fn a_cursor_loaded_from_a_table_is_set_next_to_the_first_packet() {
        let source = "extern void *G;\nextern s32 *T;\nextern s32 X;\nvoid f(s32 a) {\n    void *t;\n    t = T[a];\n    *(s32 *) ((s8 *) t + 0) = 0xE1000000;\n    X = 0;\n    G = t + 8;\n    G = t + 0x10;\n    *(s32 *) ((s8 *) t + 4) = a;\n    *(s32 *) ((s8 *) t + 8) = 0xE7000000;\n    *(s32 *) ((s8 *) t + 0xC) = 0;\n}\n";
        let found = squeezed(source);
        assert!(found[0].1.contains("{ X = 0; G = (void *) T[a]; { __Packet *__pkt = (__Packet *) G; G = (void *) (__pkt + 1); __pkt->w0 = 0xE1000000; __pkt->w1 = (s32) a; }"), "{}", found[0].1);
        // the word reads what the statement that would go first sets
        assert!(squeezed(&source.replace("t + 0) = 0xE1000000", "t + 0) = X")).is_empty());
    }
}
