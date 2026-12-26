//! What rows are counted from, when the draft hides it in a local. For `typed_record_loops`.
//!
//! * [`half_rows`]: `*(f32 *) (i * 6 + p)`, a word at a halfword's stride, is the halfword the target loads.
//! * [`rows_in_each_arm`]: `if (c) { ..; a = G; } else { ..; a = t[j].m; } x = *(s16 *) (i * 6 + a + 4);`, the tail GCC
//!   shared, is the read of `G` in one arm and of the member in the other.
//! * [`own_index`]: `v = t; for (..) { if (c) { v += 0x10; .. } *(s32 *) (v + 0x14) = ..; }`, a cursor that steps in one
//!   arm only, counts with an index of its own: `g = 0; .. g++; .. t->rows[g].m`.
//! * [`list_loops`]: `if (a != NULL) { p = a; do { .. p = p->next; .. } while (p != NULL); }` is
//!   `for (p = a; p != NULL; p = p->next) { .. }`, and lists walked one after the other share their pointer.
//! * [`one_value_at_label`]: every way to a label sets `v = &T + 1` but one, which sets a local nothing reads to that: `v` too.
//! * [`one_step_at_label`]: `i += 1; if (a) return; goto next; .. i += 1; next: ..`, a count each way to a label makes, is made there.
//! * [`search_loops`]: `for (;;) { if (a) { ..; if (b) { ..; if (++i >= 5) break; continue; } break; } break; }` is
//!   `for (i = 0; i < 5; i++) { if (!a) break; ..; if (!b) break; .. }`.
//! * [`steps_in_header`]: `for (..; i++) { ..; p++; }` is `for (..; i++, p++) { .. }`.
use super::c_tree::*;
use super::loop_inductions::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::BTreeSet;

fn times(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

fn set(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// No word is aligned at every `i * 6`: m2c guessed `f32` or `s32` where the target's instruction is `lh`.
pub fn half_rows(body: &mut Vec<S>, cx: &Cx, asm: &str) {
    let has = |op: &str| asm.lines().any(|l| l.split_whitespace().any(|w| w == op));
    // (`lwl` reads a word anywhere)
    if has("lwl") || !has("lh") && !has("lhu") {
        return;
    }
    let half = Ty::of(if has("lh") { "s16" } else { "u16" });
    let all = assigned(body, cx);
    fn go(e: E, wrong: &dyn Fn(&E) -> bool, half: &Ty) -> E {
        let to = wrong(&e);
        match map_kids(e, &mut |k| go(k, wrong, half)) {
            E::Un("*", p) if to => {
                let mut p = *p;
                while matches!(&p, E::Cast(t, _) if t.ptr > 0) {
                    let E::Cast(_, a) = p else { unreachable!() };
                    p = *a;
                }
                un("*", cast(half.pointer(), p))
            }
            e => e,
        }
    }
    let wrong = |e: &E| {
        let E::Un("*", p) = e else { return false };
        let word = cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "f32" | "s32" | "u32" | "M2C_UNK"));
        word && cx.lin(p).t.iter().any(|(a, k)| k % 4 != 0 && k % 2 == 0 && grain(&Lin { t: vec![(a.clone(), *k)], c: 0 }, cx, &all, 3) % 4 != 0)
    };
    // only what is read: a word stored there is two halfwords
    map_body(body, &mut |e| match e {
        E::Asg(op, a, v) => E::Asg(op, a, Box::new(go(*v, &wrong, &half))),
        e => go(e, &wrong, &half),
    });
}

/// Whether nothing in `b` changes what `v` reads. The function's own arrays are no global's memory.
fn unchanged(b: &[S], v: &E, cx: &Cx) -> bool {
    let (gone, _) = writes(b);
    let mut good = true;
    walk(v, &mut |e| good &= !matches!(e, E::Id(n) if gone.contains(n)));
    let frame = |a: &E| cx.address(a).map_or(false, |(l, _)| l.t.iter().any(|t| t.1 == 1 && matches!(&t.0, E::Un("&", x) if matches!(&**x, E::Id(n) if cx.is_local(n)))));
    if cx.loads(v) {
        each_expr(b, &mut |e| match e {
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => good &= matches!(&**a, E::Id(n) if cx.is_local(n)) || frame(a),
            E::Call(..) => good = false,
            _ => {}
        });
    }
    good
}

/// The value of a local set once in `b`, read where it is used. Whether every use could take it.
fn in_place(b: &mut Vec<S>, n: &str, cx: &Cx) -> bool {
    let Some(k) = b.iter().position(|s| set(s).map_or(false, |x| x.0 == n)) else { return false };
    let v = set(&b[k]).unwrap().1.clone();
    let after = &b[k + 1..];
    let last = after.iter().rposition(|s| times(std::slice::from_ref(s), n) > 0).map_or(0, |j| j + 1);
    // (the last statement's own store comes after what it reads)
    let before = if last > 0 && matches!(after[last - 1], S::Expr(E::Asg("=", ..))) { last - 1 } else { last };
    if !pure(&v) || uses(&v, n) || writes(after).0.contains(n) || times(&b[..k], n) > 0 || !unchanged(&after[..before], &v, cx) {
        return false;
    }
    let by = match cx.vars.get(n) {
        Some(t) if t.ptr > 0 => cast(t.clone(), v),
        _ => v,
    };
    b.remove(k);
    map_body(b, &mut |e| subst(e, n, &by));
    true
}

/// The statement after an `if` whose arms each set what its rows are counted from, written in each arm.
pub fn rows_in_each_arm(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let whole = body.clone();
    fn go(b: &mut Vec<S>, whole: &[S], cx: &Cx, keep: &Names) {
        let mut k = 0;
        while k < b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|x| go(x, whole, cx, keep));
            let made = (|| {
                let (S::If(c, x, y), S::Expr(e)) = (&b[k], b.get(k + 1)?) else { return None };
                let plain = |s: &[S]| {
                    let mut good = !ends(s);
                    each(s, &mut |s| good &= !matches!(s, S::Label(_) | S::Goto(_)));
                    good
                };
                if !plain(x) || !plain(y) {
                    return None;
                }
                // the locals both arms set for this statement alone
                let two = &b[k..k + 2];
                let ours: Vec<String> = cx.vars.keys().filter(|n| {
                    let in_arm = |s: &[S]| s.iter().filter(|s| set(s).map_or(false, |x| x.0 == n.as_str())).count() == 1 && times(s, n) > 0;
                    !keep.contains(*n) && !cx.func_params.contains(n) && uses(e, n) && in_arm(x) && in_arm(y) && !uses(c, n) && times(two, n) == times(whole, n)
                }).cloned().collect();
                let address = |n: &String| {
                    let from = |s: &[S]| s.iter().find_map(|s| set(s).filter(|x| x.0 == n.as_str())).map_or(false, |x| cx.loads(x.1) && pure(x.1));
                    from(x) && from(y)
                };
                let mut base = false;
                walk(e, &mut |e| if let E::Un("*", p) = e {
                    let l = cx.lin(p);
                    base |= l.t.iter().any(|t| t.1 == 1 && matches!(&t.0, E::Id(n) if ours.contains(n) && address(n))) && l.t.iter().any(|t| t.1.abs() > 1);
                });
                if !base {
                    return None;
                }
                let arm = |s: &Vec<S>| {
                    let mut s = s.clone();
                    s.push(b[k + 1].clone());
                    // the one set last first: `v = i * 2;` reads nothing the base's value does
                    ours.iter().all(|n| in_place(&mut s, n, cx)).then_some(s)
                };
                Some(S::If(c.clone(), arm(x)?, arm(y)?))
            })();
            if let Some(s) = made {
                b.splice(k..k + 2, [s]);
            }
            k += 1;
        }
    }
    go(body, &whole, cx, keep);
}

/// The cursors left after the loops are counted: one that starts at a base and steps by one distance in some passes only.
pub fn own_index(body: &mut Vec<S>, cx: &mut Cx, keep: &Names, taken: &mut Names) -> bool {
    let mut any = false;
    let names: Vec<String> = cx.vars.keys().cloned().collect();
    for v in names {
        if keep.contains(&v) || cx.func_params.contains(&v) {
            continue;
        }
        let (mut sets, mut steps, mut other, mut far) = (vec![], BTreeSet::new(), 0, vec![]);
        each(body, &mut |s| match (step_of(s, cx), s) {
            (Some((n, by)), _) if n == v => _ = steps.insert(by),
            _ => {
                match set(s) {
                    Some((n, x)) if n == v => sets.push(x.clone()),
                    _ => own(s).into_iter().for_each(|e| walk(e, &mut |e| other += matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(&v)) as usize)),
                }
            }
        });
        let ([from], [by]) = (&sets[..], &steps.iter().copied().collect::<Vec<_>>()[..]) else { continue };
        let start = cx.lin(from);
        let [(E::Id(t), 1)] = &start.t[..] else { continue };
        // the base is set once, or never: what it was where the cursor started is what it is
        let once = times_set(body, t) + cx.func_params.contains(t) as usize == 1;
        if other > 0 || by.abs() < 8 || by % 4 != 0 || *t == v || !once || !cx.is_local(t) || keep.contains(t) {
            continue;
        }
        // every other mention reads or stores at a distance from it
        each_expr(body, &mut |e| if let E::Un("*", p) = e {
            let l = cx.lin(p);
            if l.coef(&v) == 1 && l.t.len() == 1 {
                far.push(l.c);
            }
        });
        let mut all = 0;
        each(body, &mut |s| if step_of(s, cx).map_or(true, |x| x.0 != v) && set(s).map_or(true, |x| x.0 != v) {
            own(s).into_iter().for_each(|e| walk(e, &mut |e| all += (*e == id(&v)) as usize));
        });
        if far.is_empty() || far.len() != all || !in_an_arm(body, &v, cx, false) {
            continue;
        }
        let mut g = "index".to_string();
        for k in 2.. {
            if taken.insert(g.clone()) {
                break;
            }
            g = format!("index{k}");
        }
        let at = cast(Ty::to("u8"), id(t));
        let at = if start.c == 0 { at } else { bin("+", at, num(start.c)) };
        let at = cast(cx.vars[&v].clone(), bin("+", at, bin("*", id(&g), num(by.abs()))));
        cx.vars.insert(g.clone(), Ty::of("s32"));
        fn put(b: &mut Vec<S>, v: &str, g: &str, by: i64, cx: &Cx) {
            for s in b.iter_mut() {
                bodies_mut(s).into_iter().for_each(|b| put(b, v, g, by, cx));
                if step_of(s, cx).map_or(false, |x| x.0 == v) {
                    *s = S::Expr(E::Post(if by > 0 { "++" } else { "--" }, Box::new(id(g))));
                } else if set(s).map_or(false, |x| x.0 == v) {
                    *s = asg(id(g), num(0));
                }
            }
        }
        put(body, &v, &g, *by, cx);
        map_body(body, &mut |e| subst(e, &v, &at));
        any = true;
    }
    any
}

fn times_set(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if matches!(&**a, E::Id(x) if x == n)) as usize);
    k
}

/// Whether a step of `v` stands in an arm inside a loop.
fn in_an_arm(b: &[S], v: &str, cx: &Cx, within: bool) -> bool {
    b.iter().any(|s| match s {
        S::If(_, x, y) => [x, y].into_iter().any(|b| within && b.iter().any(|s| step_of(s, cx).map_or(false, |x| x.0 == v)) || in_an_arm(b, v, cx, within)),
        S::Loop(b) | S::For(_, _, _, b) | S::While(_, b) | S::Do(b, _) => in_an_arm(b, v, cx, true),
        s => bodies(s).into_iter().any(|b| in_an_arm(b, v, cx, within)),
    })
}

/// The steps of the pointers that walk with a counter, taken where it is counted: GCC lays out the latch from the header.
pub fn steps_in_header(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| any |= steps_in_header(b, cx));
        let S::For(_, Some(_), Some(step), b) = s else { continue };
        if has_continue(b) {
            continue;
        }
        while let Some(S::Expr(e)) = b.last() {
            let p = match e {
                E::Post("++" | "--", p) => p,
                E::Asg("+=" | "-=", p, k) if matches!(**k, E::Num(..)) => p,
                _ => break,
            };
            if !matches!(&**p, E::Id(n) if cx.is_local(n)) || b.len() < 2 {
                break;
            }
            let Some(S::Expr(e)) = b.pop() else { unreachable!() };
            *step = E::Comma(Box::new(step.clone()), Box::new(e));
            any = true;
        }
    }
    any
}

/// `i += 1;` before a label and before every jump to it, with nothing between that reads `i`: once, after the label.
pub fn one_step_at_label(body: &mut Vec<S>, cx: &Cx) {
    fn labels(b: &[S], out: &mut Vec<(String, (String, i64))>, cx: &Cx) {
        for k in 0..b.len() {
            bodies(&b[k]).into_iter().for_each(|b| labels(b, out, cx));
            if let (Some(x), Some(S::Label(l))) = (step_of(&b[k], cx).filter(|x| cx.is_local(&x.0)), b.get(k + 1)) {
                out.push((l.clone(), x));
            }
        }
    }
    /// The step made on the way to a jump at `k` of the same list.
    fn made(b: &[S], k: usize, x: &(String, i64), cx: &Cx) -> Option<usize> {
        let at = (0..k).rev().find(|&j| times(&b[j..j + 1], &x.0) > 0)?;
        let mut open = false;
        each(&b[at..k], &mut |s| open |= matches!(s, S::Label(_) | S::Goto(_) | S::Break | S::Continue));
        (!open && step_of(&b[at], cx).as_ref() == Some(x)).then_some(at)
    }
    fn go(b: &mut Vec<S>, l: &str, x: &(String, i64), cx: &Cx, change: bool) -> bool {
        let mut k = 0;
        while k < b.len() {
            if !bodies_mut(&mut b[k]).into_iter().all(|b| go(b, l, x, cx, change)) {
                return false;
            }
            if matches!(&b[k], S::Goto(n) if n == l) {
                let Some(at) = made(b, k, x, cx) else { return false };
                if change {
                    b.remove(at);
                    k -= 1;
                }
            }
            if change && matches!(&b[k], S::Label(n) if n == l) {
                b.swap(k - 1, k);
            }
            k += 1;
        }
        true
    }
    let mut found = vec![];
    labels(body, &mut found, cx);
    for (l, x) in found {
        let mut jumps = 0;
        each(body, &mut |s| jumps += matches!(s, S::Goto(n) if *n == l) as usize);
        if jumps > 0 && go(body, &l, &x, cx, false) {
            go(body, &l, &x, cx, true);
        }
    }
}

/// A loop that leaves at each test that fails, its count kept where the last one holds: counted from the top.
pub fn search_loops(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    /// `if (c) { ..; continue; } break;` at the end: what goes on is not in an arm.
    fn flat(b: &mut Vec<S>) -> bool {
        let mut any = false;
        loop {
            let arm = match &b[..] {
                [.., S::If(_, x, y), S::Break] if y.is_empty() && ends(x) => 2,
                [.., S::If(_, x, y)] if y[..] == [S::Break] && ends(x) => 1,
                _ => return any,
            };
            b.truncate(b.len() + 1 - arm);
            let Some(S::If(c, x, _)) = b.pop() else { unreachable!() };
            b.push(S::If(not(&c), vec![S::Break], vec![]));
            b.extend(x);
            any = true;
        }
    }
    let whole = body.clone();
    fn go(b: &mut Vec<S>, whole: &[S], cx: &Cx, keep: &Names) -> bool {
        let mut any = false;
        for k in 0..b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|x| any |= go(x, whole, cx, keep));
            let S::Loop(l) = &b[k] else { continue };
            let mut l = l.clone();
            if !flat(&mut l) {
                continue;
            }
            if l.last() == Some(&S::Continue) {
                l.pop();
            }
            let Some((at, i)) = l.iter().enumerate().find_map(|(at, s)| step_of(s, cx).filter(|x| x.1 == 1 && !keep.contains(&x.0) && cx.is_local(&x.0) && cx.vars[&x.0].ptr == 0).map(|x| (at, x.0))) else { continue };
            // the way out at the end: `i + 1 >= 5` before the step, `i >= 5` after it
            let most = |k: usize| {
                let S::If(E::Bin(">=" | "==", a, n), x, y) = &l[k] else { return None };
                let from = Lin::atom(id(&i)).add(&cx.lin(&num(if k < at { 1 } else { 0 })), 1);
                (x[..] == [S::Break] && y.is_empty() && cx.lin(a) == from).then(|| cx.lin(n).constant()).flatten()
            };
            let Some((out, n)) = (0..l.len()).rev().find_map(|k| Some((k, most(k)?))) else { continue };
            let (first, last) = (at.min(out), at.max(out));
            let starts = b[..k].iter().rev().find(|s| times(std::slice::from_ref(*s), &i) > 0).and_then(|s| set(s)).filter(|x| x.0 == i).and_then(|x| cx.lin(x.1).constant());
            // nothing outside the loop reads it, but for the values it is given
            let outside = times(whole, &i) - times(&b[k..k + 1], &i);
            let given = times_set(whole, &i) - times_set(&b[k..k + 1], &i);
            if starts.map_or(true, |s| s >= n) || outside != given || times_set(&l, &i) != 1 || has_continue(&l) || times(&l[first + 1..last], &i) + times(&l[last + 1..], &i) > 0 {
                continue;
            }
            let step = l[at].clone();
            l.remove(last);
            l.remove(first);
            l.insert(0, S::If(bin(">=", id(&i), num(n)), vec![S::Break], vec![]));
            l.push(step);
            b[k] = S::Loop(l);
            any = true;
        }
        any
    }
    go(body, &whole, cx, keep)
}

/// Loops over a list, tested before the first pass by the `if` around them.
pub fn list_loops(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let mut walked: Vec<String> = vec![];
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, walked: &mut Vec<String>) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|b| go(b, cx, keep, walked));
            let S::If(c, a, e) = s else { continue };
            let ([first, S::Do(d, t)], true) = (&a[..], e.is_empty()) else { continue };
            let Some((p, from)) = set(first) else { continue };
            let local = cx.is_local(p) && !keep.contains(p) && cx.vars[p].ptr > 0;
            if !local || !pure(from) || cx.loads(from) || !pure(t) || !uses(t, p) || canon(&subst(t.clone(), p, from), cx) != canon(c, cx) || has_continue(d) || times_set(d, p) != 1 {
                continue;
            }
            let Some(at) = d.iter().position(|s| set(s).map_or(false, |x| x.0 == p)) else { continue };
            let next = set(&d[at]).unwrap().1.clone();
            if !pure(&next) || !uses(&next, p) || !cx.loads(&next) || times(&d[at + 1..], p) > 0 || !unchanged(&d[at + 1..], &next, cx) {
                continue;
            }
            let (p, from, t, mut d) = (p.to_string(), from.clone(), t.clone(), d.clone());
            d.remove(at);
            let step = |v: E| Some(E::Asg("=", Box::new(id(&p)), Box::new(v)));
            *s = S::For(step(from), Some(t), step(next), d);
            walked.push(p);
        }
    }
    go(body, cx, keep, &mut walked);
    for k in 1..walked.len() {
        let n = walked[k].clone();
        let lead = walked[..k].iter().find(|m| **m != n && cx.vars.get(*m) == cx.vars.get(&n)).cloned();
        let Some(to) = lead else { continue };
        let live = Live::with(&plain_loops(body.clone()), true);
        if !live.clash.contains(&(n.clone(), to.clone())) && !live.clash.contains(&(to.clone(), n.clone())) {
            map_body(body, &mut |e| subst(e, &n, &id(&to)));
            walked[k] = to;
        }
    }
    !walked.is_empty()
}

/// Where the draft named one register two ways: a jump to `L`, whose code reads `v`, comes from a block that sets the
/// address every other way there puts in `v` to a local nothing reads.
pub fn one_value_at_label(body: &mut Vec<S>, cx: &Cx) {
    fn label(b: &[S], out: &mut Vec<(String, String, E)>, cx: &Cx) {
        for k in 0..b.len() {
            bodies(&b[k]).into_iter().for_each(|b| label(b, out, cx));
            if let (Some((v, x)), Some(S::Label(l)), Some(s)) = (set(&b[k]), b.get(k + 1), b.get(k + 2)) {
                let address = matches!(&cx.lin(x).t[..], [(E::Un("&", _), 1)]);
                if cx.is_local(v) && address && own(s).iter().any(|e| uses(e, v)) {
                    out.push((l.clone(), v.to_string(), x.clone()));
                }
            }
        }
    }
    /// The jumps to `l`: those with the value in `v`, those with it in a local nothing reads, the others.
    fn jumps(b: &[S], l: &str, v: &str, is: &dyn Fn(&E) -> bool, unread: &dyn Fn(&str) -> bool, out: &mut [usize; 3]) {
        for (k, s) in b.iter().enumerate() {
            if matches!(s, S::Goto(x) if x == l) {
                let there = k > 0 && set(&b[k - 1]).map_or(false, |x| x.0 == v && is(x.1));
                let other = b[..k].iter().any(|s| set(s).map_or(false, |x| unread(x.0) && is(x.1)));
                out[if there { 0 } else if other { 1 } else { 2 }] += 1;
            }
            bodies(s).into_iter().for_each(|b| jumps(b, l, v, is, unread, out));
        }
    }
    fn put(b: &mut Vec<S>, l: &str, v: &str, x: &E) {
        let mut k = 0;
        while k < b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|b| put(b, l, v, x));
            let has = k > 0 && set(&b[k - 1]).map_or(false, |s| s.0 == v);
            if matches!(&b[k], S::Goto(y) if y == l) && has {
                b.remove(k - 1);
                k -= 1;
            }
            if matches!(&b[k], S::Label(y) if y == l) && has {
                b.swap(k - 1, k);
            }
            k += 1;
        }
    }
    let mut found = vec![];
    label(body, &mut found, cx);
    for (l, v, x) in found {
        let whole = body.clone();
        let unread = |n: &str| cx.is_local(n) && times(&whole, n) == times_set(&whole, n);
        let is = |e: &E| cx.lin(e) == cx.lin(&x);
        let mut ways = [0; 3];
        jumps(body, &l, &v, &is, &unread, &mut ways);
        if ways[0] > 0 && ways[1] > 0 && ways[2] == 0 {
            put(body, &l, &v, &x);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::modules::typed_record_loops::variants;

    /// Children with the white space of one line, for a target that has `asm`'s instructions.
    fn run(source: &str, asm: &str) -> Vec<String> {
        let cs = |s: &str| s.chars().collect::<Vec<char>>();
        variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|x| x.1.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    const LISTS: &str = "void *grab(s32);\ns32 func_1(void *arg0) {\n    void *p;\n    void *q;\n    void *rows;\n    s32 n;\n\n    n = 0;\n    if (arg0 != NULL) {\n        p = arg0;\n        do {\n            p = *(void **) ((s8 *) p + 0x20);\n            n++;\n        } while (p != NULL);\n    }\n    rows = grab(n * 8);\n    n = 0;\n    if (arg0 != NULL) {\n        q = arg0;\n        do {\n            *(void **) ((s8 *) rows + n * 8 + 4) = q;\n            *(s32 *) ((s8 *) rows + n * 8) = *(s32 *) ((s8 *) q + 0x14);\n            q = *(void **) ((s8 *) q + 0x20);\n            n++;\n        } while (q != NULL);\n    }\n    return n;\n}\n";
    const OWN: &str = "s32 grab(s32);\ns32 func_1(s32 *keys, s32 n) {\n    s32 t;\n    s32 v;\n    s32 i;\n    s32 last;\n\n    t = grab(0x100);\n    last = keys[0];\n    *(s32 *) ((s8 *) t + 8) = last;\n    v = t;\n    for (i = 1; i < n; i++) {\n        if (keys[i] != last) {\n            v += 0x10;\n            last = keys[i];\n            *(s32 *) ((s8 *) v + 8) = last;\n        }\n        *(s32 *) ((s8 *) v + 0xC) = i;\n    }\n    return t;\n}\n";
    const WALK: &str = "extern s32 D_80010000;\nvoid put(s32, s32);\nvoid func_1(s32 n) {\n    s32 i;\n    void *p;\n\n    i = 0;\n    p = (u8 *) &D_80010000;\n    do {\n        put(*(s32 *) ((s8 *) p + 0), *(s16 *) ((s8 *) p + 4));\n        *(s16 *) ((s8 *) p + 6) = i;\n        i += 1;\n        p = (s8 *) p + 0xC;\n    } while (i < 8);\n}\n";
    const SEARCH: &str = "extern s32 gHits;\nextern s32 gStep;\nextern s32 gSum;\nvoid func_1(void) {\n    s32 *a;\n    s32 *b;\n    s32 i;\n\n    a = &gHits;\n    i = 0;\n    for (;;) {\n        if (*(s32 *) ((s8 *) a + 0x1C) != -1) {\n            b = &gStep + 1;\n            if (*(s32 *) ((s8 *) a + 0x24) != 0) {\n                i += 1;\n                a += 3;\n                if (i >= 5) {\n                    a = &gStep + 1;\n                    goto done;\n                }\n                continue;\n            }\n            goto done;\n        }\n        break;\n    }\n    a = &gStep + 1;\ndone:\n    gSum = gSum + *a;\n}\n";
    const ARMS: &str = "extern s32 gSpots;\nextern s32 gLanes;\nvoid func_1(s32 i, s32 k, f32 *out) {\n    s32 a;\n    s32 v;\n\n    if (k == -1) {\n        a = gSpots;\n        v = i * 2;\n    } else {\n        a = *(s32 *) ((s8 *) (k * 0x10 + gLanes) + 0xC);\n        v = i * 2;\n    }\n    out[0] = (f32) *(s16 *) ((s8 *) ((v + i) * 2 + a) + 4);\n    out[1] = (f32) (*(s16 *) (i * 6 + gSpots) - *(s16 *) ((s8 *) (i * 6 + gSpots) + -6));\n    out[2] = (f32) (*(s16 *) ((s8 *) (i * 6 + gSpots) + 2) - *(s16 *) ((s8 *) (i * 6 + gSpots) + -4));\n    out[3] = *(f32 *) (i * 6 + gSpots) + (f32) *(s16 *) ((s8 *) (i * 6 + gSpots) + 8);\n}\n";
    const BUMP: &str = "extern s32 gHits;\ns32 pick(s32);\ns32 func_1(void) {\n    s32 i;\n    s32 *a;\n\n    a = &gHits;\n    i = 0;\n    for (;;) {\n        if (*(s32 *) ((s8 *) a + 0) != -1) {\n            if (*(s32 *) ((s8 *) a + 4) != 0) {\n                i += 1;\n                if (pick(*(s32 *) ((s8 *) a + 8)) != 0) {\n                    return 1;\n                }\n                goto next;\n            }\n            i = i + 1;\nnext:\n            a += 3;\n            if (i >= 5) {\n                goto done;\n            }\n            continue;\n        }\n        break;\n    }\ndone:\n    return 0;\n}\n";

    #[test]
    fn a_list_is_walked_by_a_for_and_two_share_their_pointer() {
        let out = run(LISTS, "");
        let head = "for (p = (Rec_p *) arg0; (void *) p != NULL; p = (Rec_p *) p->unk20) {";
        assert!(out.iter().any(|t| t.matches(head).count() == 2 && !t.contains("*q;")), "{out:#?}");
        // a pointer still read after its loop is the other list's own
        let after = LISTS.replace("    rows = grab(n * 8);", "    rows = grab(n * 8);\n    p = grab(4);").replace("return n;", "return n + *(s32 *) ((s8 *) p + 0x14);");
        let out = run(&after, "");
        assert!(out.iter().all(|t| t.matches("for (p = ").count() < 2), "{out:#?}");
    }

    #[test]
    fn a_cursor_that_steps_in_one_arm_counts_with_an_index() {
        let out = run(OWN, "");
        assert!(out.iter().any(|t| t.contains("index++; last = keys[i]; t[index].unk8 = last; } t[index].unkC = i;")), "{out:#?}");
        // one that is handed on is a pointer
        let handed = OWN.replace("    return t;", "    return v;");
        assert!(run(&handed, "").iter().all(|t| !t.contains("index")));
    }

    #[test]
    fn a_pointer_steps_in_the_header() {
        let out = run(WALK, "");
        assert!(out.iter().any(|t| t.contains("for (i = 0; i < 8; i++, p++) { put(p->unk0, p->unk4); p->unk6 = i; }")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("p->unk6 = i; p++; }")), "{out:#?}");
    }

    #[test]
    fn a_search_that_leaves_at_each_failed_test_is_counted_from_the_top() {
        let out = run(SEARCH, "");
        assert!(out.iter().any(|t| t.contains("for (i = 0; i < 5; i++) {") && t.contains("== -1) { break; }") && !t.contains("goto")), "{out:#?}");
        // a count read after the loop is what the last pass left
        let read = SEARCH.replace("gSum = gSum + *a;", "gSum = gSum + *a + i;");
        assert!(run(&read, "").iter().all(|t| !t.contains("i < 5")));
    }

    #[test]
    fn a_count_made_on_each_way_to_a_label_is_made_there() {
        let out = run(BUMP, "");
        assert!(out.iter().any(|t| t.contains("for (i = 0; i < 5; i++) { if (gHits[i].unk0 == -1) { break; } if (gHits[i].unk4 != 0) { if (pick(gHits[i].unk8) != 0) { return 1; } } } return 0;")), "{out:#?}");
        // one way counts twice as far
        let other = BUMP.replace("i = i + 1;", "i = i + 2;");
        assert!(run(&other, "").iter().all(|t| !t.contains("i < 5; i++")));
    }

    #[test]
    fn rows_behind_a_base_each_arm_sets_are_written_in_the_arms() {
        let out = run(ARMS, "lh $v0, 0($a0)\nlh $v0, 2($a0)\n");
        let good = |t: &String| t.contains("extern Rec_gSpots *gSpots;") && t.contains("out[0] = (f32) gSpots[i].unk4;") && t.contains("out[0] = (f32) gLanes[k].unkC[i].unk4;") && t.contains("gSpots[i].unk0 - gSpots[i - 1].unk0") && t.contains("gSpots[i + 1].unk2");
        assert!(out.iter().any(good), "{out:#?}");
        // a target that loads no halfword says nothing of the float
        assert!(run(ARMS, "").iter().all(|t| !good(t)));
    }
}
