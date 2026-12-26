//! Loops and reads put back as they were written, for `typed_draft`: a search the compiler peeled is one `for` again, members
//! copied one by one are a record's assignment, and a value loaded once is read where it is used.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::loop_inductions::step_of;
use std::collections::BTreeMap;

fn no_int_cast(mut e: &E) -> &E {
    while let E::Cast(t, a) = e {
        if t.ptr > 0 || t.is_float() {
            break;
        }
        e = a;
    }
    e
}

/// The same through casts to whole words only: `(s32) x`, not `(s8) x`.
fn no_word_cast(mut e: &E) -> &E {
    while let E::Cast(t, a) = e {
        if t.ptr > 0 || !matches!(t.base.as_str(), "s32" | "u32" | "int") {
            break;
        }
        e = a;
    }
    e
}

/// `i = 0; if (0 < n) { if (t[0] != k) { while (1) { i++; if (i >= n) break; if (t[i] == k) goto found; } } else { found: T } }`
/// as `i = 0; while (1) { if (i >= n) break; if (t[i] == k) break; i++; } T`: the first test was the compiler's. The caller
/// checks what it does.
pub fn rolled_search(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= rolled_search(b, cx);
        }
        let made = (|| {
            // an outer test of the count, or none
            let inner = match &body[k] {
                S::If(_, a, e) if e.is_empty() => match a.last() {
                    Some(S::If(_, x, y)) if !y.is_empty() && !x.is_empty() => (&a[..a.len() - 1], a.last().unwrap()),
                    _ => return None,
                },
                _ => return None,
            };
            let S::If(_, x, y) = inner.1 else { return None };
            for (looped, tail) in [(x, y), (y, x)] {
                let [S::Loop(l)] = &looped[..] else { continue };
                let (S::Label(found), rest) = tail.split_first()? else { continue };
                let step = &l[0];
                let (i, _) = step_of(step, cx)?;
                let Some(S::If(_, out, e)) = l.get(1) else { continue };
                if *out != [S::Break] || !e.is_empty() {
                    continue;
                }
                let Some(S::If(c, go, e)) = l.last() else { continue };
                if *go != [S::Goto(found.clone())] || !e.is_empty() || count_breaks(l) != 1 {
                    continue;
                }
                let mut new = l[1..l.len() - 1].to_vec();
                new.push(S::If(c.clone(), vec![S::Break], vec![]));
                new.push(step.clone());
                let mut to = inner.0.iter().filter(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&i))).cloned().collect::<Vec<_>>();
                to.push(S::Loop(new));
                to.extend(rest.iter().cloned());
                return Some(to);
            }
            None
        })();
        if let Some(m) = made {
            let n = m.len();
            body.splice(k..=k, m);
            k += n;
            any = true;
            continue;
        }
        k += 1;
    }
    any
}

/// `if (c) { do { ... } while (c); }` as `while (c) { ... }`
pub fn guarded_do(body: &mut Vec<S>) -> bool {
    let mut any = false;
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            any |= guarded_do(b);
        }
        if let S::If(c, a, e) = s {
            if let ([S::Do(b, d)], true) = (&a[..], e.is_empty()) {
                if c == d && pure(c) {
                    *s = S::While(d.clone(), b.clone());
                    any = true;
                }
            }
        }
    }
    any
}

/// `(u32) a < (u32) b` of two unsigned bytes is `a < b`.
pub fn plain_compares(body: &mut Vec<S>, cx: &Cx) {
    let narrow = |e: &E| cx.ty(no_word_cast(e)).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(cx.unit.plain(&t).base.as_str(), "u8" | "u16"));
    fn go(e: E, narrow: &dyn Fn(&E) -> bool) -> E {
        match map_kids(e, &mut |k| go(k, narrow)) {
            E::Bin(op @ ("<" | "<=" | ">" | ">=" | "==" | "!="), a, b) => {
                let plain = |e: &E| matches!(e, E::Num(..)) || narrow(e);
                if matches!((&*a, &*b), (E::Cast(..), _) | (_, E::Cast(..))) && plain(&a) && plain(&b) && (narrow(&a) || narrow(&b)) {
                    let bare = |e: &E| match no_word_cast(e) { E::Num(v, _) => num(*v), e => e.clone() };
                    return bin(op, bare(&a), bare(&b));
                }
                E::Bin(op, a, b)
            }
            e => e,
        }
    }
    map_body(body, &mut |e| go(e, &narrow));
}

/// Members copied one by one from a record to another of its type are one assignment, when they are all of them.
pub fn record_copies(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    let part = |e: &E| -> Option<(E, String)> {
        match no_word_cast(e) {
            E::Mem(a, m, false) => Some(((**a).clone(), m.clone())),
            E::Mem(a, m, true) => Some((un("*", (**a).clone()), m.clone())),
            _ => None,
        }
    };
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= record_copies(b, cx);
        }
        let made = (|| {
            let mut whole: Option<(E, E)> = None;
            let mut seen = vec![];
            for s in &body[k..] {
                let S::Expr(E::Asg("=", a, v)) = s else { break };
                let (Some((to, m)), Some((from, n))) = (part(a), part(v)) else { break };
                if m != n || !pure(&to) || !pure(&from) || whole.as_ref().map_or(false, |w| *w != (to.clone(), from.clone())) {
                    break;
                }
                whole = Some((to, from));
                if seen.contains(&m) {
                    break;
                }
                seen.push(m);
            }
            let (to, from) = whole?;
            let (t, f) = (cx.ty(&to)?, cx.ty(&from)?);
            let r = cx.unit.record(&t)?;
            let all = r.members.iter().filter(|m| !m.name.starts_with("pad")).all(|m| seen.contains(&m.name)) && r.members.len() == seen.len();
            (t.base == f.base && t.ptr == f.ptr && seen.len() > 1 && all).then(|| (seen.len(), asg(to, from)))
        })();
        if let Some((n, s)) = made {
            body.splice(k..k + n, [s]);
            any = true;
        }
        k += 1;
    }
    any
}

/// The locals set once from memory, in order: what each would be read as again.
pub fn loaded_once(d: &Draft) -> Vec<String> {
    let keep = kept(&d.body, &d.cx);
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut order = vec![];
    each_expr(&d.body, &mut |e| {
        if let E::Asg(_, a, v) | E::Bin(_, a, v) = e {
            if let (E::Asg(op, ..), E::Id(n)) = (e, &**a) {
                *sets.entry(n.clone()).or_default() += 1;
                if *op == "=" && pure(v) && d.cx.loads(v) && size_of(v) < 40 {
                    order.push(n.clone());
                }
            }
        }
        if let E::Post(_, a) | E::Un("++" | "--", a) = e {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 1;
            }
        }
    });
    order.into_iter().filter(|n| sets[n] == 1 && d.cx.is_local(n) && !keep.contains(n) && !d.cx.func_params.contains(n)).collect()
}
fn size_of(e: &E) -> usize {
    let mut n = 0;
    walk(e, &mut |_| n += 1);
    n
}

/// Reads `n` from memory at each use.
pub fn read_each_time(body: &mut Vec<S>, n: &str, cx: &Cx) {
    let mut value = None;
    fn take(b: &mut Vec<S>, n: &str, value: &mut Option<E>) {
        let mut k = 0;
        while k < b.len() {
            if let S::Expr(E::Asg("=", a, v)) = &b[k] {
                if **a == id(n) {
                    *value = Some((**v).clone());
                    b.remove(k);
                    continue;
                }
            }
            bodies_mut(&mut b[k]).into_iter().for_each(|x| take(x, n, value));
            k += 1;
        }
    }
    take(body, n, &mut value);
    let Some(v) = value else { return };
    let v = match (cx.ty(&v), cx.name_type(n)) {
        (Some(a), Some(b)) if a.ptr != b.ptr || a.ptr > 0 && a.base != b.base => cast(b, v),
        _ => v,
    };
    map_body(body, &mut |e| subst(e, n, &v));
}

/// `if (n > 0) { m = 9; for (i = 0; i < n; i++) ... }` without the test: the loop makes it. The caller checks that it does.
pub fn guards_of_loops(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= guards_of_loops(b, cx);
        }
        let good = match &body[k] {
            S::If(c, a, e) if e.is_empty() && pure(c) => match a.split_last() {
                Some((S::For(Some(E::Asg("=", ..)), Some(_), ..), before)) => before.iter().all(|s| matches!(s, S::Expr(E::Asg("=", x, v)) if matches!(**x, E::Id(_)) && pure(v) && !cx.loads(v))),
                _ => false,
            },
            _ => false,
        };
        if good {
            let S::If(_, a, _) = body.remove(k) else { unreachable!() };
            let n = a.len();
            body.splice(k..k, a);
            k += n;
            any = true;
            continue;
        }
        k += 1;
    }
    any
}

/// Whether a local set once holds an offset or an address worked out from what is in memory: `k = p->index * 0x1C`.
pub fn worked_out(d: &Draft, n: &str) -> bool {
    let mut y = false;
    each_expr(&d.body, &mut |e| {
        if let E::Asg("=", a, v) = e {
            if **a == id(n) {
                let l = d.cx.lin(v);
                y = l.t.iter().any(|t| t.1.abs() > 1 && d.cx.loads(&t.0)) && matches!(no_int_cast(v), E::Bin(..));
            }
        }
    });
    y
}

/// Whether what the local holds is read through a symbol alone, not through a parameter.
pub fn from_symbol(d: &Draft, n: &str) -> bool {
    fn go(d: &Draft, n: &str, depth: usize) -> bool {
        let mut y = false;
        each_expr(&d.body, &mut |e| {
            if let E::Asg("=", a, v) = e {
                if **a == id(n) {
                    y = true;
                    walk(v, &mut |x| if let E::Id(m) = x { y &= !d.cx.is_local(m) || !d.cx.func_params.contains(m) && depth < 6 && go(d, m, depth + 1); });
                }
            }
        });
        y
    }
    go(d, n, 0)
}

/// `t = m - 1; m = t; if (t << 24 == 0)` for a byte m is `if (--m == 0)`; and `x - (t <<= 3)` with t read no more is `x - (t << 3)`.
pub fn steps_in_place(d: &mut Draft) {
    let cx = &d.cx;
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { *count.entry(n.clone()).or_default() += 1 });
    let mut last: BTreeMap<String, usize> = BTreeMap::new();
    let mut at = 0;
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { at += 1; last.insert(n.clone(), at); });
    fn go(b: &mut Vec<S>, cx: &Cx, count: &BTreeMap<String, usize>) {
        let mut k = 0;
        while k < b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|x| go(x, cx, count));
            let made = (|| {
                let (S::Expr(E::Asg("=", t, v)), S::Expr(E::Asg("=", m, w)), S::If(c, ..)) = (b.get(k)?, b.get(k + 1)?, b.get(k + 2)?) else { return None };
                let E::Id(n) = &**t else { return None };
                let E::Bin(op @ ("-" | "+"), x, one) = no_int_cast(v) else { return None };
                if no_int_cast(w) != &**t || no_int_cast(x) != &**m || !matches!(**one, E::Num(..)) || !cx.is_local(n) || count.get(n) != Some(&3) || !pure(m) {
                    return None;
                }
                let bits = match cx.unit.size(&cx.ty(m)?)? {
                    z @ (1 | 2) => 32 - 8 * z,
                    4 => 0,
                    _ => return None,
                };
                // what the test reads of t
                let all = if bits == 0 { id(n) } else { bin("<<", id(n), num(bits)) };
                let by = if **one == num(1) { un(if *op == "-" { "--" } else { "++" }, (**m).clone()) } else { E::Asg(if *op == "-" { "-=" } else { "+=" }, m.clone(), one.clone()) };
                let mut hit = false;
                fn put(e: E, all: &E, by: &E, hit: &mut bool) -> E {
                    if e == *all {
                        *hit = true;
                        return by.clone();
                    }
                    map_kids(e, &mut |k| put(k, all, by, hit))
                }
                let new = put(c.clone(), &all, &by, &mut hit);
                (hit && !uses(&new, n)).then_some(new)
            })();
            if let Some(c) = made {
                if let S::If(old, ..) = &mut b[k + 2] {
                    *old = c;
                }
                b.drain(k..k + 2);
            }
            k += 1;
        }
    }
    go(&mut d.body, cx, &count);
    let mut at = 0;
    fn put(e: E, at: &mut usize, last: &BTreeMap<String, usize>) -> E {
        if let E::Id(n) = &e {
            *at += 1;
            let _ = n;
            return e;
        }
        if let E::Asg(op, a, v) = &e {
            if let (E::Id(n), true) = (&**a, *op != "=") {
                let here = *at + 1;
                let v = put((**v).clone(), &mut { *at + 1 }, last);
                walk(&e, &mut |x| *at += matches!(x, E::Id(_)) as usize);
                return if last.get(n) == Some(&here) { bin(PLAIN.iter().find(|o| op.strip_suffix('=') == Some(o)).unwrap(), id(n), v) } else { E::Asg(op, a.clone(), Box::new(v)) };
            }
        }
        map_kids(e, &mut |k| put(k, at, last))
    }
    let mut last: BTreeMap<String, usize> = BTreeMap::new();
    let mut n = 0;
    each_expr(&d.body, &mut |e| if let E::Id(x) = e { n += 1; last.insert(x.clone(), n); });
    map_body(&mut d.body, &mut |e| if matches!(e, E::Asg(op, ref a, _) if op != "=" && matches!(**a, E::Id(_))) || matches!(e, E::Id(_)) { let mut a = 0; walk(&e, &mut |x| a += matches!(x, E::Id(_)) as usize); at += a; e } else { put(e, &mut at, &last) });
}

/// Members of one record loaded one after the other, with another of them that is read again and again further on: that one
/// was loaded with them, and all in the order they stand in the record.
pub fn member_run(d: &mut Draft) -> bool {
    let cx = &d.cx;
    // what is stored to has its reasons to be read where it is
    let place = |e: &E| -> Option<(String, i64, Ty)> {
        if !matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..)) {
            return None;
        }
        let (l, t) = cx.address(e)?;
        match &l.t[..] {
            [(E::Id(b), 1)] if cx.is_local(b) && t.dims.is_empty() && cx.unit.record(&t).is_none() => Some((b.clone(), l.c, t)),
            _ => None,
        }
    };
    let mut stored = vec![];
    each_expr(&d.body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            stored.extend(place(a).map(|p| (p.0, p.1)));
        }
    });
    type Added = Vec<(String, Ty)>;
    fn go(b: &mut Vec<S>, place: &dyn Fn(&E) -> Option<(String, i64, Ty)>, stored: &[(String, i64)], added: &mut Added) -> bool {
        let mut any = false;
        let mut k = 0;
        while k < b.len() {
            let load = |s: &S| match s {
                S::Expr(E::Asg("=", t, v)) if matches!(**t, E::Id(_)) => place(no_int_cast(v)).filter(|p| show(t) != p.0),
                _ => None,
            };
            let mut run = vec![];
            while let Some(p) = b.get(k + run.len()).and_then(load) {
                if run.first().map_or(false, |f: &(String, i64, Ty)| f.0 != p.0) || stored.contains(&(p.0.clone(), p.1)) || run.iter().any(|r| r.1 == p.1) {
                    break;
                }
                run.push(p);
            }
            if run.len() < 2 {
                for x in bodies_mut(&mut b[k]) {
                    any |= go(x, place, stored, added);
                }
                k += 1;
                continue;
            }
            let n = run.len();
            let base = run[0].0.clone();
            let (low, high) = (run.iter().map(|r| r.1).min().unwrap(), run.iter().map(|r| r.1).max().unwrap());
            // others read before the base changes
            let mut more: Vec<(i64, Ty, E)> = vec![];
            for s in &b[k + n..] {
                if writes(std::slice::from_ref(s)).0.contains(&base) {
                    // what is read at its start still counts
                    if bodies(s).is_empty() {
                        break;
                    }
                    more.clear();
                    break;
                }
                each_expr(std::slice::from_ref(s), &mut |e| {
                    if let Some(p) = place(e) {
                        if p.0 == base && !stored.contains(&(p.0.clone(), p.1)) && p.1 >= low - 8 && p.1 <= high + 8 && !run.iter().any(|r| r.1 == p.1) && !more.iter().any(|m| m.0 == p.1) {
                            more.push((p.1, p.2, e.clone()));
                        }
                    }
                });
            }
            let mut parts: Vec<(i64, S)> = run.iter().map(|r| r.1).zip(b[k..k + n].iter().cloned()).collect();
            for (at, t, e) in more {
                let name = format!("{base}_{at:X}");
                if added.iter().any(|a| a.0 == name) {
                    continue;
                }
                for s in &mut b[k + n..] {
                    let mut one = vec![std::mem::replace(s, S::Break)];
                    fn put(x: E, e: &E, by: &E) -> E {
                        if x == *e { by.clone() } else { map_kids(x, &mut |k| put(k, e, by)) }
                    }
                    map_body(&mut one, &mut |x| put(x, &e, &id(&name)));
                    *s = one.remove(0);
                }
                let word = Ty { quals: Default::default(), ..t };
                parts.push((at, asg(id(&name), e)));
                added.push((name, word));
            }
            parts.sort_by_key(|p| p.0);
            let new: Vec<S> = parts.into_iter().map(|p| p.1).collect();
            any |= new[..] != b[k..k + n];
            let m = new.len();
            b.splice(k..k + n, new);
            k += m;
        }
        any
    }
    let mut added = vec![];
    let mut body = d.body.clone();
    let any = go(&mut body, &place, &stored, &mut added);
    if any {
        d.body = body;
        for (n, t) in added {
            let v = Var { name: n.clone(), ty: t.clone(), init: None, storage: String::new() };
            d.cx.vars.insert(n, t);
            d.locals.push(v);
        }
    }
    any
}

/// `while (1) { c = *p; if (c == 0xFF) return 0; ... }` as `while ((c = *p) != 0xFF) { ... } return 0;`
pub fn assigned_heads(body: &mut Vec<S>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= assigned_heads(b);
        }
        let made = match &body[k] {
            S::Loop(b) | S::While(E::Num(1, _), b) if b.len() > 2 && count_breaks(b) == 0 || matches!(b.get(1), Some(S::If(_, a, _)) if *a == [S::Break]) && count_breaks(b) == 1 => match (&b[0], &b[1]) {
                (S::Expr(E::Asg("=", c, v)), S::If(E::Bin("==", x, n), out, e)) if c == x && e.is_empty() && pure(v) && ends(out) => {
                    let head = bin("!=", E::Asg("=", c.clone(), v.clone()), (**n).clone());
                    let mut new = vec![S::While(head, b[2..].to_vec())];
                    if *out != [S::Break] {
                        new.extend(out.iter().cloned());
                    }
                    Some(new)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(m) = made {
            let n = m.len();
            body.splice(k..=k, m);
            k += n;
            any = true;
            continue;
        }
        k += 1;
    }
    any
}

/// `if (c) { if (d) return; B; return; } E` at the end of the function as `if (c) { if (d) return; } else { E; return; } B`:
/// the way out of the test comes with it, and what is long isn't inside.
pub fn else_way_out(body: &mut Vec<S>) -> bool {
    let n = body.len();
    if n < 2 {
        return false;
    }
    let Some(k) = (0..n - 1).rev().find(|&k| matches!(body[k], S::If(..))) else { return false };
    let rest = &body[k + 1..];
    let S::If(c, a, e) = &body[k] else { return false };
    let plain_end = matches!(a.last(), Some(S::Return(None)));
    if !e.is_empty() || !plain_end || rest.len() > 3 || !rest.iter().all(|s| matches!(s, S::Expr(_) | S::Return(None))) || size(a) < 6 {
        return false;
    }
    let mut out = rest.to_vec();
    if !ends(&out) {
        out.push(S::Return(None));
    }
    let mut a = a.clone();
    a.pop();
    let returns = |s: &S| {
        let mut y = false;
        each(std::slice::from_ref(s), &mut |s| y |= matches!(s, S::Return(_)));
        y
    };
    let cut = a.iter().rposition(returns).map_or(0, |k| k + 1);
    let after = a.split_off(cut);
    let first = if a.is_empty() { S::If(not(c), out, vec![]) } else { S::If(c.clone(), a, out) };
    body.splice(k.., std::iter::once(first).chain(after));
    true
}

/// `if (c) { A; goto on; } return 0;` as `if (!c) return 0; A; goto on;`: the shorter way out comes first.
pub fn early_ways_out(body: &mut Vec<S>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        let last = k + 2 == body.len();
        if let (true, S::If(c, a, e), Some(r @ S::Return(_))) = (last, &body[k], body.get(k + 1)) {
            if e.is_empty() && ends(a) && a.len() > 1 {
                let first = S::If(not(c), vec![r.clone()], vec![]);
                let a = a.clone();
                body.splice(k.., std::iter::once(first).chain(a));
                any = true;
            }
        }
        for b in bodies_mut(&mut body[k]) {
            any |= early_ways_out(b);
        }
        k += 1;
    }
    any
}

/// `var_r3_2 = var_r3 + n;` where var_r3 is read no more: the value stays in its register, so it is one local. m2c gives each
/// value of a register its own.
pub fn one_register(d: &mut Draft) -> bool {
    let keep = kept(&d.body, &d.cx);
    let mut any = false;
    for _ in 0..8 {
        let mut count = 0;
        let mut last: BTreeMap<String, usize> = BTreeMap::new();
        let mut sets: BTreeMap<String, usize> = BTreeMap::new();
        let mut steps = vec![];
        each_expr(&d.body, &mut |e| {
            count += 1;
            match e {
                E::Id(n) => _ = last.insert(n.clone(), count),
                E::Asg(op, a, v) if matches!(**a, E::Id(_)) => {
                    let n = show(a);
                    *sets.entry(n.clone()).or_default() += 1;
                    if *op == "=" {
                        let mut end = count;
                        walk(v, &mut |_| end += 1);
                        walk(v, &mut |x| if let E::Id(m) = x { if *m != n { steps.push((n.clone(), m.clone(), end + 1)); } });
                    }
                }
                _ => {}
            }
        });
        let word = |n: &str| d.cx.vars.get(n).map(|t| d.cx.unit.plain(t)).map_or(false, |t| t.dims.is_empty() && !t.is_float() && d.cx.unit.size(&t) == Some(4));
        let found = steps.into_iter().find(|(new, old, end)| {
            register(new).is_some() && register(new) == register(old) && !keep.contains(new) && !keep.contains(old) && word(new) && word(old) && !d.cx.func_params.contains(old) && last.get(old).map_or(false, |l| l <= end)
        });
        let Some((new, old, _)) = found else { break };
        let (tn, to) = (d.cx.vars[&new].clone(), d.cx.vars[&old].clone());
        fn go(e: E, new: &str, old: &str, tn: &Ty, to: &Ty) -> E {
            match e {
                E::Id(n) if n == new => if tn == to { id(old) } else { cast(tn.clone(), id(old)) },
                E::Asg("=", a, v) if *a == id(new) => {
                    let v = go(*v, new, old, tn, to);
                    E::Asg("=", Box::new(id(old)), Box::new(if tn == to { v } else { cast(to.clone(), v) }))
                }
                e => map_kids(e, &mut |k| go(k, new, old, tn, to)),
            }
        }
        map_body(&mut d.body, &mut |e| go(e, &new, &old, &tn, &to));
        any = true;
    }
    any
}

/// A goto loop whose arms jump into each other: the blocks jumped to stand once at the loop's end, in the order one falls into
/// the next, and the way out is a `break`.
/// `top: A; if (a) { B; goto tail; } else { C; tail: T } goto top;` is `while (1) { A; if (a) { B; goto tail; } C; tail: T }`.
pub fn shared_blocks_last(body: &mut Vec<S>) -> bool {
    let Some(p) = body.iter().position(|s| matches!(s, S::Label(_))) else { return false };
    let S::Label(top) = body[p].clone() else { return false };
    let jumps = |b: &[S], l: &str| {
        let mut n = 0;
        each(b, &mut |s| n += matches!(s, S::Goto(g) if g == l) as usize);
        n
    };
    let mut inner = false;
    each(&body[p..], &mut |s| inner |= matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..)));
    if inner || jumps(&body[..p], &top) > 0 || jumps(&body[p..], &top) == 0 {
        return false;
    }
    let mut main = body[p + 1..].to_vec();
    let Some(end) = main.iter().rposition(|s| {
        let mut y = false;
        each(std::slice::from_ref(s), &mut |s| y |= matches!(s, S::Goto(_)));
        y
    }) else { return false };
    let after = main.split_off(end + 1);
    if !after.iter().all(|s| matches!(s, S::Expr(_) | S::Return(_))) {
        return false;
    }
    // where every arm of the last test that stays in the loop goes
    let S::If(c, a, e) = main.pop().unwrap() else { return false };
    let [S::Goto(on)] = &a[..] else { return false };
    let on = on.clone();
    if !e.is_empty() {
        return false;
    }
    main.push(S::If(not(&c), vec![S::Break], vec![]));
    main.push(S::Goto(on));
    let mut blocks: Vec<Vec<S>> = vec![];
    // the first labelled part of an arm, cut out
    fn cut(b: &mut Vec<S>, shared: &Names) -> Option<(String, Vec<S>)> {
        for s in b.iter_mut() {
            let S::If(_, x, y) = s else { continue };
            for arm in [x, y] {
                if let Some(k) = arm.iter().position(|s| matches!(s, S::Label(l) if shared.contains(l))) {
                    let part = arm.split_off(k);
                    let S::Label(l) = part[0].clone() else { unreachable!() };
                    arm.push(S::Goto(l.clone()));
                    return Some((l, part));
                }
                if let Some(f) = cut(arm, shared) {
                    return Some(f);
                }
            }
        }
        None
    }
    // the labels that something outside their own statement jumps to
    let mut shared = Names::new();
    for (k, s) in main.iter().enumerate() {
        each(std::slice::from_ref(s), &mut |x| {
            if let S::Label(l) = x {
                if jumps(&main[..k], l) + jumps(&main[k + 1..], l) > 0 {
                    shared.insert(l.clone());
                }
            }
        });
    }
    for k in 0..7 {
        let mut look = main.clone();
        let Some((l, mut part)) = cut(&mut look, &shared) else { break };
        if k == 6 {
            return false;
        }
        // what it falls to, named in the list it is still part of
        let to = super::draft_tree::exit(&mut main, &l, &format!("past_{l}"), false);
        let Some(Ok(to)) = to else { return false };
        cut(&mut main, &shared);
        if !ends(&part) {
            part.push(S::Goto(to));
        }
        blocks.push(part);
    }
    if blocks.is_empty() {
        return false;
    }
    let first = |b: &[S]| b.iter().map_while(|s| if let S::Label(l) = s { Some(l.clone()) } else { None }).collect::<Vec<_>>();
    // a block that jumps into another comes before it
    blocks.sort_by_key(|b| blocks_into(b));
    fn blocks_into(b: &[S]) -> usize {
        let mut n = 0;
        each(b, &mut |s| n += matches!(s, S::Goto(_)) as usize);
        usize::MAX - n
    }
    for b in blocks {
        main.extend(b);
    }
    // `goto a; a:`, and `if (c) goto a; goto b; a:` as `if (!c) goto b; a:`
    let mut k = 0;
    while k < main.len() {
        let next = |k: usize| first(&main[k.min(main.len())..]);
        if matches!(&main[k], S::Goto(g) if next(k + 1).contains(g)) {
            main.remove(k);
            k = k.saturating_sub(1);
            continue;
        }
        let turned = match (&main[k], main.get(k + 1)) {
            (S::If(c, a, e), Some(S::Goto(b))) if e.is_empty() => match &a[..] {
                [S::Goto(a)] if next(k + 2).contains(a) => Some(S::If(not(c), vec![S::Goto(b.clone())], vec![])),
                _ => None,
            },
            _ => None,
        };
        if let Some(s) = turned {
            main.splice(k..k + 2, [s]);
        }
        k += 1;
    }
    fn on_again(b: &mut [S], top: &str) {
        for s in b {
            if matches!(s, S::Goto(g) if g == top) {
                *s = S::Continue;
            }
            bodies_mut(s).into_iter().for_each(|x| on_again(x, top));
        }
    }
    on_again(&mut main, &top);
    if main.last() == Some(&S::Continue) {
        main.pop();
    } else if !ends(&main) {
        return false;
    }
    let mut used = Names::new();
    each(&main, &mut |s| if let S::Goto(l) = s { used.insert(l.clone()); });
    main.retain(|s| !matches!(s, S::Label(l) if !used.contains(l)));
    body.splice(p.., std::iter::once(S::Loop(main)).chain(after));
    true
}

/// What locals start with, before the first stores: `x = -1;` after `g = 21;` is `s32 x = -1;`.
pub fn starts_first(d: &mut Draft) -> bool {
    let start = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if d.cx.is_local(n)) && matches!(**v, E::Num(..)));
    let store = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if !matches!(&**a, E::Id(n) if d.cx.is_local(n)) && matches!(**v, E::Num(..)));
    let n = d.body.iter().take_while(|s| start(s) || store(s)).count();
    let was = d.body.clone();
    let (a, b): (Vec<S>, Vec<S>) = d.body[..n].iter().cloned().partition(start);
    d.body.splice(..n, a.into_iter().chain(b));
    d.body != was
}

/// Word locals that only ever hold bytes read from memory are bytes.
pub fn byte_locals(d: &mut Draft) -> bool {
    let mut sets: BTreeMap<String, bool> = BTreeMap::new();
    each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                let byte = *op == "=" && d.cx.ty(v) == Some(Ty::of("u8")) && !matches!(**v, E::Cast(..) | E::Id(_) | E::Num(..));
                *sets.entry(n.clone()).or_insert(true) &= byte;
            }
        }
        E::Un("&", x) => {
            if let E::Id(n) = &**x {
                sets.insert(n.clone(), false);
            }
        }
        _ => {}
    });
    let mut any = false;
    for v in d.locals.iter_mut() {
        if (v.ty == Ty::of("s32") || v.ty == Ty::of("u32")) && sets.get(&v.name) == Some(&true) {
            v.ty = Ty::of("u8");
            any = true;
        }
    }
    any
}

/// Pairs of locals that m2c, or a pass here, made of one register: `var_r4` and `var_r4_w2`. At `-O1` a local keeps its register,
/// so two values in one are likely one local. The caller tries each.
pub fn of_one_register(d: &Draft) -> Vec<(String, String)> {
    let keep = addressed(&d.body);
    let own: Vec<&Var> = d.locals.iter().filter(|v| register(&v.name).is_some() && !keep.contains(&v.name) && v.ty.dims.is_empty()).collect();
    let mut out = vec![];
    for (k, a) in own.iter().enumerate() {
        out.extend(own[k + 1..].iter().filter(|b| a.ty == b.ty && register(&a.name) == register(&b.name)).map(|b| (a.name.clone(), b.name.clone())));
    }
    out
}

/// `*p = 1; *(p - 1) = 1;`, where p is read no more, is `*p = 1; p = p - 1; *p = 1;`.
pub fn steps_between_stores(d: &mut Draft) -> bool {
    let cx = &d.cx;
    // the pointer, how far from it in bytes, and what is stored
    let through = |s: &S| match s {
        S::Expr(E::Asg("=", a, v)) if pure(v) => match cx.address(a) {
            Some((Lin { t, c }, ty)) => match &t[..] {
                [(E::Id(p), 1)] if cx.is_local(p) && cx.vars.get(p) == Some(&ty.pointer()) => Some((p.clone(), c, cx.unit.size(&ty)?, (**v).clone())),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    for k in 1..d.body.len() {
        let (Some((p, 0, _, _)), Some((q, by, size, v))) = (through(&d.body[k - 1]), through(&d.body[k])) else { continue };
        // what p holds is read no more: the next statement that has it sets it
        let next = d.body[k + 1..].iter().find(|s| own(s).iter().any(|e| uses(e, &p)) || bodies(s).into_iter().any(|b| !b.is_empty()));
        let later = next.map_or(false, |s| !matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(&p) && !uses(v, &p)));
        if p != q || uses(&v, &p) || later || by == 0 || by.abs() != size {
            continue;
        }
        let at = bin(if by > 0 { "+" } else { "-" }, id(&p), num(1));
        d.body.splice(k..=k, [asg(id(&p), at), S::Expr(E::Asg("=", Box::new(un("*", id(&p))), Box::new(v)))]);
        return true;
    }
    false
}

/// `p = arg1 + 6;` with arg1, an `s32`, read nowhere else and p a pointer that walks: arg1 is that pointer.
pub fn parameter_walks(d: &mut Draft) -> bool {
    for n in 0..d.func.params.len() {
        let a = d.func.params[n].name.clone();
        let (mut seen, mut set) = (0, None);
        each_expr(&d.body, &mut |e| match e {
            E::Id(x) if *x == a => seen += 1,
            E::Asg("=", v, sum) => {
                if let (E::Id(v), Lin { t, c }) = (&**v, d.cx.lin(sum)) {
                    if t[..] == [(id(&a), 1)] && c != 0 {
                        set = Some((v.clone(), c));
                    }
                }
            }
            _ => {}
        });
        let (1, Some((v, c))) = (seen, set) else { continue };
        let Some(ty) = d.cx.vars.get(&v).filter(|t| t.ptr > 0 && t.dims.is_empty()).cloned() else { continue };
        let size = ty.inner().and_then(|t| d.cx.unit.size(&t)).unwrap_or(0);
        let word = matches!(d.func.params[n].ty.base.as_str(), "s32" | "u32" | "void") || d.func.params[n].ty.ptr > 0;
        let mut first = false;
        each_expr(&d.body, &mut |e| first |= matches!(e, E::Asg("=", x, s) if **x == id(&v) && !uses(s, &a) && !uses(s, &v)));
        if size == 0 || c % size != 0 || !word || first || !d.cx.is_local(&v) || d.cx.func_params.contains(&v) || d.cx.unit.given.contains_key(&d.func.name) {
            continue;
        }
        let to = asg(id(&a), bin("+", id(&a), num(c / size)));
        fn put(b: &mut [S], v: &str, a: &str, to: &S) {
            for s in b {
                if matches!(s, S::Expr(E::Asg("=", x, e)) if **x == id(v) && uses(e, a)) {
                    *s = to.clone();
                }
                bodies_mut(s).into_iter().for_each(|x| put(x, v, a, to));
            }
        }
        put(&mut d.body, &v, &a, &to);
        map_body(&mut d.body, &mut |e| subst(e, &v, &id(&a)));
        d.func.params[n].ty = ty.clone();
        d.cx.vars.insert(a, ty);
        d.locals.retain(|x| x.name != v);
        return true;
    }
    false
}

/// `old = n; .. n = old + 1;` with old read nowhere else and n set in between by nothing: `n = n + 1;`.
pub fn counts_without_copies(d: &mut Draft) -> bool {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { *seen.entry(n.clone()).or_default() += 1; });
    fn go(b: &mut Vec<S>, seen: &BTreeMap<String, usize>, cx: &Cx) -> bool {
        for k in 0..b.len() {
            if let S::Expr(E::Asg("=", t, n)) = &b[k] {
                if let (E::Id(t), E::Id(n)) = (&**t, &**n) {
                    let (t, n) = (t.clone(), n.clone());
                    let next = b[k + 1..].iter().position(|s| own(s).iter().any(|e| uses(e, &n) || uses(e, &t)) || !matches!(s, S::Expr(_)));
                    if let Some(j) = next.map(|j| j + k + 1) {
                        let step = matches!(&b[j], S::Expr(E::Asg("=", a, v)) if **a == id(&n) && matches!(&**v, E::Bin("+" | "-", x, y) if **x == id(&t) && matches!(**y, E::Num(..))));
                        if step && seen.get(&t) == Some(&2) && cx.is_local(&t) && cx.vars.get(&t) == cx.vars.get(&n) {
                            let mut one = vec![b.remove(j)];
                            map_body(&mut one, &mut |e| subst(e, &t, &id(&n)));
                            b.insert(j, one.remove(0));
                            b.remove(k);
                            return true;
                        }
                    }
                }
            }
            if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, seen, cx)) {
                return true;
            }
        }
        false
    }
    let mut body = std::mem::take(&mut d.body);
    let any = go(&mut body, &seen, &d.cx);
    d.body = body;
    any
}
