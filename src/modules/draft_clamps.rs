//! Clamps of a step against members of one record, as an inline function that takes the step so far. For `typed_draft`.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

/// `a > lo && (t = p->lo, n < t)` with `x = m - t;` in the arm: what the test loads is read from the record in both.
pub fn tests_without_sets(d: &mut Draft) -> bool {
    fn go(b: &mut [S], cx: &Cx, any: &mut bool) {
        for s in b {
            if let S::If(c, then, _) = s {
                while let Some((n, v)) = set_in(c, cx) {
                    // the arm must not write what is read again before it does
                    let writes = then.iter().any(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(x) if cx.is_local(x) && *x != n && !uses(&v, x))));
                    if writes {
                        break;
                    }
                    *c = drop_set(c.clone(), &n, &v);
                    map_body(then, &mut |e| subst(e, &n, &v));
                    *any = true;
                }
            }
            bodies_mut(s).into_iter().for_each(|x| go(x, cx, any));
        }
    }
    /// `(t = p->m, test)` as the last part of a `&&`.
    fn set_in(c: &E, cx: &Cx) -> Option<(String, E)> {
        match c {
            E::Bin("&&", _, b) => set_in(b, cx),
            E::Comma(a, _) => match &**a {
                E::Asg("=", t, v) => match &**t {
                    E::Id(n) if cx.is_local(n) && pure(v) && !uses(v, n) && matches!(**v, E::Mem(..)) => Some((n.clone(), (**v).clone())),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        }
    }
    fn drop_set(c: E, n: &str, v: &E) -> E {
        match c {
            E::Bin("&&", a, b) => E::Bin("&&", a, Box::new(drop_set(*b, n, v))),
            E::Comma(_, b) => subst(*b, n, v),
            c => c,
        }
    }
    let mut any = false;
    let mut body = std::mem::take(&mut d.body);
    go(&mut body, &d.cx, &mut any);
    d.body = body;
    any
}

/// `r = a; t = p->m; if (a > t) r = t; x = r;` as `x = a > p->m ? p->m : a;`, and t read from the record from there on.
pub fn smaller_of_two(d: &mut Draft) -> bool {
    fn go(b: &mut Vec<S>, cx: &Cx) -> bool {
        for s in b.iter_mut() {
            if bodies_mut(s).into_iter().any(|x| go(x, cx)) {
                return true;
            }
        }
        let set = |s: &S| match s {
            S::Expr(E::Asg("=", a, v)) => match &**a {
                E::Id(n) if cx.is_local(n) => Some((n.clone(), (**v).clone())),
                _ => None,
            },
            _ => None,
        };
        for k in 0..b.len().saturating_sub(3) {
            let (Some((r, a)), Some((t, m))) = (set(&b[k]), set(&b[k + 1])) else { continue };
            let S::If(E::Bin(">", x, y), then, other) = &b[k + 2] else { continue };
            let Some((x2, last)) = set(&b[k + 3]) else { continue };
            let arm = then.len() == 1 && other.is_empty() && set(&then[0]) == Some((r.clone(), id(&t)));
            if !arm || **x != a || **y != id(&t) || last != id(&r) || !matches!(a, E::Id(_)) || !matches!(m, E::Mem(..)) {
                continue;
            }
            let mut rest = b.split_off(k + 4);
            let mut again = 0;
            each_expr(&rest, &mut |e| again += matches!(e, E::Id(n) if *n == r) as usize);
            // up to the next value of t, and only while nothing is stored
            for s in rest.iter_mut() {
                if set(s).map_or(false, |x| x.0 == t) {
                    break;
                }
                let mut one = vec![s.clone()];
                let mut stores = false;
                each_expr(&one, &mut |e| stores |= matches!(e, E::Call(..)) || matches!(e, E::Asg(_, a, _) if !matches!(&**a, E::Id(n) if cx.is_local(n) && *n != t)));
                if stores {
                    break;
                }
                map_body(&mut one, &mut |e| subst(e, &t, &m));
                *s = one.remove(0);
            }
            if again > 0 {
                b.append(&mut rest);
                return false;
            }
            b.truncate(k);
            b.push(asg(id(&x2), E::Tern(Box::new(bin(">", a.clone(), m.clone())), Box::new(m), Box::new(a))));
            b.append(&mut rest);
            return true;
        }
        false
    }
    let mut body = std::mem::take(&mut d.body);
    let any = go(&mut body, &d.cx);
    d.body = body;
    any
}

/// `v = arg1;` first in the function, with arg1 read nowhere else, is arg1.
pub fn copy_is_the_parameter(d: &mut Draft) -> bool {
    let Some(S::Expr(E::Asg("=", v, p))) = d.body.first() else { return false };
    let (E::Id(v), E::Id(p)) = (&**v, &**p) else { return false };
    let (v, p) = (v.clone(), p.clone());
    let mut seen = 0;
    each_expr(&d.body, &mut |e| seen += (*e == id(&p)) as usize);
    if seen != 1 || !d.cx.func_params.contains(&p) || !d.cx.is_local(&v) || d.cx.vars.get(&v) != d.cx.vars.get(&p) {
        return false;
    }
    d.body.remove(0);
    map_body(&mut d.body, &mut |e| subst(e, &v, &id(&p)));
    true
}

/// `if (..) x = E; else if (..) x = F;` over members of one record, two arms or more: `x = clamped(p, a, x);` with the tests in
/// `static inline u8 clamped(T *p, u8 a, u32 now) { u8 x = now; .. return x; }`.
pub fn clamps_as_inline(d: &mut Draft) -> bool {
    /// The arms of the chain when each only sets `x`.
    fn arms<'a>(s: &'a S, x: &mut Option<String>, n: &mut usize) -> bool {
        let S::If(_, then, other) = s else { return false };
        let [S::Expr(E::Asg("=", a, v))] = &then[..] else { return false };
        let E::Id(a) = &**a else { return false };
        if !pure(v) || x.get_or_insert_with(|| a.clone()) != a {
            return false;
        }
        *n += 1;
        match &other[..] {
            [] => true,
            [next] => arms(next, x, n),
            _ => false,
        }
    }
    fn find(b: &[S]) -> Option<(S, String)> {
        for s in b {
            let (mut x, mut n) = (None, 0);
            if arms(s, &mut x, &mut n) && n >= 2 {
                return Some((s.clone(), x?));
            }
            if let Some(f) = bodies(s).into_iter().find_map(|x| find(x)) {
                return Some(f);
            }
        }
        None
    }
    let Some((chain, x)) = find(&d.body) else { return false };
    let cx = &d.cx;
    let one = vec![chain.clone()];
    let (mut names, mut members, mut good) = (BTreeSet::new(), 0, true);
    each_expr(&one, &mut |e| match e {
        E::Id(n) => _ = names.insert(n.clone()),
        E::Mem(..) => members += 1,
        E::Call(..) | E::Un("&", _) => good = false,
        E::Asg(_, a, _) if **a != id(&x) => good = false,
        _ => {}
    });
    names.remove(&x);
    let ty = |n: &str| cx.vars.get(n).cloned();
    let (records, plain): (Vec<_>, Vec<_>) = names.into_iter().partition(|n| ty(n).map_or(false, |t| t.ptr == 1));
    let small = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && !t.is_float();
    let Some(own) = ty(&x).filter(|t| small(t)) else { return false };
    if !good || members < 4 || records.len() != 1 || plain.len() > 2 || !plain.iter().all(|n| cx.is_local(n) || cx.func_params.contains(n)) || !plain.iter().all(|n| ty(n).map_or(false, |t| small(&t))) {
        return false;
    }
    let free = |w: &str| (0..).map(|k| if k == 0 { w.to_string() } else { format!("{w}{k}") }).find(|n| !cx.vars.contains_key(n) && !cx.unit.globals.contains_key(n)).unwrap();
    let (name, now) = (free("clamped"), free("now"));
    let mut params = vec![ty(&records[0]).unwrap().declare(&records[0])];
    params.extend(plain.iter().map(|n| ty(n).unwrap().declare(n)));
    params.push(format!("u32 {now}"));
    let mut text = format!("static inline {}({}) {{\n    {} = {now};\n\n", own.declare(&name), params.join(", "), own.declare(&x));
    print(&one, 1, &mut text);
    text.push_str(&format!("    return {x};\n}}"));
    let mut args = vec![id(&records[0])];
    args.extend(plain.iter().map(|n| id(n)));
    args.push(id(&x));
    let call = asg(id(&x), E::Call(Box::new(id(&name)), args));
    fn put(b: &mut [S], chain: &S, call: &S) -> bool {
        for s in b {
            if s == chain {
                *s = call.clone();
                return true;
            }
            if bodies_mut(s).into_iter().any(|x| put(x, chain, call)) {
                return true;
            }
        }
        false
    }
    put(&mut d.body, &chain, &call);
    d.above.push(text);
    true
}

/// `u32 x; x = 7 & b; if (x == 0) x = 8; if (a > x) a = x;` with every value a byte's: x is a byte.
pub fn small_values_are_bytes(d: &mut Draft) -> bool {
    let mut held: BTreeMap<String, bool> = BTreeMap::new();
    let cx = &d.cx;
    let small = |v: &E| match v {
        E::Num(v, _) => (0..=255).contains(v),
        E::Bin("&", a, b) => [a, b].iter().any(|x| matches!(***x, E::Num(0..=255, _))),
        _ => false,
    };
    each_expr(&d.body, &mut |e| {
        let (a, good) = match e {
            E::Asg("=", a, v) => (a, small(v)),
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) => (a, false),
            _ => return,
        };
        if let E::Id(n) = &**a {
            *held.entry(n.clone()).or_insert(true) &= good;
        }
    });
    let word = |n: &str| matches!(cx.vars.get(n), Some(t) if *t == Ty::of("u32") || *t == Ty::of("s32"));
    let mut masked = Names::new();
    each_expr(&d.body, &mut |e| if let E::Asg("=", a, v) = e { if matches!(**v, E::Bin("&", ..)) { masked.insert(show(a)); } });
    let bytes: Names = held.into_iter().filter(|(n, good)| *good && masked.contains(n) && cx.is_local(n) && !cx.func_params.contains(n) && word(n)).map(|x| x.0).collect();
    for n in &bytes {
        d.cx.vars.insert(n.clone(), Ty::of("u8"));
    }
    d.locals.iter_mut().filter(|v| bytes.contains(&v.name)).for_each(|v| v.ty = Ty::of("u8"));
    !bytes.is_empty()
}

/// `if (g) { p->m = 0; return; }` first in the function inside `do { } while (0)`, three deep: what it reads counts for more, and
/// the parameter keeps a low register beside the copy the inline function has.
pub fn guard_in_scopes(d: &mut Draft) -> bool {
    let Some(S::If(_, then, other)) = d.body.first() else { return false };
    if !ends(then) || !other.is_empty() {
        return false;
    }
    let mut s = d.body.remove(0);
    for _ in 0..3 {
        s = S::Do(vec![s], num(0));
    }
    d.body.insert(0, s);
    true
}
