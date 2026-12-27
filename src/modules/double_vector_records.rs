//! Rust-only repair: an all-double function's records and frame slots as records of three-double vectors, in one child.
//!
//! ```text
//! { u8 *bp = G; p = bp + i * 0xC8; }                       v10.x = ((Rec *) G)[i].m68.y * a->z - ((Rec *) G)[i].m68.z * a->y;
//! t = p->m70 * a->m10 - p->m78 * a->m8;                    v10.y = ..;
//! sp18 = ..; sp10 = t; sp20 = ..;                    ->    v10.z = ..;
//! p->m18 = (f64) (p->m18 - k * sp10); ..                   ((Rec *) G)[i].m18.x = ((Rec *) G)[i].m18.x - k * v10.x; ..
//! ```
//!
//! m2c sees doubles at offsets: every pointer local gets a partial record of its own, every frame slot is a scalar (with a copy a
//! value, `sp10_1`), and a double zeroed by `sw $zero` twice is two words. Each access is read here as a base and an offset, whatever
//! spells it. The offsets a base has over the whole function, three by three 8 apart, are its vectors:
//! - every element of one array is one record, whichever pointer or index it is reached by, and is written `G[i]` at each use;
//! - a pointer parameter is a vector or a record of them;
//! - the frame's slots are vectors in address order, `sp10_1` the slot it is a value of.
//!
//! What only stands in the way of reading the function so goes with it: a step helper a search made out of statements
//! (`static inline void f_step(..)`) is opened, `do { } while (0)` too, a word parameter nothing reads beside a double (the ABI's padding)
//! is dropped, a register m2c read before setting it is the slot its new value goes to.
//!
//! Children: the records with `component_statement_groups`' first children on them, then the records alone. That family finds the
//! vector statements the scheduler mixed, once the members of a vector say which they are. The records alone rarely score much better, and
//! nothing else in the library made them.
//!
//! On a 939-instruction Nintendo 64 two-record contact solver (SN GCC 2.8.1 `-O2 -mips3 -mfp32`): m2c's draft 28962, no family
//! before it below 26593.
//!
//! Why no rule: the record is made of every access of the function to a base, the offsets computed through casts, partial records and
//! pointer locals.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::{addressed, pure, breaks, writes};
use super::loop_types::{Cx, Lin};
use super::{component_statement_groups, cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 58,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "double_vector_records";
const GROUPED: usize = 4;
type Text = Vec<char>;

/// Where m2c's `sp1A0` is, or a value of it, `sp1A0_2`.
fn slot(name: &str) -> Option<i64> {
    let digits = name.strip_prefix("sp")?;
    let digits = match digits.split_once('_') {
        Some((d, k)) if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) => d,
        Some(_) => return None,
        None => digits,
    };
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c))).then(|| i64::from_str_radix(digits, 16).ok())?
}

/// The body with its blocks and `do { } while (0)` opened.
fn open(body: Vec<S>) -> Vec<S> {
    let mut out = vec![];
    for mut s in body {
        for b in bodies_mut(&mut s) {
            *b = open(std::mem::take(b));
        }
        match s {
            S::Block(b) => out.extend(b),
            S::Do(b, E::Num(0, _)) if !breaks(&b) && !continues(&b) => out.extend(b),
            s => out.push(s),
        }
    }
    out
}

fn continues(body: &[S]) -> bool {
    body.iter().any(|s| matches!(s, S::Continue) || matches!(s, S::If(..) | S::Block(_) | S::Switch(..)) && bodies(s).iter().any(|b| continues(b)))
}

/// `f_step(&a, b);` as the statements of `static inline void f_step(..)`, when it only assigns through its parameters.
fn open_helpers(d: &mut Draft, source: &[char], header: &[char]) {
    let text: String = source.iter().collect();
    let mut helpers: BTreeMap<String, Func> = BTreeMap::new();
    for part in text.split("static inline void ").skip(1) {
        let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if let Some((_, f)) = read_up_to(source, header, &name, 30000) {
            let plain = f.body.iter().all(|s| matches!(s, S::Expr(E::Asg(..))));
            let set = writes(&f.body).0;
            if plain && f.body.len() <= 12 && f.params.iter().all(|p| p.ty.ptr > 0 && !set.contains(&p.name)) {
                helpers.insert(name, f);
            }
        }
    }
    fn go(body: &mut Vec<S>, helpers: &BTreeMap<String, Func>) {
        for mut s in std::mem::take(body) {
            bodies_mut(&mut s).into_iter().for_each(|b| go(b, helpers));
            if let S::Expr(E::Call(f, args)) = &s {
                if let E::Id(f) = &**f {
                    if let Some(h) = helpers.get(f).filter(|h| h.params.len() == args.len() && args.iter().all(|a| matches!(a, E::Id(_)) || matches!(a, E::Un("&", x) if matches!(**x, E::Id(_))))) {
                        let mut b = h.body.clone();
                        // by names of their own first: an argument may be called like another parameter
                        for (k, p) in h.params.iter().enumerate() {
                            map_body(&mut b, &mut |e| subst(e, &p.name, &id(&format!("{}@{k}", p.name))));
                        }
                        for ((k, p), a) in h.params.iter().enumerate().zip(args) {
                            let a = if p.ty.base == "void" || matches!(a, E::Un(..)) { a.clone() } else { cast(p.ty.clone(), a.clone()) };
                            map_body(&mut b, &mut |e| subst(e, &format!("{}@{k}", p.name), &a));
                        }
                        body.extend(b);
                        continue;
                    }
                }
            }
            body.push(s);
        }
    }
    if !helpers.is_empty() {
        go(&mut d.body, &helpers);
    }
}

/// Pointer locals that hold a place in an array written as that place: `p->m` with `p = G + i * 0xC8` as `(G + i * 0xC8)->m`.
struct Known<'a> {
    cx: &'a Cx,
    /// Names nothing sets.
    fixed: BTreeSet<String>,
    jumps: BTreeMap<String, Vec<BTreeMap<String, E>>>,
}

type Env = BTreeMap<String, E>;

impl Known<'_> {
    fn put(&self, e: E, env: &Env) -> E {
        match e {
            E::Id(n) => env.get(&n).cloned().unwrap_or(E::Id(n)),
            E::Asg(op, a, b) if matches!(*a, E::Id(_)) => E::Asg(op, a, Box::new(self.put(*b, env))),
            e => map_kids(e, &mut |k| self.put(k, env)),
        }
    }

    fn holds(&self, e: &E) -> bool {
        let l = self.cx.lin(e);
        let global = |a: &E| matches!(a, E::Un("&", g) if matches!(&**g, E::Id(n) if !self.cx.is_local(n)));
        l.t.iter().any(|(a, k)| *k == 1 && global(a)) && l.t.iter().all(|(a, _)| global(a) || matches!(a, E::Id(n) if self.fixed.contains(n)))
    }

    fn list(&mut self, body: &mut [S], env: &mut Env) {
        for s in body {
            match s {
                S::Expr(e) => {
                    *e = self.put(e.clone(), env);
                    let set = writes(&[S::Expr(e.clone())]).0;
                    env.retain(|n, _| !set.contains(n));
                    if let E::Asg("=", a, v) = e {
                        if let E::Id(n) = &**a {
                            if self.cx.name_type(n).map_or(false, |t| t.ptr > 0 && t.dims.is_empty()) && self.cx.is_local(n) && self.holds(v) {
                                env.insert(n.clone(), (**v).clone());
                            }
                        }
                    }
                }
                S::If(c, a, b) => {
                    *c = self.put(c.clone(), env);
                    let mut other = env.clone();
                    self.list(a, env);
                    self.list(b, &mut other);
                    let gone = |b: &[S]| matches!(b.last(), Some(S::Goto(_) | S::Return(_) | S::Break | S::Continue));
                    if gone(a) {
                        *env = other;
                    } else if !gone(b) {
                        env.retain(|n, e| other.get(n) == Some(e));
                    }
                }
                S::Return(Some(e)) => *e = self.put(e.clone(), env),
                S::Goto(l) => self.jumps.entry(l.clone()).or_default().push(env.clone()),
                S::Label(l) => {
                    for e in self.jumps.remove(l).unwrap_or_default() {
                        env.retain(|n, v| e.get(n) == Some(v));
                    }
                }
                S::Return(None) | S::Break | S::Continue | S::Case(_) | S::Default | S::Decl(_) | S::Raw(_) => {}
                // a loop: what it sets is unknown in it and after it
                s => {
                    let set = writes(std::slice::from_ref(s)).0;
                    env.retain(|n, _| !set.contains(n));
                    let at = env.clone();
                    *s = match std::mem::replace(s, S::Break) {
                        S::While(c, b) => S::While(self.put(c, &at), b),
                        S::Do(b, c) => S::Do(b, self.put(c, &at)),
                        S::Switch(c, b) => S::Switch(self.put(c, &at), b),
                        S::For(a, b, c, x) => S::For(a.map(|e| self.put(e, &at)), b.map(|e| self.put(e, &at)), c.map(|e| self.put(e, &at)), x),
                        s => s,
                    };
                    for b in bodies_mut(s) {
                        self.list(b, &mut at.clone());
                    }
                }
            }
        }
    }
}

fn place_pointers(d: &mut Draft) {
    // a jump back would bring values from below
    let mut seen = BTreeSet::new();
    let mut back = false;
    each(&d.body, &mut |s| match s {
        S::Label(l) => {
            seen.insert(l.clone());
        }
        S::Goto(l) => back |= seen.contains(l),
        _ => {}
    });
    if back {
        return;
    }
    let set = writes(&d.body).0;
    let held = addressed(&d.body);
    let fixed = d.cx.func_params.iter().filter(|p| !set.contains(*p) && !held.contains(*p)).cloned().collect();
    let mut body = std::mem::take(&mut d.body);
    let mut k = Known { cx: &d.cx, fixed, jumps: BTreeMap::new() };
    k.list(&mut body, &mut Env::new());
    d.body = body;
}

/// What an access is made to.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Base {
    /// Elements of a global array, and how far apart they are.
    Array(String, i64),
    Pointer(String),
    /// A global that is one record itself.
    Object(String),
    Frame,
}

struct Reader<'a> {
    cx: &'a Cx,
    params: &'a [String],
    frame: BTreeMap<String, (i64, Ty)>,
    /// The globals m2c knows no type of, whose sums are in bytes.
    bytes: BTreeSet<String>,
}

impl Reader<'_> {
    /// The base, the element's index, the offset in the element and the type of a place in memory.
    fn place(&self, e: &E) -> Option<(Base, Option<E>, i64, Ty)> {
        match e {
            E::Id(n) => {
                let (at, t) = self.frame.get(n)?;
                return t.dims.is_empty().then(|| (Base::Frame, None, *at, t.clone()));
            }
            E::Index(a, k) => {
                if let (E::Id(n), E::Num(k, _)) = (&**a, &**k) {
                    if let Some((at, t)) = self.frame.get(n) {
                        let t = t.inner()?;
                        return Some((Base::Frame, None, at + k * self.cx.unit.size(&t)?, t));
                    }
                }
            }
            E::Un("*", _) | E::Mem(..) => {}
            _ => return None,
        }
        let (l, t) = self.cx.address(e)?;
        let (base, index, at) = self.base(&l)?;
        Some((base, index, at, t))
    }

    fn base(&self, l: &Lin) -> Option<(Base, Option<E>, i64)> {
        let global = |a: &E| matches!(a, E::Un("&", g) if matches!(&**g, E::Id(n) if !self.cx.is_local(n)));
        match &l.t[..] {
            [(E::Id(n), 1)] if self.params.contains(n) && self.cx.name_type(n)?.ptr > 0 => Some((Base::Pointer(n.clone()), None, l.c)),
            [(E::Un("&", s), 1)] => match &**s {
                E::Id(n) if self.frame.contains_key(n) => Some((Base::Frame, None, self.frame[n].0 + l.c)),
                E::Id(n) if !self.cx.is_local(n) && self.bytes.contains(n) => Some((Base::Object(n.clone()), None, l.c)),
                _ => None,
            },
            [a, b] => {
                let (g, i) = if global(&a.0) { (a, b) } else { (b, a) };
                let E::Un("&", n) = &g.0 else { return None };
                let E::Id(n) = &**n else { return None };
                (global(&g.0) && !global(&i.0) && g.1 == 1 && i.1 >= 24 && i.1 % 8 == 0 && (0..i.1).contains(&l.c)).then(|| (Base::Array(n.clone(), i.1), Some(i.0.clone()), l.c))
            }
            _ => None,
        }
    }
}

/// The members of a record: a vector at each of its starts, and what else is read.
#[derive(Default, Debug)]
struct Shape {
    vectors: BTreeSet<i64>,
    others: BTreeMap<i64, Ty>,
}

fn is_double(t: &Ty) -> bool {
    t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "f64" | "double")
}

/// Offsets three by three, 8 apart. `open`: a slot no statement names may be missing from a vector.
fn three_by_three(at: &BTreeSet<i64>, open: bool) -> Option<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    let mut next = 0;
    let mut start: Option<i64> = None;
    for a in at {
        if start.map_or(true, |_| *a >= next) {
            if start.is_some() && !open && *a != next && out.iter().next_back().map_or(false, |s: &i64| (0..3).any(|k| !at.contains(&(s + k * 8)))) {
                return None;
            }
            out.insert(*a);
            start = Some(*a);
            next = a + 24;
        } else if (a - start?) % 8 != 0 {
            return None;
        }
    }
    let whole = out.iter().filter(|s| (0..3).all(|k| at.contains(&(*s + k * 8)))).count();
    (whole == out.len() || open && out.iter().all(|s| (0..3).filter(|k| at.contains(&(s + k * 8))).count() >= 2)).then_some(out)
}

const PARTS: [&str; 3] = ["x", "y", "z"];

/// Two words set to 0 one after the other are one double's; a float stored in the first is the double itself.
fn zeroed_words(body: &mut Vec<S>, r: &Reader) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| zeroed_words(b, r));
    }
    let word = |s: &S| -> Option<(i64, bool)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let (Base::Frame, _, at, t) = r.place(a)? else { return None };
        (t.ptr == 0 && matches!(t.base.as_str(), "s32" | "u32" | "M2C_UNK")).then(|| (at, matches!(**v, E::Num(0, _))))
    };
    let mut k = 0;
    while k < body.len() {
        if let Some((at, zero)) = word(&body[k]) {
            let E::Asg(_, to, v) = (match &body[k] { S::Expr(e) => e.clone(), _ => unreachable!() }) else { unreachable!() };
            if zero {
                if let Some(j) = (k + 1..body.len().min(k + 4)).find(|j| word(&body[*j]) == Some((at + 4, true))) {
                    body.remove(j);
                    body[k] = asg(un("*", cast(Ty::to("f64"), un("&", *to))), E::Flt("0.0".into()));
                }
            } else if r.cx.ty(&v).map_or(false, |t| is_double(&t)) {
                body[k] = asg(un("*", cast(Ty::to("f64"), un("&", *to))), *v);
            }
        }
        k += 1;
    }
}

/// `t = t - a; P = t;` where nothing has set t: m2c lost that the register held P.
fn registers_read_unset(body: &mut [S], doubles: &BTreeSet<String>) {
    fn go(body: &mut [S], doubles: &BTreeSet<String>, set: &mut BTreeSet<String>) {
        for k in 0..body.len() {
            let mut held = None;
            if let S::Expr(E::Asg("=", a, v)) = &body[k] {
                if let E::Id(n) = &**a {
                    if doubles.contains(n) && !set.contains(n) && uses(v, n) {
                        held = body[k + 1..].iter().take(3).find_map(|s| match s {
                            S::Expr(E::Asg("=", p, w)) if **w == **a && !matches!(**p, E::Id(_)) => Some((n.clone(), (**p).clone())),
                            _ => None,
                        });
                    }
                }
            }
            if let Some((n, p)) = held {
                if let S::Expr(E::Asg(_, _, v)) = &mut body[k] {
                    **v = subst((**v).clone(), &n, &p);
                }
            }
            set.extend(own(&body[k]).into_iter().flat_map(|e| writes(&[S::Expr(e.clone())]).0));
            for b in bodies_mut(&mut body[k]) {
                go(b, doubles, set);
            }
        }
    }
    go(body, doubles, &mut BTreeSet::new());
}

/// A double in `$a2:$a3` is `arg3` to m2c, with a word `arg2` before it that nothing reads and a zero put in it: the halves.
fn halved_parameters(d: &mut Draft) {
    let number = |v: &Var| v.name.strip_prefix("arg").and_then(|k| k.parse::<usize>().ok());
    for k in (1..d.func.params.len()).rev() {
        let (word, double) = (&d.func.params[k - 1], &d.func.params[k]);
        let (Some(n), Some(m)) = (number(double), number(word)) else { continue };
        if n % 2 == 0 || m + 1 != n || !is_double(&d.cx.unit.plain(&double.ty)) || is_double(&d.cx.unit.plain(&word.ty)) {
            continue;
        }
        let (word, double) = (word.name.clone(), double.name.clone());
        let mut read = false;
        each_expr(&d.body, &mut |e| read |= matches!(e, E::Id(n) if *n == word));
        if !read {
            d.func.params.remove(k - 1);
            d.body.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(&double) && matches!(**v, E::Num(0, _))));
        }
    }
}

/// `__typeof__(x + 0) t = x;`, a search's way to say a type: the type of what is stored.
/// The globals m2c declares `extern M2C_UNK G;`. Its `i * 0xC8 + &G` is a sum of bytes, as the target adds it, which C would scale by
/// the four bytes of an `M2C_UNK`: the sum is written so.
fn unknown_globals(source: &[char], header: &[char], d: &mut Draft) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for text in [source, header] {
        for l in text.iter().collect::<String>().lines() {
            if let Some(n) = l.trim().strip_prefix("extern M2C_UNK ").and_then(|l| l.strip_suffix(';')) {
                if n.chars().all(|c| c.is_alphanumeric() || c == '_') && !d.cx.is_local(n) {
                    found.insert(n.to_string());
                }
            }
        }
    }
    fn go(e: E, found: &BTreeSet<String>) -> E {
        let unknown = |e: &E| matches!(e, E::Un("&", a) if matches!(&**a, E::Id(n) if found.contains(n)));
        let bytes = |e: E| cast(Ty::to("u8"), e);
        match map_kids(e, &mut |k| go(k, found)) {
            E::Bin("+", a, b) if unknown(&b) && !matches!(*a, E::Num(..)) => E::Bin("+", bytes(*b).into(), a),
            E::Bin("+", a, b) if unknown(&a) && !matches!(*b, E::Num(..)) => E::Bin("+", bytes(*a).into(), b),
            e => e,
        }
    }
    let mut body = std::mem::take(&mut d.body);
    map_body(&mut body, &mut |e| go(e, &found));
    d.body = body;
    found
}

fn plain_types(d: &mut Draft) {
    let wanted: BTreeSet<String> = d.locals.iter().filter(|v| v.ty.base.starts_with("__typeof__")).map(|v| v.name.clone()).collect();
    let mut found: BTreeMap<String, Ty> = BTreeMap::new();
    each_expr(&d.body, &mut |e| {
        if let E::Asg("=", a, v) = e {
            if let (E::Id(n), Some(t)) = (&**a, d.cx.ty(v)) {
                if wanted.contains(n) && (is_double(&t) || t.is_float()) {
                    found.entry(n.clone()).or_insert(t);
                }
            }
        }
    });
    for v in &mut d.locals {
        if let Some(t) = found.get(&v.name) {
            v.ty = t.clone();
            d.cx.vars.insert(v.name.clone(), t.clone());
        }
    }
}

/// Locals that are set and never read, with the values set.
fn drop_unread(d: &mut Draft) {
    let mut read = BTreeSet::new();
    fn go(e: &E, read: &mut BTreeSet<String>) {
        match e {
            E::Asg("=", a, v) if matches!(**a, E::Id(_)) => go(v, read),
            E::Id(n) => {
                read.insert(n.clone());
            }
            e => kids(e).into_iter().for_each(|k| go(k, read)),
        }
    }
    each(&d.body, &mut |s| own(s).into_iter().for_each(|e| go(e, &mut read)));
    let dead: BTreeSet<String> = d.locals.iter().filter(|v| v.storage.is_empty() && v.ty.quals.is_empty() && slot(&v.name).is_none() && !read.contains(&v.name)).map(|v| v.name.clone()).collect();
    fn clear(b: &mut Vec<S>, dead: &BTreeSet<String>) {
        b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if dead.contains(n)) && super::loop_tree::pure(v)));
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| clear(x, dead)));
    }
    clear(&mut d.body, &dead);
}

/// A member of a frame vector: `v10.x`.
fn part_of_slot(e: &E, vectors: &BTreeSet<String>) -> bool {
    matches!(e, E::Mem(a, _, false) if matches!(&**a, E::Id(n) if vectors.contains(n)))
}

fn mentions(s: &S, what: &E) -> bool {
    let mut hit = false;
    own(s).into_iter().for_each(|e| walk(e, &mut |x| hit |= x == what));
    hit
}

/// `v.z = t;` up behind the statement that makes t, when t is read in between: the scheduler sinks a store below what is made with t,
/// and there it would seem to change what the later value was made of.
fn stores_where_made(body: &mut Vec<S>, vectors: &BTreeSet<String>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| stores_where_made(b, vectors));
    }
    for k in 1..body.len() {
        let S::Expr(E::Asg("=", to, v)) = &body[k] else { continue };
        let (to, v) = ((**to).clone(), (**v).clone());
        if !part_of_slot(&to, vectors) || !matches!(v, E::Id(_)) {
            continue;
        }
        let mut at = None;
        let mut read = false;
        for j in (0..k).rev() {
            let S::Expr(E::Asg("=", a, w)) = &body[j] else { break };
            if **a == v {
                at = read.then_some(j + 1);
                break;
            }
            read |= mentions(&body[j], &v);
            if mentions(&body[j], &to) || !super::loop_tree::pure(w) {
                break;
            }
        }
        if let Some(j) = at.filter(|j| *j < k) {
            let s = body.remove(k);
            body.insert(j, s);
        }
    }
}

/// Whether a local the place names is the one assigned.
fn uses_any(place: &E, to: &E) -> bool {
    matches!(to, E::Id(n) if uses(place, n))
}

/// `p->z = v.z; p->x /= t; p->z = v.z / t;`: the member was changed in place like its neighbours, and m2c reads the register it was copied
/// from.
fn copies_changed_in_place(body: &mut [S]) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| copies_changed_in_place(b));
    }
    for k in 0..body.len() {
        let S::Expr(E::Asg("=", a, v)) = &body[k] else { continue };
        let ((E::Mem(owner, _, _), true), (E::Mem(from, _, _), true)) = ((&**a, pure(a)), (&**v, pure(v))) else { continue };
        if owner == from {
            continue;
        }
        let (a, v, owner) = ((**a).clone(), (**v).clone(), (**owner).clone());
        for j in k + 1..body.len() {
            // only the vector's other members change between, and locals
            let S::Expr(E::Asg(_, to, by)) = &body[j] else { break };
            // `t = v.z / d; p->z = t;`
            let through = matches!(&**to, E::Id(_)) && matches!(body.get(j + 1), Some(S::Expr(E::Asg("=", next, t))) if **next == a && t == to);
            let member = matches!(&**to, E::Mem(o, _, _) if **o == owner);
            if !pure(by) || !member && !matches!(&**to, E::Id(_)) || uses_any(&a, to) || uses_any(&v, to) {
                break;
            }
            if **to == a || through {
                if let S::Expr(E::Asg(_, _, by)) = &mut body[j] {
                    **by = swapped((**by).clone(), &v, &a);
                }
                break;
            }
        }
    }
}

/// `t = a.x; v.x = t + b.x;` beside `v.y = u; v.y = u + b.y;` and the same for z: the first store of x is dead, and the compiler dropped
/// it where it could; written back, the three components say the same.
fn dropped_first_stores(body: &mut Vec<S>, vectors: &BTreeSet<String>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| dropped_first_stores(b, vectors));
    }
    // (member, local) of `v.y = u;`, and of `v.y = u + e;` or of `t = u + e; v.y = t;`
    let set = |body: &[S], k: usize| -> Option<(String, String, E)> {
        let S::Expr(E::Asg("=", to, v)) = &body[k] else { return None };
        let E::Mem(o, m, false) = &**to else { return None };
        part_of_slot(to, vectors).then(|| (show(o), m.clone(), (**v).clone()))
    };
    let sum = |body: &[S], k: usize, v: &E| -> Option<(&'static str, String)> {
        let made = match v {
            E::Id(n) => body[..k].iter().rev().find_map(|s| match s {
                S::Expr(E::Asg("=", a, w)) if matches!(&**a, E::Id(m) if m == n) => Some((**w).clone()),
                _ => None,
            })?,
            v => v.clone(),
        };
        let E::Bin(op @ ("+" | "-"), a, _) = made else { return None };
        let E::Id(n) = *a else { return None };
        Some((op, n))
    };
    let mut k = 0;
    while k < body.len() {
        let found = (|| {
            let (o, m, v) = set(body, k)?;
            let (op, t) = sum(body, k, &v)?;
            let first = |m: &str, n: &str| body[..k.max(1)].iter().any(|s| *s == asg(E::Mem(id(&o).into(), m.into(), false), id(n)));
            if first(&m, &t) {
                return None;
            }
            // the other two have both stores
            let near = k.saturating_sub(12)..body.len().min(k + 12);
            let both = PARTS.iter().filter(|x| **x != m).all(|x| {
                near.clone().any(|j| set(body, j).map_or(false, |(a, b, w)| a == o && b == *x && sum(body, j, &w).map_or(false, |(q, u)| {
                    q == op && body[..j].iter().any(|s| *s == asg(E::Mem(id(&o).into(), x.to_string(), false), id(&u)))
                })))
            });
            let at = body[..k].iter().rposition(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&t)))?;
            let to = E::Mem(id(&o).into(), m, false);
            (both && body[at..k].iter().all(|s| matches!(s, S::Expr(_)) && !mentions(s, &to))).then(|| (at + 1, asg(to, id(&t))))
        })();
        if let Some((at, s)) = found {
            body.insert(at, s);
            k += 1;
        }
        k += 1;
    }
}

/// `v = a; v = b; k = f(dot(a, a) * c + dot(b, b) * c)`: what is made of a vector's first values only is a local of its own, set
/// before the vector's next values.
fn products_before_overwrite(body: &mut Vec<S>, vectors: &BTreeSet<String>, fresh: &mut dyn FnMut() -> String) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| products_before_overwrite(b, vectors, fresh));
    }
    let store = |s: &S| -> Option<(E, String)> {
        let S::Expr(E::Asg("=", to, v)) = s else { return None };
        match &**v {
            E::Id(n) if part_of_slot(to, vectors) => Some(((**to).clone(), n.clone())),
            _ => None,
        }
    };
    let mut k = 0;
    while k < body.len() {
        // the locals whose member has another value by now, and where it lost theirs
        let mut old: BTreeMap<String, usize> = BTreeMap::new();
        let mut held: Vec<(E, String)> = vec![];
        for (j, s) in body[..k].iter().enumerate() {
            if let S::Expr(E::Asg(_, to, _)) = s {
                if let Some(i) = held.iter().position(|h| h.0 == **to) {
                    old.entry(held.remove(i).1).or_insert(j);
                }
                if let Some(h) = store(s) {
                    held.push(h);
                }
                if let E::Id(n) = &**to {
                    old.remove(n);
                }
            } else {
                old.clear();
                held.clear();
            }
        }
        let made = match &body[k] {
            S::Expr(E::Asg("=", _, v)) if old.len() >= 3 => first_values(v, &old),
            _ => None,
        };
        if let Some(e) = made {
            let mut names: Vec<usize> = vec![];
            walk(&e, &mut |x| if let E::Id(n) = x { names.extend(old.get(n).copied()) });
            let at = *names.iter().min().unwrap();
            let own = fresh();
            if let S::Expr(E::Asg(_, _, v)) = &mut body[k] {
                **v = swapped((**v).clone(), &e, &id(&own));
            }
            body.insert(at, asg(id(&own), e));
            continue;
        }
        k += 1;
    }
}

fn swapped(e: E, what: &E, by: &E) -> E {
    if e == *what { by.clone() } else { map_kids(e, &mut |k| swapped(k, what, by)) }
}

/// The largest part of `e` made of the overwritten values and of what nothing changes, three of them at least.
fn first_values(e: &E, old: &BTreeMap<String, usize>) -> Option<E> {
    fn only(e: &E, old: &BTreeMap<String, usize>) -> bool {
        match e {
            E::Id(n) => old.contains_key(n) || n.starts_with("D_"),
            E::Num(..) | E::Flt(_) => true,
            E::Bin(..) | E::Un("-", _) | E::Cast(..) => kids(e).into_iter().all(|k| only(k, old)),
            _ => false,
        }
    }
    if only(e, old) {
        let mut names = BTreeSet::new();
        walk(e, &mut |x| if let E::Id(n) = x { if old.contains_key(n) { names.insert(n.clone()); } });
        return (names.len() >= 3).then(|| e.clone());
    }
    kids(e).into_iter().find_map(|k| first_values(k, old))
}

/// The locals that hold one number for several statements, `k` of `v.x = k * n.x; v.y = k * n.y; ..`: made of no vector, of a whole
/// one, or of three components. They stay locals, where a component's value goes back into its statement.
fn scalars(body: &[S], doubles: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut components: BTreeSet<String> = BTreeSet::new();
    let mut reads: BTreeMap<String, usize> = BTreeMap::new();
    each(body, &mut |s| {
        let mut here = BTreeSet::new();
        for e in own(s) {
            let set = if let E::Asg("=", a, v) = e { if let E::Id(n) = &**a { Some((n, &**v)) } else { None } } else { None };
            walk(set.map_or(e, |s| s.1), &mut |x| if let E::Id(n) = x { here.insert(n.clone()); });
            let Some((n, v)) = set.filter(|s| doubles.contains(s.0)) else { continue };
            let mut parts: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
            let mut of = BTreeSet::new();
            walk(v, &mut |x| match x {
                E::Mem(o, m, _) if PARTS.contains(&m.as_str()) => {
                    parts.entry(show(o)).or_default().insert(m);
                }
                E::Id(m) if components.contains(m) => {
                    of.insert(m.clone());
                }
                _ => {}
            });
            if parts.values().any(|p| p.len() == 3) || of.len() > 2 || parts.is_empty() && of.is_empty() {
                if !matches!(v, E::Id(_) | E::Num(..) | E::Flt(_)) {
                    out.insert(n.clone());
                }
            } else {
                components.insert(n.clone());
            }
        }
        here.into_iter().for_each(|n| *reads.entry(n).or_default() += 1);
    });
    out.retain(|n| !components.contains(n) && reads.get(n).map_or(false, |k| *k > 1));
    out
}

fn records(source: &[char], header: &[char], name: &str) -> Option<(Text, BTreeSet<String>)> {
    let mut d = load_up_to(source, header, name, 30000)?;
    if !d.locals.iter().chain(&d.func.params).any(|v| d.cx.unit.plain(&v.ty).base == "f64") {
        return None;
    }
    open_helpers(&mut d, source, header);
    d.body = open(std::mem::take(&mut d.body));
    halved_parameters(&mut d);
    plain_types(&mut d);
    let bytes = unknown_globals(source, header, &mut d);
    place_pointers(&mut d);
    drop_unread(&mut d);

    let frame: BTreeMap<String, (i64, Ty)> = d.locals.iter().filter_map(|v| Some((v.name.clone(), (slot(&v.name)?, d.cx.unit.plain(&v.ty))))).collect();
    let set = writes(&d.body).0;
    let params: Vec<String> = d.cx.func_params.iter().filter(|p| !set.contains(*p)).cloned().collect();
    let mut body = std::mem::take(&mut d.body);
    let r = Reader { cx: &d.cx, params: &params, frame: frame.clone(), bytes };
    zeroed_words(&mut body, &r);
    // an offset past the product's step: the product was not in bytes
    let mut past = false;
    each_expr(&body, &mut |e| if matches!(e, E::Un("*", _)) {
        if let Some((l, _)) = r.cx.address(e) {
            past |= match &l.t[..] {
                [a, b] => [(a, b), (b, a)].iter().any(|(g, i)| matches!(&g.0, E::Un("&", n) if matches!(&**n, E::Id(n) if r.bytes.contains(n))) && !(0..i.1.max(1)).contains(&l.c)),
                _ => false,
            };
        }
    });
    if past {
        return None;
    }

    // every offset of every base
    let mut doubles: BTreeMap<Base, BTreeSet<i64>> = BTreeMap::new();
    let mut others: BTreeMap<Base, BTreeMap<i64, Ty>> = BTreeMap::new();
    let mut odd: BTreeSet<Base> = BTreeSet::new();
    fn accesses(e: &E, r: &Reader, f: &mut dyn FnMut(Base, i64, Ty)) {
        // a slot's address reads nothing
        if matches!(e, E::Un("&", a) if matches!(&**a, E::Id(n) if r.frame.contains_key(n))) {
            return;
        }
        if let Some((b, _, at, t)) = r.place(e) {
            let frame = b == Base::Frame;
            f(b, at, t);
            // what an index or a pointer in it reads
            if !frame {
                kids(e).into_iter().for_each(|k| if !matches!(k, E::Id(_)) { accesses(k, r, f) });
            }
            return;
        }
        kids(e).into_iter().for_each(|k| accesses(k, r, f));
    }
    each(&body, &mut |s| {
        for e in own(s) {
            accesses(e, &r, &mut |b, at, t| {
                if is_double(&t) {
                    doubles.entry(b).or_default().insert(at);
                } else if others.entry(b.clone()).or_default().insert(at, t.clone()).map_or(false, |o| o != t) {
                    odd.insert(b);
                }
            });
        }
    });
    // a slot by its name alone: the start of an array passed on, or a double declared and never read
    for (at, t) in frame.values() {
        if is_double(t) || t.inner().map_or(false, |t| is_double(&t)) {
            doubles.entry(Base::Frame).or_default().insert(*at);
        }
    }
    let mut shapes: BTreeMap<Base, Shape> = BTreeMap::new();
    for (b, at) in &doubles {
        if odd.contains(b) {
            continue;
        }
        let others = others.get(b).cloned().unwrap_or_default();
        let Some(vectors) = three_by_three(at, *b == Base::Frame) else { continue };
        let clash = others.keys().any(|o| vectors.iter().any(|v| (*v..v + 24).contains(o)));
        let past = matches!(b, Base::Array(_, size) if vectors.iter().any(|v| v + 24 > *size));
        if !past && (!clash || *b == Base::Frame) {
            shapes.insert(b.clone(), Shape { vectors, others });
        }
    }
    // the words of a zeroed double left over in a frame vector: a half that is no double
    if let Some(f) = shapes.get(&Base::Frame) {
        if f.others.keys().any(|o| f.vectors.iter().any(|v| (*v..v + 24).contains(o))) {
            shapes.remove(&Base::Frame);
        }
    }
    if shapes.is_empty() || shapes.values().map(|s| s.vectors.len()).sum::<usize>() < 3 {
        return None;
    }

    let taken: BTreeSet<String> = lex(source)?.into_iter().chain(lex(header)?).filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    let free = |stem: &str| std::iter::once(stem.to_string()).chain((2..).map(|k| format!("{stem}_{k}"))).find(|n| !taken.contains(n)).unwrap();
    let vector = free("Vec3d");
    let mut above = vec![format!("typedef struct {{ f64 x; f64 y; f64 z; }} {vector};")];
    let mut types: BTreeMap<Base, String> = BTreeMap::new();
    for (b, s) in &shapes {
        let one = s.others.is_empty() && s.vectors.iter().eq([0].iter());
        let size = match b {
            Base::Array(_, size) => Some(*size),
            _ => None,
        };
        if *b == Base::Frame || one && size.map_or(true, |s| s == 24) {
            types.insert(b.clone(), vector.clone());
            continue;
        }
        let stem = match b {
            Base::Array(n, _) | Base::Pointer(n) | Base::Object(n) => n.clone(),
            Base::Frame => unreachable!(),
        };
        let own = free(&format!("Rec_{stem}"));
        let mut text = "typedef struct { ".to_string();
        let mut at = 0;
        let mut fields: Vec<(i64, i64, String)> = s.vectors.iter().map(|v| (*v, 24, format!("{vector} m{v:X};"))).collect();
        for (o, t) in &s.others {
            fields.push((*o, d.cx.unit.size(t)?, format!("{};", t.declare(&format!("m{o:X}")))));
        }
        fields.sort();
        for (o, wide, t) in fields {
            if o < at {
                return None;
            }
            if o > at && (o + 7) / 8 * 8 != (at + 7) / 8 * 8 || o > at && !t.starts_with(&vector) {
                text.push_str(&format!("u8 pad{at:X}[0x{:X}]; ", o - at));
            }
            text.push_str(&t);
            text.push(' ');
            at = o + wide;
        }
        if let Some(size) = size {
            if (at + 7) / 8 * 8 < size {
                text.push_str(&format!("u8 pad{at:X}[0x{:X}]; ", size - at));
            }
        }
        above.push(format!("{text}}} {own};"));
        types.insert(b.clone(), own);
    }
    let slots: BTreeMap<i64, String> = shapes.get(&Base::Frame).map(|s| s.vectors.iter().map(|v| (*v, free(&format!("v{v:X}")))).collect()).unwrap_or_default();

    let member = |b: &Base, index: Option<&E>, at: i64| -> Option<E> {
        let s = shapes.get(b)?;
        let start = s.vectors.range(..=at).next_back().filter(|v| at - *v < 24 && (at - *v) % 8 == 0);
        let whole = types.get(b)? == &vector;
        let owner = match b {
            Base::Frame => id(slots.get(start?)?),
            Base::Pointer(n) => id(n),
            Base::Object(n) => cast(Ty { ptr: 1, ..Ty::of(types.get(b)?) }, un("&", id(n))),
            Base::Array(g, _) => {
                let start = if r.bytes.contains(g) { un("&", id(g)) } else { id(g) };
                E::Index(cast(Ty { ptr: 1, ..Ty::of(types.get(b)?) }, start).into(), index?.clone().into())
            }
        };
        let arrow = matches!(b, Base::Pointer(_) | Base::Object(_));
        let part = |v: &i64| PARTS[((at - v) / 8) as usize].to_string();
        Some(match (b, start) {
            (Base::Frame, Some(v)) => E::Mem(owner.into(), part(v), false),
            (_, Some(v)) if whole => E::Mem(owner.into(), part(v), arrow),
            (_, Some(v)) => E::Mem(E::Mem(owner.into(), format!("m{v:X}"), arrow).into(), part(v), false),
            (_, None) => {
                s.others.get(&at)?;
                E::Mem(owner.into(), format!("m{at:X}"), arrow)
            }
        })
    };
    let mut lost = false;
    fn go(e: E, r: &Reader, member: &dyn Fn(&Base, Option<&E>, i64) -> Option<E>, slots: &BTreeMap<i64, String>, lost: &mut bool) -> E {
        if let Some((b, index, at, _)) = r.place(&e) {
            let index = index.map(|i| go(i, r, member, slots, lost));
            if let Some(m) = member(&b, index.as_ref(), at) {
                return m;
            }
        }
        // `&sp28`, or the array by its name
        let named = match &e {
            E::Un("&", a) => match &**a {
                E::Id(n) => r.frame.get(n),
                a => {
                    if let Some((Base::Frame, _, at, _)) = r.place(a) {
                        if let Some(m) = member(&Base::Frame, None, at) {
                            return if slots.contains_key(&at) { un("&", id(&slots[&at])) } else { un("&", m) };
                        }
                    }
                    None
                }
            },
            E::Id(n) => r.frame.get(n).filter(|(_, t)| !t.dims.is_empty()),
            _ => None,
        };
        if let Some((at, _)) = named {
            if let Some(v) = slots.get(at) {
                return un("&", id(v));
            }
            if let Some(m) = member(&Base::Frame, None, *at) {
                return un("&", m);
            }
        }
        // `(f64)` of what is a double already
        if let E::Cast(t, a) = &e {
            if is_double(t) && r.cx.ty(a).map_or(false, |t| is_double(&t)) {
                return go((**a).clone(), r, member, slots, lost);
            }
        }
        map_kids(e, &mut |k| go(k, r, member, slots, lost))
    }
    map_body(&mut body, &mut |e| go(e, &r, &member, &slots, &mut lost));
    each_expr(&body, &mut |e| lost |= matches!(e, E::Id(n) if frame.get(n).map_or(false, |(at, _)| slots.keys().any(|v| (*v..v + 24).contains(at)))));
    if lost {
        return None;
    }
    // m2c's own copies of a slot, `sp10_1 = t; .. sp10 = t`, are stores to it still
    let floats: BTreeSet<String> = d.locals.iter().filter(|v| is_double(&d.cx.unit.plain(&v.ty)) && !frame.contains_key(&v.name)).map(|v| v.name.clone()).collect();
    registers_read_unset(&mut body, &floats);
    let vectors: BTreeSet<String> = slots.values().cloned().collect();
    stores_where_made(&mut body, &vectors);
    copies_changed_in_place(&mut body);
    dropped_first_stores(&mut body, &vectors);
    let mut made = vec![];
    products_before_overwrite(&mut body, &vectors, &mut || {
        let n = (1..).map(|k| format!("made{k}")).find(|n| !taken.contains(n) && !made.contains(n)).unwrap();
        made.push(n.clone());
        n
    });
    let mut every = floats.clone();
    every.extend(made.iter().cloned());
    let kept = scalars(&body, &every);

    let mut declared = vec![];
    for v in slots.values() {
        declared.push(Var { ty: Ty::of(&vector), name: v.clone(), init: None, storage: String::new() });
    }
    declared.extend(made.iter().map(|n| Var { ty: Ty::of("f64"), name: n.clone(), init: None, storage: String::new() }));
    declared.extend(std::mem::take(&mut d.locals));
    d.locals = declared;
    for p in &mut d.func.params {
        if let Some(t) = types.get(&Base::Pointer(p.name.clone())) {
            p.ty = Ty::to(t);
        }
    }
    d.body = body;
    d.above.extend(above);
    Some((render(source, &d), kept))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let of = |t: &[char]| t.iter().collect::<String>();
    if !of(source).contains("f64") {
        return vec![];
    }
    let Some((typed, kept)) = records(source, header, &of(name)) else { return vec![] };
    let mut out: Vec<(Text, Text)> = component_statement_groups::keeping(&typed, name, header, &kept).into_iter().take(GROUPED).map(|(_, t)| (cs(FAMILY), t)).collect();
    out.push((cs(FAMILY), typed));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "double_vector_records.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef signed int s32;\ntypedef unsigned char u8;\ntypedef double f64;\ntypedef s32 M2C_UNK;\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr) ((u8 *) (expr) + (offset)))\nextern u8 G[];\nextern f64 D_1;\nvoid use(s32, f64 *);\n";

    fn children(above: &str, params: &str, body: &str) -> Vec<String> {
        let text = |t: &str| t.chars().collect::<Text>();
        let source = format!("{HEAD}{above}void f({params}) {{\n{body}\n}}\n");
        variants(&text(&source), &text("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").replace("((Rec_G *) G)", "R")).collect()
    }

    #[test]
    fn every_access_of_an_array_is_one_record_s() {
        let body = "f64 t; void *p; void *q;\n{ u8 *bp = G; p = bp + i * 0x38; }\nt = M2C_FIELD(p, f64 *, 0) * k; M2C_FIELD(p, f64 *, 0x18) = t; M2C_FIELD(p, f64 *, 0x20) = M2C_FIELD(p, f64 *, 8) * k; M2C_FIELD(p, f64 *, 0x28) = M2C_FIELD(p, f64 *, 0x10) * k; { u8 *bp = G; q = bp + j * 0x38; } M2C_FIELD(q, f64 *, 0) = M2C_FIELD(n, f64 *, 0); M2C_FIELD(q, f64 *, 8) = M2C_FIELD(n, f64 *, 8); M2C_FIELD(q, f64 *, 0x10) = M2C_FIELD(n, f64 *, 0x10); M2C_FIELD(q, s32 *, 0x30) = 1;";
        let found = children("", "s32 i, s32 j, f64 k, void *n", body);
        let last = found.last().unwrap();
        assert!(last.contains("typedef struct { Vec3d m0; Vec3d m18; s32 m30; } Rec_G;"), "{last}");
        assert!(last.contains("Vec3d *n)") && last.contains("R[j].m0.x = n->x;") && last.contains("R[j].m30 = 1;"), "{last}");
        assert!(found[0].contains("R[i].m18.x = R[i].m0.x * k; R[i].m18.y = R[i].m0.y * k; R[i].m18.z = R[i].m0.z * k;"), "{}", found[0]);
    }

    #[test]
    fn frame_slots_are_vectors_in_address_order() {
        let body = "f64 sp10; f64 sp18; f64 sp20; s32 sp28[2]; f64 sp30; f64 sp38; f64 s;\nsp10 = M2C_FIELD(n, f64 *, 0); sp18 = M2C_FIELD(n, f64 *, 8); sp20 = M2C_FIELD(n, f64 *, 0x10); sp28[0] = 0; sp28[1] = 0; s = k * D_1; sp30 = sp18 * s; sp38 = sp20 * s; use(1, &sp10); use(2, (f64 *) sp28);";
        let found = children("", "f64 k, void *n", body);
        let last = found.last().unwrap();
        assert!(last.contains("Vec3d v10; Vec3d v28;") && last.contains("v28.x = 0.0;") && last.contains("v28.y = v10.y * s;"), "{last}");
        assert!(last.contains("use(1, &v10); use(2, (f64 *) &v28);"), "{last}");
    }

    #[test]
    fn offsets_that_are_no_vectors_stay() {
        // two doubles and a word
        assert!(children("", "void *n", "M2C_FIELD(n, f64 *, 0) = 1.0; M2C_FIELD(n, f64 *, 8) = 2.0; M2C_FIELD(n, s32 *, 0x10) = 3;").is_empty());
        // a word in the middle of what would be one
        assert!(children("", "void *n", "f64 sp10; f64 sp18; f64 sp20; f64 sp28; sp10 = 1.0; sp18 = 2.0; sp20 = 3.0; sp28 = 4.0; M2C_FIELD(n, f64 *, 0) = sp10; M2C_FIELD(n, s32 *, 8) = 1; M2C_FIELD(n, f64 *, 0x10) = sp18;").is_empty());
    }

    #[test]
    fn a_sum_with_a_global_of_unknown_type_is_in_bytes() {
        let above = "extern M2C_UNK T;\nextern M2C_UNK O;\n";
        let body = "f64 t; void *p; void *q;\np = (i * 0x38) + &T;\nt = M2C_FIELD(p, f64 *, 0) * k; M2C_FIELD(p, f64 *, 0x18) = t; M2C_FIELD(p, f64 *, 0x20) = M2C_FIELD(p, f64 *, 8) * k; M2C_FIELD(p, f64 *, 0x28) = M2C_FIELD(p, f64 *, 0x10) * k; M2C_FIELD(&O, f64 *, 0x18) = M2C_FIELD(p, f64 *, 0); M2C_FIELD(&O, f64 *, 0x20) = M2C_FIELD(p, f64 *, 8); M2C_FIELD(&O, f64 *, 0x28) = M2C_FIELD(p, f64 *, 0x10);";
        let found = children(above, "s32 i, f64 k", body);
        let last = found.last().unwrap();
        assert!(last.contains("typedef struct { Vec3d m0; Vec3d m18; u8 pad30[0x8]; } Rec_T;"), "{last}");
        assert!(last.contains("((Rec_T *) &T)[i].m18.y = ((Rec_T *) &T)[i].m0.y * k;") && last.contains("((Rec_O *) &O)->m18.x = ((Rec_T *) &T)[i].m0.x;"), "{last}");
        // offsets past the product: it was no count of bytes
        assert!(children(above, "s32 i, f64 k", &body.replace("i * 0x38", "i * 0x20")).is_empty());
    }

    #[test]
    fn a_vector_m2c_declares_as_words_is_one() {
        let body = "s32 sp10; s32 sp14; f64 sp18; s32 sp20; s32 sp24;\nif (k < 0.0) { sp10 = 0; sp14 = 0; sp18 = k; sp20 = 0; sp24 = 0; use(1, &sp10); return; }\nsp10 = -M2C_FIELD(n, f64 *, 0); sp18 = M2C_FIELD(n, f64 *, 8); sp20 = -M2C_FIELD(n, f64 *, 0x10); use(2, &sp10); M2C_FIELD(n, f64 *, 0x18) = k; M2C_FIELD(n, f64 *, 0x20) = k; M2C_FIELD(n, f64 *, 0x28) = k;";
        let found = children("", "f64 k, void *n", body);
        let last = found.last().unwrap();
        assert!(last.contains("v10.x = 0.0; v10.y = k; v10.z = 0.0; use(1, &v10);") && last.contains("v10.x = -n->m0.x; v10.y = n->m0.y; v10.z = -n->m0.z; use(2, &v10);"), "{last}");
    }

    #[test]
    fn a_copied_vector_is_divided_in_place() {
        let body = "f64 t; f64 sp10; f64 sp18; f64 sp20;\nsp10 = M2C_FIELD(n, f64 *, 0); sp18 = M2C_FIELD(n, f64 *, 8); sp20 = M2C_FIELD(n, f64 *, 0x10); use(1, &sp10); M2C_FIELD(n, f64 *, 0) = sp10; M2C_FIELD(n, f64 *, 0x10) = sp20; M2C_FIELD(n, f64 *, 8) = sp18; M2C_FIELD(n, f64 *, 0) = M2C_FIELD(n, f64 *, 0) / k; t = sp20 / k; M2C_FIELD(n, f64 *, 0x10) = t; M2C_FIELD(n, f64 *, 8) = M2C_FIELD(n, f64 *, 8) / k; M2C_FIELD(m, f64 *, 0) = k; M2C_FIELD(m, f64 *, 8) = k; M2C_FIELD(m, f64 *, 0x10) = k;";
        let found = children("", "f64 k, void *n, void *m", body);
        assert!(found[0].contains("n->x = v10.x; n->y = v10.y; n->z = v10.z; n->x /= k; n->y /= k; n->z /= k;"), "{}", found[0]);
    }

    #[test]
    fn a_shared_factor_stays_a_local() {
        let body = "f64 sp10; f64 sp18; f64 sp20; f64 s;\ns = M2C_FIELD(n, f64 *, 0) * M2C_FIELD(m, f64 *, 0) + M2C_FIELD(n, f64 *, 8) * M2C_FIELD(m, f64 *, 8) + M2C_FIELD(n, f64 *, 0x10) * M2C_FIELD(m, f64 *, 0x10); sp18 = s * M2C_FIELD(n, f64 *, 8); sp10 = s * M2C_FIELD(n, f64 *, 0); sp20 = s * M2C_FIELD(n, f64 *, 0x10); use(1, &sp10);";
        let found = children("", "void *n, void *m", body);
        assert!(found[0].contains("s = n->x * m->x + n->y * m->y + n->z * m->z; v10.x = s * n->x; v10.y = s * n->y; v10.z = s * n->z;"), "{}", found[0]);
    }

    #[test]
    fn a_product_of_a_vector_s_first_values_is_made_before_the_second() {
        let body = "f64 sp10; f64 sp18; f64 sp20; f64 a; f64 b; f64 c; f64 s;\na = M2C_FIELD(n, f64 *, 0) * k; sp10 = a; b = M2C_FIELD(n, f64 *, 8) * k; sp18 = b; c = M2C_FIELD(n, f64 *, 0x10) * k; sp20 = c; sp10 = M2C_FIELD(m, f64 *, 0); sp18 = M2C_FIELD(m, f64 *, 8); sp20 = M2C_FIELD(m, f64 *, 0x10); s = (a * a + b * b + c * c) * D_1 + sp10; M2C_FIELD(n, f64 *, 0) = s; use(1, &sp10);";
        let found = children("", "void *n, void *m, f64 k", body);
        assert!(found[0].contains("v10.z = n->z * k; made1 = (v10.x * v10.x + v10.y * v10.y + v10.z * v10.z) * D_1; v10.x = m->x;"), "{}", found[0]);
    }

    #[test]
    fn the_halves_of_a_double_parameter_are_no_parameter() {
        let body = "f64 sp10; f64 sp18; f64 sp20;\narg3 = 0; sp10 = M2C_FIELD(n, f64 *, 0) * arg3; sp18 = M2C_FIELD(n, f64 *, 8) * arg3; sp20 = M2C_FIELD(n, f64 *, 0x10) * arg3; use(arg0, &sp10); M2C_FIELD(n, f64 *, 0) = sp10;";
        let found = children("", "s32 arg0, M2C_UNK arg2, f64 arg3, void *n", body);
        assert!(found.iter().all(|f| f.contains("void f(s32 arg0, f64 arg3, Vec3d *n)") && !f.contains("arg3 = 0")), "{found:?}");
        // one that is read is one
        let found = children("", "s32 arg0, M2C_UNK arg2, f64 arg3, void *n", &format!("{body} use(arg2, &sp10);"));
        assert!(found.iter().all(|f| f.contains("M2C_UNK arg2")), "{found:?}");
    }
}
