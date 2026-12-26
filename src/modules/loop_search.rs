//! A table search as the source had it, from the locals m2c carries round the loop. For `typed_record_loops`.
//!
//! * [`carried_reads`]: `v = t[0].id; do { .. v ..; i++; v = t[i].id; } while (v != -1);` reads `t[i].id` in both places.
//! * [`reloaded`]: `m = p->m; .. do { .. m->a ..; m = p->m; } while (i < m->n);`, a value the target loads again, is `p->m`.
//! * [`found_below`]: `if (t[0].id != -1) { for (i = 0; t[i].id != -1; i++) .. if (t[i].id != -1) { FOUND } }` needs no guard:
//!   the test below the loop is false when the loop had nothing to look at.
//! * [`default_at_label`]: `if (c) { ..; v = 0; if (d) { v = x; goto L; } } v = 0; L:` sets the default once, above.
use super::c_tree::*;
use super::loop_inductions::*;
use super::loop_lockstep::follow;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

type Names = BTreeSet<String>;

fn set(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", x, v)) => match &**x {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

fn times(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

/// Whether two values are one, however their addresses are written.
fn same(a: &E, b: &E, cx: &Cx) -> bool {
    a == b || canon(a, cx) == canon(b, cx)
}

/// A value read at the top of every pass, held in a local that is set above the loop and again at its end, read in place.
pub fn carried_reads(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    carried(body, cx, keep, BTreeMap::new());
}

/// `known`: the locals that hold a number where this list starts.
fn carried(body: &mut Vec<S>, cx: &Cx, keep: &Names, mut known: BTreeMap<String, E>) {
    let mut k = 0;
    while k < body.len() {
        let gone = writes(&body[k..=k]).0;
        let arms = matches!(body[k], S::If(..) | S::Block(_));
        let mut inside = known.clone();
        inside.retain(|n, _| arms || !gone.contains(n));
        bodies_mut(&mut body[k]).into_iter().for_each(|b| carried(b, cx, keep, inside.clone()));
        if matches!(body[k], S::Loop(_)) {
            while one_carried(body, &mut k, cx, keep, &known) {}
        }
        if matches!(body[k], S::Label(_) | S::Case(_) | S::Default) {
            known.clear();
        }
        known.retain(|n, _| !gone.contains(n));
        if let Some((n, v @ E::Num(..))) = set(&body[k]) {
            known.insert(n.to_string(), v.clone());
        }
        k += 1;
    }
}

fn one_carried(body: &mut Vec<S>, k: &mut usize, cx: &Cx, keep: &Names, known: &BTreeMap<String, E>) -> bool {
    let S::Loop(b) = &body[*k] else { return false };
    // what is read must still be there when it is read again
    if writes(b).1 {
        return false;
    }
    for (at, s) in b.iter().enumerate() {
        let Some((v, next)) = set(s) else { continue };
        if !cx.is_local(v) || keep.contains(v) || !cx.loads(next) || uses(next, v) || times(&b[at..=at], v) != 1 {
            continue;
        }
        let Some(above) = (0..*k).rev().find(|&j| writes(&body[j..=j]).0.contains(v)) else { continue };
        let Some((_, first)) = set(&body[above]).filter(|x| x.0 == v) else { continue };
        let others = |b: &[S]| b.iter().filter(|s| writes(std::slice::from_ref(*s)).0.contains(v)).count();
        if others(b) != 1 || times(&body[above + 1..*k], v) > 0 || times(&body[*k + 1..], v) > 0 || writes(&body[above + 1..*k]).1 {
            continue;
        }
        // the counter: stepped once in each pass, at the same level
        let steps: Vec<(usize, String, i64)> = b.iter().enumerate().filter_map(|(j, s)| step_of(s, cx).map(|x| (j, x.0, x.1))).filter(|x| uses(next, &x.1)).collect();
        let [(step, i, c)] = &steps[..] else { continue };
        if b.iter().enumerate().any(|(j, s)| j != *step && writes(std::slice::from_ref(s)).0.contains(i)) || has_continue(b) {
            continue;
        }
        // as the counter is once it has stepped
        let less = bin("-", id(i), num(*c));
        let now = if at < *step { settled(subst(next.clone(), i, &less), cx) } else { next.clone() };
        let near = (0..*k).rev().find(|&j| writes(&body[j..=j]).0.contains(i));
        let from = near.map_or(known.get(i).cloned(), |j| set(&body[j]).filter(|x| x.0 == i).map(|x| x.1.clone()));
        let begins = same(first, &now, cx) || from.map_or(false, |f| same(first, &settled(subst(now.clone(), i, &f), cx), cx));
        if !begins {
            continue;
        }
        let (v, next, step) = (v.to_string(), next.clone(), *step);
        let S::Loop(b) = &mut body[*k] else { unreachable!() };
        for (j, s) in b.iter_mut().enumerate() {
            let by = if at < j && j <= step { &next } else { &now };
            if j != at {
                let mut one = vec![std::mem::replace(s, S::Break)];
                map_body(&mut one, &mut |e| subst(e, &v, by));
                *s = one.pop().unwrap();
            }
        }
        b.remove(at);
        body.remove(above);
        *k -= 1;
        return true;
    }
    false
}

/// A local set to the same read of memory in two places or more: the source has no local, the compiler loaded the value
/// again where something could have changed it. Read in place when every use still finds what the last load found.
pub fn reloaded(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let mut sets: BTreeMap<String, Vec<Option<E>>> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(op, x, v) => {
            if let E::Id(n) = &**x {
                sets.entry(n.clone()).or_default().push((*op == "=").then(|| (**v).clone()));
            }
        }
        E::Post(_, x) | E::Un("++" | "--" | "&", x) => {
            if let E::Id(n) = &**x {
                sets.entry(n.clone()).or_default().push(None);
            }
        }
        _ => {}
    });
    for (v, values) in sets {
        let Some(value) = values[0].clone().filter(|_| values.len() > 1 && values.iter().all(|x| *x == values[0])) else { continue };
        let plain = cx.is_local(&v) && !keep.contains(&v) && !cx.func_params.contains(&v) && matches!(value, E::Mem(..)) && pure(&value) && !uses(&value, &v);
        // (the pointer it is read through is a local: nothing but an assignment changes that)
        let mut names = Names::new();
        walk(&value, &mut |e| if let E::Id(n) = e { names.insert(n.clone()); });
        if !plain || names.iter().any(|n| !cx.is_local(n) || keep.contains(n)) {
            continue;
        }
        let mut good = true;
        let mut sets = 0;
        let could = follow(&mut body.clone(), false, |a, b| *a && *b, &mut |s, fresh, last| {
            if set(s).map_or(false, |(n, x)| n == v && *x == value) {
                sets += last as usize;
                *fresh = true;
                return;
            }
            let own = own(s);
            good &= !last || *fresh || !own.iter().any(|e| uses(e, &v));
            for e in own {
                let (gone, stores) = writes(&[S::Expr(e.clone())]);
                *fresh &= !stores && names.iter().all(|n| !gone.contains(n));
            }
        });
        if could && good && sets == values.len() {
            fn drop(b: &mut Vec<S>, v: &str) {
                b.retain(|s| set(s).map_or(true, |x| x.0 != v));
                b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| drop(b, v)));
            }
            drop(body, &v);
            map_body(body, &mut |e| subst(e, &v, &value));
        }
    }
}

/// `t[i + 1 - 1]` is `t[i]`.
fn settled(e: E, cx: &Cx) -> E {
    map_kids(e, &mut |x| match x {
        E::Bin("+" | "-", ..) if cx.ty(&x).map_or(false, |t| t.ptr == 0 && !t.is_float()) => cx.lin(&x).show(),
        x => settled(x, cx),
    })
}

/// The guard of a search and what it found: both tests are the loop's own.
pub fn found_below(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(|b| found_below(b, cx));
        let mut open = false;
        if let S::If(c, a, e) = &body[k] {
            if let (true, Some(at)) = (e.is_empty(), a.iter().position(|s| matches!(s, S::For(..)))) {
                let rest = &a[at + 1..];
                let plain = |s: &S| set(s).map_or(false, |(n, v)| cx.is_local(n) && pure(v) && !cx.loads(v));
                let tested = match (&a[at], rest.last()) {
                    (S::For(_, Some(t), ..), Some(S::If(d, _, e))) => e.is_empty() && rest[..rest.len() - 1].iter().all(plain) && canon(t, cx) == canon(d, cx),
                    _ => false,
                };
                open = tested && first_test(&a[..=at], &canon(c, cx), cx);
            }
        }
        if open {
            let S::If(_, a, _) = body.remove(k) else { unreachable!() };
            let n = a.len();
            body.splice(k..k, a);
            k += n - 1;
        }
        k += 1;
    }
}

/// `v = 0; for (..) { .. } if (found) { v = x; }` as `for (..) { .. } if (found) { v = x; } else { v = 0; }`: with no
/// guard left the default belongs to the one test. `k` is the test's place.
pub fn defaults_below(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(|b| defaults_below(b, cx));
        if let (Some(S::For(_, Some(t), ..)), S::If(d, ..)) = (k.checked_sub(1).map(|j| &body[j]), &body[k]) {
            if canon(t, cx) == canon(d, cx) {
                default_below(body, &mut k);
            }
        }
        k += 1;
    }
}

fn default_below(body: &mut Vec<S>, k: &mut usize) {
    let S::If(c, a, e) = &body[*k] else { return };
    let (Some((v, _)), true) = (a.last().and_then(set), a.len() == 1 && e.is_empty()) else { return };
    let v = v.to_string();
    if uses(c, &v) {
        return;
    }
    let Some(at) = (0..*k).rev().find(|&j| times(&body[j..=j], &v) > 0) else { return };
    let plain = |s: &S| matches!(s, S::For(..)) || set(s).is_some();
    if set(&body[at]).map_or(true, |(n, x)| n != v || !matches!(x, E::Num(..))) || !body[at..*k].iter().all(plain) {
        return;
    }
    let default = body.remove(at);
    *k -= 1;
    if let S::If(_, _, e) = &mut body[*k] {
        e.push(default);
    }
}

/// `if (t[0].id != -1) { id = p->id; i = 0; for (..) { .. id .. } .. }`: what the search looks for is read in the search, where
/// nothing changes it. Read above the loop it would hold the guard in place. Whether there was one.
pub fn read_in_search(a: &mut Vec<S>) -> bool {
    let Some(at) = a.iter().position(|s| matches!(s, S::Loop(_))) else { return false };
    let (gone, stores) = writes(&a[at..]);
    let mut any = false;
    for k in (0..at).rev() {
        let Some((n, v)) = set(&a[k]).map(|(n, v)| (n.to_string(), v.clone())) else { continue };
        let mut moves = matches!(v, E::Mem(..)) && !stores && pure(&v) && !gone.contains(&n) && times(&a[k..], &n) == times(&a[k..=k], &n) + times(&a[at..], &n);
        walk(&v, &mut |e| moves &= !matches!(e, E::Id(x) if gone.contains(x)));
        if moves {
            a.remove(k);
            map_body(a, &mut |e| subst(e, &n, &v));
            any = true;
        }
    }
    any
}

/// The default a jump goes past, set before the test that decides.
pub fn default_at_label(body: &mut Vec<S>) {
    let jumps = |b: &[S], l: &str| {
        let mut n = 0;
        each(b, &mut |s| n += matches!(s, S::Goto(x) if x == l) as usize);
        n
    };
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(default_at_label);
        let found = (|| {
            let [S::If(c, a, e), reset, S::Label(l)] = body.get(k..k + 3)? else { return None };
            let (v, value) = set(reset).filter(|x| matches!(x.1, E::Num(..) | E::Flt(_)))?;
            let [head @ .., again, S::If(d, x, y)] = &a[..] else { return None };
            let own = e.is_empty() && y.is_empty() && again == reset && matches!(x.last(), Some(S::Goto(g)) if g == l) && jumps(a, l) == 1;
            (own && !uses(c, v) && !uses(d, v) && times(head, v) == 0 && !matches!(value, E::Str(_))).then_some(())
        })();
        if found.is_some() {
            let reset = body.remove(k + 1);
            if let S::If(_, a, _) = &mut body[k] {
                let n = a.len();
                if let S::If(_, x, _) = &mut a[n - 1] {
                    x.pop();
                }
                a.remove(n - 2);
            }
            body.insert(k, reset);
            k += 1;
        }
        k += 1;
    }
}
