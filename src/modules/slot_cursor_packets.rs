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
//! A JSON rule cannot say it: the offsets are sums along copies and no word may be left over. `joined_packet_tails` and
//! `goto_carrier_tail_packets` want a global cursor, `gbi_cursor_chain_packets` one in a register.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::{cs, goto_paths_written_out, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "slot_cursor_packets";
const RECORD: &str = "__Packet";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn sets(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// Everything a statement and the ones in it write by name.
fn assigned(s: &S) -> BTreeSet<String> {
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

fn effects(e: &E) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    y
}

fn leaves(s: &S) -> bool {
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

    fn known(&self, run: &Run) -> BTreeSet<String> {
        run.copies.keys().cloned().chain([self.cursor.to_string()]).collect()
    }

    /// Takes a statement into the run; `Some(false)` when the run ends before it, `None` when it can't be read.
    fn take(&mut self, run: &mut Run, s: &S) -> Option<bool> {
        let event = run.events;
        if let Some((n, v)) = sets(s) {
            if let Some(at) = self.address(run, v) {
                if n == self.cursor {
                    run.at = at;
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
            if self.locals.contains_key(n) && (matches!(v, E::Num(..)) || matches!(v, E::Un("&", a) if matches!(**a, E::Id(_)))) {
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
    fn close(&mut self, run: Run, out: &mut Vec<S>) -> Option<()> {
        let count = run.at / 8;
        if run.at % 8 != 0 || run.at < 0 || run.words.len() as i64 != count * 2 || !(0..count * 2).all(|k| run.words.contains_key(&(k * 4))) {
            return None;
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
            let slot = (0..count).find(|&p| pair(p).0.event.max(pair(p).1.event) > *event).unwrap_or(count);
            let written = assigned(s);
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

    fn list(&mut self, body: &[S]) -> Option<Vec<S>> {
        let mut out = vec![];
        let mut open: Option<Run> = None;
        for s in body {
            for again in [false, true] {
                if let Some(mut run) = open.take() {
                    if self.take(&mut run, s)? {
                        open = Some(run);
                        break;
                    }
                    self.close(run, &mut out)?;
                }
                // a copy of the cursor or a step starts a run; a word stored through the cursor itself does too
                let mut fresh = Run::default();
                let starts = match s {
                    S::Expr(E::Asg("=", a, v)) => match &**a {
                        E::Id(_) => self.address(&fresh, v).is_some(),
                        a => self.place(&fresh, a).is_some(),
                    },
                    _ => false,
                };
                if starts && !again {
                    if !self.take(&mut fresh, s)? {
                        return None;
                    }
                    open = Some(fresh);
                    break;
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

fn is_packet(s: &S) -> bool {
    matches!(s, S::Block(b) if matches!(b.first(), Some(S::Decl(v)) if v.len() == 1 && v[0].name == "__pkt"))
}

/// The packets, and calls after them, that both arms of an `if` end with, once after it.
fn shared_ends(body: &mut Vec<S>, moved: &mut usize) {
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
fn unread(body: &mut Vec<S>, names: &BTreeSet<String>) {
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
        body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
    drop_dead(body, &dead);
}

/// `*(T *) ((s8 *) p + K)` in m2c's spelling, which other repairs read.
fn as_fields(body: &mut Vec<S>, text: &str) {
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
    for (cursor, ty) in locals.iter().filter(|(n, t)| t.is_ptr() && passed.contains(*n)) {
        let read = [true, false].into_iter().find_map(|bytes| {
            let mut p = Packets { unit: &unit, cursor, cursor_type: ty.clone(), locals: locals.clone(), bytes, made: 0, copies: BTreeSet::new() };
            let body = p.list(&func.body)?;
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
        if moved > 0 {
            out.push((cs(FAMILY), written(source, &func, part.opening, &once)));
        }
        out.push((cs(FAMILY), written(source, &func, part.opening, &body)));
    }
    Some(())
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    let text: String = source.iter().collect();
    if !["0xE7000000", "0xB7000000", "0xD9000000", "0xFB000000", "0x06000000", "0xDE000000", "0xF5"].iter().any(|w| text.contains(w)) || text.contains(RECORD) {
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
    fn a_missing_word_or_a_copy_used_elsewhere_declines() {
        assert!(texts("    sp10 = *out;\n    t = sp10;\n    sp10 = t + 8;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n").is_empty());
        assert!(texts("    sp10 = *out;\n    t = sp10;\n    sp10 = t + 0x10;\n    *(s32 *)((s8 *) t + 0) = 0xE7000000;\n    *(s32 *)((s8 *) t + 4) = 0;\n    *(s32 *)((s8 *) t + 8) = 0xE7000000;\n    *(s32 *)((s8 *) t + 0xC) = 0;\n    g(t);\n").is_empty());
    }
}
