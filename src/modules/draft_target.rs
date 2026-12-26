//! What only the target tells about an m2c draft of Thumb code, for `typed_draft`: the order its `switch` arms stand in, the
//! local that is 0 and that m2c folded away, and which of two copies of a parameter each member is read through.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::address_of_name;
use std::collections::BTreeMap;

pub struct Line {
    pub label: Option<String>,
    pub op: String,
    pub args: Vec<String>,
}

pub fn lines(asm: &str) -> Vec<Line> {
    asm.lines()
        .filter_map(|l| {
            let l = l.trim();
            // `ldr r0, _08001234 @ =0x0000FFF6` is `ldr r0, =0x0000FFF6`
            let (l, value) = l.split_once('@').map_or((l, None), |(a, b)| (a.trim(), b.trim().strip_prefix('=')));
            if l.is_empty() || l.starts_with('.') {
                return None;
            }
            if let Some(n) = l.strip_suffix(':') {
                return Some(Line { label: Some(n.to_string()), op: String::new(), args: vec![] });
            }
            if l.contains(": .") {
                return None;
            }
            let (op, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
            let mut args: Vec<String> = rest.replace(['[', ']'], "").split(',').map(|a| a.trim().trim_start_matches('#').to_string()).collect();
            if let (Some(v), true) = (value, args.len() == 2) {
                args[1] = v.to_string();
            }
            Some(Line { label: None, op: op.to_string(), args })
        })
        .collect()
}
fn high(r: &str) -> &str {
    match r {
        "sb" => "r9",
        "sl" => "r10",
        "fp" => "r11",
        "ip" => "r12",
        r => r,
    }
}

/// The arms of each `switch` in the order the target has them: where the jump for each value goes.
pub fn arms_in_order(body: &mut Vec<S>, asm: &str) -> bool {
    let l = lines(asm);
    let at: BTreeMap<&str, usize> = l.iter().enumerate().filter_map(|(k, l)| Some((l.label.as_deref()?, k))).collect();
    // by register: a function compares other things with the same numbers
    let mut to: BTreeMap<String, BTreeMap<i64, Vec<usize>>> = BTreeMap::new();
    for w in l.windows(2) {
        if w[0].op == "cmp" && w[1].op == "beq" && w[0].args.len() == 2 {
            if let (Some(v), Some(t)) = (number(&w[0].args[1]), w[1].args.first().and_then(|x| at.get(x.as_str()))) {
                to.entry(w[0].args[0].clone()).or_default().entry(v).or_default().push(*t);
            }
        }
    }
    fn go(b: &mut [S], all: &BTreeMap<String, BTreeMap<i64, Vec<usize>>>) -> bool {
        let mut any = false;
        for s in b {
            for x in bodies_mut(s) {
                any |= go(x, all);
            }
            let S::Switch(_, arms) = s else { continue };
            let values: Vec<i64> = arms.iter().filter_map(|s| if let S::Case(E::Num(v, _)) = s { Some(*v) } else { None }).collect();
            let Some(to) = all.values().max_by_key(|t| values.iter().filter(|v| t.contains_key(v)).count()) else { continue };
            let mut parts: Vec<(Option<usize>, Vec<S>)> = vec![];
            let mut labels = true;
            for s in arms.iter() {
                let label = matches!(s, S::Case(_) | S::Default);
                if label && !labels || parts.is_empty() {
                    parts.push((None, vec![]));
                }
                labels = label;
                let last = parts.last_mut().unwrap();
                if let S::Case(E::Num(v, _)) = s {
                    if let Some([t]) = to.get(v).map(|t| &t[..]) {
                        last.0 = Some(*t);
                    }
                }
                last.1.push(s.clone());
            }
            // every arm must leave by itself, and all but one must be known
            if parts.len() < 2 || !parts.iter().all(|p| ends(&p.1)) || parts.iter().filter(|p| p.0.is_none()).count() > 0 {
                continue;
            }
            let was = arms.clone();
            parts.sort_by_key(|p| p.0);
            *arms = parts.into_iter().flat_map(|p| p.1).collect();
            any |= *arms != was;
        }
        any
    }
    go(body, &to)
}

/// `(s16) (0 >> 0x10)`: m2c's word for a narrow local that was 0 when it was passed. The local comes back, set where the target
/// sets its register: before the local that is set next.
pub fn lost_zero(d: &mut Draft, asm: &str) -> bool {
    let shifted = |e: &E| matches!(e, E::Cast(t, x) if t.ptr == 0 && matches!(&**x, E::Bin(">>", a, b) if **a == num(0) && matches!(**b, E::Num(16 | 24, _))));
    let mut seen = 0;
    let mut ty = Ty::of("s16");
    each_expr(&d.body, &mut |e| {
        if shifted(e) {
            seen += 1;
            if let E::Cast(t, _) = e {
                ty = t.clone();
            }
        }
    });
    if seen != 1 {
        return false;
    }
    // `movs r0, #0; mov r9, r0`, for a high register no local of the draft has
    let l = lines(asm);
    let mine = |r: &str| d.cx.vars.keys().any(|n| register(n) == Some(r));
    let mut sets: Vec<(String, usize)> = vec![];
    for (k, w) in l.windows(2).enumerate() {
        if w[0].op == "movs" && w[1].op == "mov" && w[0].args.len() == 2 && w[1].args.len() == 2 && number(&w[0].args[1]) == Some(0) && w[1].args[1] == w[0].args[0] {
            let r = high(&w[1].args[0]);
            if !mine(r) && r.trim_start_matches('r').parse::<u8>().map_or(false, |r| r >= 8) {
                sets.push((r.to_string(), k + 2));
            }
        }
    }
    let Some(r) = sets.first().map(|s| s.0.clone()) else { return false };
    if sets.iter().any(|s| s.0 != r) || sets.len() > 6 {
        return false;
    }
    // what the target sets next: a constant in a register that a local has
    let mut before: Vec<(String, i64)> = vec![];
    for (_, k) in &sets {
        let mut held: BTreeMap<&str, i64> = BTreeMap::new();
        let mut found = None;
        for l in &l[*k..l.len().min(k + 6)] {
            if l.args.len() != 2 {
                break;
            }
            let v = match l.op.as_str() {
                "movs" | "ldr" => number(&l.args[1]),
                "mov" => held.get(l.args[1].as_str()).copied(),
                _ => break,
            };
            let Some(v) = v else { break };
            held.insert(&l.args[0], v);
            if mine(high(&l.args[0])) && (l.op == "mov" || l.op == "movs") {
                found = Some((high(&l.args[0]).to_string(), v));
                break;
            }
        }
        let Some(f) = found else { return false };
        before.push(f);
    }
    let taken = |n: &str| d.cx.vars.contains_key(n);
    let name = format!("var_{r}");
    if taken(&name) {
        return false;
    }
    let zero = asg(id(&name), num(0));
    let mut left = before.into_iter().peekable();
    fn go(b: &mut Vec<S>, left: &mut std::iter::Peekable<std::vec::IntoIter<(String, i64)>>, zero: &S) {
        let mut k = 0;
        while k < b.len() {
            if let (S::Expr(E::Asg("=", a, v)), Some((r, c))) = (&b[k], left.peek()) {
                if matches!((&**a, &**v), (E::Id(n), E::Num(v, _)) if register(n) == Some(r) && (v & 0xFFFF == c & 0xFFFF)) {
                    left.next();
                    b.insert(k, zero.clone());
                    k += 2;
                    continue;
                }
            }
            for x in bodies_mut(&mut b[k]) {
                go(x, left, zero);
            }
            k += 1;
        }
    }
    let mut body = d.body.clone();
    go(&mut body, &mut left, &zero);
    if left.peek().is_some() {
        return false;
    }
    fn put(e: E, shifted: &dyn Fn(&E) -> bool, by: &E) -> E {
        if shifted(&e) { by.clone() } else { map_kids(e, &mut |k| put(k, shifted, by)) }
    }
    map_body(&mut body, &mut |e| put(e, &shifted, &id(&name)));
    d.body = body;
    d.cx.vars.insert(name.clone(), ty.clone());
    d.locals.push(Var { name, ty, init: None, storage: String::new() });
    true
}

/// `mov r12, r0; mov r5, r12` at the entry: the parameter has a copy. What the target reads through the first register stays
/// with the parameter, all else is the copy's.
pub fn second_copy(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let head: Vec<&Line> = l.iter().filter(|l| l.label.is_none()).take(16).collect();
    let mut any = false;
    for (n, p) in d.cx.func_params.clone().into_iter().enumerate().take(4) {
        let r = format!("r{n}");
        let copy = head.windows(2).find_map(|w| {
            let two = w[0].args.len() == 2 && w[1].args.len() == 2;
            (two && w[0].op == "mov" && w[1].op == "mov" && w[0].args[1] == r && w[1].args[1] == w[0].args[0]).then(|| (w[0].args[0].clone(), w[1].args[0].clone()))
        });
        let Some((first, second)) = copy else { continue };
        let ty = match d.cx.name_type(&p) {
            Some(t) if t.ptr > 0 => t,
            _ => continue,
        };
        // `mov r0, r12; ldr r1, [r0, #0x18]`
        let mut own = vec![];
        let mut call = false;
        for (k, x) in l.iter().enumerate() {
            if x.op == "mov" && x.args.len() == 2 && x.args[1] == first && x.args[0] != second {
                let next = &l[k + 1];
                if next.op.starts_with("ld") || next.op.starts_with("st") {
                    if next.args.len() == 3 && next.args[1] == x.args[0] {
                        own.extend(number(&next.args[2]));
                    }
                } else {
                    call = true;
                }
            }
        }
        let mut set = false;
        each_expr(&d.body, &mut |e| set |= matches!(e, E::Asg(_, a, _) | E::Post(_, a) if **a == id(&p)));
        let name = (0..).map(|k| if k == 0 { "self".to_string() } else { format!("self{k}") }).find(|x| !d.cx.vars.contains_key(x) && !d.cx.unit.globals.contains_key(x)).unwrap();
        if set || call {
            continue;
        }
        let cx = &d.cx;
        fn go(e: E, p: &str, by: &str, own: &[i64], cx: &Cx) -> E {
            if matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..)) {
                if let Some((l, _)) = cx.address(&e) {
                    if matches!(&l.t[..], [(E::Id(b), 1)] if b == p) {
                        return if own.contains(&l.c) { e } else { subst(e, p, &id(by)) };
                    }
                }
            }
            if e == id(p) {
                return id(by);
            }
            map_kids(e, &mut |k| go(k, p, by, own, cx))
        }
        let mut body = d.body.clone();
        map_body(&mut body, &mut |e| go(e, &p, &name, &own, cx));
        body.insert(0, asg(id(&name), id(&p)));
        d.body = body;
        d.cx.vars.insert(name.clone(), ty.clone());
        d.locals.push(Var { name, ty, init: None, storage: String::new() });
        any = true;
    }
    any
}

/// A narrow local that only ever holds small constants is a word when the target passes it without narrowing it: the draft has
/// the callee's type.
pub fn word_constants(d: &mut Draft) -> bool {
    let mut held: BTreeMap<String, bool> = BTreeMap::new();
    each_expr(&d.body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            if let E::Id(n) = &**a {
                let small = matches!(e, E::Asg("=", _, v) if matches!(**v, E::Num(1..=255, _)));
                let h = held.entry(n.clone()).or_insert(true);
                *h &= small;
            }
        }
    });
    let mut any = false;
    for (n, good) in held {
        if !good || !d.cx.is_local(&n) || d.cx.func_params.contains(&n) {
            continue;
        }
        if d.cx.vars[&n] == Ty::of("s16") || d.cx.vars[&n] == Ty::of("u16") {
            d.cx.vars.insert(n.clone(), Ty::of("s32"));
            for v in d.locals.iter_mut().filter(|v| v.name == n) {
                v.ty = Ty::of("s32");
            }
            any = true;
        }
    }
    any
}

/// `if (*(u16 **) A != 0) { }` and a call one argument short: the target reads a pointer at A, adds what it points to to the
/// word at B when it is one, and still holds the sum in the register of the call's next argument. m2c drops the sum and keeps the
/// test. Returns the callee, whose declaration has the draft's number of arguments.
pub fn lost_resolve(d: &mut Draft, asm: &str) -> Option<String> {
    let l = lines(asm);
    let l: Vec<&Line> = l.iter().filter(|x| x.label.is_none()).collect();
    let two = |x: &Line, op: &str| x.op == op && x.args.len() >= 2 && x.args.get(2).map_or(true, |z| number(z) == Some(0));
    let empty = d.body.iter().position(|s| matches!(s, S::If(_, a, b) if a.is_empty() && b.is_empty()))?;
    let S::If(c, ..) = &d.body[empty] else { return None };
    let mut from = None;
    walk(c, &mut |e| {
        if let E::Un("*", p) = e {
            if let Lin { t, c } = d.cx.lin(p) {
                if t.is_empty() {
                    from = Some(c);
                }
            }
        }
    });
    let from = from?;
    // `ldrh r1, [r1]; adds r1, r1, r0`, where r1 came from A and r0 from B
    let (mut held, mut found): (BTreeMap<&str, (i64, bool)>, _) = (BTreeMap::new(), None);
    for (k, x) in l.iter().enumerate().take(40) {
        if x.op == "ldr" && x.args.len() == 2 && number(&x.args[1]).is_some() {
            held.insert(&x.args[0], (number(&x.args[1])?, false));
        } else if two(x, "ldr") {
            match held.get(x.args[1].as_str()).copied() {
                Some((v, false)) => held.insert(&x.args[0], (v, true)),
                _ => held.remove(x.args[0].as_str()),
            };
        } else if two(x, "ldrh") && held.get(x.args[1].as_str()) == Some(&(from, true)) {
            let y = l.get(k + 1)?;
            let r = &x.args[0];
            if (y.op == "adds" || y.op == "add") && y.args.len() == 3 && y.args[0] == *r && y.args[1..].contains(r) {
                let b = y.args[1..].iter().find(|z| *z != r)?;
                if let Some((v, true)) = held.get(b.as_str()) {
                    found = Some((r.clone(), *v, k + 2));
                    break;
                }
            }
        }
    }
    let (r, base, on) = found?;
    let nth: usize = r.strip_prefix('r')?.parse().ok().filter(|n| (1..4).contains(n))?;
    // the first call, with nothing written to the register before it
    let call = l[on..].iter().position(|x| x.op == "bl")? + on;
    if l[on..call].iter().any(|x| x.args.first() == Some(&r) && !x.op.starts_with("st") && x.op != "cmp") {
        return None;
    }
    let mut callee = None;
    each_expr(&d.body[empty..], &mut |e| {
        if let (E::Call(f, a), None) = (e, &callee) {
            callee = Some((show(f), a.len()));
        }
    });
    let (callee, n) = callee?;
    let mut calls = 0;
    each_expr(&d.body, &mut |e| calls += matches!(e, E::Call(f, _) if show(f) == callee) as usize);
    if n != nth || calls != 1 || d.cx.is_local(&callee) {
        return None;
    }
    let mut local = |d: &mut Draft, n: &str, ty: Ty| {
        let name = (0..).map(|k| if k == 0 { n.to_string() } else { format!("{n}{k}") }).find(|x| !d.cx.vars.contains_key(x) && !d.cx.unit.globals.contains_key(x)).unwrap();
        d.cx.vars.insert(name.clone(), ty.clone());
        d.locals.push(Var { name: name.clone(), ty, init: None, storage: String::new() });
        name
    };
    let half = Ty::of("u16").pointer();
    let entry = local(d, "entry", half.clone());
    let word = local(d, "base", Ty::of("s32"));
    let at = |v: i64, t: Ty| un("*", cast(t.pointer(), num(v)));
    let sum = cast(half.clone(), bin("+", un("*", id(&entry)), id(&word)));
    let set = [asg(id(&entry), at(from, half)), asg(id(&word), at(base, Ty::of("s32"))), S::If(bin("!=", id(&entry), num(0)), vec![asg(id(&entry), sum)], vec![])];
    fn put(e: E, callee: &str, by: &str) -> E {
        match map_kids(e, &mut |k| put(k, callee, by)) {
            E::Call(f, mut a) if show(&f) == callee => {
                a.push(id(by));
                E::Call(f, a)
            }
            e => e,
        }
    }
    map_body(&mut d.body, &mut |e| put(e, &callee, &entry));
    d.body.splice(empty..=empty, set);
    Some(callee)
}

/// The source with `callee` declared without arguments: how many it takes is no more what the draft said.
pub fn open_declaration(source: &[char], callee: &str) -> Vec<char> {
    let Some(tokens) = lex(source) else { return source.to_vec() };
    let is = |k: usize, w: &str| matches!(tokens.get(k), Some((T::P(x), ..)) if *x == w);
    let mut depth = 0;
    for k in 0..tokens.len() {
        depth += is(k, "{") as i32 - is(k, "}") as i32;
        if depth == 0 && matches!(&tokens[k].0, T::Id(x) if x == callee) && is(k + 1, "(") {
            let Some(end) = (k + 2..tokens.len().min(k + 40)).find(|&j| is(j, ")") && is(j + 1, ";")) else { continue };
            let mut out = source[..tokens[k + 1].2].to_vec();
            out.extend(&source[tokens[end].1..]);
            return out;
        }
    }
    source.to_vec()
}

/// `t = *(u16 **) A; if (t != 0) { v = base + *v; }` where nothing has set v: v is what was loaded.
pub fn lost_handle(d: &mut Draft) -> bool {
    for k in 1..d.body.len() {
        let S::Expr(E::Asg("=", t, _)) = &d.body[k - 1] else { continue };
        let S::If(E::Bin("!=", x, z), then, other) = &d.body[k] else { continue };
        if !matches!(&**t, E::Id(n) if d.cx.is_local(n)) || x != t || !(**z == num(0) || **z == id("NULL")) || !other.is_empty() {
            continue;
        }
        let t = show(t);
        let Some(v) = then.iter().find_map(|s| match s {
            S::Expr(E::Asg("=", v, e)) => match &**v {
                E::Id(v) if *v != t && d.cx.is_local(v) && !d.cx.func_params.contains(v) && uses(e, v) => Some(v.clone()),
                _ => None,
            },
            _ => None,
        }) else { continue };
        let mut before = false;
        each_expr(&d.body[..k], &mut |e| before |= *e == id(&v));
        let mut after = 0;
        each_expr(&d.body, &mut |e| after += (*e == id(&t)) as usize);
        if before || after != 2 || d.cx.unit.size(&d.cx.vars[&t]) != d.cx.unit.size(&d.cx.vars[&v]) {
            continue;
        }
        let mut two = d.body[k - 1..=k].to_vec();
        map_body(&mut two, &mut |e| subst(e, &t, &id(&v)));
        d.body.splice(k - 1..=k, two);
        return true;
    }
    false
}

/// `if (h != 0) { b = *(s32 *) B; h = b + *h; }` where the target has loaded the word at B before it tests h.
pub fn base_before_test(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let l: Vec<&Line> = l.iter().filter(|x| x.label.is_none()).collect();
    let mut any = false;
    for k in 0..d.body.len() {
        let S::If(E::Bin("!=", h, _), then, other) = &d.body[k] else { continue };
        let (E::Id(h), [S::Expr(E::Asg("=", b, v)), S::Expr(E::Asg("=", h2, sum))], true) = (&**h, &then[..], other.is_empty()) else { continue };
        let E::Id(b) = &**b else { continue };
        let mut from = None;
        walk(v, &mut |e| {
            if let E::Un("*", p) = e {
                if let Lin { t, c } = d.cx.lin(p) {
                    from = t.is_empty().then_some(c);
                }
            }
        });
        let Some(from) = from else { continue };
        if **h2 != id(h) || !uses(sum, h) || !uses(sum, b) || !d.cx.is_local(b) || uses(v, h) {
            continue;
        }
        // `ldr rB, =B; ..; ldr rB, [rB]; ..; cmp; beq`
        let early = l.iter().enumerate().any(|(i, x)| {
            if x.op != "ldr" || x.args.len() != 2 || number(&x.args[1]) != Some(from) {
                return false;
            }
            let r = &x.args[0];
            let next = l[i + 1..].iter().take(6).take_while(|y| y.op != "cmp" && !y.op.starts_with('b')).any(|y| y.op == "ldr" && y.args.get(1) == Some(r));
            let after = l[i + 1..].iter().take(7).skip_while(|y| y.op != "cmp").nth(2);
            next && after.map_or(false, |y| y.op == "ldrh")
        });
        if !early {
            continue;
        }
        let S::If(_, then, _) = &mut d.body[k] else { unreachable!() };
        let first = then.remove(0);
        d.body.insert(k, first);
        any = true;
    }
    any
}

/// `if (c) { p->f = g; h(D.unk1); }` where the target loads D's address before that store: `u = &D;` stands at the block's head,
/// and D is read through u.
pub fn early_address(d: &mut Draft, asm: &str) -> bool {
    let l = lines(asm);
    let mut early: Vec<i64> = vec![];
    for (k, x) in l.iter().enumerate() {
        let Some(v) = (x.op == "ldr" && x.args.len() == 2).then(|| number(&x.args[1])).flatten().filter(|v| data_address(*v)) else { continue };
        let mut stored = false;
        for y in l[k + 1..].iter().take(12) {
            if y.op.starts_with('b') || y.label.is_some() || y.args.first() == Some(&x.args[0]) && !y.op.starts_with("st") {
                break;
            }
            if y.args.len() > 1 && y.args[1..].contains(&x.args[0]) {
                // through the register, not a copy of it
                if stored && (y.op.starts_with("ld") || y.op.starts_with("st")) {
                    early.push(v);
                }
                break;
            }
            stored |= y.op.starts_with("st");
        }
    }
    early.sort();
    early.dedup();
    let mut any = false;
    for v in early.into_iter().take(4) {
        let Some((sym, ty)) = d.cx.unit.globals.iter().find(|(n, t)| address_of_name(n) == Some(v) && t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && d.cx.unit.record(t).is_some()).map(|(n, t)| (n.clone(), t.clone())) else { continue };
        let mut total = 0;
        each_expr(&d.body, &mut |e| total += (*e == id(&sym)) as usize);
        let name = (0..).map(|k| if k == 0 { "at".to_string() } else { format!("at{k}") }).find(|x| !d.cx.vars.contains_key(x) && !d.cx.unit.globals.contains_key(x)).unwrap();
        // the one list that holds every use, after a statement of its own
        fn go(b: &mut Vec<S>, sym: &str, name: &str, total: usize) -> bool {
            for s in b.iter_mut() {
                if bodies_mut(s).into_iter().any(|x| go(x, sym, name, total)) {
                    return true;
                }
            }
            let mut n = 0;
            let mut bare = 0;
            each_expr(b, &mut |e| match e {
                E::Mem(a, _, false) if **a == id(sym) => bare += 1,
                E::Id(x) if x == sym => n += 1,
                _ => {}
            });
            let first = b.iter().position(|s| own(s).iter().any(|e| uses(e, sym)));
            if n != total || bare != total || !matches!(first, Some(k) if k > 0) {
                return false;
            }
            fn put(e: E, sym: &str, name: &str) -> E {
                match map_kids(e, &mut |k| put(k, sym, name)) {
                    E::Mem(a, m, false) if *a == id(sym) => E::Mem(Box::new(id(name)), m, true),
                    e => e,
                }
            }
            map_body(b, &mut |e| put(e, sym, name));
            b.insert(0, asg(id(name), un("&", id(sym))));
            true
        }
        if total > 0 && go(&mut d.body, &sym, &name, total) {
            let ty = ty.pointer();
            d.cx.vars.insert(name.clone(), ty.clone());
            d.locals.push(Var { name, ty, init: None, storage: String::new() });
            any = true;
        }
    }
    any
}
