//! An m2c draft as a `c_tree` in its plainest form: blocks and commas opened, the search's scaffolding folded away, fixed
//! addresses named, then printed back. For `typed_draft`, which types and structures what is left.
use super::c_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::address_of_name;
use std::collections::{BTreeMap, BTreeSet};

pub struct Draft {
    pub cx: Cx,
    pub func: Func,
    /// Every local, in the order declared.
    pub locals: Vec<Var>,
    /// The body without declarations.
    pub body: Vec<S>,
    /// Declarations to put above the function.
    pub externs: Vec<(String, Ty)>,
    /// Functions of its own to put above it.
    pub above: Vec<String>,
}

/// Reads the function: inner declarations go to the top (renamed where two blocks use one name), `do { } while (0)` and
/// blocks are opened, and commas become statements where that changes no order.
pub fn load(source: &[char], header: &[char], name: &str) -> Option<Draft> {
    let (unit, func) = read(source, header, name)?;
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let mut taken: Names = lex(source)?.into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    taken.extend(unit.globals.keys().cloned());
    let mut locals = vec![];
    let body = lift(func.body.clone(), &mut vars, &mut taken, &mut locals)?;
    let mut unit = unit;
    unit.globals.extend(locals.iter().filter(|v| v.storage == "extern").map(|v| (v.name.clone(), v.ty.clone())));
    let cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little: true };
    let mut d = Draft { cx, func, locals, body: plain_loops(body), externs: vec![], above: vec![] };
    open_commas(&mut d.body);
    d.body = plain_loops(std::mem::take(&mut d.body));
    join_steps(&mut d.body);
    Some(d)
}

fn lift(body: Vec<S>, vars: &mut BTreeMap<String, Ty>, taken: &mut Names, locals: &mut Vec<Var>) -> Option<Vec<S>> {
    let mut out = vec![];
    let mut renamed: Vec<(String, String)> = vec![];
    for mut s in body {
        for (a, b) in &renamed {
            let mut one = vec![s];
            map_body(&mut one, &mut |e| subst(e, a, &id(b)));
            s = one.remove(0);
        }
        match s {
            S::Decl(v) => {
                for mut v in v {
                    // `extern T g[];` in a block is a global's declaration
                    if v.storage == "extern" && v.init.is_none() && !vars.contains_key(&v.name) {
                        if !locals.iter().any(|x| x.name == v.name) {
                            locals.push(v);
                        }
                        continue;
                    }
                    if v.storage == "static" || matches!(v.init, Some(E::Init(_))) || !v.ty.dims.is_empty() && v.init.is_some() {
                        return None;
                    }
                    if vars.contains_key(&v.name) {
                        let new = (2..).map(|n| format!("{}_{n}", v.name)).find(|n| !taken.contains(n))?;
                        taken.insert(new.clone());
                        renamed.retain(|r| r.0 != v.name);
                        renamed.push((v.name.clone(), new.clone()));
                        v.name = new;
                    }
                    if let Some(e) = v.init.take() {
                        out.push(asg(id(&v.name), e));
                    }
                    vars.insert(v.name.clone(), v.ty.clone());
                    v.storage.clear();
                    locals.push(v);
                }
            }
            S::Raw(_) => return None,
            mut s => {
                for b in bodies_mut(&mut s) {
                    *b = lift(std::mem::take(b), vars, taken, locals)?;
                }
                out.push(s);
            }
        }
    }
    Some(out)
}

/// `(x = a, b)` read first in an expression: `x = a` goes before the statement.
fn first_comma(e: &mut E, out: &mut Vec<S>) {
    loop {
        match e {
            E::Comma(a, b) => {
                out.extend(statements((**a).clone()));
                let b = (**b).clone();
                *e = b;
            }
            // m2c's operand holders: `x = (t = 1, t |= *p)`
            E::Asg("=", a, b) if pure(a) => return first_comma(b, out),
            E::Un("!" | "-" | "~" | "*", a) | E::Cast(_, a) | E::Mem(a, ..) => return first_comma(a, out),
            E::Bin("&&" | "||", a, _) => return first_comma(a, out),
            E::Bin(_, a, b) => {
                first_comma(a, out);
                if matches!(**a, E::Num(..)) {
                    first_comma(b, out);
                }
                return;
            }
            E::Call(f, args) if pure(f) => {
                for a in args.iter_mut() {
                    first_comma(a, out);
                    if !matches!(a, E::Num(..)) {
                        break;
                    }
                }
                return;
            }
            // the value of an assignment to a local, read once more
            E::Asg(op, a, _) if *op != "=" && matches!(**a, E::Id(_)) && !out.is_empty() => {
                let x = (**a).clone();
                out.push(S::Expr(std::mem::replace(e, x)));
                return;
            }
            _ => return,
        }
    }
}

fn open_commas(body: &mut Vec<S>) {
    let mut k = 0;
    while k < body.len() {
        let mut before = vec![];
        match &mut body[k] {
            S::Expr(e) | S::If(e, ..) | S::Switch(e, _) | S::Return(Some(e)) => first_comma(e, &mut before),
            _ => {}
        }
        for b in bodies_mut(&mut body[k]) {
            open_commas(b);
        }
        let n = before.len();
        body.splice(k..k, before);
        k += n + 1;
    }
}

/// `x = 1; x |= *p;` as `x = 1 | *p;`
fn join_steps(body: &mut Vec<S>) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            join_steps(b);
        }
        let joined = match (k.checked_sub(1).map(|p| &body[p]), &body[k]) {
            (Some(S::Expr(E::Asg("=", x, v))), S::Expr(E::Asg(op, y, w))) if *op != "=" && x == y && matches!(**x, E::Id(_)) && matches!(**v, E::Num(..)) && !uses(w, &show(x)) => {
                let op = PLAIN.iter().find(|o| op.strip_suffix('=') == Some(o)).copied();
                op.map(|op| asg((**x).clone(), bin(op, (**v).clone(), (**w).clone())))
            }
            _ => None,
        };
        if let Some(s) = joined {
            body[k - 1] = s;
            body.remove(k);
            continue;
        }
        k += 1;
    }
}
pub const PLAIN: &[&str] = &["+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>"];

/// Whether a constant can be the address of a game's own data on a GBA: work RAM or the cartridge.
pub fn data_address(v: i64) -> bool {
    let v = v & 0xFFFF_FFFF;
    (0x0200_0000..0x0204_0000).contains(&v) || (0x0300_0000..0x0300_8000).contains(&v) || (0x0800_0000..0x0A00_0000).contains(&v)
}

/// The constants the target keeps in its literal pools.
pub fn pool(asm: &str) -> BTreeSet<i64> {
    asm.lines().filter_map(|l| l.split("@ =").nth(1)).filter_map(|w| number(w.trim())).collect()
}

/// A local that only ever holds a fixed address (or a sum over one) is that sum wherever it is read, and an access through
/// a fixed address is one through a symbol: `*(u8 *) (0x03001234 + 0x10)` is `*(u8 *) (D_03001234 + 0x10)`, with the symbol
/// where the target's literal pool has it.
pub fn name_addresses(d: &mut Draft, asm: &str) -> bool {
    let keep = kept(&d.body, &d.cx);
    for _ in 0..4 {
        let before = d.body.clone();
        let cx = &d.cx;
        carry(&mut d.body, &|x, e| {
            let t = cx.vars.get(x).map(|t| cx.unit.plain(t))?;
            if keep.contains(x) || t.quals.contains("volatile") || !t.dims.is_empty() || t.is_float() || cx.unit.size(&t) != Some(4) || cx.loads(e) {
                return None;
            }
            let l = cx.lin(e);
            // a number that is no address stays where it is: the draft's constants have their own registers
            let fixed = l.t.is_empty() && (data_address(l.c) || (0x0400_0000..0x0700_0000).contains(&l.c));
            fixed.then(|| if t.ptr > 0 { cast(t, num(l.c)) } else { num(l.c) })
        });
        drop_dead(&mut d.body, &d.cx.vars, &keep);
        if d.body == before {
            break;
        }
    }
    let pool = pool(asm);
    let mut seen: BTreeMap<String, Vec<(i64, Option<Ty>, bool)>> = BTreeMap::new();
    let mut body = std::mem::take(&mut d.body);
    map_body(&mut body, &mut |e| symbols(e, &d.cx, &pool, &mut seen));
    d.body = body;
    if seen.is_empty() {
        return false;
    }
    // a second constant inside what is reached from the first is no table of its own
    let at = |n: &str| address_of_name(n).unwrap_or(0);
    let names: Vec<String> = seen.keys().cloned().collect();
    for w in (1..names.len()).rev() {
        let b = &names[w];
        let Some(a) = names[..w].iter().find(|a| {
            let d = at(b) - at(a);
            d > 0 && d < 0x400 && seen[*a].iter().any(|u| u.0 > d) && seen[*a].iter().chain(&seen[b]).all(|u| !u.2 && u.1.is_some())
        }) else { continue };
        let far = at(b) - at(a);
        let by = bin("+", id(a), num(far));
        map_body(&mut d.body, &mut |e| subst(e, b, &by));
        let moved = seen.remove(b).unwrap();
        seen.get_mut(a).unwrap().extend(moved.into_iter().map(|u| (u.0 + far, u.1, u.2)));
    }
    let mut plain: BTreeMap<String, Ty> = BTreeMap::new();
    let mut read = Names::new();
    fn reads(e: &E, read: &mut Names) {
        match e {
            E::Asg("=", a, v) => {
                reads(v, read);
                if let E::Un("*", p) = &**a {
                    if matches!(&**p, E::Cast(_, x) if matches!(**x, E::Id(_))) {
                        return;
                    }
                }
                reads(a, read);
            }
            E::Id(n) => _ = read.insert(n.clone()),
            e => kids(e).into_iter().for_each(|k| reads(k, read)),
        }
    }
    each(&d.body, &mut |s| own(s).into_iter().for_each(|e| reads(e, &mut read)));
    for (n, uses) in &seen {
        if d.cx.unit.globals.contains_key(n) {
            continue;
        }
        let first = uses.iter().find_map(|u| u.1.clone());
        let one = uses.iter().all(|u| u.0 == 0 && !u.2 && u.1.as_ref().map_or(false, |t| Some(t) == first.as_ref()));
        // `*(void **) D` here and `*(s32 *) D` there: one word that holds an address
        let words = || uses.iter().all(|u| u.0 == 0 && !u.2 && u.1.as_ref().map_or(false, |t| !t.is_float() && t.dims.is_empty() && t.func.is_none() && d.cx.unit.size(t) == Some(4)));
        let address = uses.iter().filter_map(|u| u.1.clone()).find(|t| t.ptr == 1).filter(|_| !one && words());
        let (one, first) = if address.is_some() { (true, address) } else { (one, first) };
        let ty = match (one, first) {
            (true, Some(mut t)) => {
                // a byte that is only set: nothing says it has a sign
                if t == Ty::of("s8") && !read.contains(n) {
                    t = Ty::of("u8");
                }
                plain.insert(n.clone(), t.clone());
                t
            }
            _ => Ty { dims: vec![-1], ..Ty::of("u8") },
        };
        d.cx.unit.globals.insert(n.clone(), ty.clone());
        d.externs.push((n.clone(), ty));
    }
    map_body(&mut d.body, &mut |e| scalars(e, &plain));
    true
}

/// `*(T *) D` as `D`, for a symbol that is only ever that.
fn scalars(e: E, plain: &BTreeMap<String, Ty>) -> E {
    if let E::Un("*", a) = &e {
        if let E::Cast(c, x) = &**a {
            if let E::Id(n) = &**x {
                if let Some(t) = plain.get(n) {
                    let read = Ty { ptr: c.ptr - 1, ..c.clone() };
                    let same = read == *t || t.ptr == 0 || c.ptr == 0;
                    return if same { (**x).clone() } else { cast(read, (**x).clone()) };
                }
            }
        }
    }
    map_kids(e, &mut |k| scalars(k, plain))
}

fn symbols(e: E, cx: &Cx, pool: &BTreeSet<i64>, seen: &mut BTreeMap<String, Vec<(i64, Option<Ty>, bool)>>) -> E {
    let place = matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..));
    let (l, ty) = if place {
        match cx.address(&e) {
            Some((l, t)) => (l, Some(t)),
            None => return map_kids(e, &mut |k| symbols(k, cx, pool, seen)),
        }
    } else {
        // a sum over a fixed address that is a pointer
        let t = cx.promoted(&e).filter(|t| t.ptr > 0);
        if t.is_none() || !matches!(e, E::Bin(..) | E::Cast(..)) {
            return map_kids(e, &mut |k| symbols(k, cx, pool, seen));
        }
        (cx.lin(&e), t)
    };
    let named = l.t.iter().any(|(a, k)| *k == 1 && (matches!(a, E::Un("&", _)) || cx.ty(a).map_or(true, |t| t.ptr > 0)));
    // -16 as a pointer is no address, and neither is what a pointer in a table is counted from
    let part = |at: i64| (0x0800_0000..0x0A00_0000).contains(&at) && at % 2 == 1 && ty.as_ref().map_or(false, |t| t.func.is_some());
    if named || !data_address(l.c) || part(l.c) || place && ty.as_ref().map_or(false, |t| !t.dims.is_empty()) {
        return map_kids(e, &mut |k| symbols(k, cx, pool, seen));
    }
    // the source's own base first, then the nearest constant below that the target loads
    let mut own = vec![];
    walk(&e, &mut |x| {
        if let E::Num(v, _) = x {
            if data_address(*v) {
                own.push(*v);
            }
        }
    });
    let stride = l.t.iter().map(|t| t.1.abs()).max().unwrap_or(0).max(0x40);
    let near = |v: i64| v <= l.c && l.c - v < stride.max(0x100);
    let at = own.iter().copied().filter(|v| pool.contains(v) && near(*v)).max().or_else(|| pool.iter().copied().filter(|v| near(*v)).max()).or_else(|| own.iter().copied().filter(|v| near(*v)).max()).unwrap_or(l.c);
    let name = format!("D_{at:08X}");
    debug_assert_eq!(address_of_name(&name), Some(at));
    let terms: Vec<(E, i64)> = l.t.iter().map(|(a, k)| (symbols(a.clone(), cx, pool, seen), *k)).collect();
    seen.entry(name.clone()).or_default().push((l.c - at, if place { ty.clone() } else { None }, !terms.is_empty()));
    let rest = Lin { t: terms, c: l.c - at };
    let sum = if rest == Lin::default() { id(&name) } else { bin("+", id(&name), rest.show()) };
    match ty {
        Some(t) if place => un("*", cast(t.pointer(), sum)),
        Some(t) => cast(t, sum),
        None => sum,
    }
}

/// The source with the function printed from the draft, and what it declares above it.
pub fn render(source: &[char], d: &Draft) -> Vec<char> {
    let s = |a: usize, b: usize| source[a..b].iter().collect::<String>();
    let mut out = s(0, d.func.start);
    for (n, t) in &d.externs {
        out.push_str(&format!("extern {};\n", t.declare(n)));
    }
    for t in &d.cx.unit.local {
        out.push_str(t);
        out.push('\n');
    }
    for t in &d.above {
        out.push_str(t);
        out.push('\n');
    }
    let f = &d.func;
    let mut used = Names::new();
    each_expr(&d.body, &mut |e| {
        if let E::Id(n) = e {
            used.insert(n.clone());
        }
    });
    let params = f.params.iter().map(|v| v.ty.declare(&v.name)).collect::<Vec<_>>().join(", ");
    let params = if params.is_empty() && f.void_params { "void".to_string() } else { params };
    let head = if f.storage.is_empty() { String::new() } else { format!("{} ", f.storage) };
    let mut text = format!("{head}{}({params}) {{\n", f.ret.declare(&f.name));
    let mut any = false;
    for v in d.locals.iter().filter(|v| used.contains(&v.name)) {
        print(&[S::Decl(vec![v.clone()])], 1, &mut text);
        any = true;
    }
    if any {
        text.push('\n');
    }
    print(&field_spelling(source, &d.func, &d.body), 1, &mut text);
    text.push('}');
    for (n, t) in &d.cx.unit.unnamed {
        if text.contains(&format!("{n} ")) {
            out.push_str(t);
            out.push('\n');
        }
    }
    out.push_str(&text);
    out.push_str(&s(f.end, source.len()));
    out.chars().collect()
}

/// `goto L;` where L labels a short run at the end of an inner block: the run itself, then a jump past the block L is in.
/// The compiler made one store of two arms' (cross-jumping); in the source each arm has its own.
pub fn own_tails(body: &mut Vec<S>, most: usize) -> bool {
    let mut any = false;
    for round in 0..8 {
        let mut labels = vec![];
        each(body, &mut |s| {
            if let S::Label(l) = s {
                if !l.starts_with("past_") {
                    labels.push(l.clone());
                }
            }
        });
        let mut done = false;
        for l in labels {
            if let Some((run, _)) = tail_run(body, &l, most) {
                let past = format!("past_{round}_{l}");
                if split_tail(body, &l, &run, &past) {
                    done = true;
                    any = true;
                    break;
                }
            }
        }
        if !done {
            break;
        }
    }
    any
}

/// The statements after label `l` to the end of its block, when they are few and jump nowhere.
fn tail_run(body: &[S], l: &str, most: usize) -> Option<(Vec<S>, ())> {
    if let Some(k) = body.iter().position(|s| matches!(s, S::Label(x) if x == l)) {
        let run = body[k + 1..].to_vec();
        let mut plain = !run.is_empty() && size(&run) <= most;
        each(&run, &mut |s| plain &= matches!(s, S::Expr(_) | S::If(..)));
        return plain.then_some((run, ()));
    }
    body.iter().flat_map(bodies).find_map(|b| tail_run(b, l, most))
}

/// Where the block that starts at label `l`, in an arm of an `if`, falls to, by name. `Err`: off the end of this list, which is
/// where the `if` around it ends.
pub fn exit(b: &mut Vec<S>, l: &str, past: &str, arm: bool) -> Option<Result<String, ()>> {
    let is = |s: &S| matches!(s, S::Label(x) if x == l);
    for k in 0..b.len() {
        let direct = matches!(&b[k], S::If(_, x, y) if x.iter().any(is) || y.iter().any(is));
        let mut off = direct;
        if !direct {
            let inner = matches!(b[k], S::If(..));
            let mut found = None;
            for x in bodies_mut(&mut b[k]) {
                found = exit(x, l, past, inner);
                if found.is_some() {
                    break;
                }
            }
            match found {
                None => continue,
                Some(Ok(n)) => return Some(Ok(n)),
                Some(Err(())) => off = true,
            }
        }
        if off {
            return Some(match b.get(k + 1) {
                Some(S::Goto(x) | S::Label(x)) => Ok(x.clone()),
                None if arm => Err(()),
                _ => {
                    b.insert(k + 1, S::Label(past.to_string()));
                    Ok(past.to_string())
                }
            });
        }
    }
    None
}

/// Every `goto l;` becomes `run` and a jump to where the run falls to: past the `if` whose arm label `l` stands in.
fn split_tail(body: &mut Vec<S>, l: &str, run: &[S], past: &str) -> bool {
    let mut jumps = 0;
    each(body, &mut |s| jumps += matches!(s, S::Goto(g) if g == l) as usize);
    if jumps == 0 || jumps > 6 || jumps * size(run) > 40 {
        return false;
    }
    let Some(Ok(on)) = exit(body, l, past, false) else { return false };
    let mut to = run.to_vec();
    to.push(S::Goto(on));
    fn put(b: &mut Vec<S>, l: &str, by: &[S]) {
        b.retain(|s| !matches!(s, S::Label(x) if x == l));
        let mut k = 0;
        while k < b.len() {
            if matches!(&b[k], S::Goto(g) if g == l) {
                b.splice(k..=k, by.iter().cloned());
                k += by.len();
                continue;
            }
            for x in bodies_mut(&mut b[k]) {
                put(x, l, by);
            }
            k += 1;
        }
    }
    put(body, l, &to);
    true
}

/// `v = 0; *p = v;` is `*p = 0;`, and in the arm of `if (v == 0)` v is 0: a constant is read where it is known.
pub fn known_values(d: &mut Draft) {
    let keep = kept(&d.body, &d.cx);
    let cx = &d.cx;
    carry(&mut d.body, &|x, e| {
        let e = if let E::Cast(_, a) = e { a } else { e };
        (matches!(e, E::Num(..)) && !keep.contains(x) && cx.vars.get(x).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && !t.is_float())).then(|| e.clone())
    });
    fn go(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
        for s in body.iter_mut() {
            if let S::If(c, a, b) = s {
                for (op, arm) in [("==", &mut *a), ("!=", &mut *b)] {
                    if let E::Bin(o, x, v) = &*c {
                        if let (true, E::Id(n), E::Num(..)) = (*o == op, &**x, &**v) {
                            if cx.is_local(n) && !keep.contains(n) {
                                let v = (**v).clone();
                                for s in arm.iter_mut() {
                                    if writes(std::slice::from_ref(s)).0.contains(n) || !matches!(s, S::Expr(_)) {
                                        break;
                                    }
                                    let mut one = vec![std::mem::replace(s, S::Break)];
                                    map_body(&mut one, &mut |e| subst(e, n, &v));
                                    *s = one.remove(0);
                                }
                            }
                        }
                    }
                }
            }
            for b in bodies_mut(s) {
                go(b, cx, keep);
            }
        }
    }
    go(&mut d.body, cx, &keep);
    drop_dead(&mut d.body, &d.cx.vars, &keep);
}

/// What m2c or a search got wrong about registers, told from the names m2c gives (`var_r8` is what r8 held):
/// - a write to `var_r8_1` that nothing reads was one to `var_r8`;
/// - a mask made in `var_r8`, which Thumb's `and` can't write to, was made in another register: read where it is tested.
pub fn register_webs(d: &mut Draft) {
    let mut read = Names::new();
    each(&d.body, &mut |s| {
        for e in own(s) {
            if let E::Asg("=", a, b) = e {
                if matches!(**a, E::Id(_)) {
                    walk(b, &mut |x| if let E::Id(n) = x { read.insert(n.clone()); });
                    continue;
                }
            }
            walk(e, &mut |x| if let E::Id(n) = x { read.insert(n.clone()); });
        }
    });
    let vars = &d.cx.vars;
    map_body(&mut d.body, &mut |e| match e {
        E::Asg("=", a, b) => {
            if let E::Id(n) = &*a {
                if let Some(x) = n.strip_suffix("_1").filter(|x| !read.contains(n) && read.contains(*x) && vars.get(*x) == vars.get(n) && vars.contains_key(*x)) {
                    return E::Asg("=", Box::new(id(x)), b);
                }
            }
            E::Asg("=", a, b)
        }
        e => e,
    });
    fn go(b: &mut Vec<S>, d: &Cx) {
        let mut k = 0;
        while k < b.len() {
            for x in bodies_mut(&mut b[k]) {
                go(x, d);
            }
            let high = match (&b[k], b.get(k + 1)) {
                (S::Expr(E::Asg("=", a, v)), Some(S::If(c, ..))) => match (&**a, &**v) {
                    (E::Id(n), E::Bin("&", ..)) if d.is_local(n) && ["r8", "r9", "r10", "r11", "r12"].iter().any(|r| n.split('_').any(|w| w == *r)) && uses(c, n) && pure(v) => Some((n.clone(), (**v).clone())),
                    _ => None,
                },
                _ => None,
            };
            if let Some((n, v)) = high {
                if let S::If(c, ..) = &mut b[k + 1] {
                    *c = subst(c.clone(), &n, &v);
                }
                b.remove(k);
                continue;
            }
            k += 1;
        }
    }
    go(&mut d.body, &d.cx);
}

/// Pointers m2c steps by constants (`p = arg0 + 0xE0; q = p + 4; q->m4 = x;`) are the sum they come to: every access is
/// written on what the first was counted from.
pub fn carry_sums(d: &mut Draft) {
    let keep = kept(&d.body, &d.cx);
    let copies = super::typed_record_loops::copies_of_params(&d.body, &d.cx);
    let cx = &d.cx;
    for _ in 0..3 {
        let before = d.body.clone();
        // whole numbers that are addresses: what is read through them says so
        let mut through = Names::new();
        each_expr(&d.body, &mut |e| {
            if let E::Un("*", _) | E::Index(..) | E::Mem(..) = e {
                for (a, k) in cx.address(e).map(|x| x.0.t).unwrap_or_default() {
                    if let (E::Id(n), 1) = (a, k) {
                        through.insert(n);
                    }
                }
            }
        });
        let address = |n: &str| cx.name_type(n).map(|t| cx.unit.plain(&t)).map_or(false, |t| t.dims.is_empty() && (t.ptr > 0 || through.contains(n) && cx.unit.size(&t) == Some(4) && !t.is_float()));
        carry(&mut d.body, &|x, e| {
            let t = cx.vars.get(x).map(|t| cx.unit.plain(t))?;
            if keep.contains(x) || !address(x) || cx.loads(e) {
                return None;
            }
            let l = cx.lin(e);
            let [(base, 1)] = &l.t[..] else { return None };
            if l.c == 0 && copies.contains(x) {
                return None; // the copy of a parameter may have had a register of its own
            }
            let good = match base {
                E::Id(n) => cx.is_local(n) && !keep.contains(n) && (address(n) || t.ptr == 0),
                E::Un("&", g) => matches!(&**g, E::Id(_)),
                _ => false,
            };
            good.then(|| {
                let b = cast(Ty::to("u8"), base.clone());
                cast(t, if l.c == 0 { b } else if l.c > 0 { bin("+", b, num(l.c)) } else { bin("-", b, num(-l.c)) })
            })
        });
        drop_dead(&mut d.body, &cx.vars, &keep);
        if d.body == before {
            break;
        }
    }
}

/// `if (c) { v = a; } else { v = b; } *p = v;` as `if (c) { *p = a; } else { *p = b; }`: the one store is the compiler's.
pub fn stores_into_arms(d: &mut Draft) {
    let members = frame_members(&d.body);
    let live = |body: &[S], n: &str| {
        let mut k = 0;
        each_expr(body, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
        k
    };
    fn last_set(b: &[S], n: &str) -> Option<usize> {
        let k = b.len().checked_sub(1)?;
        matches!(&b[k], S::Expr(E::Asg("=", a, v)) if **a == id(n) && pure(v)).then_some(k)
    }
    fn go(b: &mut Vec<S>, cx: &Cx, all: &dyn Fn(&str) -> usize) {
        let mut k = 0;
        while k < b.len() {
            for x in bodies_mut(&mut b[k]) {
                go(x, cx, all);
            }
            let found = match (&b[k], b.get(k + 1)) {
                (S::If(_, x, y), Some(S::Expr(E::Asg("=", p, v)))) if !matches!(**p, E::Id(_)) && pure(p) => {
                    let mut v = &**v;
                    while let E::Cast(_, a) = v {
                        v = a;
                    }
                    match v {
                        // set once in each arm and read by the store only
                        E::Id(n) if cx.is_local(n) && !uses(p, n) && all(n) == 3 => match (last_set(x, n), last_set(y, n)) {
                            (Some(i), Some(j)) => Some((n.clone(), (**p).clone(), i, j)),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some((_, p, i, j)) = found {
                b.remove(k + 1);
                if let S::If(_, x, y) = &mut b[k] {
                    for (arm, at) in [(x, i), (y, j)] {
                        if let S::Expr(E::Asg(_, a, _)) = &mut arm[at] {
                            **a = p.clone();
                        }
                    }
                }
            }
            k += 1;
        }
    }
    let was = d.body.clone();
    go(&mut d.body, &d.cx, &|n| if members.contains(n) { 0 } else { live(&was, n) });
}

/// The function as it is written, with its declarations at the top: for a rewrite of single expressions.
pub fn load_plain(source: &[char], header: &[char], name: &str) -> Option<Draft> {
    load_up_to(source, header, name, 6000)
}

pub fn load_up_to(source: &[char], header: &[char], name: &str, most: usize) -> Option<Draft> {
    let (unit, func) = read_up_to(source, header, name, most)?;
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let mut taken: Names = lex(source)?.into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    taken.extend(unit.globals.keys().cloned());
    let mut locals = vec![];
    let body = lift(func.body.clone(), &mut vars, &mut taken, &mut locals)?;
    let mut unit = unit;
    unit.globals.extend(locals.iter().filter(|v| v.storage == "extern").map(|v| (v.name.clone(), v.ty.clone())));
    let cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little: true };
    Some(Draft { cx, func, locals, body, externs: vec![], above: vec![] })
}

/// `p += 0x2A;` on a pointer as `p = p + 0x2A;`, so what it holds can be followed.
pub fn plain_steps(d: &mut Draft) {
    fn go(b: &mut [S], cx: &Cx) {
        for s in b {
            if let S::Expr(E::Asg(op @ ("+=" | "-="), a, v)) = s {
                if matches!(&**a, E::Id(n) if cx.is_local(n) && cx.name_type(n).map_or(false, |t| t.ptr > 0)) && matches!(**v, E::Num(..)) {
                    let op = if *op == "+=" { "+" } else { "-" };
                    *s = asg((**a).clone(), bin(op, (**a).clone(), (**v).clone()));
                }
            }
            bodies_mut(s).into_iter().for_each(|x| go(x, cx));
        }
    }
    go(&mut d.body, &d.cx);
}

/// What the draft itself has wrong or wraps:
/// - a value read as a byte and then as an address was a whole word (a search narrowed the load);
/// - an unknown symbol stored where its like are stored by address is stored by address;
/// - `static inline u8 f(u8 x) { return x; }` is a fence of the search's: its call is its argument.
pub fn draft_faults(source: &[char], d: &mut Draft) {
    let mut fences = vec![];
    let tokens = lex(source).unwrap_or_default();
    let word = |k: usize| if let Some((T::Id(w), ..)) = tokens.get(k) { Some(w.as_str()) } else { None };
    let is = |k: usize, w: &str| matches!(tokens.get(k), Some((T::P(p), ..)) if *p == w);
    for k in 0..tokens.len() {
        if !matches!(word(k), Some("inline" | "__inline__" | "__inline")) {
            continue;
        }
        let Some(open) = (k..tokens.len().min(k + 8)).find(|&j| is(j, "(")) else { continue };
        let Some(shut) = (open..tokens.len().min(open + 6)).find(|&j| is(j, ")")) else { continue };
        if let (Some(f), Some(x)) = (word(open - 1), word(shut - 1)) {
            if is(shut + 1, "{") && word(shut + 2) == Some("return") && word(shut + 3) == Some(x) && is(shut + 4, ";") {
                fences.push(f.to_string());
            }
        }
    }
    let cx = &d.cx;
    let narrow = |e: &E| matches!(e, E::Un("*", _) | E::Index(..)) && cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(cx.unit.size(&t), Some(1 | 2)));
    let same_size = |x: &E, t: &Ty| cx.ty(x).map_or(false, |u| u.ptr == 0 && u.dims.is_empty() && !u.is_float() && cx.unit.size(&u) == cx.unit.size(t));
    fn go(e: E, fences: &[String], narrow: &dyn Fn(&E) -> bool, narrow_member: &dyn Fn(&E, &Ty) -> bool) -> E {
        let e = map_kids(e, &mut |k| go(k, fences, narrow, narrow_member));
        match e {
            E::Call(f, mut a) if a.len() == 1 && matches!(&*f, E::Id(n) if fences.contains(n)) => a.remove(0),
            // an unsigned byte read as a signed one is a signed one
            E::Cast(t, x) if t.ptr == 0 && matches!((t.base.as_str(), &*x), ("s8" | "s16", E::Un("*", p)) if matches!(&**p, E::Cast(u, _) if u.ptr == 1 && u.base.strip_prefix('u') == t.base.strip_prefix('s') && u.base.starts_with('u'))) => {
                let E::Un(_, p) = *x else { unreachable!() };
                let E::Cast(_, a) = *p else { unreachable!() };
                un("*", cast(t.pointer(), *a))
            }
            E::Cast(t, x) if t.ptr == 0 && matches!(t.base.as_str(), "s8" | "s16") && matches!(*x, E::Mem(..)) && narrow_member(&x, &t) => un("*", cast(t.pointer(), un("&", *x))),
            // `(u32) ((n << 16) + 0x30000) >> 16` is what the compiler makes of `(u16) (n + 3)`
            E::Bin(">>", x, k) if matches!(*k, E::Num(16, _)) && halfword_sum(&x).is_some() => cast(Ty::of("u16"), halfword_sum(&x).unwrap()),
            // the low half of a word read is a halfword read
            E::Cast(t, x) if t.ptr == 0 && matches!((t.base.as_str(), &*x), ("u8" | "u16", E::Un("*", p)) if matches!(&**p, E::Cast(u, _) if u.ptr == 1 && matches!(u.base.as_str(), "s32" | "u32") && u.quals.is_empty())) => {
                let E::Un(_, p) = *x else { unreachable!() };
                let E::Cast(_, a) = *p else { unreachable!() };
                un("*", cast(t.pointer(), *a))
            }
            E::Un("*", p) => {
                if let E::Cast(t, x) = &*p {
                    if t.ptr > 0 && narrow(x) {
                        let word = Ty { ptr: 2, ..Ty::of("u8") };
                        let at = match &**x {
                            E::Un("*", a) => (**a).clone(),
                            x => un("&", x.clone()),
                        };
                        return un("*", cast(t.clone(), un("*", cast(word, at))));
                    }
                }
                E::Un("*", p)
            }
            e => e,
        }
    }
    // `p->unk24 = g;` with `extern M2C_UNK g;`: what is stored in a member that holds addresses of such is the address
    let unknown = |t: Ty| t.base == "M2C_UNK" && t.func.is_none() && t.dims.is_empty();
    let holds = |a: &E| match a {
        E::Un("*", p) => matches!(&**p, E::Cast(t, _) if t.ptr == 2 && unknown(t.clone())),
        _ => false,
    };
    let bare = |v: &E| matches!(v, E::Id(g) if !cx.is_local(g) && cx.unit.globals.get(g).map_or(false, |t| t.ptr == 0 && unknown(t.clone())));
    fn stored(e: E, holds: &dyn Fn(&E) -> bool, bare: &dyn Fn(&E) -> bool) -> E {
        match map_kids(e, &mut |k| stored(k, holds, bare)) {
            E::Asg("=", a, v) if holds(&a) && bare(&v) => E::Asg("=", a, Box::new(un("&", *v))),
            e => e,
        }
    }
    let mut body = std::mem::take(&mut d.body);
    map_body(&mut body, &mut |e| stored(e, &holds, &bare));
    map_body(&mut body, &mut |e| go(e, &fences, &narrow, &same_size));
    d.body = body;
}

/// A local set once, to a constant, is that constant.
pub fn one_constants(d: &mut Draft) {
    let keep = kept(&d.body, &d.cx);
    let mut set: BTreeMap<String, (usize, Option<E>)> = BTreeMap::new();
    each_expr(&d.body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
            if let E::Id(n) = &**a {
                let c = set.entry(n.clone()).or_insert((0, None));
                c.0 += 1;
                c.1 = if let E::Asg("=", _, v) = e { Some((**v).clone()) } else { None };
            }
        }
    });
    for (n, (k, v)) in set {
        let (1, Some(v)) = (k, v) else { continue };
        let Some(c) = d.cx.lin(&v).constant() else { continue };
        let t = d.cx.unit.plain(&d.cx.name_type(&n).unwrap_or(Ty::of("s32")));
        if keep.contains(&n) || !d.cx.is_local(&n) || d.cx.func_params.contains(&n) || !t.dims.is_empty() || t.is_float() {
            continue;
        }
        let by = if t.ptr > 0 { cast(t, num(c)) } else { num(c) };
        map_body(&mut d.body, &mut |e| match e {
            E::Asg("=", ref a, _) if **a == id(&n) => e,
            e => subst(e, &n, &by),
        });
        drop_dead(&mut d.body, &d.cx.vars, &keep);
    }
}

/// The register an m2c local stands for: `r0` of `var_r0_2`.
pub fn register(n: &str) -> Option<&str> {
    let r = n.strip_prefix("var_").or_else(|| n.strip_prefix("temp_"))?.split('_').next()?;
    r.strip_prefix('r').filter(|k| k.parse::<u8>().map_or(false, |k| k < 16)).map(|_| r)
}

/// m2c gives each value of a register a name, and loses track now and then: a local read where nothing has set it is the one
/// that last set its register, and a value nothing reads was one for the register's next reader.
pub fn lost_names(d: &mut Draft) {
    #[derive(Clone, Default)]
    struct At {
        set: Names,
        last: BTreeMap<String, String>,
    }
    struct Walk<'a> {
        cx: &'a Cx,
        labels: bool,
    }
    impl Walk<'_> {
        fn read(&self, e: &mut E, at: &mut At) {
            match e {
                E::Asg(op, a, v) => {
                    self.read(v, at);
                    if let (E::Id(n), "=") = (&**a, *op) {
                        at.set.insert(n.clone());
                        if let Some(r) = register(n) {
                            at.last.insert(r.to_string(), n.clone());
                        }
                    } else {
                        self.read(a, at);
                    }
                }
                E::Id(n) if self.cx.is_local(n) && !self.cx.func_params.contains(n) && !at.set.contains(n) => {
                    if let Some(w) = register(n).and_then(|r| at.last.get(r)) {
                        *e = id(w);
                    }
                }
                e => {
                    let mut x = std::mem::replace(e, num(0));
                    x = map_kids(x, &mut |mut k| {
                        self.read(&mut k, at);
                        k
                    });
                    *e = x;
                }
            }
        }
        fn list(&mut self, b: &mut [S], at: &mut At) {
            for s in b {
                match s {
                    S::Expr(e) | S::Return(Some(e)) => self.read(e, at),
                    S::If(c, x, y) => {
                        self.read(c, at);
                        let mut other = at.clone();
                        self.list(x, at);
                        self.list(y, &mut other);
                        at.set.extend(other.set);
                        at.last.retain(|r, n| other.last.get(r) == Some(n));
                    }
                    S::Label(_) => self.labels = true,
                    s => {
                        // what a loop sets may be set at its top
                        at.set.extend(writes(std::slice::from_ref(s)).0);
                        for x in bodies_mut(s) {
                            let mut one = at.clone();
                            self.list(x, &mut one);
                        }
                        at.last.clear();
                    }
                }
                if self.labels {
                    return;
                }
            }
        }
    }
    let mut body = d.body.clone();
    Walk { cx: &d.cx, labels: false }.list(&mut body, &mut At::default());
    d.body = body;
    // the second: values nothing reads
    let mut read = Names::new();
    let mut set = vec![];
    each_expr(&d.body, &mut |e| match e {
        E::Asg("=", a, _) if matches!(**a, E::Id(_)) => set.push(show(a)),
        E::Id(n) => _ = read.insert(n.clone()),
        _ => {}
    });
    // the walk above counts what is assigned as read too: count again without
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { *count.entry(n.clone()).or_default() += 1 });
    for n in set.iter().filter(|n| count.get(*n) == Some(&set.iter().filter(|m| m == n).count())) {
        let Some(r) = register(n) else { continue };
        let mut path = vec![];
        if let Some(v) = next_reader(&d.body, n, r, &mut path) {
            if v != *n && d.cx.vars.contains_key(&v) {
                map_body(&mut d.body, &mut |e| subst(e, n, &id(&v)));
            }
        }
    }
}

/// The local of register `r` that is read first after `n` is set.
fn next_reader(body: &[S], n: &str, r: &str, _path: &mut Vec<usize>) -> Option<String> {
    // the statements after the set, then after what holds it
    fn after<'a>(b: &'a [S], n: &str, rest: &mut Vec<&'a [S]>) -> bool {
        for (k, s) in b.iter().enumerate() {
            if matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(n)) {
                rest.push(&b[k + 1..]);
                return true;
            }
            for x in bodies(s) {
                if after(x, n, rest) {
                    rest.push(&b[k + 1..]);
                    return true;
                }
            }
        }
        false
    }
    fn at_label<'a>(b: &'a [S], l: &str, rest: &mut Vec<&'a [S]>) -> bool {
        for (k, s) in b.iter().enumerate() {
            if matches!(s, S::Label(x) if x == l) {
                rest.push(&b[k + 1..]);
                return true;
            }
            for x in bodies(s) {
                if at_label(x, l, rest) {
                    rest.push(&b[k + 1..]);
                    return true;
                }
            }
        }
        false
    }
    let mut rest = vec![];
    after(body, n, &mut rest);
    for _ in 0..4 {
        let mut to = None;
        'scan: for part in &rest {
            for s in part.iter() {
                if let S::Goto(l) = s {
                    to = Some(l.clone());
                    break 'scan;
                }
                let mut found = None;
                for e in own(s) {
                    // the value is read before the place it is stored in names it again
                    walk(e, &mut |e| if let E::Id(v) = e { if found.is_none() && register(v) == Some(r) { found = Some(v.clone()); } });
                }
                if found.is_some() {
                    return found;
                }
                if !bodies(s).is_empty() || matches!(s, S::Return(_) | S::Break | S::Continue) {
                    return None;
                }
            }
        }
        let l = to?;
        rest.clear();
        if !at_label(body, &l, &mut rest) {
            return None;
        }
    }
    None
}

/// Each value of a local that is read apart from its others is a local of its own (m2c reuses names, a search shares them).
pub fn split_locals(d: &mut Draft) {
    type State = BTreeMap<String, BTreeSet<usize>>;
    let keep = kept(&d.body, &d.cx);
    let mut jumps = false;
    each(&d.body, &mut |s| jumps |= matches!(s, S::Goto(_) | S::Label(_)));
    if jumps {
        return;
    }
    let mine = |n: &str| d.cx.is_local(n) && !keep.contains(n) && !d.cx.func_params.iter().any(|p| p == n) && d.cx.vars.get(n).map_or(false, |t| t.dims.is_empty());
    // every mention gets its number: `x` is `x@7`
    let mut body = d.body.clone();
    let mut count = 0usize;
    fn mark(e: E, mine: &dyn Fn(&str) -> bool, count: &mut usize) -> E {
        match e {
            E::Id(n) if mine(&n) => {
                *count += 1;
                E::Id(format!("{n}@{}", *count - 1))
            }
            e => map_kids(e, &mut |k| mark(k, mine, count)),
        }
    }
    map_body(&mut body, &mut |e| mark(e, &mine, &mut count));
    struct Webs {
        to: Vec<usize>,
    }
    impl Webs {
        fn root(&self, mut a: usize) -> usize {
            while self.to[a] != a {
                a = self.to[a];
            }
            a
        }
        fn join(&mut self, a: usize, b: usize) {
            let (a, b) = (self.root(a), self.root(b));
            self.to[a.max(b)] = a.min(b);
        }
        fn expr(&mut self, e: &E, st: &mut State) {
            let name = |e: &E| if let E::Id(n) = e { n.split_once('@').map(|(n, k)| (n.to_string(), k.parse::<usize>().unwrap())) } else { None };
            match e {
                E::Id(_) => {
                    if let Some((n, k)) = name(e) {
                        for r in st.get(&n).cloned().unwrap_or_default() {
                            self.join(r, k);
                        }
                    }
                }
                E::Asg(op, a, v) if name(a).is_some() => {
                    if *op != "=" {
                        self.expr(a, st);
                    }
                    self.expr(v, st);
                    let (n, k) = name(a).unwrap();
                    st.insert(n, [k].into());
                }
                E::Post(_, a) | E::Un("++" | "--", a) if name(a).is_some() => {
                    self.expr(a, st);
                    let (n, k) = name(a).unwrap();
                    st.insert(n, [k].into());
                }
                E::Bin("&&" | "||", a, b) => {
                    self.expr(a, st);
                    let mut other = st.clone();
                    self.expr(b, &mut other);
                    meet(st, other);
                }
                E::Asg(_, a, v) => {
                    self.expr(v, st);
                    self.expr(a, st);
                }
                e => {
                    let before = st.clone();
                    for k in kids(e) {
                        self.expr(k, st);
                    }
                    if !matches!(e, E::Un(..) | E::Cast(..) | E::Bin(..) | E::Mem(..) | E::Index(..) | E::Call(..)) {
                        meet(st, before);
                    }
                }
            }
        }
        /// `out`: what holds at each `break` and each `continue`.
        fn list(&mut self, b: &[S], st: &mut State, out: &mut Vec<(bool, State)>) {
            for s in b {
                match s {
                    S::Expr(e) => self.expr(e, st),
                    S::Return(e) => {
                        if let Some(e) = e {
                            self.expr(e, st);
                        }
                        st.clear();
                    }
                    S::If(c, x, y) => {
                        self.expr(c, st);
                        let mut other = st.clone();
                        self.list(x, st, out);
                        self.list(y, &mut other, out);
                        meet(st, other);
                    }
                    S::Break | S::Continue => {
                        out.push((matches!(s, S::Break), std::mem::take(st)));
                    }
                    S::Switch(e, b) => {
                        self.expr(e, st);
                        let mut now = State::new();
                        let mut ends = vec![];
                        for s in b {
                            if matches!(s, S::Case(_) | S::Default) {
                                meet(&mut now, st.clone());
                            } else {
                                self.list(std::slice::from_ref(s), &mut now, &mut ends);
                            }
                        }
                        meet(st, now);
                        for (b, e) in ends {
                            if b { meet(st, e) } else { out.push((false, e)) }
                        }
                    }
                    s => {
                        let heads = own(s);
                        if let S::For(Some(i), ..) = s {
                            self.expr(i, st);
                        }
                        for _ in 0..3 {
                            let mut one = st.clone();
                            if !matches!(s, S::For(..)) {
                                heads.iter().for_each(|e| self.expr(e, &mut one));
                            } else if let S::For(_, Some(c), ..) = s {
                                self.expr(c, &mut one);
                            }
                            meet(st, one.clone());
                            let mut ends = vec![];
                            for b in bodies(s) {
                                self.list(b, &mut one, &mut ends);
                            }
                            for (_, e) in ends {
                                meet(&mut one, e);
                            }
                            if let S::For(_, _, Some(p), _) = s {
                                self.expr(p, &mut one);
                            }
                            if matches!(s, S::Do(..)) {
                                heads.iter().for_each(|e| self.expr(e, &mut one));
                            }
                            meet(st, one);
                        }
                    }
                }
            }
        }
    }
    fn meet(a: &mut State, b: State) {
        for (n, s) in b {
            a.entry(n).or_default().extend(s);
        }
    }
    let mut w = Webs { to: (0..count).collect() };
    w.list(&body, &mut State::new(), &mut vec![]);
    let mut names: BTreeMap<(String, usize), String> = BTreeMap::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut made = vec![];
    let taken: Names = d.cx.vars.keys().cloned().collect();
    fn unmark(e: E, f: &mut dyn FnMut(&str, usize) -> String) -> E {
        match e {
            E::Id(n) => match n.split_once('@') {
                Some((n, k)) => E::Id(f(n, k.parse().unwrap())),
                None => E::Id(n),
            },
            e => map_kids(e, &mut |k| unmark(k, f)),
        }
    }
    map_body(&mut body, &mut |e| {
        unmark(e, &mut |n, k| {
            names
                .entry((n.to_string(), w.root(k)))
                .or_insert_with(|| {
                    let c = seen.entry(n.to_string()).or_default();
                    *c += 1;
                    if *c == 1 {
                        return n.to_string();
                    }
                    let new = (*c..).map(|j| format!("{n}_w{j}")).find(|x| !taken.contains(x)).unwrap();
                    made.push((n.to_string(), new.clone()));
                    new
                })
                .clone()
        })
    });
    d.body = body;
    for (n, new) in made {
        let ty = d.cx.vars[&n].clone();
        d.cx.vars.insert(new.clone(), ty.clone());
        if let Some(v) = d.locals.iter().find(|v| v.name == n).cloned() {
            d.locals.push(Var { name: new, ty, ..v });
        }
    }
}

/// `t = -9 & p->m; p->m = (u8) t;` with t read nowhere else is `p->m = (u8) (-9 & p->m);`.
pub fn stored_at_once(d: &mut Draft) {
    let keep = kept(&d.body, &d.cx);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { *seen.entry(n.clone()).or_default() += 1; });
    fn pair(a: &S, b: &S) -> Option<String> {
        let (S::Expr(E::Asg("=", t, v)), S::Expr(E::Asg("=", to, w))) = (a, b) else { return None };
        let E::Id(n) = &**t else { return None };
        let mut bare = &**w;
        while let E::Cast(_, x) = bare {
            bare = x;
        }
        (matches!(**v, E::Bin(..)) && *bare == **t && !matches!(**to, E::Id(_)) && pure(v) && !uses(v, n) && !uses(to, n)).then(|| n.clone())
    }
    fn count(b: &[S], out: &mut BTreeMap<String, usize>) {
        b.windows(2).filter_map(|w| pair(&w[0], &w[1])).for_each(|n| *out.entry(n).or_default() += 2);
        b.iter().for_each(|s| bodies(s).into_iter().for_each(|x| count(x, out)));
    }
    let mut pairs = BTreeMap::new();
    count(&d.body, &mut pairs);
    let good: Names = pairs.into_iter().filter(|(n, k)| seen.get(n) == Some(k) && d.cx.is_local(n) && !d.cx.func_params.contains(n) && !keep.contains(n) && d.cx.unit.size(&d.cx.vars[n]) == Some(4)).map(|x| x.0).collect();
    fn go(b: &mut Vec<S>, good: &Names) {
        let mut k = 0;
        while k + 1 < b.len() {
            if let Some(n) = pair(&b[k], &b[k + 1]).filter(|n| good.contains(n)) {
                let S::Expr(E::Asg(_, _, v)) = b.remove(k) else { unreachable!() };
                let mut one = vec![b.remove(k)];
                map_body(&mut one, &mut |e| subst(e, &n, &v));
                b.insert(k, one.remove(0));
            }
            k += 1;
        }
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| go(x, good)));
    }
    go(&mut d.body, &good);
}

fn halfword_sum(e: &E) -> Option<E> {
    let E::Cast(t, x) = e else { return None };
    match &**x {
        E::Bin("+", a, k) if *t == Ty::of("u32") => match (&**a, &**k) {
            (E::Bin("<<", n, by), E::Num(k, _)) if **by == num(16) && k % 0x10000 == 0 => Some(bin("+", (**n).clone(), num(k / 0x10000))),
            _ => None,
        },
        _ => None,
    }
}
