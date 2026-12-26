//! An m2c draft's stack slots, call arguments and DMA registers as the source had them, for `typed_draft`.
use super::c_tree::*;
use super::draft_callees::listed;
use super::draft_target::{lines, Line};
use super::draft_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::address_of_name;
use std::collections::BTreeMap;

/// `sp0 = arg0; .. sp0 .. sp0 = 0; f(&sp0);`: a slot m2c uses twice. What it holds first is the parameter.
pub fn slot_of_a_parameter(d: &mut Draft) -> bool {
    let mut any = false;
    for n in addressed(&d.body) {
        if !d.cx.is_local(&n) {
            continue;
        }
        let set = |s: &S| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&n));
        let Some(first) = d.body.iter().position(|s| own(s).iter().any(|e| uses(e, &n))) else { continue };
        let S::Expr(E::Asg("=", a, v)) = &d.body[first] else { continue };
        let (E::Id(p), true) = (&**v, **a == id(&n)) else { continue };
        let p = p.clone();
        let mut writes = 0;
        each_expr(&d.body, &mut |e| writes += matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(&p)) as usize);
        let Some(next) = d.body[first + 1..].iter().position(|s| set(s)).map(|k| k + first + 1) else { continue };
        let between = &d.body[first + 1..next];
        let mut touched = false;
        each_expr(between, &mut |e| touched |= matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(&n)));
        // the second value can't come from the first, nor a label bring one round to the other
        let mut label = false;
        each(&d.body, &mut |s| label |= matches!(s, S::Label(_)));
        if !d.cx.func_params.contains(&p) || writes > 0 || touched || label {
            continue;
        }
        if let S::Expr(E::Asg(_, _, v)) = &d.body[next] {
            if uses(v, &n) {
                continue;
            }
        }
        let mut part = d.body[first + 1..next].to_vec();
        map_body(&mut part, &mut |e| subst(e, &n, &id(&p)));
        d.body.splice(first..next, part);
        any = true;
    }
    any
}

/// `f(arg0, temp_r5)` where the target puts r5 in r0 and calls: m2c took what r0 held before for an argument. Returns the
/// callees that lost arguments: the draft declares them with too many.
pub fn moved_arguments(d: &mut Draft, asm: &str) -> Vec<String> {
    let l = lines(asm);
    let mut out = vec![];
    let mut calls: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Call(f, _) = e { *calls.entry(show(f)).or_default() += 1; });
    let names = listed(&d.body, &|n| d.cx.is_local(n), asm);
    for (f, n) in calls {
        let Some(there) = names.get(&f) else { continue };
        let at: Vec<usize> = (0..l.len()).filter(|&k| l[k].op == "bl" && l[k].args.first() == Some(there)).collect();
        let (1, [k]) = (n, &at[..]) else { continue };
        let Some(x) = k.checked_sub(1).map(|k| &l[k]) else { continue };
        let copy = x.op == "adds" && x.args.len() == 3 && number(&x.args[2]) == Some(0) || x.op == "mov" && x.args.len() == 2;
        if !copy || x.args[0] != "r0" {
            continue;
        }
        let from = x.args[1].clone();
        let mut skip = 0;
        each_expr(&d.body, &mut |e| {
            if let E::Call(g, a) = e {
                if show(g) == f {
                    // the last argument, which nothing else can be
                    let last = a.last().map(|x| show(x)).unwrap_or_default();
                    if a.len() > 1 && register(&last) == Some(from.as_str()) && !a[..a.len() - 1].iter().any(|x| show(x) == last) && a.iter().all(|x| pure(x)) {
                        skip = a.len() - 1;
                    }
                }
            }
        });
        if skip == 0 {
            continue;
        }
        fn put(e: E, f: &str, skip: usize) -> E {
            match map_kids(e, &mut |k| put(k, f, skip)) {
                E::Call(g, a) if show(&g) == f => E::Call(g, a[skip..].to_vec()),
                e => e,
            }
        }
        map_body(&mut d.body, &mut |e| put(e, &f, skip));
        out.push(f);
    }
    out
}

/// Three stores to a DMA channel's registers go through one `volatile` pointer: `dma[0] = (u32) &x; dma[1] = (u32) p; dma[2] = n;`,
/// and `dma[2];` when the target reads the last one back. A word the first points to that the target sets by halves is a `u16`.
pub fn dma_registers(d: &mut Draft, asm: &str) -> bool {
    let l: Vec<Line> = lines(asm).into_iter().filter(|x| x.label.is_none()).collect();
    let at = |s: &S, cx: &Cx| match s {
        S::Expr(E::Asg("=", a, v)) => match cx.address(a) {
            Some((Lin { t, c }, ty)) if t.is_empty() && cx.unit.size(&ty) == Some(4) => Some((c, (**v).clone())),
            _ => None,
        },
        _ => None,
    };
    let Some((k, base)) = d.body.windows(3).enumerate().find_map(|(k, w)| {
        let c = at(&w[0], &d.cx)?.0;
        let channel = (0x0400_00B0..0x0400_00E0).contains(&c) && (c - 0x0400_00B0) % 12 == 0;
        (channel && at(&w[1], &d.cx)?.0 == c + 4 && at(&w[2], &d.cx)?.0 == c + 8).then_some((k, c))
    }) else { return false };
    let name = (0..).map(|k| if k == 0 { "dma".to_string() } else { format!("dma{k}") }).find(|x| !d.cx.vars.contains_key(x) && !d.cx.unit.globals.contains_key(x)).unwrap();
    let ty = Ty { quals: "volatile".into(), ..Ty::of("u32") }.pointer();
    let reg = |n: i64| E::Index(Box::new(id(&name)), Box::new(num(n)));
    let values: Vec<E> = (k..k + 3).map(|j| at(&d.body[j], &d.cx).unwrap().1).collect();
    let mut new = vec![asg(id(&name), cast(ty.clone(), num(base)))];
    for (n, v) in values.iter().enumerate() {
        let v = if n < 2 { cast(Ty::of("u32"), v.clone()) } else { v.clone() };
        new.push(asg(reg(n as i64), v));
    }
    // `str r0, [r2, #8]; ldr r0, [r2, #8]`
    let back = l.windows(2).any(|w| w[0].op == "str" && w[1].op == "ldr" && w[0].args.len() == 3 && number(&w[0].args[2]) == Some(8) && w[1].args.get(1..) == w[0].args.get(1..));
    if back {
        new.push(S::Expr(reg(2)));
    }
    // the word filled with
    let half = l.windows(2).any(|w| w[0].op == "mov" && w[0].args.get(1).map_or(false, |r| r == "sp")) && l.iter().any(|x| x.op == "strh");
    let mut bare = &values[0];
    while let E::Cast(_, x) = bare {
        bare = x;
    }
    let slot = match bare {
        E::Un("&", x) => match &**x {
            E::Id(n) if d.cx.is_local(n) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    };
    d.body.splice(k..k + 3, new);
    if let (Some(n), true) = (slot, half) {
        let mut seen = 0;
        each_expr(&d.body, &mut |e| seen += (*e == id(&n)) as usize);
        let set = d.body.iter().any(|s| matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(&n) && matches!(**v, E::Num(0..=0xFFFF, _))));
        if set && seen == 2 && d.cx.unit.size(&d.cx.vars[&n]) == Some(4) {
            let t = Ty { quals: "volatile".into(), ..Ty::of("u16") };
            d.cx.vars.insert(n.clone(), t.clone());
            d.locals.iter_mut().filter(|v| v.name == n).for_each(|v| v.ty = t.clone());
        }
    }
    d.cx.vars.insert(name.clone(), ty.clone());
    d.locals.push(Var { name, ty, init: None, storage: String::new() });
    true
}

/// `e = i * 12 + 0x08001000;` in a word that is only an address: a pointer.
pub fn address_words(d: &mut Draft) {
    let mut sets: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    each_expr(&d.body, &mut |e| {
        if let E::Asg(op, a, v) = e {
            if let E::Id(n) = &**a {
                let l = d.cx.lin(v);
                let c = sets.entry(n.clone()).or_default();
                *c = (c.0 + 1, *op == "=" && data_address(l.c) && l.t.len() == 1 && l.t[0].1 > 1);
            }
        }
    });
    let bytes = Ty::of("u8").pointer();
    for (n, how) in sets {
        // every other use counts from it
        let mut uses_all = 0;
        let mut through = 0;
        let base = |e: &E| {
            let mut b = e;
            while let E::Cast(t, x) = b {
                if t.ptr == 0 {
                    break;
                }
                b = x;
            }
            *b == id(&n)
        };
        each_expr(&d.body, &mut |e| match e {
            E::Id(x) if *x == n => uses_all += 1,
            E::Bin("+", a, k) if matches!(**a, E::Cast(..)) && matches!(**k, E::Num(..)) && base(a) => through += 1,
            _ => {}
        });
        if how != (1, true) || uses_all != through + 1 || !d.cx.is_local(&n) || d.cx.vars[&n].ptr > 0 || d.cx.unit.size(&d.cx.vars[&n]) != Some(4) {
            continue;
        }
        d.cx.vars.insert(n.clone(), bytes.clone());
        d.locals.iter_mut().filter(|v| v.name == n).for_each(|v| v.ty = bytes.clone());
        fn put(b: &mut [S], n: &str, t: &Ty) {
            for s in b {
                if let S::Expr(E::Asg("=", a, v)) = s {
                    if **a == id(n) {
                        **v = cast(t.clone(), (**v).clone());
                    }
                }
                bodies_mut(s).into_iter().for_each(|x| put(x, n, t));
            }
        }
        put(&mut d.body, &n, &bytes);
    }
}

/// `x = T[i].a; .. e = &T[i]; .. e->b`: e is set before the first member of `T[i]` is read, where the target works it out.
pub fn element_first(d: &mut Draft) -> bool {
    for k in 1..d.body.len() {
        let S::Expr(E::Asg("=", e, v)) = &d.body[k] else { continue };
        let E::Un("&", el) = strip(v) else { continue };
        let (E::Id(e), E::Index(t, i)) = (&**e, &**el) else { continue };
        let (E::Id(t), E::Id(i)) = (&**t, &**i) else { continue };
        if address_of_name(t).is_none() || !d.cx.func_params.contains(i) || !d.cx.is_local(e) {
            continue;
        }
        let Some(first) = d.body[..k].iter().position(|s| own(s).iter().any(|x| {
            let mut y = false;
            walk(x, &mut |x| y |= x == &**el);
            y
        })) else { continue };
        let mut other = false;
        each_expr(&d.body[first..k], &mut |x| other |= *x == id(e) || matches!(x, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(i)));
        if other {
            continue;
        }
        let s = d.body.remove(k);
        d.body.insert(first, s);
        return true;
    }
    false
}

fn strip(mut e: &E) -> &E {
    while let E::Cast(_, x) = e {
        e = x;
    }
    e
}

/// `u8 sp0[8]; u8 sp8[0x80];`, one after the other on the stack, and a call that is given `sp0` with a count of 0x44: one array
/// of that many halfwords. What indexes it counts in halfwords, as the target's `lsls r0, r1, #1` does.
pub fn halfword_buffer(d: &mut Draft) -> bool {
    let at = |n: &str| n.strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok());
    let bytes: Vec<(i64, i64, String)> = d.locals.iter().filter(|v| matches!(&v.ty.dims[..], [n] if *n > 0) && matches!(v.ty.base.as_str(), "u8" | "s8") && v.ty.ptr == 0).filter_map(|v| Some((at(&v.name)?, v.ty.dims[0], v.name.clone()))).collect();
    for (x, n, a) in &bytes {
        let Some((_, m, b)) = bytes.iter().find(|o| o.0 == x + n) else { continue };
        let all = (n + m) / 2;
        let (mut counted, mut walked) = (false, false);
        each_expr(&d.body, &mut |e| match e {
            E::Call(_, v) => counted |= v.iter().any(|v| uses(v, a)) && v.iter().any(|v| matches!(v, E::Num(k, _) if *k == all)),
            E::Asg("=", p, v) => {
                let half = d.cx.ty(p).map_or(false, |t| t.ptr == 1 && matches!(t.base.as_str(), "u16" | "s16"));
                walked |= half && (uses(v, a) || uses(v, b));
            }
            _ => {}
        });
        if !counted || !walked || n % 2 != 0 || m % 2 != 0 {
            continue;
        }
        let ty = Ty { dims: vec![all], ..Ty::of("u16") };
        let second = un("&", E::Index(Box::new(id(a)), Box::new(num(n / 2))));
        map_body(&mut d.body, &mut |e| subst(e, b, &second));
        d.cx.vars.insert(a.clone(), ty.clone());
        d.cx.vars.remove(b);
        d.locals.retain(|v| v.name != *b);
        d.locals.iter_mut().filter(|v| v.name == *a).for_each(|v| v.ty = ty.clone());
        return true;
    }
    false
}

/// `var_r2 -= 2;` on a `u16 *` where the target has `subs r2, #2` and no `subs r2, #4`: m2c counted bytes, and the pointer steps by
/// one. Two steps in a row are one.
pub fn steps_in_elements(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let steps = |r: &str, op: &str, k: i64| l.iter().any(|x| (x.op == op || x.op == format!("{op}s")) && x.args.first().map_or(false, |a| a == r) && x.args.len() == 2 && number(&x.args[1]) == Some(k));
    fn step(s: &S) -> Option<(String, i64)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        match (&**a, &**v) {
            (E::Id(p), E::Bin(op @ ("+" | "-"), q, k)) if **q == id(p) => match &**k {
                E::Num(k, _) => Some((p.clone(), if *op == "+" { *k } else { -k })),
                _ => None,
            },
            _ => None,
        }
    }
    fn go(b: &mut Vec<S>, cx: &Cx, steps: &dyn Fn(&str, &str, i64) -> bool, any: &mut bool) {
        let mut k = 0;
        while k < b.len() {
            bodies_mut(&mut b[k]).into_iter().for_each(|x| go(x, cx, steps, any));
            if let Some((p, mut by)) = step(&b[k]) {
                let mut end = k + 1;
                while let Some((_, more)) = b.get(end).and_then(step).filter(|x| x.0 == p) {
                    by += more;
                    end += 1;
                }
                let size = cx.vars.get(&p).filter(|t| t.ptr > 0).and_then(|t| cx.unit.size(&t.inner()?)).unwrap_or(1);
                if let Some(r) = register(&p) {
                    let op = if by > 0 { "add" } else { "sub" };
                    let far = by.abs();
                    if size > 1 && far % size == 0 && far > 0 && steps(r, op, far) && !steps(r, op, far * size) {
                        let to = bin(if by > 0 { "+" } else { "-" }, id(&p), num(far / size));
                        b.splice(k..end, [asg(id(&p), to)]);
                        *any = true;
                    }
                }
            }
            k += 1;
        }
    }
    let mut any = false;
    let mut body = std::mem::take(&mut d.body);
    go(&mut body, &d.cx, &steps, &mut any);
    d.body = body;
    any
}

/// `p = &buffer[n] + 1;` where the target adds the stack address last (`add r2, r0, r4` with `mov r4, sp` above): the address was
/// summed as a number, `(u16 *) (n * 2 + (u32) buffer) + 1`, with n in a local.
pub fn stack_address_last(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let is = |x: &Line, op: &str| x.op == op || x.op == format!("{op}s");
    let last = l.windows(2).any(|w| is(&w[0], "mov") && w[0].args.get(1).map_or(false, |a| a == "sp") && is(&w[1], "add") && w[1].args.len() == 3 && w[1].args[2] == w[0].args[0] && w[1].args[1] != w[0].args[0] && w[1].args[1].starts_with('r'));
    if !last {
        return false;
    }
    let mut found = None;
    for (k, s) in d.body.iter().enumerate() {
        let S::Expr(E::Asg("=", p, v)) = s else { continue };
        let E::Id(p) = &**p else { continue };
        let Some(item) = d.cx.vars.get(p).filter(|t| t.ptr > 0).and_then(|t| t.inner()) else { continue };
        let Some(size) = d.cx.unit.size(&item).filter(|n| *n > 1) else { continue };
        let Lin { t, c } = d.cx.lin(v);
        let own = |n: &str| d.locals.iter().any(|x| x.name == n && x.ty.dims.len() == 1);
        let buffer = t.iter().find_map(|(e, by)| match e {
            E::Id(n) if *by == 1 && own(n) => Some(n.clone()),
            E::Un("&", x) if *by == 1 => match &**x {
                E::Id(n) if own(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        });
        let (Some(b), [_, _]) = (buffer, &t[..]) else { continue };
        let Some((n, by)) = t.iter().find(|x| x.0 != id(&b) && x.0 != un("&", id(&b))) else { continue };
        if *by == size && c % size == 0 && pure(n) {
            let ty = d.cx.ty(n).filter(|t| t.ptr == 0 && t.dims.is_empty()).unwrap_or(Ty::of("s32"));
            found = Some((k, p.clone(), n.clone(), b, size, c / size, ty, item));
            break;
        }
    }
    let Some((k, p, n, b, size, c, ty, item)) = found else { return false };
    let count = (0..).map(|k| if k == 0 { "count".to_string() } else { format!("count{k}") }).find(|n| !d.cx.vars.contains_key(n) && !d.cx.unit.given.contains_key(n)).unwrap();
    d.locals.push(Var { name: count.clone(), ty: ty.clone(), init: None, storage: String::new() });
    d.cx.vars.insert(count.clone(), ty);
    let sum = cast(item.pointer(), bin("+", bin("*", id(&count), num(size)), cast(Ty::of("u32"), id(&b))));
    let to = if c == 0 { sum } else { bin(if c > 0 { "+" } else { "-" }, sum, num(c.abs())) };
    d.body.splice(k..=k, [asg(id(&count), n), asg(id(&p), to)]);
    true
}
