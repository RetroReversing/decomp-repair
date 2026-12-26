//! `for` loops that GCC turned round, for `typed_draft`: `if (0 < n) { c = s[0]; if (G != 9) { do { ...; i++; if (i >= n) break;
//! c = s[i]; } while (G != 9); } }` is `for (i = 0; i < n; i++) { c = s[i]; if (G == 9) break; ... }`, with the entry's copy of
//! the head taken off. m2c keeps both copies, and a value it carries from one round to the next hides that they are the same, so
//! first a parameter's copy, a stepped global's copy and a call's byte are said as they were.
use super::c_tree::*;
use super::draft_target::lines;
use super::draft_tree::*;
use super::loop_inductions::canon;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::address_of_name;

/// `if (p != 0) p = *(s8 *) p + BASE;` where every handle the target resolves is read with `ldrh`: the offset is a halfword.
pub fn handle_width(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let l: Vec<_> = l.iter().filter(|x| x.label.is_none()).collect();
    let resolves = l
        .windows(4)
        .filter(|w| {
            let zero = w[0].op == "cmp" && w[0].args.get(1).and_then(|a| number(a)) == Some(0) && w[1].op == "beq";
            let read = w[2].op == "ldrh" && w[2].args.get(1) == w[0].args.first() && w[2].args.get(2).map_or(true, |z| number(z) == Some(0));
            zero && read && matches!(w[3].op.as_str(), "adds" | "add") && w[3].args.len() == 3 && w[3].args[1..].contains(&w[2].args[0])
        })
        .count();
    fn go(b: &mut Vec<S>, seen: &mut usize, change: bool) {
        for s in b {
            if let S::If(c, a, e) = s {
                let tested = match c {
                    E::Bin("!=", x, z) if matches!(**z, E::Num(0, _)) || matches!(&**z, E::Id(n) if n == "NULL") => Some((**x).clone()),
                    _ => None,
                };
                if let (Some(x), [S::Expr(E::Asg("=", y, v))], true) = (&tested, &mut a[..], e.is_empty()) {
                    let read = match &mut **v {
                        E::Bin("+", l, r) => [&mut **l, &mut **r].into_iter().find(|o| matches!(o, E::Un("*", p) if matches!(&**p, E::Cast(t, q) if t.ptr == 1 && t.func.is_none() && matches!(t.base.as_str(), "s8" | "u8" | "s16" | "u16") && **q == *x))),
                        _ => None,
                    };
                    if let (Some(read), true) = (read, **y == *x) {
                        *seen += 1;
                        if change {
                            *read = un("*", cast(Ty::of("u16").pointer(), x.clone()));
                        }
                    }
                }
            }
            bodies_mut(s).into_iter().for_each(|b| go(b, seen, change));
        }
    }
    let (mut seen, was) = (0, d.body.clone());
    go(&mut d.body, &mut seen, false);
    if seen > 0 && seen == resolves {
        go(&mut d.body, &mut seen, true);
    }
    d.body != was
}

fn no_cast(mut e: &E) -> &E {
    while let E::Cast(_, a) = e {
        e = a;
    }
    e
}

/// `v = arg1;` with arg1 read nowhere else and v not set before: v is arg1. Of another sign, only while v is set nowhere else.
pub fn copies_are_parameters(d: &mut Draft) -> bool {
    let mut any = false;
    let keep = kept(&d.body, &d.cx);
    let mut k = 0;
    while k < d.body.len() {
        let pair = match &d.body[k] {
            S::Expr(E::Asg("=", v, p)) => match (&**v, no_cast(p)) {
                (E::Id(v), E::Id(p)) => Some((v.clone(), p.clone())),
                _ => None,
            },
            _ => None,
        };
        k += 1;
        let Some((v, p)) = pair else { continue };
        let (Some(a), Some(b)) = (d.cx.vars.get(&v).cloned(), d.cx.vars.get(&p).cloned()) else { continue };
        let whole = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && !t.is_float() && d.cx.unit.record(t).is_none();
        if !d.cx.func_params.contains(&p) || !d.cx.is_local(&v) || d.cx.func_params.contains(&v) || keep.contains(&v) || keep.contains(&p) || d.body[..k - 1].iter().any(|s| own(s).iter().any(|e| uses(e, &v)) || !bodies(s).is_empty()) {
            continue;
        }
        let (mut read, mut sets) = (0, 0);
        each_expr(&d.body, &mut |e| {
            read += (*e == id(&p)) as usize;
            sets += matches!(e, E::Asg(_, x, _) | E::Post(_, x) | E::Un("++" | "--", x) if **x == id(&v)) as usize;
        });
        let same = a == b;
        if read != 1 || !(same || sets == 1 && whole(&a) && whole(&b) && d.cx.unit.size(&a) == d.cx.unit.size(&b)) {
            continue;
        }
        k -= 1;
        d.body.remove(k);
        let by = if same { id(&p) } else { cast(a, id(&p)) };
        fn plain(e: E, p: &str, t: &Ty) -> E {
            match map_kids(e, &mut |k| plain(k, p, t)) {
                E::Cast(u, x) if u == *t && *no_cast(&x) == id(p) => id(p),
                e => e,
            }
        }
        map_body(&mut d.body, &mut |e| plain(subst(e, &v, &by), &p, &b));
        any = true;
    }
    any
}

/// A word that only ever holds what one call returned is as wide as that.
pub fn call_width(d: &mut Draft) -> bool {
    let mut any = false;
    let keep = kept(&d.body, &d.cx);
    for k in 0..d.locals.len() {
        let v = &d.locals[k];
        if keep.contains(&v.name) || !matches!(v.ty, ref t if *t == Ty::of("u32") || *t == Ty::of("s32")) {
            continue;
        }
        let mut held = vec![];
        each_expr(&d.body, &mut |e| match e {
            E::Asg(op, a, x) if **a == id(&v.name) => held.push(if *op == "=" && matches!(no_cast(x), E::Call(..)) { d.cx.ty(no_cast(x)) } else { None }),
            E::Post(_, a) | E::Un("++" | "--", a) if **a == id(&v.name) => held.push(None),
            _ => {}
        });
        if let [Some(t)] = &held[..] {
            if t.ptr == 0 && matches!(t.base.as_str(), "u8" | "u16") {
                let (n, t) = (v.name.clone(), Ty::of(&t.base));
                d.locals[k].ty = t.clone();
                d.cx.vars.insert(n, t);
                any = true;
            }
        }
    }
    any
}

/// `t = G; .. t ..; t += 1; G = t; .. t ..` is `.. G ..; G += 1; .. G ..`: t is what the target holds of G between the calls.
pub fn stepped_global(d: &mut Draft) -> bool {
    let keep = kept(&d.body, &d.cx);
    let alike = |a: Option<&Ty>, b: Option<&Ty>| matches!((a, b), (Some(a), Some(b)) if a.base == b.base && a.ptr == b.ptr && a.dims.is_empty() && b.dims.is_empty() && !b.quals.contains("volatile"));
    fn go(b: &mut Vec<S>, whole: &[S], cx: &Cx, keep: &Names, alike: &dyn Fn(Option<&Ty>, Option<&Ty>) -> bool) -> bool {
        for k in 0..b.len() {
            if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, whole, cx, keep, alike)) {
                return true;
            }
            let (t, g) = match &b[k] {
                S::Expr(E::Asg("=", t, g)) => match (&**t, &**g) {
                    (E::Id(t), E::Id(g)) if cx.is_local(t) && !cx.is_local(g) && !keep.contains(t) && !cx.func_params.contains(t) && alike(cx.vars.get(t), cx.unit.globals.get(g)) => (t.clone(), g.clone()),
                    _ => continue,
                },
                _ => continue,
            };
            let stored = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(&g) && **v == id(&t));
            let step = |s: &S| match s {
                S::Expr(E::Asg("=", a, v)) if **a == id(&t) => match &**v {
                    E::Bin(op @ ("+" | "-"), x, n) if **x == id(&t) && matches!(**n, E::Num(..)) => Some((if *op == "+" { "+=" } else { "-=" }, (**n).clone())),
                    _ => None,
                },
                S::Expr(E::Asg(op @ ("+=" | "-="), a, n)) if **a == id(&t) && matches!(**n, E::Num(..)) => Some((*op, (**n).clone())),
                _ => None,
            };
            let Some(j) = (k + 1..b.len().saturating_sub(1)).find(|&j| step(&b[j]).is_some() && stored(&b[j + 1])) else { continue };
            // nothing else sets t or G, and t is read nowhere else
            let count = |b: &[S], f: &dyn Fn(&E) -> bool| {
                let mut n = 0;
                each_expr(b, &mut |e| n += f(e) as usize);
                n
            };
            let is = |e: &E| *e == id(&t);
            let sets = |e: &E| matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if **a == id(&t) || **a == id(&g));
            if count(whole, &is) != count(&b[k..], &is) || count(&b[k..], &sets) != 3 {
                continue;
            }
            let (op, by) = step(&b[j]).unwrap();
            b.splice(j..j + 2, [S::Expr(E::Asg(op, Box::new(id(&g)), Box::new(by)))]);
            b.remove(k);
            let mut rest = b.split_off(k);
            map_body(&mut rest, &mut |e| subst(e, &t, &id(&g)));
            b.append(&mut rest);
            return true;
        }
        false
    }
    let mut any = false;
    for _ in 0..8 {
        let whole = d.body.clone();
        if !go(&mut d.body, &whole, &d.cx, &keep, &alike) {
            break;
        }
        any = true;
    }
    any
}

/// What stands at the head of a loop: values set, and tests that must hold to go on.
#[derive(Clone)]
enum Head {
    Set(E),
    Test(E),
}

fn same(a: &Head, b: &Head, i: &str, cx: &Cx) -> bool {
    let first = |e: &E| subst(e.clone(), i, &num(0));
    match (a, b) {
        (Head::Test(a), Head::Test(b)) => canon(a, cx) == canon(&first(b), cx),
        (Head::Set(E::Asg("=", a, v)), Head::Set(E::Asg("=", b, w))) => a == b && canon(v, cx) == canon(&first(w), cx),
        _ => false,
    }
}

/// The entry of a turned loop, down to the loop: its head, and the loop's body.
fn entry(s: &S, i: &str, head: &mut Vec<Head>, zero: &mut bool) -> Option<Vec<S>> {
    match s {
        S::Loop(b) => Some(b.clone()),
        S::If(c, a, e) if e.is_empty() => {
            head.push(Head::Test(c.clone()));
            let (last, before) = a.split_last()?;
            for s in before {
                match s {
                    S::Expr(E::Asg("=", x, v)) if **x == id(i) && matches!(**v, E::Num(0, _)) => *zero = true,
                    S::Expr(e @ E::Asg("=", x, v)) if matches!(**x, E::Id(_)) && pure(v) => head.push(Head::Set(e.clone())),
                    _ => return None,
                }
            }
            entry(last, i, head, zero)
        }
        _ => None,
    }
}

/// The loops above as the `for` they were. `body` holds plain loops (`plain_loops`); the caller checks what this makes.
pub fn turned_loops(body: &mut Vec<S>, cx: &Cx) -> bool {
    let mut any = false;
    for k in 0..body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= turned_loops(b, cx);
        }
        let mut counters = vec![];
        each(&body[k..=k], &mut |s| {
            if let S::Loop(b) = s {
                counters.extend(b.iter().filter_map(|s| match s {
                    S::Expr(E::Asg("+=", x, n)) if matches!(**n, E::Num(1, _)) => Some(show(x)),
                    S::Expr(E::Post("++", x)) | S::Expr(E::Un("++", x)) => Some(show(x)),
                    S::Expr(E::Asg("=", x, v)) if matches!(&**v, E::Bin("+", y, n) if y == x && matches!(**n, E::Num(1, _))) => Some(show(x)),
                    _ => None,
                }));
            }
        });
        for i in counters.into_iter().filter(|i| cx.is_local(i)) {
            let (mut head, mut zero) = (vec![], false);
            let Some(b) = entry(&body[k], &i, &mut head, &mut zero).filter(|_| !head.is_empty()) else { continue };
            // `i = 0;` above, with nothing between that reads it
            let above = body[..k].iter().rposition(|s| own(s).iter().any(|e| uses(e, &i)) || !bodies(s).is_empty());
            let above = above.filter(|&j| matches!(&body[j], S::Expr(E::Asg("=", x, v)) if **x == id(&i) && matches!(**v, E::Num(0, _))));
            if !zero && above.is_none() {
                continue;
            }
            let is_step = |s: &S| matches!(s, S::Expr(E::Asg(_, x, _) | E::Post(_, x) | E::Un("++", x)) if **x == id(&i));
            let Some(at) = b.iter().rposition(is_step) else { continue };
            let tail: Option<Vec<Head>> = b[at + 1..]
                .iter()
                .map(|s| match s {
                    S::If(c, a, e) if e.is_empty() && matches!(a[..], [S::Break]) => Some(Head::Test(not(c))),
                    S::Expr(e @ E::Asg("=", ..)) => Some(Head::Set(e.clone())),
                    _ => None,
                })
                .collect();
            let Some(tail) = tail.filter(|t| t.len() == head.len() && t.iter().zip(&head).all(|(t, h)| same(h, t, &i, cx))) else { continue };
            let mut rest = tail.into_iter();
            let Some(Head::Test(test)) = rest.next() else { continue };
            let mut new: Vec<S> = rest
                .map(|h| match h {
                    Head::Set(e) => S::Expr(e),
                    Head::Test(c) => S::If(not(&c), vec![S::Break], vec![]),
                })
                .collect();
            if super::loop_inductions::has_continue(&b) {
                continue;
            }
            new.extend(b[..at].iter().cloned());
            body[k] = S::For(Some(E::Asg("=", Box::new(id(&i)), Box::new(num(0)))), Some(test), Some(E::Post("++", Box::new(id(&i)))), new);
            if let Some(j) = above {
                body[j] = S::Block(vec![]);
            }
            any = true;
            break;
        }
    }
    body.retain(|s| !matches!(s, S::Block(b) if b.is_empty()));
    any
}

fn new_local(d: &mut Draft, n: &str, ty: Ty) -> E {
    let name = (0..).map(|k| if k == 0 { n.to_string() } else { format!("{n}{k}") }).find(|x| !d.cx.vars.contains_key(x) && !d.cx.unit.globals.contains_key(x)).unwrap();
    d.cx.vars.insert(name.clone(), ty.clone());
    d.locals.push(Var { name: name.clone(), ty, init: None, storage: String::new() });
    id(&name)
}

/// `if (h != 0) h = h->unk0 + G;` where the target has loaded G before it tests h: `base = G; if (h != 0) h = h->unk0 + base;`, or
/// `base = (s32) &G; base = *(s32 *) base;` where one register holds first the address and then the word.
pub fn base_loaded_first(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let l: Vec<_> = l.iter().filter(|x| x.label.is_none()).collect();
    let mut found = None;
    for (k, s) in d.body.iter().enumerate() {
        let S::If(E::Bin("!=", h, _), then, other) = s else { continue };
        let ([S::Expr(E::Asg("=", to, sum))], true) = (&then[..], other.is_empty()) else { continue };
        if no_cast(to) != no_cast(h) || !matches!(**to, E::Id(_)) {
            continue;
        }
        let mut words = vec![];
        walk(sum, &mut |e| if let E::Id(g) = e { if !d.cx.is_local(g) { words.push(g.clone()); } });
        let [g] = &words[..] else { continue };
        let (Some(at), Some(ty)) = (address_of_name(g), d.cx.unit.globals.get(g)) else { continue };
        if ty.ptr > 0 || !matches!(ty.base.as_str(), "s32" | "u32") || !ty.dims.is_empty() {
            continue;
        }
        // `ldr rB, =G; ldr rB, [rB]; cmp rH, #0; beq; ldrh`
        let early = l.iter().enumerate().find_map(|(i, x)| {
            let of_g = x.op == "ldr" && x.args.len() == 2 && number(&x.args[1]) == Some(at);
            let read = l[i + 1..].iter().take(6).take_while(|y| y.op != "cmp" && !y.op.starts_with('b')).find(|y| y.op == "ldr" && y.args.get(1) == x.args.first())?;
            let tested = l[i + 1..].iter().take(7).skip_while(|y| y.op != "cmp").nth(2).map_or(false, |y| y.op == "ldrh");
            (of_g && tested).then(|| read.args[0] == x.args[0])
        });
        if let Some(own) = early {
            found = Some((k, g.clone(), Ty::of(&ty.base), own));
            break;
        }
    }
    let Some((k, g, ty, own)) = found else { return false };
    let base = new_local(d, "base", ty);
    let mut one = vec![d.body.remove(k)];
    map_body(&mut one, &mut |e| subst(e, &g, &base));
    d.body.insert(k, one.remove(0));
    if own {
        // the address and the word at it in one register: one local held both
        d.body.insert(k, asg(base.clone(), un("*", cast(Ty::of(&d.cx.vars[&show(&base)].base).pointer(), base.clone()))));
        d.body.insert(k, asg(base.clone(), cast(d.cx.vars[&show(&base)].clone(), un("&", id(&g)))));
    } else {
        d.body.insert(k, asg(base, id(&g)));
    }
    true
}

/// `p->a = 0; p->b = 1; p->f = (p->f & 0xF7) | 0x20;` where the target loads and masks p->f before it stores a and b:
/// `flags = p->f; flags &= 0xF7; p->a = 0; p->b = 1; flags |= 0x20; p->f = flags;`.
pub fn mask_before_stores(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    // for each byte at an offset that is loaded, masked and stored back: how many other stores through its base stand after the mask
    let mut between = vec![];
    for (i, x) in l.iter().enumerate() {
        if x.op != "ldrb" || x.args.len() != 3 || number(&x.args[2]).is_none() {
            continue;
        }
        let (mut masked, mut stores) = (false, 0);
        for y in l[i + 1..].iter().take(16).take_while(|y| y.label.is_none() && !y.op.starts_with('b')) {
            masked |= matches!(y.op.as_str(), "ands" | "and") && y.args[1..].contains(&x.args[0]) | y.args[..1].contains(&x.args[0]);
            if y.op.starts_with("str") && y.args.get(1) == x.args.get(1) {
                if y.op == "strb" && y.args.get(2) == x.args.get(2) {
                    if masked && stores > 0 {
                        between.push((number(&x.args[2]).unwrap(), stores));
                    }
                    break;
                }
                stores += masked as usize;
            }
        }
    }
    if between.is_empty() {
        return false;
    }
    fn site(b: &[S], cx: &Cx, between: &[(i64, usize)]) -> Option<(usize, usize, E, E, E)> {
        // the pointer and the offset of a member
        let member = |e: &E| match e {
            E::Mem(p, _, true) => Some(((**p).clone(), cx.address(e)?.0.c)),
            _ => None,
        };
        for k in 1..b.len() {
            let S::Expr(E::Asg("=", m, v)) = &b[k] else { continue };
            let E::Bin("|", a, set) = no_cast(v) else { continue };
            let E::Bin("&", x, y) = no_cast(a) else { continue };
            let mask = if **x == **m { y } else if **y == **m { x } else { continue };
            let (Some((p, at)), E::Num(..), E::Num(..)) = (member(m), &**mask, &**set) else { continue };
            let Some(&(_, n)) = between.iter().find(|w| w.0 == at) else { continue };
            let plain = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if pure(v) && !cx.loads(v) && member(a).map_or(false, |(q, o)| q == p && o != at));
            if n <= k && b[k - n..k].iter().all(plain) {
                return Some((k, n, (**m).clone(), (**mask).clone(), (**set).clone()));
            }
        }
        None
    }
    fn go(b: &mut Vec<S>, d: &mut Draft, between: &[(i64, usize)]) -> bool {
        if let Some((k, n, m, mask, set)) = site(b, &d.cx, between) {
            let f = new_local(d, "flags", Ty::of("u32"));
            let step = |op: &'static str, v: E| S::Expr(E::Asg(op, Box::new(f.clone()), Box::new(v)));
            b.splice(k..=k, [step("|=", set), asg(m.clone(), f.clone())]);
            b.splice(k - n..k - n, [step("=", m), step("&=", mask)]);
            return true;
        }
        b.iter_mut().any(|s| bodies_mut(s).into_iter().any(|x| go(x, d, between)))
    }
    let mut body = std::mem::take(&mut d.body);
    let any = go(&mut body, d, &between);
    d.body = body;
    any
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    const TYPES: &str = "typedef unsigned char u8; typedef signed char s8; typedef unsigned short u16; typedef short s16; typedef unsigned int u32; typedef int s32;\ntypedef struct { u16 unk0; u8 unk2; u8 unk3; u8 unk4; } Rec;\nextern s32 D_03001000; extern s32 G; u8 size(u8 *); void use(s32);\n";

    fn after(source: &str, rewrite: impl Fn(&mut Draft) -> bool) -> (bool, String) {
        let source = cs(source);
        let mut d = load_plain(&source, &cs(TYPES), "f").unwrap();
        let any = rewrite(&mut d);
        (any, render(&source, &d).into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
    }

    fn turned(source: &str) -> (bool, String) {
        after(source, |d| {
            d.body = plain_loops(std::mem::take(&mut d.body));
            turned_loops(&mut d.body, &d.cx)
        })
    }

    #[test]
    fn the_entry_copy_of_a_loops_head_goes() {
        let (any, t) = turned("void f(u8 *s, u8 n) {\nu8 i;\nu8 c;\ni = 0;\nif (n > 0) {\nc = *s;\nif (G != 9) {\ndo {\nuse(c);\ni += 1;\nif (i >= n) break;\nc = s[i];\n} while (G != 9);\n}\n}\n}\n");
        assert!(any, "{t}");
        assert!(t.contains("for (i = 0; i < n; i++) { c = s[i]; if (G == 9) { break; } use(c); }"), "{t}");
        assert!(!t.contains("c = *s;"), "{t}");
    }

    #[test]
    fn a_loop_whose_entry_differs_stays() {
        // another value first, another test, a counter that starts elsewhere
        for (first, test, start) in [("s[1]", "9", "0"), ("*s", "8", "0"), ("*s", "9", "1")] {
            let source = format!("void f(u8 *s, u8 n) {{\nu8 i;\nu8 c;\ni = {start};\nif (n > 0) {{\nc = {first};\nif (G != {test}) {{\ndo {{\nuse(c);\ni += 1;\nif (i >= n) break;\nc = s[i];\n}} while (G != 9);\n}}\n}}\n}}\n");
            assert!(!turned(&source).0, "{source}");
        }
    }

    #[test]
    fn a_stepped_global_is_read_and_stepped_in_place() {
        let (any, t) = after("void f(s32 *t, s32 v) {\ns32 n;\nn = G;\nt[n] = v;\nn += 1;\nG = n;\nif (n == 9) use(n);\n}\n", stepped_global);
        assert!(any);
        assert!(t.contains("t[G] = v; G += 1; if (G == 9) { use(G); }"), "{t}");
        // stepped, but not what is stored
        assert!(!after("void f(s32 *t, s32 v) {\ns32 n;\nn = G;\nn += 1;\nt[n] = v;\nG = v;\n}\n", stepped_global).0);
    }

    #[test]
    fn a_copy_of_a_parameter_is_the_parameter() {
        let (any, t) = after("void f(u16 a, u16 b) {\nu16 x;\nshort y;\nx = a;\ny = (s32) b;\nx += 2;\nuse(x);\nuse((u16) y);\n}\n", copies_are_parameters);
        assert!(any);
        assert!(t.contains("a += 2; use(a); use(b);"), "{t}");
        // the parameter is read again: two values
        assert!(!after("void f(u16 a) {\nu16 x;\nx = a;\nx += 2;\nuse(x + a);\n}\n", copies_are_parameters).0);
    }

    #[test]
    fn a_word_holding_a_byte_call_is_a_byte() {
        let (any, t) = after("void f(u8 *s) {\nu32 n;\nn = (u32) size(s);\nuse(n);\n}\n", call_width);
        assert!(any && t.contains("u8 n;"), "{t}");
        assert!(!after("void f(u8 *s) {\nu32 n;\nn = size(s);\nn += 300;\nuse(n);\n}\n", call_width).0);
    }

    const RESOLVE: &str = "ldr r1, _1 @ =0x03001000\nldr r1, [r1, #0x00]\ncmp r0, #0x00\nbeq _2\nldrh r0, [r0, #0x00]\nadds r0, r0, r1\n_2:\n";

    #[test]
    fn a_handle_read_with_ldrh_is_a_halfword() {
        let c = "void f(u16 *p) {\nif (p != 0) {\np = *(s8 *) p + D_03001000;\n}\nuse(p);\n}\n";
        let (any, t) = after(c, |d| handle_width(d, RESOLVE));
        assert!(any && t.contains("*(u16 *) p + D_03001000"), "{t}");
        assert!(!after(c, |d| handle_width(d, &RESOLVE.replace("ldrh", "ldrb"))).0);
    }

    #[test]
    fn a_base_loaded_before_the_test_has_a_local() {
        let c = "void f(Rec *p) {\nif (p != 0) {\np = (Rec *) (p->unk0 + D_03001000);\n}\nuse(p);\n}\n";
        let (any, t) = after(c, |d| base_loaded_first(d, RESOLVE));
        assert!(any && t.contains("base = (s32) &D_03001000; base = *(s32 *) base; if (p != 0) { p = (Rec *) (p->unk0 + base); }"), "{t}");
        // address and word in two registers: only the word has a local
        let two = RESOLVE.replace("ldr r1, _1", "ldr r2, _1").replace("ldr r1, [r1", "ldr r1, [r2");
        let (any, t) = after(c, |d| base_loaded_first(d, &two));
        assert!(any && t.contains("base = D_03001000; if (p != 0)"), "{t}");
        // loaded after the test: it stays where it is
        let late = "cmp r0, #0x00\nbeq _2\nldr r1, _1 @ =0x03001000\nldr r1, [r1, #0x00]\nldrh r0, [r0, #0x00]\nadds r0, r0, r1\n_2:\n";
        assert!(!after(c, |d| base_loaded_first(d, late)).0);
    }

    #[test]
    fn a_byte_masked_before_other_stores_is_kept_in_a_local() {
        let c = "void f(Rec *p) {\np->unk3 = 1;\np->unk4 = 0;\np->unk2 = (0xF7 & p->unk2) | 0x20;\n}\n";
        let asm = "movs r1, #0xF7\nldrb r3, [r0, #0x02]\nands r1, r3\nstrb r5, [r0, #0x03]\nstrb r7, [r0, #0x04]\nmovs r2, #0x20\norrs r1, r2\nstrb r1, [r0, #0x02]\n";
        let (any, t) = after(c, |d| mask_before_stores(d, asm));
        assert!(any && t.contains("flags = p->unk2; flags &= 0xF7; p->unk3 = 1; p->unk4 = 0; flags |= 0x20; p->unk2 = flags;"), "{t}");
        // the mask stands after the other stores in the target too
        let late = "strb r5, [r0, #0x03]\nstrb r7, [r0, #0x04]\nmovs r1, #0xF7\nldrb r3, [r0, #0x02]\nands r1, r3\nmovs r2, #0x20\norrs r1, r2\nstrb r1, [r0, #0x02]\n";
        assert!(!after(c, |d| mask_before_stores(d, late)).0);
    }
}
