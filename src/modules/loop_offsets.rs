//! Byte offsets m2c keeps in locals, `v = *p * 0xC; row = v + frame * 0x150; .. *(f32 *) ((s8 *) &t + row)`, written where
//! they are added to an address, so that `typed_record_loops` finds the table's rows in them.
use super::c_tree::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

type Names = BTreeSet<String>;

/// A value counted in bytes: some index read from memory times the size of a row.
fn offset(e: &E, cx: &Cx) -> bool {
    pure(e) && cx.lin(e).t.iter().any(|(a, k)| k.abs() >= 4 && cx.loads(a) && cx.ty(a).map_or(false, |t| t.ptr == 0 && !t.is_float()))
}

struct Walk<'a> {
    cx: &'a Cx,
    /// The locals that may be written out.
    own: Names,
}

impl Walk<'_> {
    fn put(&self, e: E, now: &BTreeMap<String, E>) -> E {
        match e {
            E::Id(ref n) if now.contains_key(n) => now[n].clone(),
            // (what is set or has its address taken stays)
            E::Asg(op, a, v) if matches!(*a, E::Id(_)) => E::Asg(op, a, Box::new(self.put(*v, now))),
            e => map_kids(e, &mut |k| self.put(k, now)),
        }
    }
    /// The symbol a place in memory belongs to.
    fn symbol(&self, e: &E) -> Option<String> {
        if let E::Id(n) = e {
            return Some(n.clone());
        }
        let l = self.cx.address(e)?.0;
        let mut found = l.t.iter().filter_map(|t| match &t.0 {
            E::Un("&", a) if t.1 == 1 => if let E::Id(n) = &**a { Some(n.clone()) } else { None },
            _ => None,
        });
        found.next().filter(|_| found.next().is_none())
    }
    /// Whether the statement may store to what `v` reads: not when both are named and the names differ.
    fn clash(&self, s: &[S], v: &E) -> bool {
        let (mut set, mut unknown, mut through) = (Names::new(), false, false);
        each_expr(s, &mut |e| match e {
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if !matches!(&**a, E::Id(n) if self.cx.is_local(n)) => match self.symbol(a) {
                Some(n) => _ = set.insert(n),
                // (a packet written through a cursor changes no count the game keeps by name)
                None => through = true,
            },
            E::Call(..) => unknown = true,
            _ => {}
        });
        let mut read = Names::new();
        walk(v, &mut |e| match e {
            E::Id(n) if self.cx.is_local(n) => {}
            E::Id(n) => _ = read.insert(n.clone()),
            E::Un("*", _) | E::Index(..) | E::Mem(..) if self.cx.loads(e) => match self.symbol(e) {
                Some(n) => {
                    unknown |= through;
                    read.insert(n);
                }
                None => unknown = true,
            },
            _ => {}
        });
        unknown || read.iter().any(|n| set.contains(n))
    }
    /// `if (c) v += E * 0x150;`: `v + (c ? E : 0) * 0x150`.
    fn choice(&self, s: &S, now: &BTreeMap<String, E>) -> Option<(String, E)> {
        let S::If(c, a, b) = s else { return None };
        let ([S::Expr(E::Asg("+=", x, by))], true) = (&a[..], b.is_empty()) else { return None };
        let E::Id(x) = &**x else { return None };
        let by = self.cx.lin(&self.put((**by).clone(), now));
        let k = by.t.iter().map(|t| t.1.abs()).min()?;
        if !pure(c) || self.cx.loads(c) || k < 4 || by.c % k != 0 || by.t.iter().any(|t| t.1 % k != 0 || self.cx.loads(&t.0)) {
            return None;
        }
        let rows = Lin { t: by.t.iter().map(|t| (t.0.clone(), t.1 / k)).collect(), c: by.c / k };
        let some = E::Tern(Box::new(self.put(c.clone(), now)), Box::new(rows.show()), Box::new(num(0)));
        Some((x.clone(), bin("+", now.get(x)?.clone(), bin("*", some, num(k)))))
    }
    fn list(&self, b: &mut Vec<S>, mut now: BTreeMap<String, E>) {
        let mut k = 0;
        while k < b.len() {
            if let S::Expr(E::Asg("=", x, v)) = &b[k] {
                if let E::Id(x) = &**x {
                    let v = self.put((**v).clone(), &now);
                    if self.own.contains(x) && offset(&v, self.cx) {
                        now.insert(x.clone(), v);
                        b.remove(k);
                        continue;
                    }
                }
            }
            if let Some((x, v)) = self.choice(&b[k], &now) {
                now.insert(x, v);
                b.remove(k);
                continue;
            }
            // a statement of its own, or the test of an `if`, reads before it writes; a call may write before the rest is read
            let mut one = vec![b.remove(k)];
            let calls = |e: &E| {
                let mut n = 0;
                walk(e, &mut |e| n += matches!(e, E::Call(..)) as usize);
                n
            };
            if !matches!(one[0], S::Loop(_) | S::For(..) | S::While(..) | S::Do(..)) && own(&one[0]).iter().all(|e| calls(e) == 0 || matches!(e, E::Call(..)) && calls(e) == 1) {
                let mut inner = vec![];
                for (n, b) in bodies_mut(&mut one[0]).into_iter().enumerate() {
                    inner.push((n, std::mem::take(b)));
                }
                map_body(&mut one, &mut |e| self.put(e, &now));
                for ((_, was), b) in inner.into_iter().zip(bodies_mut(&mut one[0])) {
                    *b = was;
                }
            }
            let arms = matches!(&one[0], S::If(c, ..) if pure(c));
            for b in bodies_mut(&mut one[0]) {
                self.list(b, if arms { now.clone() } else { BTreeMap::new() });
            }
            let (set, stores) = writes(&one);
            now.retain(|x, v| !set.contains(x) && !set.iter().any(|n| uses(v, n)) && !(stores && self.cx.loads(v) && self.clash(&one, v)));
            if matches!(one[0], S::Label(_) | S::Case(_) | S::Default) {
                now.clear();
            }
            b.insert(k, one.pop().unwrap());
            k += 1;
        }
    }
}

/// Writes the offsets out. Whether there was one: a local goes only when nothing reads it any more.
pub fn byte_offsets(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let mut sets: BTreeMap<String, bool> = BTreeMap::new();
    let mut taken = Names::new();
    each_expr(body, &mut |e| match e {
        E::Asg("=", a, v) => {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() |= cx.lin(v).t.iter().any(|t| t.1.abs() >= 4);
            }
        }
        E::Un("&", a) => _ = taken.insert(show(a)),
        _ => {}
    });
    let word = |n: &String| cx.vars.get(n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(&t.base[..], "s32" | "u32"));
    let mut own: Names = sets.into_iter().filter(|x| x.1).map(|x| x.0).filter(|n| word(n) && !keep.contains(n) && !taken.contains(n) && !cx.func_params.contains(n)).collect();
    for _ in 0..12 {
        if own.is_empty() {
            return false;
        }
        let mut new = body.clone();
        Walk { cx, own: own.clone() }.list(&mut new, BTreeMap::new());
        let mut left = Names::new();
        each_expr(&new, &mut |e| if let E::Id(n) = e { left.insert(n.clone()); });
        let bad: Vec<String> = own.iter().filter(|n| left.contains(*n)).cloned().collect();
        if bad.is_empty() {
            let any = new != *body;
            *body = new;
            return any;
        }
        own.retain(|n| !bad.contains(n));
    }
    false
}

/// `p = i * 6 + G; x = p->a - q->a; y = p->b - q->b;` with a `void *p` that only names the row for the next statements:
/// `G[i].a`, read where it is used while nothing is stored in between.
pub fn rows_in_place(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let whole = body.clone();
    let count = |b: &[S], n: &str| {
        let mut k = 0;
        each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
        k
    };
    fn go(b: &mut Vec<S>, cx: &Cx, keep: &Names, count: &dyn Fn(&[S], &str) -> usize, whole: &[S]) -> bool {
        let mut any = false;
        let mut k = 0;
        while k < b.len() {
            for x in bodies_mut(&mut b[k]) {
                any |= go(x, cx, keep, count, whole);
            }
            let found = (|| {
                let S::Expr(E::Asg("=", a, v)) = &b[k] else { return None };
                let E::Id(n) = &**a else { return None };
                let untyped = cx.is_local(n) && !keep.contains(n) && cx.vars.get(n).map_or(false, |t| t.ptr == 1 && t.base == "void" && t.dims.is_empty());
                if !untyped || !pure(v) || !cx.loads(v) || uses(v, n) || !cx.lin(v).t.iter().any(|t| t.1.abs() > 1) {
                    return None;
                }
                let mut left = count(whole, n) - 1;
                let mut j = k + 1;
                while left > 0 {
                    let s = b.get(j)?;
                    let (gone, stores) = writes(std::slice::from_ref(s));
                    let mut changed = gone.contains(n) || matches!(s, S::Label(_) | S::Goto(_) | S::Case(_) | S::Default) || !bodies(s).is_empty();
                    walk(v, &mut |e| changed |= matches!(e, E::Id(x) if gone.contains(x)));
                    left = left.checked_sub(count(&b[j..=j], n))?;
                    // (its own store comes after what it reads)
                    if changed && !matches!(s, S::Expr(_)) || (stores || changed) && left > 0 || gone.contains(n) {
                        return None;
                    }
                    j += 1;
                }
                Some((n.clone(), cast(cx.vars[n].clone(), (**v).clone()), j))
            })();
            if let Some((n, v, end)) = found.filter(|f| f.2 > k + 1) {
                let mut some: Vec<S> = b.drain(k + 1..end).collect();
                map_body(&mut some, &mut |e| subst(e, &n, &v));
                b.splice(k..=k, some);
                any = true;
                continue;
            }
            k += 1;
        }
        any
    }
    go(body, cx, keep, &count, &whole)
}

/// `v = t[i].x; r[i].x = v + (t[j].x - v) * f;`: a value read from memory for the next statement alone, read there again.
pub fn reads_in_place(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    fn go(b: &mut Vec<S>, total: &BTreeMap<String, usize>, cx: &Cx, keep: &Names) -> bool {
        let mut any = false;
        for s in b.iter_mut() {
            for b in bodies_mut(s) {
                any |= go(b, total, cx, keep);
            }
        }
        for k in (1..b.len()).rev() {
            let (S::Expr(E::Asg("=", x, v)), S::Expr(to)) = (&b[k - 1], &b[k]) else { continue };
            let E::Id(x) = &**x else { continue };
            let (mut seen, mut calls) = (0, false);
            walk(to, &mut |e| {
                seen += matches!(e, E::Id(n) if n == x) as usize;
                calls |= matches!(e, E::Call(..));
            });
            let set = matches!(to, E::Asg(_, a, _) if **a == E::Id(x.clone()));
            let same = match (cx.vars.get(x), cx.ty(v)) {
                (Some(a), Some(z)) => a.dims.is_empty() && cx.unit.record(a).is_none() && cx.unit.plain(a) == cx.unit.plain(&z),
                _ => false,
            };
            let asked = cx.unit.globals.values().any(|t| t.quals.contains("volatile") && t.dims.is_empty()) && {
                let mut y = false;
                walk(v, &mut |e| y |= matches!(e, E::Id(n) if cx.name_type(n).map_or(false, |t| t.quals.contains("volatile"))));
                y
            };
            if seen == 0 || calls || set || !same || asked || !pure(v) || !cx.loads(v) || keep.contains(x) || cx.func_params.contains(x) || total.get(x) != Some(&(seen + 1)) {
                continue;
            }
            let (x, v) = (x.clone(), (**v).clone());
            if let S::Expr(e) = &mut b[k] {
                *e = subst(std::mem::replace(e, num(0)), &x, &v);
            }
            b.remove(k - 1);
            any = true;
        }
        any
    }
    let mut total: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| if let E::Id(n) = e { *total.entry(n.clone()).or_default() += 1 });
    go(body, &total, cx, keep)
}

/// What a search leaves around plain reads, taken away: `__typeof__((X) + 0) v = X;` as an `s32` (named in the answer, for the
/// caller to check that `X` is a number) and calls of `static __inline__ s32 __repair_inline(s32 a) { return a; }`.
pub fn plain_source(source: &[char]) -> (Vec<char>, Names) {
    let mut text: String = source.iter().collect();
    let mut names = Names::new();
    let same = "static __inline__ s32 __repair_inline(s32 a) { return a; }";
    if text.contains(same) {
        text = text.replace(same, "").replace("__repair_inline(", "(s32) (");
    }
    // `#define D_80010000_unk14 (((Rec *) D_80010000)->unk14)`: what it stands for
    let defined: Vec<(String, String)> = text.lines().filter_map(|l| l.strip_prefix("#define D_")?.split_once(' ')).filter(|(n, v)| n.chars().all(|c| c.is_alphanumeric() || c == '_') && v.trim().starts_with('(') && v.trim().ends_with(')')).map(|(n, v)| (format!("D_{n}"), v.trim().to_string())).collect();
    for (name, value) in defined {
        let part = |c: Option<char>| c.map_or(false, |c| c.is_alphanumeric() || c == '_');
        text = text.lines().map(|l| {
            let (mut out, mut rest) = (String::new(), l);
            while let Some(at) = rest.find(&name).filter(|_| !l.starts_with('#')) {
                let after = &rest[at + name.len()..];
                let whole = !part(rest[..at].chars().last().or(out.chars().last())) && !part(after.chars().next());
                out.push_str(&rest[..at]);
                out.push_str(if whole { &value } else { &name });
                rest = after;
            }
            out + rest + "\n"
        }).collect();
    }
    while let Some(at) = text.find("__typeof__(") {
        let from = at + "__typeof__".len();
        let mut deep = 0;
        let end = text[from..].char_indices().find_map(|(k, c)| {
            deep += (c == '(') as i32 - (c == ')') as i32;
            (deep == 0).then_some(from + k + 1)
        });
        let Some(end) = end else { break };
        let name: String = text[end..].trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if name.is_empty() {
            break;
        }
        names.insert(name);
        text.replace_range(at..end, "s32");
    }
    (text.chars().collect(), names)
}

/// `a - &b` or `a - t[i]`: the distance between two addresses, no place in memory.
pub fn distance(l: &Lin, cx: &Cx) -> bool {
    l.t.iter().any(|(a, k)| *k == -1 && (matches!(a, E::Un("&", _)) || cx.loads(a)))
}
