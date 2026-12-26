//! top_tested_index_loop: a loop m2c wrote as a jump back to its own test, with the compiler's cursors read from its counter again.
//!
//! ```text
//! i = 0;                                          i = 0;
//! p = &recs;                                      while (1) {
//! sp94 = 0x490000;                                    if (i >= 10) {
//! loop_8:                                                 break;
//! if (i < 10) {                                       }
//!     f(p->x, sp94 >> 0x10);                 ->       p = &recs + i * 50;
//!     p += 50;                                        f(p->x, (s16) (y + 1));
//!     y += 0x21;                                      y += 0x21;
//!     sp94 = sp94 + 0x1A0000 + 0x70000;               i += 1;
//!     i += 1;                                     }
//!     goto loop_8;
//! }
//! ```
//!
//! The target jumps back to a test at the top, which GCC leaves so for a `while (1)` with a `break`; a `for` or `while` it turns around.
//! What the loop optimizer made of the counters stands in the draft as locals of their own: an address stepped beside the counter, and a
//! halfword expression kept shifted by 16. Each is written from the counter it came from: the address set at the head of every pass
//! (one child) or where it is read (the other), the shifted value as `(s16) (y + K)` of the counter with the same step.
//! Counters that hold plain numbers stay as they are.
//!
//! A last child goes on to what the cursors walked: a table read byte by byte at `i * 3 + 0..2` is declared as the rows it is, `extern u8
//! t[][3];` read as `t[i][k]`. GCC 2.x then makes one cursor per table itself, with the offsets in the loads; the same reads through a cast or
//! a sum give every read a register of its own (10777 against 3228 in the case behind this). It writes a number held in a local out where
//! it is read, and takes the counter's step apart as the shifted copy's shows it: `sp94 + 0x1A0000 + 0x70000` is `y += 0x1A; y += 7;`.
//!
//! Assignments m2c folded into a call's arguments become statements first, where nothing evaluated before them reads what they set.
//!
//! Why no rule: a cursor is recognised by its start, its step and every read of it together, against another local's start and step.
use super::c_tree::{bin, bodies_mut, cast, each_expr, id, map_body, map_kids, num, own, read, rewritten, uses, Ty, Var, E, S};
use super::loop_tree::writes;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "top_tested_index_loop";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// `do { x = 1; } while (0)`: a fence around a number's start, opened so that the start is found. Other fences stay.
fn opened(list: &mut Vec<S>) {
    let mut out = vec![];
    for mut s in std::mem::take(list) {
        bodies_mut(&mut s).into_iter().for_each(opened);
        let start = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if matches!((&**a, &**v), (E::Id(_), E::Num(..))));
        match s {
            S::Do(b, E::Num(0, _)) if b.iter().all(start) => out.extend(b),
            s => out.push(s),
        }
    }
    *list = out;
}

/// Assignments in front of a call's argument, as statements before the call.
fn hoisted(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(hoisted);
        let mut out = vec![];
        if let S::Expr(E::Call(_, args)) = &mut list[k] {
            for j in 0..args.len() {
                while let E::Comma(first, rest) = &args[j] {
                    // `(a, b), c` is `a, (b, c)`
                    if let E::Comma(a, b) = &**first {
                        args[j] = E::Comma(a.clone(), Box::new(E::Comma(b.clone(), rest.clone())));
                        continue;
                    }
                    let one = S::Expr((**first).clone());
                    let (names, _) = writes(std::slice::from_ref(&one));
                    let plain = |e: &E| {
                        let mut y = true;
                        super::c_tree::walk(e, &mut |e| y &= !matches!(e, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("*", _) | E::Index(..) | E::Mem(..)));
                        y
                    };
                    let simple = matches!(&**first, E::Asg("=", a, _) if matches!(**a, E::Id(_)));
                    if !simple || args[..j].iter().any(|a| !plain(a) || names.iter().any(|n| uses(a, n))) {
                        break;
                    }
                    let rest = (**rest).clone();
                    out.push(one);
                    args[j] = rest;
                }
            }
        }
        let n = out.len();
        list.splice(k..k, out);
        k += n + 1;
    }
}

fn types(list: &[S], out: &mut BTreeMap<String, (Ty, Option<E>)>) {
    for s in list {
        if let S::Decl(v) = s {
            out.extend(v.iter().filter(|v| v.storage.is_empty()).map(|v| (v.name.clone(), (v.ty.clone(), v.init.clone()))));
        }
        super::c_tree::bodies(s).into_iter().for_each(|b| types(b, out));
    }
}

/// `v += 3;`, `v = v + 0x1A0000 + 0x70000;`, `v++;`: the local and what is added.
fn step(s: &S) -> Option<(String, i64)> {
    fn sum(e: &E, n: &str) -> Option<(bool, i64)> {
        match e {
            E::Id(x) if x == n => Some((true, 0)),
            E::Num(k, _) => Some((false, *k)),
            E::Bin("+", a, b) => {
                let (a, b) = (sum(a, n)?, sum(b, n)?);
                (!(a.0 && b.0)).then_some((a.0 || b.0, a.1 + b.1))
            }
            _ => None,
        }
    }
    let S::Expr(e) = s else { return None };
    match e {
        E::Asg("+=", a, k) => match (&**a, &**k) {
            (E::Id(n), E::Num(k, _)) => Some((n.clone(), *k)),
            _ => None,
        },
        E::Asg("=", a, v) => match &**a {
            E::Id(n) => sum(v, n).filter(|s| s.0).map(|s| (n.clone(), s.1)),
            _ => None,
        },
        E::Post("++", a) | E::Un("++", a) => match &**a {
            E::Id(n) => Some((n.clone(), 1)),
            _ => None,
        },
        _ => None,
    }
}

fn count(list: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(list, &mut |e| k += (*e == id(n)) as usize);
    k
}

/// How often `n` stands as `n >> 0x10`.
fn shifted(list: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(list, &mut |e| k += matches!(e, E::Bin(">>", a, b) if **a == id(n) && matches!(**b, E::Num(16, _))) as usize);
    k
}

/// How often `n` is added to an address: `n + table`.
fn added(list: &[S], n: &str, address: &dyn Fn(&E) -> bool) -> usize {
    let mut k = 0;
    each_expr(list, &mut |e| k += matches!(e, E::Bin("+", a, b) if **a == id(n) && address(b) || **b == id(n) && address(a)) as usize);
    k
}

fn swap(e: E, was: &E, by: &E) -> E {
    if e == *was {
        return by.clone();
    }
    map_kids(e, &mut |k| swap(k, was, by))
}

struct Way<'a> {
    vars: &'a BTreeMap<String, (Ty, Option<E>)>,
    arrays: &'a dyn Fn(&str) -> bool,
    /// The addresses are set at the head of each pass, or read where they are used.
    head: bool,
    /// The counter's steps are the source's own, one by one, with the loop's own counter last.
    apart: bool,
}

/// The numbers a step adds, in the order written.
fn parts(e: &E, n: &str, out: &mut Vec<i64>) {
    match e {
        E::Bin("+", a, b) => {
            parts(a, n, out);
            parts(b, n, out);
        }
        E::Num(k, _) => out.push(*k),
        E::Asg("=" | "+=", _, v) => parts(v, n, out),
        _ => {}
    }
}

/// The loop at `list[k..k + 2]`, rewritten; what it needs set before stays there.
fn turned(list: &mut Vec<S>, k: usize, w: &Way) -> Option<()> {
    let (S::Label(l), S::If(test, body, other)) = (&list[k], &list[k + 1]) else { return None };
    if !other.is_empty() || !matches!(body.last(), Some(S::Goto(g)) if g == l) {
        return None;
    }
    let mut jumps = 0;
    super::c_tree::each(&list[k + 1..=k + 1], &mut |s| jumps += matches!(s, S::Goto(g) if g == l) as usize);
    let E::Bin("<", i, most) = test else { return None };
    let (E::Id(i), E::Num(..), 1) = (&**i, &**most, jumps) else { return None };
    let (i, most) = (i.clone(), (**most).clone());
    let mut body = body[..body.len() - 1].to_vec();
    // the steps the loop ends in
    let from = body.iter().rposition(|s| step(s).is_none()).map_or(0, |k| k + 1);
    let mut steps: BTreeMap<String, i64> = BTreeMap::new();
    for s in &body[from..] {
        let (n, k) = step(s)?;
        if steps.insert(n, k).is_some() {
            return None;
        }
    }
    let inner = writes(&body[..from]).0;
    let mut starts: BTreeMap<String, (Option<usize>, E)> = BTreeMap::new();
    for n in steps.keys() {
        let set = list[..k].iter().rposition(|s| writes(std::slice::from_ref(s)).0.contains(n));
        let value = match set {
            Some(j) => match &list[j] {
                S::Expr(E::Asg("=", a, v)) if **a == id(n) && count(&list[j + 1..k], n) == 0 => (Some(j), (**v).clone()),
                _ => continue,
            },
            None => match w.vars.get(n) {
                Some((_, Some(v))) if count(&list[..k], n) == 0 => (None, v.clone()),
                _ => continue,
            },
        };
        starts.insert(n.clone(), value);
    }
    if steps.get(&i) != Some(&1) || inner.contains(&i) || !matches!(starts.get(&i), Some((_, E::Num(0, _)))) {
        return None;
    }
    let after = |n: &str| count(&list[k + 2..], n) > 0;
    let constant = |e: &E| {
        let mut e = e;
        while let E::Cast(_, a) | E::Un("&", a) = e {
            e = a;
        }
        matches!(e, E::Id(n) if !w.vars.contains_key(n))
    };
    let address = |e: &E| matches!(e, E::Id(n) if (w.arrays)(n)) || matches!(e, E::Un("&", _));
    let work = body[..from].to_vec();
    let mut gone: Vec<String> = vec![];
    let mut heads = vec![];
    let mut split: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for (n, by) in &steps {
        let (Some((_, start)), Some((ty, _))) = (starts.get(n), w.vars.get(n)) else { continue };
        if *n == i || inner.contains(n) || after(n) {
            continue;
        }
        let reads = count(&work, n);
        let times = |k: i64| if k == 1 { id(&i) } else { bin("*", id(&i), num(k)) };
        let value = match start {
            E::Num(at, _) if *at != 0 && at % 0x10000 == 0 && by % 0x10000 == 0 && reads == shifted(&work, n) => {
                // the halfword of another counter, kept shifted
                let y = steps.iter().find(|(m, k)| *m != n && **k == by >> 16 && !inner.contains(*m) && matches!(starts.get(*m), Some((_, E::Num(..)))) && w.vars.get(*m).is_some_and(|t| t.0.ptr == 0));
                let Some((y, _)) = y else { continue };
                let Some((_, E::Num(first, _))) = starts.get(y) else { continue };
                let off = (at >> 16) - first;
                let sum = if off == 0 { id(y) } else if off > 0 { bin("+", id(y), num(off)) } else { bin("-", id(y), num(-off)) };
                let was = bin(">>", id(n), num(16));
                let mut own = vec![];
                body[from..].iter().filter(|s| step(s).is_some_and(|x| x.0 == *n)).for_each(|s| if let S::Expr(e) = s {
                    parts(e, n, &mut own);
                });
                if w.apart && own.len() > 1 && own.iter().all(|k| *k > 0 && k % 0x10000 == 0) {
                    split.insert(y.clone(), own.iter().map(|k| k >> 16).collect());
                }
                map_body(&mut body, &mut |e| unshifted(e, &was, n, &cast(Ty::of("s16"), sum.clone())));
                gone.push(n.clone());
                continue;
            }
            // an offset only ever added to a table
            E::Num(0, _) if ty.ptr == 0 && reads > 0 && reads == added(&work, n, &address) => times(*by),
            e if ty.ptr > 0 && constant(e) => bin("+", cast(ty.clone(), e.clone()), times(*by)),
            _ => continue,
        };
        gone.push(n.clone());
        if w.head {
            heads.push(super::c_tree::asg(id(n), value));
        } else {
            map_body(&mut body, &mut |e| match step(&S::Expr(e.clone())) {
                Some((m, _)) if m == *n => e,
                _ => swap(e, &id(n), &value),
            });
        }
    }
    body.retain(|s| !step(s).is_some_and(|(n, _)| gone.contains(&n)));
    if w.apart {
        let (last, rest): (Vec<S>, Vec<S>) = body.into_iter().partition(|s| step(s).is_some_and(|x| x.0 == i));
        body = rest;
        body.extend(last);
        for (y, own) in &split {
            if let Some(at) = body.iter().rposition(|s| step(s).is_some_and(|x| x.0 == *y)) {
                body.splice(at..=at, own.iter().map(|k| S::Expr(E::Asg("+=", Box::new(id(y)), Box::new(num(*k))))));
            }
        }
    }
    let mut whole = vec![S::If(bin(">=", id(&i), most), vec![S::Break], vec![])];
    whole.extend(heads);
    whole.append(&mut body);
    let mut dead: Vec<usize> = gone.iter().filter_map(|n| starts[n].0).collect();
    list.splice(k..k + 2, [S::While(num(1), whole)]);
    dead.sort();
    dead.into_iter().rev().for_each(|j| {
        list.remove(j);
    });
    Some(())
}

fn unshifted(e: E, was: &E, n: &str, by: &E) -> E {
    if matches!((&e, was), (E::Bin(">>", a, k), E::Bin(..)) if **a == id(n) && matches!(**k, E::Num(16, _))) {
        return by.clone();
    }
    map_kids(e, &mut |k| unshifted(k, was, n, by))
}

fn everywhere(list: &mut Vec<S>, w: &Way) -> bool {
    let mut any = false;
    let mut k = 0;
    while k + 1 < list.len() {
        any |= matches!(list[k], S::Label(_)) && turned(list, k, w).is_some();
        k += 1;
    }
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            any |= everywhere(b, w);
        }
    }
    any
}

/// Declarations of what nothing names any more; a start in one that is set in the loop now goes.
fn trimmed(body: &mut Vec<S>) {
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    super::c_tree::each(body, &mut |s| if !matches!(s, S::Decl(_)) {
        own(s).into_iter().for_each(|e| super::c_tree::walk(e, &mut |e| if let E::Id(n) = e {
            *named.entry(n.clone()).or_default() += 1;
        }));
    });
    fn go(list: &mut Vec<S>, named: &BTreeMap<String, usize>) {
        for s in list.iter_mut() {
            if let S::Decl(v) = s {
                v.retain(|v: &Var| named.contains_key(&v.name) || v.init.as_ref().is_some_and(|e| !matches!(e, E::Num(..))) || !v.ty.dims.is_empty());
            }
            bodies_mut(s).into_iter().for_each(|b| go(b, named));
        }
        list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
    go(body, &named);
}

/// A byte address as a table, what is counted in it and a constant.
#[derive(Default, Clone)]
struct Place {
    table: Option<String>,
    counted: Vec<(String, i64)>,
    at: i64,
}

fn byte(t: &Ty) -> bool {
    t.func.is_none() && matches!(t.base.as_str(), "u8" | "s8" | "char" | "void" | "unsigned char" | "signed char")
}

fn place(e: &E, bytes: &dyn Fn(&str) -> bool, rows: &BTreeMap<String, Place>) -> Option<Place> {
    match e {
        E::Id(n) if bytes(n) => Some(Place { table: Some(n.clone()), ..Place::default() }),
        E::Id(n) => Some(rows.get(n).cloned().unwrap_or(Place { counted: vec![(n.clone(), 1)], ..Place::default() })),
        E::Num(k, _) => Some(Place { at: *k, ..Place::default() }),
        E::Cast(t, a) if t.ptr == 1 && byte(t) => place(a, bytes, rows),
        E::Bin("*", a, k) => match (&**a, &**k) {
            (E::Id(n), E::Num(k, _)) if !bytes(n) && !rows.contains_key(n) => Some(Place { counted: vec![(n.clone(), *k)], ..Place::default() }),
            _ => None,
        },
        E::Bin("+", a, b) => {
            let (mut a, b) = (place(a, bytes, rows)?, place(b, bytes, rows)?);
            if a.table.is_some() && b.table.is_some() {
                return None;
            }
            a.table = a.table.or(b.table);
            a.counted.extend(b.counted);
            a.at += b.at;
            Some(a)
        }
        _ => None,
    }
}

/// `t[i][k]` for every read of a byte table at `i * n + k`, and the tables with their row lengths. A table with any other mention stays.
fn byte_rows(body: &mut Vec<S>, bytes: &dyn Fn(&str) -> bool, vars: &BTreeMap<String, (Ty, Option<E>)>) -> BTreeMap<String, i64> {
    // `row = i * 3 + t;`, set once
    let mut sets: BTreeMap<String, Vec<E>> = BTreeMap::new();
    each_expr(body, &mut |e| if let E::Asg(_, a, v) = e {
        if let E::Id(n) = &**a {
            sets.entry(n.clone()).or_default().push((**v).clone());
        }
    });
    let mut rows = BTreeMap::new();
    for (n, v) in &sets {
        let pointer = vars.get(n).is_some_and(|(t, first)| t.ptr == 1 && byte(t) && t.dims.is_empty() && first.is_none());
        if let ([v], true) = (&v[..], pointer) {
            if let Some(p) = place(v, bytes, &BTreeMap::new()).filter(|p| p.table.is_some() && p.counted.len() == 1) {
                rows.insert(n.clone(), p);
            }
        }
    }
    let found = |e: &E, rows: &BTreeMap<String, Place>| -> Option<(String, String, i64, i64)> {
        let p = match e {
            E::Un("*", a) => {
                if !matches!(&**a, E::Cast(t, _) if t.ptr == 1 && byte(t) && t.base != "void") {
                    return None;
                }
                place(a, bytes, rows)?
            }
            E::Index(a, k) => place(&bin("+", (**a).clone(), (**k).clone()), bytes, rows)?,
            _ => return None,
        };
        let (table, [(i, n)]) = (p.table?, &p.counted[..]) else { return None };
        (*n > 1 && p.at >= 0 && p.at < *n).then(|| (table, i.clone(), *n, p.at))
    };
    fn put(e: E, at: &dyn Fn(&E) -> Option<(String, String, i64, i64)>, good: &BTreeMap<String, i64>) -> E {
        if let Some((t, i, _, k)) = at(&e).filter(|x| good.contains_key(&x.0)) {
            let row = E::Index(Box::new(id(&t)), Box::new(id(&i)));
            return E::Index(Box::new(row), Box::new(num(k)));
        }
        map_kids(e, &mut |x| put(x, at, good))
    }
    let mut lengths: BTreeMap<String, i64> = BTreeMap::new();
    let mut mixed = vec![];
    each_expr(body, &mut |e| if let Some((t, _, n, _)) = found(e, &rows) {
        if *lengths.entry(t.clone()).or_insert(n) != n {
            mixed.push(t);
        }
    });
    lengths.retain(|t, _| !mixed.contains(t));
    // what would be left of each table once its reads and its rows' sets are gone
    loop {
        let mut next = body.clone();
        map_body(&mut next, &mut |e| put(e, &|e| found(e, &rows), &lengths));
        let own = |s: &S| matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if rows.get(n).is_some_and(|p| p.table.as_ref().is_some_and(|t| lengths.contains_key(t)))));
        drop_all(&mut next, &own);
        let bad: Vec<String> = lengths
            .keys()
            .filter(|t| {
                let mut left = 0;
                each_expr(&next, &mut |e| left += (*e == id(t)) as usize);
                let mut reads = 0;
                each_expr(&next, &mut |e| reads += matches!(e, E::Index(r, _) if matches!(&**r, E::Index(b, _) if **b == id(t))) as usize);
                left != reads || rows.iter().any(|(n, p)| p.table.as_ref() == Some(t) && count(&next, n) > 0)
            })
            .cloned()
            .collect();
        if bad.is_empty() {
            *body = next;
            return lengths;
        }
        lengths.retain(|t, _| !bad.contains(t));
    }
}

fn drop_all(list: &mut Vec<S>, gone: &dyn Fn(&S) -> bool) {
    list.retain(|s| !gone(s));
    for s in list.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| drop_all(b, gone));
    }
}

/// A number a local holds from its one assignment on, written where it is read.
fn held_numbers(body: &mut Vec<S>, vars: &BTreeMap<String, (Ty, Option<E>)>) {
    let mut values: Vec<(String, E)> = vec![];
    for (k, s) in body.iter().enumerate() {
        let S::Expr(E::Asg("=", a, v)) = s else { continue };
        let (E::Id(n), E::Num(..)) = (&**a, &**v) else { continue };
        let word = vars.get(n).is_some_and(|(t, first)| t.ptr == 0 && t.dims.is_empty() && first.is_none() && matches!(t.base.as_str(), "s32" | "int"));
        let mut others = 0;
        each_expr(body, &mut |e| others += matches!(e, E::Asg(_, x, _) | E::Post(_, x) | E::Un("++" | "--" | "&", x) if **x == id(n)) as usize);
        if word && others == 1 && count(&body[..k], n) == 0 {
            values.push((n.clone(), (**v).clone()));
        }
    }
    for (n, v) in values {
        drop_all(body, &|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&n)));
        map_body(body, &mut |e| swap(e, &id(&n), &v));
    }
}

/// The source with its tables declared as rows, or nothing when a declaration is not one of the source's own.
fn declared(source: Text, was: &[char], unit: &super::c_tree::Unit, rows: &BTreeMap<String, i64>) -> Option<Text> {
    let mut edits = vec![];
    for (t, n) in rows {
        let top = unit.tops.iter().find(|d| d.is_extern && matches!(&d.vars[..], [v] if v.name == *t))?;
        let ty = Ty { ptr: 0, quals: String::new(), dims: vec![-1, *n], ..Ty::of("u8") };
        edits.push((top.start, top.end, format!("extern {};", ty.declare(t))));
    }
    edits.sort();
    let mut out = source;
    for (a, b, text) in edits.into_iter().rev() {
        if out.get(a..b)? != was.get(a..b)? {
            return None;
        }
        out.splice(a..b, text.chars());
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &n) else { return vec![] };
    let mut vars = BTreeMap::new();
    types(&func.body, &mut vars);
    vars.extend(func.params.iter().map(|p| (p.name.clone(), (p.ty.clone(), None))));
    let arrays = |n: &str| unit.globals.get(n).is_some_and(|t| !t.dims.is_empty());
    let mut out: Vec<(Text, Text)> = vec![];
    for head in [true, false] {
        let mut body = func.body.clone();
        opened(&mut body);
        hoisted(&mut body);
        if !everywhere(&mut body, &Way { vars: &vars, arrays: &arrays, head, apart: false }) {
            return vec![];
        }
        trimmed(&mut body);
        let made = rewritten(source, &unit, &func, &body);
        if !out.iter().any(|o| o.1 == made) {
            out.push((cs(FAMILY), made));
        }
    }
    let mut body = func.body.clone();
    opened(&mut body);
    hoisted(&mut body);
    everywhere(&mut body, &Way { vars: &vars, arrays: &arrays, head: false, apart: true });
    held_numbers(&mut body, &vars);
    let bytes = |n: &str| unit.globals.get(n).is_some_and(|t| t.ptr == 0 && t.dims.len() == 1 && byte(t)) && !vars.contains_key(n);
    let rows = byte_rows(&mut body, &bytes, &vars);
    trimmed(&mut body);
    if let Some(made) = declared(rewritten(source, &unit, &func, &body), source, &unit, &rows).filter(|m| !out.iter().any(|o| o.1 == *m)) {
        out.push((cs(FAMILY), made));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "top_tested_index_loop.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern u8 D_table[];\nextern s32 D_recs;\nextern s32 D_mode;\nvoid rows(void) {\n    s32 i;\n    s32 y;\n    s32 inset;\n    s32 off = 0;\n    s32 high;\n    u8 *cur;\n    s32 *rec;\n    u8 *t;\n\n    do { y = 0x48; } while (0);\n    inset = 0;\n    cur = D_table;\n    rec = &D_recs;\n    high = 0x490000;\n    i = 0;\nloop_1:\n    if (i < 4) {\n        put(1, y, (D_mode = 2, t = off + D_table, t[0]), cur[1], 0x100 - inset);\n        put(2, high >> 0x10, rec[3], 0, 0);\n        y += 0x21;\n        inset += 0x16;\n        cur += 3;\n        rec += 50;\n        off += 3;\n        high = high + 0x1A0000 + 0x70000;\n        i += 1;\n        goto loop_1;\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("rows"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_test_stays_at_the_top_and_the_cursors_come_from_the_counter() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 3);
        let one = &out[0];
        assert!(one.contains("    while (1) {\n        if (i >= 4) {\n            break;\n        }\n"), "{one}");
        assert!(one.contains("        rec = (s32 *) &D_recs + i * 0x32;\n") && one.contains("        cur = (u8 *) D_table + i * 3;\n"), "{one}");
        assert!(one.contains("put(2, (s16) (y + 1), rec[3], 0, 0);") && !one.contains("high") && !one.contains("goto"), "{one}");
        assert!(one.contains("        y += 0x21;\n        inset += 0x16;\n        i += 1;\n    }"), "{one}");
        assert!(out[1].contains("((s32 *) &D_recs + i * 0x32)[3]") && !out[1].contains("rec "), "{}", out[1]);
    }

    #[test]
    fn byte_rows_are_declared_and_the_counters_steps_stand_apart() {
        let text = DRAFT.replace("s32 *rec;", "s32 *rec;\n    s32 two;").replace("    inset = 0;", "    inset = 0;\n    two = 2;").replace("rec[3], 0, 0", "rec[3], two, 0").replace("cur[1]", "*(u8 *) ((s8 *) t + 2)");
        let rows = all(&text.replace("cur = D_table", "cur = D_other").replace("extern s32 D_mode;", "extern s32 D_mode;\nextern char D_other[];")).remove(2);
        assert!(rows.contains("extern u8 D_table[][3];") && rows.contains("put(1, y, D_table[i][0], D_table[i][2], 0x100 - inset);"), "{rows}");
        assert!(rows.contains("        y += 0x1A;\n        y += 7;\n        inset += 0x16;\n        i += 1;\n    }"), "{rows}");
        assert!(rows.contains("[3], 2, 0);") && !rows.contains("two"), "{rows}");
        // the table is passed on too: it stays what it is
        let other = all(&text.replace("put(2, ", "put(D_table, ")).remove(2);
        assert!(other.contains("extern u8 D_table[];") && !other.contains("D_table[i]["), "{other}");
    }

    #[test]
    fn assignments_in_an_argument_stand_before_the_call() {
        let one = all(DRAFT).remove(1);
        assert!(one.contains("        D_mode = 2;\n        t = i * 3 + D_table;\n        put(1, y, t[0], "), "{one}");
    }

    #[test]
    fn a_cursor_read_behind_the_loop_and_a_step_of_no_counter_stay() {
        let one = all(&DRAFT.replace("        goto loop_1;\n    }\n", "        goto loop_1;\n    }\n    put(cur);\n").replace("0x1A0000 + 0x70000", "0x1A0000")).remove(0);
        assert!(one.contains("cur += 3;") && one.contains("high >> 0x10") && one.contains("high = high + 0x1A0000;"), "{one}");
        assert!(all(&DRAFT.replace("if (i < 4)", "if (y < 4)")).is_empty());
    }
}
