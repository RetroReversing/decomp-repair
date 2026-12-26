//! Loops on a `c_tree` body: `goto` loops and every other kind become one form (`while (1)` with `break`), copies of
//! address arithmetic are carried to where they are read, and what nothing reads is dropped. For `typed_record_loops`.
use super::c_tree::*;
use super::loop_inductions::decide;
use super::loop_types::*;
use super::record_layout::stack_offset;
use std::collections::{BTreeMap, BTreeSet};

pub type Names = BTreeSet<String>;

fn mentions_goto(s: &S, l: &str) -> bool {
    let mut y = false;
    each(std::slice::from_ref(s), &mut |x| y |= matches!(x, S::Goto(g) if g == l));
    y
}

fn gotos(body: &[S], l: &str) -> usize {
    let mut n = 0;
    each(body, &mut |x| n += matches!(x, S::Goto(g) if g == l) as usize);
    n
}

/// Whether control never comes out of the end of `body`.
pub fn ends(body: &[S]) -> bool {
    match body.last() {
        Some(S::Return(_) | S::Goto(_) | S::Break | S::Continue) => true,
        Some(S::If(_, a, b)) => ends(a) && ends(b),
        Some(S::Block(b)) => ends(b),
        Some(S::Loop(b)) => !breaks(b),
        _ => false,
    }
}

/// Whether a `break` in `body` leaves the loop whose body it is.
pub fn breaks(body: &[S]) -> bool {
    body.iter().any(|s| match s {
        S::Break => true,
        S::If(_, a, b) => breaks(a) || breaks(b),
        S::Block(b) => breaks(b),
        _ => false,
    })
}

fn continues(body: &[S]) -> bool {
    body.iter().any(|s| match s {
        S::Continue => true,
        S::If(_, a, b) => continues(a) || continues(b),
        S::Block(b) | S::Switch(_, b) => continues(b),
        _ => false,
    })
}

pub fn size(body: &[S]) -> usize {
    let mut n = 0;
    each(body, &mut |_| n += 1);
    n
}

/// Replaces `continue` of this loop by `by` + `continue`.
fn before_continue(body: &mut Vec<S>, by: &[S]) {
    let mut at = 0;
    while at < body.len() {
        match &mut body[at] {
            S::Continue => {
                body.splice(at..at, by.iter().cloned());
                at += by.len();
            }
            S::If(_, a, b) => {
                before_continue(a, by);
                before_continue(b, by);
            }
            S::Block(b) | S::Switch(_, b) => before_continue(b, by),
            _ => {}
        }
        at += 1;
    }
}

fn is_zero(e: &E) -> bool {
    matches!(e, E::Num(0, _))
}
fn is_one(e: &E) -> bool {
    matches!(e, E::Num(n, _) if *n != 0)
}

/// Every loop as `Loop`, blocks without declarations and `do { } while (0)` opened up, assignments taken out of commas.
/// `if (c) { L: A } else { if (d) goto L; B }` as `if (c || d) { A } else { B }`, and with the arms the other way round.
pub fn join_tests(body: &mut Vec<S>) {
    let mut to: BTreeMap<String, usize> = BTreeMap::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            *to.entry(l.clone()).or_default() += 1;
        }
    });
    fn go(body: &mut Vec<S>, to: &BTreeMap<String, usize>) {
        for s in body.iter_mut() {
            for b in bodies_mut(s) {
                go(b, to);
            }
            let S::If(c, a, b) = s else { continue };
            let mut entry = |held: &Vec<S>, jumps: &Vec<S>| match (held.first(), jumps.first()) {
                (Some(S::Label(l)), Some(S::If(d, g, e))) if e.is_empty() && *g == [S::Goto(l.clone())] && to.get(l) == Some(&1) => Some(d.clone()),
                _ => None,
            };
            if let Some(d) = entry(a, b) {
                *c = bin("||", c.clone(), d);
                a.remove(0);
                b.remove(0);
            } else if let Some(d) = entry(b, a) {
                *c = bin("&&", c.clone(), not(&d));
                b.remove(0);
                a.remove(0);
            }
        }
    }
    go(body, &to);
}

pub fn plain_loops(body: Vec<S>) -> Vec<S> {
    let mut out = vec![];
    for s in body {
        match s {
            S::If(c, a, b) => {
                // a condition with a side effect in front: (x = f(), x == 1)
                let (mut before, c) = split_commas(c);
                out.append(&mut before);
                if is_zero(&c) {
                    out.extend(plain_loops(b));
                } else if is_one(&c) {
                    out.extend(plain_loops(a));
                } else {
                    out.push(S::If(c, plain_loops(a), plain_loops(b)));
                }
            }
            S::Loop(b) => out.push(S::Loop(plain_loops(b))),
            S::While(c, b) => {
                let mut b = plain_loops(b);
                if !is_one(&c) {
                    b.insert(0, S::If(not(&c), vec![S::Break], vec![]));
                }
                out.push(S::Loop(b));
            }
            S::Do(b, c) => {
                let mut b = plain_loops(b);
                if is_zero(&c) {
                    if !breaks(&b) && !continues(&b) {
                        out.append(&mut b);
                    } else {
                        out.push(S::Do(b, c));
                    }
                    continue;
                }
                let test = if is_one(&c) { vec![] } else { vec![S::If(not(&c), vec![S::Break], vec![])] };
                before_continue(&mut b, &test);
                b.extend(test);
                out.push(S::Loop(b));
            }
            S::For(a, c, n, b) => {
                if let Some(a) = a {
                    out.extend(statements(a));
                }
                let mut b = plain_loops(b);
                let step: Vec<S> = n.map_or(vec![], statements);
                before_continue(&mut b, &step);
                if !ends(&b) {
                    b.extend(step);
                }
                if let Some(c) = c.filter(|c| !is_one(c)) {
                    b.insert(0, S::If(not(&c), vec![S::Break], vec![]));
                }
                out.push(S::Loop(b));
            }
            S::Switch(e, b) => out.push(S::Switch(e, plain_loops(b))),
            S::Block(b) => {
                let b = plain_loops(b);
                if b.iter().any(|s| matches!(s, S::Decl(_) | S::Raw(_))) {
                    out.push(S::Block(b));
                } else {
                    out.extend(b);
                }
            }
            S::Expr(e) => out.extend(statements(e)),
            S::Return(Some(E::Num(v, t))) => out.push(S::Return(Some(E::Num(v, t)))),
            s => out.push(s),
        }
    }
    out
}

fn split_commas(e: E) -> (Vec<S>, E) {
    match e {
        E::Comma(a, b) => {
            let mut before = statements(*a);
            let (more, last) = split_commas(*b);
            before.extend(more);
            (before, last)
        }
        e => (vec![], e),
    }
}

/// An expression statement as statements: `a = 0, b = 1` as two, `x++` as `x += 1`, `a = b = 0` as `b = 0; a = 0`.
pub fn statements(e: E) -> Vec<S> {
    match e {
        E::Comma(a, b) => {
            let mut out = statements(*a);
            out.extend(statements(*b));
            out
        }
        E::Post(op, a) | E::Un(op @ ("++" | "--"), a) if matches!(*a, E::Id(_)) => {
            vec![S::Expr(E::Asg(if op == "++" { "+=" } else { "-=" }, a, Box::new(num(1))))]
        }
        // m2c's `(s8 *)p += 2`, which only GCC reads: a step in bytes
        E::Asg(op @ ("+=" | "-="), a, b) if matches!(&*a, E::Cast(t, x) if t.ptr > 0 && matches!(**x, E::Id(_))) => {
            let E::Cast(t, x) = *a else { unreachable!() };
            let sum = bin(if op == "+=" { "+" } else { "-" }, E::Cast(t, x.clone()), *b);
            vec![S::Expr(E::Asg("=", x, Box::new(cast(Ty::to("void"), sum))))]
        }
        E::Asg("=", a, b) if matches!(&*a, E::Id(_)) && matches!(&*b, E::Asg("=", x, y) if matches!(**x, E::Id(_)) && matches!(**y, E::Num(..))) => {
            let E::Asg(_, x, y) = *b else { unreachable!() };
            vec![S::Expr(E::Asg("=", x, y.clone())), S::Expr(E::Asg("=", a, y))]
        }
        // `x <<= 16`: a value to carry like any other
        E::Asg(op @ ("<<=" | ">>="), a, b) if matches!(*a, E::Id(_)) => {
            vec![S::Expr(E::Asg("=", a.clone(), Box::new(bin(if op == "<<=" { "<<" } else { ">>" }, *a, *b))))]
        }
        e => vec![S::Expr(e)],
    }
}

/// Turns the gotos of `body` into loops, `else` arms, `break` and copies of short endings, as far as they go.
pub fn structure(mut body: Vec<S>) -> Vec<S> {
    let mut named = 0;
    for _ in 0..40 {
        let before = body.clone();
        name_jumps(&mut body, &mut named);
        copy_case_tails(&mut body);
        goto_loops(&mut body);
        let none = Falls::default();
        tidy(&mut body, &none);
        copy_endings(&mut body);
        drop_labels(&mut body);
        if body == before {
            break;
        }
    }
    body
}

/// Where a loop holds a label jumped back to, its own `break` and `continue` become gotos: that label is a loop soon.
fn name_jumps(body: &mut Vec<S>, named: &mut usize) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            name_jumps(b, named);
        }
        if let S::Loop(b) = &mut body[k] {
            if turns_back(b) && (breaks(b) || continues(b)) && *named < 40 {
                *named += 1;
                let (next, past) = (format!("__next_{named}"), format!("__past_{named}"));
                to_gotos(b, &next, &past);
                b.push(S::Label(next));
                body.insert(k + 1, S::Label(past));
            }
        }
        k += 1;
    }
}

fn turns_back(body: &[S]) -> bool {
    body.iter().enumerate().any(|(k, s)| match s {
        S::Label(l) => gotos(&body[k + 1..], l) > 0,
        S::If(_, a, b) => turns_back(a) || turns_back(b),
        S::Block(b) => turns_back(b),
        _ => false,
    })
}

/// `break` and `continue` of the loop with this body as gotos.
fn to_gotos(body: &mut Vec<S>, next: &str, past: &str) {
    for s in body.iter_mut() {
        match s {
            S::Break => *s = S::Goto(past.into()),
            S::Continue => *s = S::Goto(next.into()),
            S::If(_, a, b) => {
                to_gotos(a, next, past);
                to_gotos(b, next, past);
            }
            S::Block(b) => to_gotos(b, next, past),
            S::Switch(_, b) if continues(b) => {
                each_continue(b, next);
            }
            _ => {}
        }
    }
}

fn each_continue(body: &mut Vec<S>, next: &str) {
    for s in body.iter_mut() {
        match s {
            S::Continue => *s = S::Goto(next.into()),
            S::If(_, a, b) => {
                each_continue(a, next);
                each_continue(b, next);
            }
            S::Block(b) | S::Switch(_, b) => each_continue(b, next),
            _ => {}
        }
    }
}

/// A label jumped back to becomes a loop, the last (innermost) label first.
fn goto_loops(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            goto_loops(b);
        }
    }
    let mut p = body.len();
    while p > 0 {
        p -= 1;
        let S::Label(l) = &body[p] else { continue };
        let l = l.clone();
        let Some(q) = (p + 1..body.len()).rev().find(|&k| mentions_goto(&body[k], &l)) else { continue };
        if gotos(&body[..p], &l) > 0 {
            continue; // also jumped into from above
        }
        let mut inside: Vec<S> = body[p + 1..=q].to_vec();
        if breaks(&inside) || continues(&inside) {
            continue; // those of a loop around this one
        }
        if inside.iter().any(|s| matches!(s, S::Case(_) | S::Default)) {
            continue; // a tail the cases of a `switch` share
        }
        if !to_continue(&mut inside, &l) {
            continue;
        }
        // a label inside that something outside jumps to would be entered in the middle: leave it
        let mut labels = vec![];
        each(&inside, &mut |s| {
            if let S::Label(x) = s {
                labels.push(x.clone());
            }
        });
        if labels.iter().any(|x| gotos(&body[..p], x) + gotos(&body[q + 1..], x) > 0) {
            continue;
        }
        if inside.iter().any(|s| matches!(s, S::Decl(_))) {
            continue;
        }
        if !ends(&inside) {
            inside.push(S::Break);
        }
        body.splice(p + 1..=q, [S::Loop(inside)]);
    }
}

/// `goto l` as `continue`; false when one is inside another loop.
fn to_continue(body: &mut Vec<S>, l: &str) -> bool {
    let mut good = true;
    for s in body.iter_mut() {
        match s {
            S::Goto(g) if g == l => *s = S::Continue,
            S::If(_, a, b) => good &= to_continue(a, l) && to_continue(b, l),
            S::Block(b) | S::Switch(_, b) => good &= to_continue(b, l),
            s => good &= !mentions_goto(s, l),
        }
    }
    good
}

/// The labels control reaches with nothing in between: at the end of this list, on `break`, on `continue`.
#[derive(Clone, Default)]
struct Falls {
    end: Names,
    brk: Names,
    cont: Names,
    /// In a loop's own body, not in a switch: `break` may be written.
    may_break: bool,
    may_continue: bool,
    /// The end of this list is the end of the loop's body.
    tail: bool,
}

fn tidy(body: &mut Vec<S>, f: &Falls) {
    // nothing after a jump is reached, up to the next label
    let mut k = 0;
    while k < body.len() {
        if ends(&body[k..=k]) {
            let next = body[k + 1..].iter().position(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default)).map_or(body.len(), |n| k + 1 + n);
            // a loop that only returns still has its label after it
            body.drain(k + 1..next);
        }
        k += 1;
    }
    let mut k = body.len();
    while k > 0 {
        k -= 1;
        // what follows statement k
        let mut end: Names = BTreeSet::new();
        let mut last = true;
        for s in &body[k + 1..] {
            if let S::Label(l) = s {
                end.insert(l.clone());
            } else {
                last = false;
                break;
            }
        }
        if last {
            end.extend(f.end.iter().cloned());
        }
        let inner = Falls { end: end.clone(), tail: last && f.tail, ..f.clone() };
        match &mut body[k] {
            S::If(_, a, b) => {
                tidy(a, &inner);
                tidy(b, &inner);
            }
            S::Block(b) => tidy(b, &inner),
            S::Loop(b) => tidy(b, &Falls { end: Names::new(), brk: end.clone(), cont: b.iter().rev().map_while(|s| if let S::Label(l) = s { Some(l.clone()) } else { None }).collect(), may_break: true, may_continue: true, tail: true }),
            S::Switch(_, b) => tidy(b, &Falls { end: end.clone(), brk: end.clone(), cont: f.cont.clone(), may_break: true, may_continue: f.may_continue, tail: false }),
            S::Goto(l) => {
                if end.contains(l) {
                    body.remove(k);
                    continue;
                }
                if f.may_break && f.brk.contains(l) {
                    body[k] = S::Break;
                } else if f.may_continue && f.cont.contains(l) {
                    body[k] = S::Continue;
                }
            }
            S::Continue if last && f.tail => {
                body.remove(k);
                continue;
            }
            _ => {}
        }
        arms(body, k, f, last);
    }
}

/// The shapes of one `if` and what follows it.
fn arms(body: &mut Vec<S>, k: usize, f: &Falls, last: bool) {
    let S::If(c, a, b) = &body[k] else {
        // a loop whose other way out jumps past what follows it: that follows in the found arm instead
        if let S::Loop(_) = &body[k] {
            rotate(body, k, f);
        }
        return;
    };
    let (c, a, b) = (c.clone(), a.clone(), b.clone());
    if a.is_empty() && b.is_empty() {
        if pure(&c) {
            body.remove(k);
        } else {
            body[k] = S::Expr(c);
        }
        return;
    }
    if a.is_empty() {
        body[k] = S::If(not(&c), b, vec![]);
        return;
    }
    let jump = |x: &[S]| matches!(x, [S::Break] | [S::Continue] | [S::Goto(_)] | [S::Return(None)] | [S::Return(Some(E::Num(..) | E::Id(_)))]);
    // if (c) { ... jump; } else { rest }  ->  if (c) { ... jump; } rest
    if !b.is_empty() && ends(&a) {
        let mut rest = b;
        body[k] = S::If(c, a, vec![]);
        body.splice(k + 1..k + 1, rest.drain(..));
        return;
    }
    if !b.is_empty() && ends(&b) && jump(&b) {
        body[k] = S::If(not(&c), b, vec![]);
        body.splice(k + 1..k + 1, a);
        return;
    }
    // if (c) { A } else { B; if (d) continue; } break;   ->   if (c) { A; break; } B; if (d) continue; break;
    if !b.is_empty() && f.tail && body[k + 1..] == [S::Break] && (continues(&a) != continues(&b)) {
        let (c, mut a, b) = if continues(&b) { (c, a, b) } else { (not(&c), b, a) };
        a.push(S::Break);
        body.truncate(k);
        body.push(S::If(c, a, vec![]));
        body.extend(b);
        body.push(S::Break);
        return;
    }
    if !b.is_empty() {
        return;
    }
    // if (c) { A; goto X; } B; X:   ->   if (c) { A } else { B } X:
    if let Some(S::Goto(l)) = a.last() {
        if let Some(n) = body[k + 1..].iter().position(|s| matches!(s, S::Label(x) if x == l)) {
            let between = body[k + 1..k + 1 + n].to_vec();
            let labels: Vec<_> = between.iter().filter_map(|s| if let S::Label(x) = s { Some(x.clone()) } else { None }).collect();
            if !between.is_empty() && !between.iter().any(|s| matches!(s, S::Case(_) | S::Default | S::Decl(_))) && labels.is_empty() {
                let a = a[..a.len() - 1].to_vec();
                let new = if a.is_empty() { S::If(not(&c), between, vec![]) } else { S::If(c, a, between) };
                body.splice(k..k + 1 + n, [new]);
                return;
            }
        } else if f.end.contains(l) && k + 1 < body.len() && !body[k + 1..].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default | S::Decl(_))) {
            let rest = body.split_off(k + 1);
            let a = a[..a.len() - 1].to_vec();
            body[k] = if a.is_empty() { S::If(not(&c), rest, vec![]) } else { S::If(c, a, rest) };
            return;
        }
    }
    let rest = body[k + 1..].to_vec();
    if f.tail && !last && !rest.iter().any(|s| matches!(s, S::Label(_) | S::Decl(_) | S::Case(_) | S::Default)) {
        // if (c) { A; continue; } R   ->   R in the else arm, or turned round when R only leaves the loop
        if a.last() == Some(&S::Continue) {
            let a = a[..a.len() - 1].to_vec();
            if ends(&rest) {
                body.truncate(k);
                body.push(S::If(not(&c), rest, vec![]));
                body.extend(a);
            } else if a.is_empty() {
                body.truncate(k);
                body.push(S::If(not(&c), rest, vec![]));
            } else {
                body.truncate(k);
                body.push(S::If(c, a, rest));
            }
            return;
        }
        // if (c) { A } break;   ->   if (!c) break; A; break;
        if rest == [S::Break] && !ends(&a) && size(&a) > 1 && (continues(&a) || a.iter().any(|s| matches!(s, S::If(..)))) {
            body.truncate(k);
            body.push(S::If(not(&c), vec![S::Break], vec![]));
            body.extend(a);
            body.push(S::Break);
            return;
        }
    }
    // if (c) break; break;
    if a == rest && ends(&a) && pure(&c) {
        body.remove(k);
    }
}

/// `loop { ... if (found) break; ... goto past; } F (never falls through) past:` with F moved into the found arm.
fn rotate(body: &mut Vec<S>, k: usize, f: &Falls) {
    let S::Loop(inner) = &body[k] else { return };
    if let Some(S::If(_, over, e)) = inner.last() {
        // loop { ...; if (done) { A; return; } } with A as the code after the loop. Where that is taken by the code for
        // a found item, `if (found) break;`, that code goes into the found arm
        let plain = |b: &[S]| {
            let mut y = true;
            each(b, &mut |s| y &= !matches!(s, S::Label(_) | S::Case(_) | S::Default | S::Decl(_)));
            y && !breaks(b) && !continues(b)
        };
        let clean = e.is_empty() && matches!(over.last(), Some(S::Return(_))) && plain(over);
        let found = count_breaks(inner);
        let rest = body[k + 1..].to_vec();
        if clean && (found == 0 || found == 1 && !rest.is_empty() && ends(&rest) && plain(&rest) && size(&rest) < 60) {
            let over = over.clone();
            let mut new = inner.clone();
            if found == 1 {
                replace_breaks(&mut new, &rest);
                body.truncate(k + 1);
            }
            let n = new.len();
            if let S::If(_, a, _) = &mut new[n - 1] {
                *a = vec![S::Break];
            }
            body[k] = S::Loop(new);
            let labelled = body[k + 1..].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default));
            if !labelled {
                body.truncate(k + 1);
            }
            body.splice(k + 1..k + 1, over);
            return;
        }
    }
    let rest: Vec<S> = body[k + 1..].iter().take_while(|s| !matches!(s, S::Label(_) | S::Case(_) | S::Default)).cloned().collect();
    if rest.is_empty() || !ends(&rest) || rest.iter().any(|s| matches!(s, S::Decl(_))) {
        return;
    }
    let mut reached: Names = BTreeSet::new();
    let after = &body[k + 1 + rest.len()..];
    let mut all = true;
    for s in after {
        if let S::Label(l) = s {
            reached.insert(l.clone());
        } else {
            all = false;
            break;
        }
    }
    if all {
        reached.extend(f.end.iter().cloned());
    }
    let out: Vec<_> = reached.iter().filter(|l| gotos(inner, l) > 0).cloned().collect();
    let found = count_breaks(inner);
    if out.is_empty() || found == 0 || (found > 1 && size(&rest) > 4) || size(&rest) > 60 {
        return;
    }
    // the exit that goes past must be this loop's own statement, or `break` can't stand for it
    let mut new = inner.clone();
    if breaks(&rest) || continues(&rest) {
        return;
    }
    replace_breaks(&mut new, &rest);
    if !out.iter().all(|l| to_break(&mut new, l)) {
        return;
    }
    let n = rest.len();
    body.splice(k..k + 1 + n, [S::Loop(new)]);
}

pub fn count_breaks(body: &[S]) -> usize {
    body.iter()
        .map(|s| match s {
            S::Break => 1,
            S::If(_, a, b) => count_breaks(a) + count_breaks(b),
            S::Block(b) => count_breaks(b),
            _ => 0,
        })
        .sum()
}

fn replace_breaks(body: &mut Vec<S>, by: &[S]) {
    let mut at = 0;
    while at < body.len() {
        match &mut body[at] {
            S::Break => {
                body.splice(at..=at, by.iter().cloned());
                at += by.len();
                continue;
            }
            S::If(_, a, b) => {
                replace_breaks(a, by);
                replace_breaks(b, by);
            }
            S::Block(b) => replace_breaks(b, by),
            _ => {}
        }
        at += 1;
    }
}

fn to_break(body: &mut Vec<S>, l: &str) -> bool {
    let mut good = true;
    for s in body.iter_mut() {
        match s {
            S::Goto(g) if g == l => *s = S::Break,
            S::If(_, a, b) => good &= to_break(a, l) && to_break(b, l),
            S::Block(b) => good &= to_break(b, l),
            s => good &= !mentions_goto(s, l),
        }
    }
    good
}

/// `goto X` where X's code is a short run that ends: a copy of it, or the run itself when nothing else reaches it.
fn copy_endings(body: &mut Vec<S>) {
    let mut found: Option<(String, Vec<S>)> = None;
    let mut seek = |list: &Vec<S>| {
        for (k, s) in list.iter().enumerate() {
            let S::Label(l) = s else { continue };
            if found.is_some() {
                return;
            }
            let mut run: Vec<S> = vec![];
            for s in &list[k + 1..] {
                match s {
                    S::Label(_) => continue,
                    S::Case(_) | S::Default | S::Decl(_) => return,
                    s => run.push(s.clone()),
                }
                if ends(&run) {
                    break;
                }
            }
            if !ends(&run) || size(&run) > 3 || !matches!(run.last(), Some(S::Return(_))) {
                continue;
            }
            found = Some((l.clone(), run));
        }
    };
    fn lists<'a>(b: &'a Vec<S>, f: &mut dyn FnMut(&'a Vec<S>)) {
        f(b);
        for s in b {
            for x in bodies(s) {
                lists(x, f);
            }
        }
    }
    lists(body, &mut |l| seek(l));
    let Some((l, run)) = found else { return };
    run_for_goto(body, &l, &run);
}

/// `case 4: ... L: A; goto M; case 5: ... goto L;`: the tail two cases share (cross-jumping), written out in each.
fn copy_case_tails(body: &mut Vec<S>) {
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            *all.entry(l.clone()).or_default() += 1;
        }
    });
    fn find(b: &mut Vec<S>, all: &BTreeMap<String, usize>) -> Option<(String, Vec<S>)> {
        for s in b.iter_mut() {
            if let S::Switch(_, b) = s {
                for k in 0..b.len() {
                    let S::Label(l) = &b[k] else { continue };
                    let own = gotos(b, l);
                    let n = (k + 1..b.len()).find(|&n| ends(&b[n..=n]) || matches!(b[n], S::Label(_) | S::Case(_) | S::Default | S::Decl(_)));
                    let Some(n) = n.filter(|&n| own > 0 && all.get(l) == Some(&own) && ends(&b[n..=n])) else { continue };
                    let run = b[k + 1..=n].to_vec();
                    let mut plain = true;
                    each(&run, &mut |s| plain &= !matches!(s, S::Label(_) | S::Loop(_) | S::Switch(..)));
                    // `break` leaves the switch from any of its cases, but not from a loop or a switch in one
                    let mut held = false;
                    if breaks(&run) || continues(&run) {
                        each(b, &mut |s| held |= matches!(s, S::Loop(_) | S::Do(..) | S::Switch(..)) && mentions_goto(s, l));
                    }
                    if plain && !held && gotos(&run, l) == 0 && size(&run) <= TAIL && size(&run) * own <= COPIES {
                        let l = l.clone();
                        b.remove(k);
                        return Some((l, run));
                    }
                }
            }
            for x in bodies_mut(s) {
                if let Some(f) = find(x, all) {
                    return Some(f);
                }
            }
        }
        None
    }
    if let Some((l, run)) = find(body, &all) {
        run_for_goto(body, &l, &run);
    }
}

/// Each `goto l` as the run of statements.
fn run_for_goto(b: &mut Vec<S>, l: &str, run: &[S]) {
    let mut k = 0;
    while k < b.len() {
        if matches!(&b[k], S::Goto(g) if g == l) {
            b.splice(k..=k, run.iter().cloned());
            k += run.len();
            continue;
        }
        for x in bodies_mut(&mut b[k]) {
            run_for_goto(x, l, run);
        }
        k += 1;
    }
}

/// The most statements a shared tail may have, and all its copies together.
const TAIL: usize = 14;
const COPIES: usize = 60;

/// `goto L` into an arm of an `if` elsewhere, which m2c writes for a tail the compiler shared (cross-jumping): the tail
/// from L on is copied to each jump, followed by a jump to what comes after that `if`. False when no label is one.
fn copy_tail(body: &mut Vec<S>, made: &mut usize) -> bool {
    /// Finds the last arm with such a label below `list` and takes the label out: the label, its tail, and the one behind.
    fn find(list: &mut Vec<S>, all: &BTreeMap<String, usize>, made: usize) -> Option<(String, Vec<S>)> {
        for k in (0..list.len()).rev() {
            let mut found = None;
            if let S::If(_, a, b) = &mut list[k] {
                for arm in [b, a] {
                    if found.is_some() {
                        break;
                    }
                    if let Some(at) = arm.iter().rposition(|s| matches!(s, S::Label(l) if all.contains_key(l))) {
                        let S::Label(l) = arm[at].clone() else { unreachable!() };
                        let tail = arm[at + 1..].to_vec();
                        let mut plain = true;
                        each(&tail, &mut |s| plain &= !matches!(s, S::Label(_) | S::Decl(_) | S::Case(_) | S::Default | S::Loop(_) | S::Switch(..)));
                        let n = size(&tail);
                        if plain && !breaks(&tail) && !continues(&tail) && n <= TAIL && n * all[&l] <= COPIES && gotos(&tail, &l) == 0 {
                            arm.remove(at);
                            found = Some((l, tail));
                        }
                    }
                }
            }
            if let Some((l, mut run)) = found {
                if !ends(&run) {
                    let past = format!("__tail_{made}");
                    run.push(S::Goto(past.clone()));
                    list.insert(k + 1, S::Label(past));
                }
                return Some((l, run));
            }
            for x in bodies_mut(&mut list[k]) {
                if let Some(f) = find(x, all, made) {
                    return Some(f);
                }
            }
        }
        None
    }
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            *all.entry(l.clone()).or_default() += 1;
        }
    });
    let Some((l, run)) = find(body, &all, *made) else { return false };
    *made += 1;
    run_for_goto(body, &l, &run);
    true
}

/// `if (a) { if (b) { goto L; } }` is `if (a && b) { goto L; }`: one jump over what follows, which is then an `if`.
fn join_jumps(body: &mut Vec<S>) -> bool {
    let mut done = false;
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            done |= join_jumps(b);
        }
        let new = match s {
            S::If(c, a, b) if b.is_empty() => match &a[..] {
                [S::If(d, x, y)] if y.is_empty() && matches!(x[..], [S::Goto(_)]) => Some(S::If(chain("&&", c.clone(), d.clone()), x.clone(), vec![])),
                _ => None,
            },
            _ => None,
        };
        if let Some(new) = new {
            *s = new;
            done = true;
        }
    }
    done
}

/// `if (c) { A; goto L; } R` with R never coming out of its end is `if (!c) { R } A; goto L;`: the jump is then at the end
/// of its list, where it may be a jump to what follows anyway. Whether one was turned.
fn turn_jumps(body: &mut Vec<S>) -> bool {
    let mut done = false;
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            done |= turn_jumps(b);
        }
    }
    for k in 0..body.len() {
        let rest = &body[k + 1..];
        let turns = match &body[k] {
            S::If(_, a, b) => b.is_empty() && matches!(a.last(), Some(S::Goto(_))) && !matches!(rest.last(), Some(S::Goto(_))),
            _ => false,
        };
        if turns && ends(rest) && !rest.iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default | S::Decl(_))) {
            let rest = body.split_off(k + 1);
            let Some(S::If(c, a, _)) = body.pop() else { unreachable!() };
            body.push(S::If(not(&c), rest, vec![]));
            body.extend(a);
            return true;
        }
    }
    done
}

/// How many labels are left.
fn labels(body: &[S]) -> usize {
    let mut n = 0;
    each(body, &mut |s| n += matches!(s, S::Label(_)) as usize);
    n
}

/// `structure`, with jumps turned round when that leaves fewer labels.
pub fn structure_turned(body: Vec<S>) -> Vec<S> {
    let mut body = structure(body);
    while labels(&body) > 0 {
        let mut new = body.clone();
        for _ in 0..8 {
            if !turn_jumps(&mut new) {
                break;
            }
            new = structure(new);
        }
        if labels(&new) >= labels(&body) {
            break;
        }
        body = new;
    }
    body
}

/// `structure`, with the tails the compiler shared written out in each arm again where labels are left.
pub fn structure_tails(body: Vec<S>) -> Vec<S> {
    let mut body = structure(body);
    if join_jumps(&mut body) {
        body = structure(body);
    }
    let most = size(&body) * 2 + COPIES;
    let mut made = 0;
    while made < 24 && size(&body) < most && copy_tail(&mut body, &mut made) {
        body = structure(body);
    }
    body
}

/// `a || b || c` for `a || (b || c)`.
fn chain(op: &'static str, a: E, b: E) -> E {
    match b {
        E::Bin(o, x, y) if o == op => bin(op, chain(op, a, *x), *y),
        b => bin(op, a, b),
    }
}

/// Arms that say the same become one: `if (a) X else if (b) X` is `if (a || b) X`, `if (a) { if (b) Y else X } else X`
/// is `if (a && b) Y else X`.
pub fn join_arms(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            join_arms(b);
        }
        while let S::If(c, a, b) = s {
            if a.is_empty() {
                break;
            }
            let new = match (&a[..], &b[..]) {
                (a, b) if a == b && pure(c) => {
                    *s = S::Block(a.to_vec());
                    break;
                }
                (_, [S::If(d, x, y)]) if x == a => S::If(chain("||", c.clone(), d.clone()), a.clone(), y.clone()),
                (_, [S::If(d, x, y)]) if y == a => S::If(chain("||", c.clone(), not(d)), a.clone(), x.clone()),
                ([S::If(d, x, y)], _) if x == b && !b.is_empty() => S::If(chain("||", not(c), d.clone()), b.clone(), y.clone()),
                // (a test right above a loop is the first test of its `for`)
                ([S::If(d, x, y)], _) if y == b && !matches!(x.last(), Some(S::Loop(_))) => S::If(chain("&&", c.clone(), d.clone()), x.clone(), b.clone()),
                _ => break,
            };
            *s = new;
        }
    }
    if body.iter().any(|s| matches!(s, S::Block(b) if !b.iter().any(|s| matches!(s, S::Decl(_))))) {
        *body = std::mem::take(body).into_iter().flat_map(|s| match s {
            S::Block(b) if !b.iter().any(|s| matches!(s, S::Decl(_))) => b,
            s => vec![s],
        }).collect();
    }
}

/// `x == 4` or `x < 5`: the value looked at, and what the test says for a value of it.
fn compared(c: &E) -> Option<(&E, &'static str, i64)> {
    let E::Bin(op @ ("==" | "!=" | "<" | ">=" | ">" | "<="), a, b) = c else { return None };
    match (&**a, &**b) {
        (x, E::Num(k, t)) if pure(x) && !matches!(x, E::Num(..)) && !t.ends_with(['u', 'U']) => Some((x, op, *k)),
        _ => None,
    }
}

/// The compare tree GCC and IDO make of a `switch` with few cases, `if (x != 4) { if (x < 5) { if (x == 3) A } else if
/// (x == 5) B } else C`, as that `switch`, its cases in the order of their values.
pub fn switches(body: &mut Vec<S>) -> usize {
    let mut n = 0;
    for s in body.iter_mut() {
        if let Some(new) = one_switch(s) {
            *s = new;
            n += 1;
        }
        for b in bodies_mut(s) {
            n += switches(b);
        }
    }
    n
}

fn one_switch(s: &S) -> Option<S> {
    let S::If(c, ..) = s else { return None };
    let (x, ..) = compared(c)?;
    /// The tests of the tree below `s` and whether one of them splits the values in two.
    fn tests(s: &[S], x: &E, out: &mut BTreeSet<i64>, split: &mut bool) {
        if let [S::If(c, a, b)] = s {
            if let Some((_, op, k)) = compared(c).filter(|t| t.0 == x) {
                if matches!(op, "==" | "!=") {
                    out.insert(k);
                } else {
                    *split = true;
                }
                tests(a, x, out, split);
                tests(b, x, out, split);
            }
        }
    }
    fn leaf<'a>(s: &'a [S], x: &E, v: i64) -> &'a [S] {
        if let [S::If(c, a, b)] = s {
            if let Some((_, op, k)) = compared(c).filter(|t| t.0 == x) {
                let yes = match op {
                    "==" => v == k,
                    "!=" => v != k,
                    "<" => v < k,
                    ">=" => v >= k,
                    ">" => v > k,
                    _ => v <= k,
                };
                return leaf(if yes { a } else { b }, x, v);
            }
        }
        s
    }
    let whole = std::slice::from_ref(s);
    let (mut at, mut split) = (BTreeSet::new(), false);
    tests(whole, x, &mut at, &mut split);
    if at.len() < 3 || !split {
        return None;
    }
    // every value without a case of its own goes one way
    let other = leaf(whole, x, i64::from(i32::MIN));
    for v in at.iter().flat_map(|k| [k - 1, k + 1]).chain([i64::from(i32::MAX)]) {
        if !at.contains(&v) && leaf(whole, x, v) != other {
            return None;
        }
    }
    let mut cases: Vec<(Vec<i64>, &[S])> = vec![];
    for k in &at {
        let to = leaf(whole, x, *k);
        if to == other {
            continue;
        }
        match cases.iter_mut().find(|c| c.1 == to) {
            Some(c) => c.0.push(*k),
            None => cases.push((vec![*k], to)),
        }
    }
    let plain = |b: &[S]| {
        let mut y = !breaks(b);
        each(b, &mut |s| y &= !matches!(s, S::Label(_) | S::Decl(_)));
        y
    };
    if cases.len() < 2 || !cases.iter().all(|c| plain(c.1)) || !plain(other) {
        return None;
    }
    let mut out = vec![];
    let mut arm = |head: Vec<S>, b: &[S]| {
        out.extend(head);
        out.extend(b.iter().cloned());
        if !ends(b) {
            out.push(S::Break);
        }
    };
    for (k, b) in &cases {
        arm(k.iter().map(|k| S::Case(num(*k))).collect(), b);
    }
    if !other.is_empty() {
        arm(vec![S::Default], other);
    }
    Some(S::Switch(x.clone(), out))
}

fn drop_labels(body: &mut Vec<S>) {
    let mut used = Names::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            used.insert(l.clone());
        }
    });
    fn go(b: &mut Vec<S>, used: &Names) {
        b.retain(|s| !matches!(s, S::Label(l) if !used.contains(l)));
        for s in b.iter_mut() {
            for x in bodies_mut(s) {
                go(x, used);
            }
        }
    }
    go(body, &used);
}

/// No assignment, step or call: evaluating it, once or not at all, changes nothing.
pub fn pure(e: &E) -> bool {
    let mut y = true;
    walk(e, &mut |x| y &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    y
}

/// Conditions that are known, and assignments of plain sums inside a test: `if ((x = i * 4) < n)` is `x = i * 4; if (x < n)`.
pub fn settle(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            settle(b, cx);
        }
        if let S::If(c, a, b) = &mut body[k] {
            if a.is_empty() && !b.is_empty() {
                *c = not(c);
                std::mem::swap(a, b);
            }
            if let Some(s) = lift_first(c, cx) {
                body.insert(k, s);
                k += 1;
            }
        }
        // x = 0; if (x) ...
        let known = match (k.checked_sub(1).map(|p| &body[p]), &body[k]) {
            (Some(S::Expr(E::Asg("=", x, v))), S::If(c, ..)) if matches!((&**x, &**v), (E::Id(_), E::Num(..))) => match (&**x, c) {
                (E::Id(n), c) if uses(c, n) && pure(c) => Some(subst(c.clone(), n, v)),
                _ => None,
            },
            (_, S::If(c, ..)) => Some(c.clone()),
            _ => None,
        };
        let truth = known.and_then(|c| match c {
            E::Num(v, _) => Some(v != 0),
            E::Un("!", a) => match *a {
                E::Num(v, _) => Some(v == 0),
                _ => None,
            },
            c => decide(&c, cx),
        });
        if let Some(y) = truth {
            let S::If(_, a, b) = body.remove(k) else { unreachable!() };
            let arm = if y { a } else { b };
            let n = arm.len();
            let leaves = ends(&arm);
            body.splice(k..k, arm);
            if leaves && !body[k + n..].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default | S::Decl(_))) {
                body.truncate(k + n);
            }
            k += n;
            continue;
        }
        // a loop left at the end of its first pass
        if let S::Loop(b) = &body[k] {
            if b.last() == Some(&S::Break) && count_breaks(b) == 1 && !continues(b) {
                let mut b = b.clone();
                b.pop();
                let n = b.len();
                body.splice(k..=k, b);
                k += n;
                continue;
            }
        }
        k += 1;
    }
}

/// Takes `x = sum` out of the front of a test.
fn lift_first(c: &mut E, cx: &Cx) -> Option<S> {
    match c {
        E::Asg("=", a, b) if matches!(**a, E::Id(_)) && pure(b) && !cx.loads(b) => {
            let a = (**a).clone();
            let s = S::Expr(std::mem::replace(c, a));
            Some(s)
        }
        E::Bin(op, a, b) => {
            if let Some(s) = lift_first(a, cx) {
                return Some(s);
            }
            if matches!(*op, "&&" | "||") || !matches!(**a, E::Num(..)) {
                return None;
            }
            lift_first(b, cx)
        }
        E::Un("!" | "-", a) | E::Cast(_, a) => lift_first(a, cx),
        _ => None,
    }
}

// --- what is read later ---

#[derive(Default)]
pub struct Live {
    pub labels: BTreeMap<String, Names>,
    /// The names read after each loop, by where the loop is in memory: for the tree this was made of, unchanged.
    pub loops: BTreeMap<usize, Names>,
    /// What each loop's top reads, so far.
    tops: BTreeMap<usize, Names>,
    pairs: bool,
    /// Assignments whose value nothing reads, by number in order of `each`.
    pub dead: BTreeSet<usize>,
    /// Pairs of names where the second still holds a value that is read later when the first is written.
    pub clash: BTreeSet<(String, String)>,
}

fn reads(e: &E, out: &mut Names) {
    match e {
        E::Asg("=", a, b) if matches!(**a, E::Id(_)) => reads(b, out),
        E::Id(n) => {
            out.insert(n.clone());
        }
        e => kids(e).into_iter().for_each(|k| reads(k, out)),
    }
}

impl Live {
    pub fn of(body: &[S]) -> Live {
        Live::with(body, false)
    }
    /// `pairs`: `clash` too.
    pub fn with(body: &[S], pairs: bool) -> Live {
        let mut l = Live { pairs, ..Live::default() };
        let mut settled = false;
        for _ in 0..12 {
            let was = l.labels.clone();
            l.loops.clear();
            l.dead.clear();
            let n = size(body);
            l.list(body, Names::new(), &Names::new(), &Names::new(), n);
            settled = was == l.labels;
            if settled {
                break;
            }
        }
        if !settled {
            // jumps it couldn't follow to the end: everything may be read
            l.dead.clear();
            let mut all = Names::new();
            each_expr(body, &mut |e| {
                if let E::Id(n) = e {
                    all.insert(n.clone());
                }
            });
            l.loops.values_mut().for_each(|x| x.extend(all.iter().cloned()));
        }
        l
    }
    fn list(&mut self, body: &[S], mut out: Names, brk: &Names, cont: &Names, end: usize) -> Names {
        let mut at = end;
        for s in body.iter().rev() {
            at -= size(std::slice::from_ref(s));
            out = self.one(s, out, brk, cont, at);
        }
        out
    }
    fn one(&mut self, s: &S, out: Names, brk: &Names, cont: &Names, at: usize) -> Names {
        let read = |e: &E, mut l: Names| {
            reads(e, &mut l);
            l
        };
        match s {
            S::Expr(E::Asg("=", a, b)) if matches!(**a, E::Id(_)) => {
                let E::Id(n) = &**a else { unreachable!() };
                let mut l = out;
                if self.pairs {
                    self.clash.extend(l.iter().filter(|x| *x != n && **b != id(x)).map(|x| (n.clone(), x.clone())));
                }
                if !l.remove(n) {
                    self.dead.insert(at);
                }
                read(b, l)
            }
            S::Expr(E::Asg(_, a, b)) if matches!(**a, E::Id(_)) => {
                let E::Id(n) = &**a else { unreachable!() };
                if self.pairs {
                    self.clash.extend(out.iter().filter(|x| *x != n).map(|x| (n.clone(), x.clone())));
                }
                if !out.contains(n) {
                    self.dead.insert(at);
                    return read(b, out);
                }
                read(b, out)
            }
            S::Expr(e) => read(e, out),
            S::Decl(v) => {
                let mut l = out;
                for v in v.iter().rev() {
                    l.remove(&v.name);
                    if let Some(e) = &v.init {
                        l = read(e, l);
                    }
                }
                l
            }
            S::If(c, a, b) => {
                let mid = at + 1 + size(a);
                let mut l = self.list(b, out.clone(), brk, cont, mid + size(b));
                l.extend(self.list(a, out, brk, cont, mid));
                read(c, l)
            }
            S::Loop(b) => {
                let me = s as *const S as usize;
                self.loops.entry(me).or_default().extend(out.iter().cloned());
                let mut top = self.tops.get(&me).cloned().unwrap_or_default();
                let dead = self.dead.clone();
                loop {
                    // what an unfinished round takes for unread doesn't count
                    self.dead = dead.clone();
                    let l = self.list(b, top.clone(), &out, &top, at + 1 + size(b));
                    if l.is_subset(&top) {
                        break;
                    }
                    top.extend(l);
                }
                self.tops.insert(me, top.clone());
                top
            }
            S::Do(b, _) => {
                let l = self.list(b, out.clone(), &out, &out, at + 1 + size(b));
                l
            }
            S::Switch(e, b) => {
                // entered at any case, or not at all
                let mut l = out.clone();
                let mut next = out.clone();
                let mut k = at + 1 + size(b);
                for s in b.iter().rev() {
                    k -= size(std::slice::from_ref(s));
                    next = self.one(s, next, &out, cont, k);
                    if matches!(s, S::Case(_) | S::Default) {
                        l.extend(next.iter().cloned());
                    }
                }
                read(e, l)
            }
            S::Block(b) => self.list(b, out, brk, cont, at + 1 + size(b)),
            S::Label(l) => {
                self.labels.entry(l.clone()).or_default().extend(out.iter().cloned());
                out
            }
            S::Goto(l) => self.labels.get(l).cloned().unwrap_or_default(),
            S::Break => brk.clone(),
            S::Continue => cont.clone(),
            S::Return(e) => e.as_ref().map_or(Names::new(), |e| read(e, Names::new())),
            S::While(..) | S::For(..) => {
                let mut l = out;
                each_expr(std::slice::from_ref(s), &mut |e| {
                    if let E::Id(n) = e {
                        l.insert(n.clone());
                    }
                });
                l
            }
            S::Case(_) | S::Default | S::Raw(_) => out,
        }
    }
}

/// The names whose address is taken, or that aren't plain scalars.
pub fn addressed(body: &[S]) -> Names {
    let mut out = Names::new();
    each_expr(body, &mut |e| {
        if let E::Un("&", a) = e {
            let mut a = &**a;
            while let E::Mem(b, _, false) | E::Index(b, _) = a {
                a = b;
            }
            if let E::Id(n) = a {
                out.insert(n.clone());
            }
        }
    });
    out
}

/// The members of a stack object the function gives another its address of: m2c draws the object as one word it knows
/// nothing of, `sp28`, and a local for each member the function sets itself, `sp3B`. Whoever is given `&sp28` reads `sp3B`, so
/// its stores are not dead. Those are the frame cells above an addressed one with a store that nothing in `body` reads: ask
/// it of the source as it came, since a rewrite leaves a spilled cursor without readers too.
pub fn frame_members(body: &[S]) -> Names {
    let own = addressed(body);
    let Some(low) = own.iter().filter_map(|n| stack_offset(n)).min() else { return Names::new() };
    // (what a `do` loop's next round reads is followed in a plain loop only)
    let body = &plain_loops(body.to_vec());
    let dead = Live::of(body).dead;
    let (mut stored, mut read) = (Names::new(), Names::new());
    let mut out = Names::new();
    let mut at = 0;
    each(body, &mut |s| {
        // (`x += 1.0f;` reads x for itself alone)
        let mine = match s {
            S::Expr(E::Asg(_, a, v)) if pure(v) => Some(&**a),
            S::Expr(E::Post(_, a) | E::Un("++" | "--", a)) => Some(&**a),
            _ => None,
        };
        let mine = if let Some(E::Id(n)) = mine { Some(n) } else { None };
        if let Some(n) = mine {
            stored.insert(n.clone());
            if dead.contains(&at) {
                out.insert(n.clone());
            }
        }
        own_reads(s, mine, &mut read);
        at += 1;
    });
    out.extend(stored.into_iter().filter(|n| !read.contains(n)));
    out.retain(|n| !own.contains(n) && stack_offset(n).is_some_and(|at| at > low));
    out
}

fn own_reads(s: &S, mine: Option<&String>, read: &mut Names) {
    for e in super::c_tree::own(s) {
        walk(e, &mut |e| if let E::Id(n) = e {
            if mine != Some(n) {
                read.insert(n.clone());
            }
        });
    }
}

/// `addressed`, the members of stack objects (`frame_members`), and every frame cell above one that nothing but its address is
/// known of (`M2C_UNK sp28;`) or that lies within a record: a call given the object may set those, so no value is carried past
/// it. As far as an array or a spilled pointer, which are their own, and not a cell that steps, which is a variable.
pub fn kept(body: &[S], cx: &Cx) -> Names {
    let mut out = addressed(body);
    let mut frame: Vec<(i64, &String, &Ty)> = cx.vars.iter().filter_map(|(n, t)| Some((stack_offset(n)?, n, t))).collect();
    frame.sort_by_key(|x| x.0);
    let mut steps = Names::new();
    each(body, &mut |s| if let S::Expr(E::Asg("+=" | "-=", a, _) | E::Post(_, a) | E::Un("++" | "--", a)) = s {
        if let E::Id(n) = &**a {
            steps.insert(n.clone());
        }
    });
    let mut members = frame_members(body);
    for (k, (at, n, t)) in frame.iter().enumerate() {
        let end = if t.ptr > 0 || !t.dims.is_empty() || !out.contains(*n) {
            continue;
        } else if t.base.starts_with("M2C_UNK") {
            i64::MAX
        } else if cx.unit.record(t).is_some() {
            at + cx.unit.size(t).unwrap_or(0)
        } else {
            continue;
        };
        let inside = frame[k + 1..].iter().take_while(|x| x.0 < end && x.2.dims.is_empty() && x.2.ptr == 0 && !out.contains(x.1));
        members.extend(inside.filter(|x| !steps.contains(x.1)).map(|x| x.1.clone()));
    }
    out.extend(members);
    out
}

/// Drops assignments to locals that nothing reads (their right side has no effect). Returns whether any went.
pub fn drop_dead(body: &mut Vec<S>, locals: &BTreeMap<String, Ty>, keep: &Names) -> bool {
    let mut any = false;
    for _ in 0..8 {
        let dead = Live::of(body).dead;
        let mut n = 0;
        let mut went = false;
        fn go(b: &mut Vec<S>, n: &mut usize, dead: &BTreeSet<usize>, locals: &BTreeMap<String, Ty>, keep: &Names, went: &mut bool) {
            let mut k = 0;
            while k < b.len() {
                let me = *n;
                *n += 1;
                let mut gone = false;
                if let S::Expr(E::Asg(_, a, v)) = &b[k] {
                    if let E::Id(x) = &**a {
                        gone = dead.contains(&me) && locals.contains_key(x) && !keep.contains(x) && pure(v);
                    }
                }
                for x in bodies_mut(&mut b[k]) {
                    go(x, n, dead, locals, keep, went);
                }
                if gone {
                    b.remove(k);
                    *went = true;
                } else {
                    k += 1;
                }
            }
            b.retain(|s| !matches!(s, S::If(c, x, y) if x.is_empty() && y.is_empty() && pure(c)));
        }
        go(body, &mut n, &dead, locals, keep, &mut went);
        any |= went;
        if !went {
            break;
        }
    }
    any
}

/// Every name a statement tree writes, and whether it stores to memory or calls.
pub fn writes(body: &[S]) -> (Names, bool) {
    let (mut names, mut memory) = (Names::new(), false);
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => {
            let mut a = &**a;
            while let E::Cast(_, b) = a {
                a = b;
            }
            match a {
                E::Id(n) => {
                    names.insert(n.clone());
                }
                _ => memory = true,
            }
        }
        E::Call(..) => memory = true,
        _ => {}
    });
    (names, memory)
}

/// Carries `x = e` to the reads of x while nothing in `e` changes, for each assignment `want` picks.
pub fn carry(body: &mut Vec<S>, want: &dyn Fn(&str, &E) -> Option<E>) {
    let mut env = BTreeMap::new();
    carry_list(body, &mut env, want);
}

fn strip_casts(mut e: &E) -> &E {
    while let E::Cast(_, a) = e {
        e = a;
    }
    e
}

type Env = BTreeMap<String, E>;

fn kill(env: &mut Env, names: &Names) {
    env.retain(|x, e| {
        let mut hit = names.contains(x);
        walk(e, &mut |k| hit |= matches!(k, E::Id(n) if names.contains(n)));
        !hit
    });
}

fn put(e: E, env: &Env) -> E {
    match e {
        E::Id(ref n) => env.get(n).cloned().unwrap_or(e),
        E::Un("&", a) if matches!(*a, E::Id(_)) => E::Un("&", a),
        E::Asg(op, a, b) if matches!(*a, E::Id(_)) => E::Asg(op, a, Box::new(put(*b, env))),
        E::Post(op, a) if matches!(*a, E::Id(_)) => E::Post(op, a),
        E::Un(op @ ("++" | "--"), a) if matches!(*a, E::Id(_)) => E::Un(op, a),
        e => map_kids(e, &mut |k| put(k, env)),
    }
}

fn put_in(e: &mut E, env: &Env) {
    let was = std::mem::replace(e, E::Num(0, String::new()));
    *e = put(was, env);
}

fn carry_list(body: &mut Vec<S>, env: &mut Env, want: &dyn Fn(&str, &E) -> Option<E>) {
    for s in body.iter_mut() {
        let written = writes(std::slice::from_ref(s)).0;
        match s {
            S::Expr(e) => {
                put_in(e, env);
                // x = t, where t is x + 1 from above: from here on t is x
                let mut same = None;
                if let E::Asg("=", a, b) = e {
                    if let E::Id(x) = &**a {
                        same = env.iter().find(|(t, v)| *t != x && strip_casts(b) == strip_casts(v) && uses(v, x)).map(|(t, _)| (t.clone(), id(x)));
                    }
                }
                kill(env, &written);
                if let Some((t, x)) = same {
                    env.insert(t, x);
                }
                if let E::Asg("=", a, b) = e {
                    if let E::Id(x) = &**a {
                        if let (true, Some(v)) = (pure(b) && !uses(b, x), want(x, b)) {
                            env.insert(x.clone(), v);
                        }
                    }
                }
            }
            S::Decl(v) => {
                for v in v.iter_mut() {
                    if let Some(e) = &mut v.init {
                        put_in(e, env);
                    }
                    kill(env, &[v.name.clone()].into());
                    if let Some(b) = &v.init {
                        if let (true, Some(e)) = (pure(b) && v.storage != "static" && !uses(b, &v.name), want(&v.name, b)) {
                            env.insert(v.name.clone(), e);
                        }
                    }
                }
            }
            S::If(c, a, b) => {
                put_in(c, env);
                kill(env, &writes(&[S::Expr(c.clone())]).0);
                let (mut x, mut y) = (env.clone(), env.clone());
                carry_list(a, &mut x, want);
                carry_list(b, &mut y, want);
                *env = match (ends(a), ends(b)) {
                    (true, true) => Env::new(),
                    (true, false) => y,
                    (false, true) => x,
                    _ => x.into_iter().filter(|(k, e)| y.get(k) == Some(e)).collect(),
                };
            }
            S::Loop(b) | S::Do(b, _) => {
                // x = t * 8 before the loop and again in it, where t stays: x is that all along
                let mut sets: BTreeMap<String, Vec<E>> = BTreeMap::new();
                each_expr(b, &mut |e| match e {
                    E::Asg("=", a, v) => {
                        if let E::Id(x) = &**a {
                            sets.entry(x.clone()).or_default().push((**v).clone());
                        }
                    }
                    E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => {
                        if let E::Id(x) = &**a {
                            sets.entry(x.clone()).or_default().push(E::Num(0, String::new()));
                        }
                    }
                    _ => {}
                });
                let held: Env = env.iter().filter(|(x, e)| written.contains(*x) && !written.iter().any(|w| uses(e, w)) && sets.get(*x).map_or(false, |v| v.iter().all(|v| strip_casts(v) == strip_casts(e)))).map(|(x, e)| (x.clone(), e.clone())).collect();
                kill(env, &written);
                env.extend(held);
                let mut x = env.clone();
                carry_list(b, &mut x, want);
                // only what held all along is known at a `break`
            }
            S::Switch(e, b) => {
                put_in(e, env);
                kill(env, &written);
                // each case starts from what held before the switch
                let mut x = env.clone();
                let mut from = 0;
                while from < b.len() {
                    let to = b[from + 1..].iter().position(|s| matches!(s, S::Case(_) | S::Default)).map_or(b.len(), |n| from + 1 + n);
                    let mut part: Vec<S> = b[from..to].to_vec();
                    x = env.clone();
                    carry_list(&mut part, &mut x, want);
                    let n = part.len();
                    b.splice(from..to, part);
                    from += n;
                }
                let _ = x;
            }
            S::Block(b) => carry_list(b, env, want),
            S::Return(Some(e)) => put_in(e, env),
            S::Label(_) => env.clear(),
            // `env` is already what held before the switch, less what any case writes
            S::Case(_) | S::Default => {}
            S::While(..) | S::For(..) => kill(env, &written),
            _ => {}
        }
    }
}
