//! The `switch` behind m2c's nested tests of one value, for `typed_draft`: an arm whose jump m2c lost gets it back, a tail
//! the compiler merged goes into its arms, and a tree of comparisons with constants becomes `switch` with its cases.
use super::c_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::BTreeSet;

/// `if (k != 0) { D } C` where D only sets what C sets again: D's jump past C is lost. D is there once more as an arm of its
/// own (the default the tests share), and that is where it jumped to.
pub fn lost_jumps(body: &mut Vec<S>) -> bool {
    let mut arms: Vec<Vec<S>> = vec![];
    each(body, &mut |s| {
        if let S::If(_, a, b) = s {
            arms.push(a.clone());
            arms.push(b.clone());
        }
    });
    fn go(body: &mut Vec<S>, arms: &[Vec<S>]) -> bool {
        let mut any = false;
        for k in 0..body.len() {
            for b in bodies_mut(&mut body[k]) {
                any |= go(b, arms);
            }
            let S::If(_, d, e) = &body[k] else { continue };
            if !e.is_empty() || d.is_empty() || k + 1 == body.len() || arms.iter().filter(|a| *a == d).count() < 2 {
                continue;
            }
            // what D sets, C sets before it reads it
            let mut set: BTreeSet<String> = BTreeSet::new();
            let plain = d.iter().all(|s| match s {
                S::Expr(E::Asg("=", a, v)) if pure(v) => match &**a {
                    E::Id(n) => set.insert(n.clone()) || true,
                    _ => false,
                },
                _ => false,
            });
            let mut left = set.clone();
            let mut read = false;
            for s in &body[k + 1..] {
                if let S::Expr(E::Asg("=", a, v)) = s {
                    if let E::Id(n) = &**a {
                        read |= left.iter().any(|x| uses(v, x));
                        left.remove(n);
                        continue;
                    }
                }
                each_expr(std::slice::from_ref(s), &mut |e| read |= matches!(e, E::Id(n) if left.contains(n)));
            }
            if !plain || read || !left.is_empty() || body[k + 1..].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default)) {
                continue;
            }
            let rest = body.split_off(k + 1);
            if let S::If(_, _, e) = &mut body[k] {
                *e = rest;
            }
            return true;
        }
        any
    }
    let mut any = false;
    while go(body, &arms) {
        any = true;
    }
    any
}

/// `if (c) { v = a; } else { v = b; } if (v != 0) r = f(v);` with the second statement in both arms, on the arm's own value.
pub fn tails_into_arms(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= tails_into_arms(b, cx);
        }
        let found = match (&body[k], body.get(k + 1)) {
            (S::If(_, a, b), Some(t @ (S::If(..) | S::Expr(_)))) => match (a.last(), b.last()) {
                (Some(S::Expr(E::Asg("=", x, v))), Some(S::Expr(E::Asg("=", y, w)))) if x == y && pure(v) && pure(w) => match &**x {
                    E::Id(n) if cx.is_local(n) && size(std::slice::from_ref(t)) <= 3 => {
                        let mut here = 0;
                        each_expr(std::slice::from_ref(t), &mut |e| here += (**x == *e) as usize);
                        let mut later = false;
                        each_expr(&body[k + 2..], &mut |e| later |= **x == *e);
                        // a value read once more after the arms is one the source had there
                        (here > 0 && !later && !writes(std::slice::from_ref(t)).0.contains(n)).then(|| (n.clone(), t.clone()))
                    }
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        if let Some((n, tail)) = found {
            body.remove(k + 1);
            if let S::If(_, a, b) = &mut body[k] {
                for arm in [a, b] {
                    let Some(S::Expr(E::Asg(_, _, v))) = arm.pop() else { unreachable!() };
                    let mut one = vec![tail.clone()];
                    map_body(&mut one, &mut |e| subst(e, &n, &v));
                    arm.extend(one);
                }
            }
            any = true;
        }
        k += 1;
    }
    any
}

/// What a tree of tests does for one value of what it tests: the arm reached.
fn reach<'a>(body: &'a [S], on: &E, v: i64, tested: &mut BTreeSet<i64>) -> Option<&'a [S]> {
    let [S::If(c, a, b)] = body else { return Some(body) };
    let Some(y) = holds(c, on, v, tested) else { return Some(body) };
    reach(if y { a } else { b }, on, v, tested)
}
fn holds(c: &E, on: &E, v: i64, tested: &mut BTreeSet<i64>) -> Option<bool> {
    match c {
        E::Bin(op, x, k) if **x == *on => {
            let E::Num(k, _) = &**k else { return None };
            if matches!(*op, "==" | "!=") {
                tested.insert(*k);
            }
            Some(match *op {
                "==" => v == *k,
                "!=" => v != *k,
                "<" => v < *k,
                "<=" => v <= *k,
                ">" => v > *k,
                ">=" => v >= *k,
                _ => return None,
            })
        }
        E::Un("!", x) if **x == *on => {
            tested.insert(0);
            Some(v == 0)
        }
        x if x == on => {
            tested.insert(0);
            Some(v != 0)
        }
        _ => None,
    }
}

/// Nested tests of one value with constants, three ways or more, as a `switch`. The arms stand in the order of `order`.
pub fn compare_trees(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    for k in 0..body.len() {
        if let Some(s) = one_switch(&body[k], cx) {
            body[k] = s;
            any = true;
        }
        for b in bodies_mut(&mut body[k]) {
            any |= compare_trees(b, cx);
        }
    }
    any
}

fn one_switch(s: &S, cx: &Cx) -> Option<S> {
    let S::If(c, ..) = s else { return None };
    let on = match c {
        E::Bin("==" | "!=" | "<" | "<=" | ">" | ">=", x, k) if matches!(**k, E::Num(..)) => (**x).clone(),
        E::Un("!", x) => (**x).clone(),
        x => x.clone(),
    };
    let integer = |t: Ty| t.ptr == 0 && t.dims.is_empty() && !t.is_float();
    if !pure(&on) || matches!(on, E::Num(..) | E::Bin("&&" | "||" | "&", ..)) || !cx.ty(&on).map_or(false, integer) {
        return None;
    }
    let whole = std::slice::from_ref(s);
    let mut tested = BTreeSet::new();
    let mut bounds = BTreeSet::new();
    fn all(b: &[S], on: &E, out: &mut BTreeSet<i64>) {
        if let [S::If(c, x, y)] = b {
            if holds(c, on, 0, &mut BTreeSet::new()).is_some() {
                walk(c, &mut |e| if let E::Num(v, _) = e { out.insert(*v); });
                out.insert(0);
                all(x, on, out);
                all(y, on, out);
            }
        }
    }
    all(whole, &on, &mut bounds);
    let ends: Vec<i64> = [i32::MIN as i64, i32::MAX as i64].into_iter().chain(bounds.iter().flat_map(|b| [b - 1, *b, b + 1])).collect();
    for v in &ends {
        reach(whole, &on, *v, &mut tested)?;
    }
    if tested.len() < 2 || tested.len() > 40 {
        return None;
    }
    let other = ends.iter().find(|v| !tested.contains(v))?;
    let default = reach(whole, &on, *other, &mut BTreeSet::new())?;
    if ends.iter().any(|v| !tested.contains(v) && reach(whole, &on, *v, &mut BTreeSet::new()) != Some(default)) {
        return None; // a range: not a plain switch
    }
    let mut arms: Vec<(Vec<i64>, &[S])> = vec![];
    for v in &tested {
        let arm = reach(whole, &on, *v, &mut BTreeSet::new())?;
        match arms.iter_mut().find(|a| a.1 == arm) {
            Some(a) => a.0.push(*v),
            None => arms.push((vec![*v], arm)),
        }
    }
    let ways = arms.len() + !arms.iter().any(|a| a.1 == default) as usize;
    let inside = |b: &[S]| breaks(b);
    if ways < 3 || arms.iter().any(|a| inside(a.1)) || inside(default) {
        return None;
    }
    let mut out = vec![];
    let mut put = |labels: Vec<S>, arm: &[S]| {
        out.extend(labels);
        out.extend(arm.iter().cloned());
        if !super::loop_tree::ends(arm) {
            out.push(S::Break);
        }
    };
    let mut shared = None;
    for (v, arm) in &arms {
        if *arm == default {
            shared = Some(v.clone());
            continue;
        }
        put(v.iter().map(|v| S::Case(num(*v))).collect(), arm);
    }
    if shared.is_some() || !default.is_empty() {
        let mut labels: Vec<S> = shared.unwrap_or_default().into_iter().map(|v| S::Case(num(v))).collect();
        labels.push(S::Default);
        put(labels, default);
    }
    Some(S::Switch(on, out))
}
