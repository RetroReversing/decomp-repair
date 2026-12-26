//! What is left to say as a person would once the loops are written. For `typed_record_loops`.
//!
//! * [`named_sum`]: `y = x + 1; if (x + 1 >= 4) y -= 4;` tests `y`.
//! * [`one_position`]: `y = x + 1;`, both in one register of the target and `x` done with, is `x++`.
//! * [`counted_down`]: `for (i = 0; i <= 20; i++) t[20 - i] = 1;` is `for (i = 20; i >= 0; i--) t[i] = 1;`.
//! * [`local_pointers`]: `v = &vec.x;` stands where `v` is read, not above the loop it was hoisted from.
use super::c_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::BTreeSet;

type Names = BTreeSet<String>;

fn times(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

/// `y = x + 4;`, both plain word locals.
fn sum(s: &S, cx: &Cx, keep: &Names) -> Option<(String, String, E)> {
    let S::Expr(E::Asg("=", y, v)) = s else { return None };
    let (E::Id(y), E::Bin("+" | "-", x, k)) = (&**y, &**v) else { return None };
    let (E::Id(x), E::Num(..)) = (&**x, &**k) else { return None };
    let word = |n: &str| cx.is_local(n) && !keep.contains(n) && cx.vars[n].ptr == 0 && cx.vars[n].dims.is_empty() && matches!(cx.unit.plain(&cx.vars[n]).base.as_str(), "s32" | "u32" | "int");
    (x != y && word(x) && word(y) && cx.vars[x] == cx.vars[y]).then(|| (y.clone(), x.clone(), (**v).clone()))
}

/// The sum named again by the local that holds it, where that local is set elsewhere too and so stays.
pub fn named_sum(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    fn put(e: E, sum: &E, y: &str) -> E {
        if e == *sum {
            return id(y);
        }
        map_kids(e, &mut |k| put(k, sum, y))
    }
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|b| go(b, cx, keep));
        }
        for k in 0..b.len() {
            let Some((y, x, v)) = sum(&b[k], cx, keep) else { continue };
            for j in k + 1..b.len() {
                let gone = writes(std::slice::from_ref(&b[j])).0;
                let ends = gone.contains(&x) || gone.contains(&y);
                match &mut b[j] {
                    // (the test is before the arms)
                    S::If(c, ..) => *c = put(c.clone(), &v, &y),
                    S::Expr(e) if !ends => *e = put(e.clone(), &v, &y),
                    _ => break,
                }
                if ends {
                    break;
                }
            }
        }
    }
    let before = body.clone();
    go(body, cx, keep);
    // a sum whose local only ever holds that one value was put back in its place on purpose
    let mut sets: std::collections::BTreeMap<String, usize> = Default::default();
    each_expr(&before, &mut |e| if let E::Asg(_, a, _) = e {
        if let E::Id(n) = &**a {
            *sets.entry(n.clone()).or_default() += 1;
        }
    });
    let mut once = false;
    each(&before, &mut |s| once |= sum(s, cx, keep).map_or(false, |s| sets.get(&s.0) == Some(&1)));
    if once {
        *body = before;
    }
}

/// `var_s0_2` is `s0`.
fn register(n: &str) -> Option<&str> {
    let r = n.strip_prefix("temp_").or_else(|| n.strip_prefix("var_"))?.split('_').next()?;
    (r.len() == 2 && r.as_bytes()[0].is_ascii_lowercase() && r.as_bytes()[1].is_ascii_digit()).then_some(r)
}

/// One local for a position counted on in copies.
pub fn one_position(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    fn rename(e: E, y: &str, x: &str) -> E {
        match e {
            E::Id(n) if n == y => id(x),
            e => map_kids(e, &mut |k| rename(k, y, x)),
        }
    }
    fn go(b: &mut Vec<S>, whole: &dyn Fn(&str) -> usize, cx: &Cx, keep: &Names) -> bool {
        for k in 0..b.len() {
            if let Some((y, x, v)) = sum(&b[k], cx, keep) {
                let set = b[..k].iter().any(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&x)));
                if register(&x).is_some() && register(&x) == register(&y) && set && times(&b[k + 1..], &x) == 0 && times(&b[..k], &x) + 1 == whole(&x) && times(&b[k..], &y) == whole(&y) {
                    let E::Bin(op, _, by) = v else { return false };
                    b[k] = S::Expr(E::Asg(if op == "+" { "+=" } else { "-=" }, Box::new(id(&x)), by));
                    let mut rest = b.split_off(k + 1);
                    map_body(&mut rest, &mut |e| rename(e, &y, &x));
                    b.extend(rest);
                    return true;
                }
            }
            if bodies_mut(&mut b[k]).into_iter().any(|b| go(b, whole, cx, keep)) {
                return true;
            }
        }
        false
    }
    for _ in 0..40 {
        let now = body.clone();
        if !go(body, &|n| times(&now, n), cx, keep) {
            break;
        }
    }
}

/// A counter that only says how far it is from the end counts down.
pub fn counted_down(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    fn turn(e: E, i: &str, top: i64, cx: &Cx, good: &mut bool) -> E {
        if uses(&e, i) && matches!(e, E::Bin(..)) && cx.ty(&e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty()) {
            // (`0xA4 - i * 8` in bytes is the member at 4 of the row)
            let l = cx.lin(&e);
            let (by, rest) = (-l.coef(i), l.c + l.coef(i) * top);
            if by > 0 && l.t.len() == 1 && (0..by).contains(&rest) {
                return Lin { t: vec![(id(i), by)], c: rest }.show();
            }
        }
        if e == id(i) {
            *good = false;
        }
        map_kids(e, &mut |k| turn(k, i, top, cx, good))
    }
    let whole = body.clone();
    fn go(b: &mut Vec<S>, whole: &[S], cx: &Cx, keep: &Names) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|b| go(b, whole, cx, keep));
            let S::For(Some(E::Asg("=", x, from)), Some(E::Bin(op @ ("<" | "<="), a, n)), Some(E::Post("++", y)), inner) = s else { continue };
            let E::Id(i) = &**x else { continue };
            let i = i.clone();
            let (Some(0), Some(n)) = (cx.lin(from).constant(), cx.lin(n).constant()) else { continue };
            let last = if *op == "<" { n - 1 } else { n };
            if **a != id(&i) || **y != id(&i) || keep.contains(&i) || !cx.is_local(&i) || last < 1 || matches!(cx.unit.plain(&cx.vars[&i]).base.as_str(), "u8" | "u16" | "u32") {
                continue;
            }
            // nothing else reads what the counter ends with: each other mention is a loop's that starts it again
            let mut others = 0;
            each(whole, &mut |s| if let S::For(Some(E::Asg("=", x, _)), ..) = s {
                if **x == id(&i) {
                    others += times(std::slice::from_ref(s), &i);
                }
            });
            if others != times(whole, &i) || writes(inner).0.contains(&i) {
                continue;
            }
            let (mut good, mut new) = (times(inner, &i) > 0, inner.clone());
            map_body(&mut new, &mut |e| turn(e, &i, last, cx, &mut good));
            if good {
                *s = S::For(Some(E::Asg("=", Box::new(id(&i)), Box::new(num(last)))), Some(bin(">=", id(&i), num(0))), Some(E::Post("--", Box::new(id(&i)))), new);
            }
        }
    }
    go(body, &whole, cx, keep);
}

/// A pointer to a member of a local record, set once: the compiler takes the address out of the loops, the source sets the
/// pointer in the block that reads it.
pub fn local_pointers(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let into_local = |s: &S| match s {
        S::Expr(E::Asg("=", x, v)) => match (&**x, &**v) {
            (E::Id(n), E::Un("&", m)) if cx.is_local(n) && !keep.contains(n) && matches!(&**m, E::Mem(o, _, false) if matches!(&**o, E::Id(r) if cx.is_local(r))) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    };
    fn put(b: &mut Vec<S>, n: &str, s: S) {
        let all = times(b, n);
        for k in 0..b.len() {
            if !matches!(b[k], S::Case(_)) {
                if let Some(inner) = bodies_mut(&mut b[k]).into_iter().find(|b| times(b, n) == all) {
                    return put(inner, n, s);
                }
            }
        }
        let at = b.iter().position(|s| times(std::slice::from_ref(s), n) > 0).unwrap_or(0);
        b.insert(at, s);
    }
    fn go(b: &mut Vec<S>, all: &dyn Fn(&str) -> usize, into_local: &dyn Fn(&S) -> Option<String>) {
        let mut k = 0;
        while k < b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|b| go(b, all, into_local));
            if let Some(n) = into_local(&b[k]) {
                let after = times(&b[k + 1..], &n);
                if after > 0 && after + 1 == all(&n) && !writes(&b[k + 1..]).0.contains(&n) {
                    let s = b.remove(k);
                    let mut rest = b.split_off(k);
                    put(&mut rest, &n, s.clone());
                    k += (rest.first() == Some(&s)) as usize;
                    b.append(&mut rest);
                    continue;
                }
            }
            k += 1;
        }
    }
    let mut jumps = false;
    each(body, &mut |s| jumps |= matches!(s, S::Label(_) | S::Goto(_)));
    if !jumps {
        let whole = body.clone();
        go(body, &|n| times(&whole, n), &into_local);
    }
}
