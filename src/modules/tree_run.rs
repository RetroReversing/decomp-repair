//! Runs a `c_tree` function on made-up memories, to tell whether a rewrite of it still does the same: the calls it makes
//! (arguments, and a digest of memory at each), what it returns and what it leaves in memory. Calls answer and change
//! globals by their number, so a value read before a call and one read after it differ. For `typed_record_loops`.
use super::c_tree::*;
use super::loop_types::*;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum V {
    I(i64),
    F(f64),
    /// A record's bytes.
    B(Vec<u8>),
}

#[derive(Debug, PartialEq, Clone)]
pub struct Trace {
    calls: Vec<(u64, Vec<u64>, u64)>,
    pub end: Option<(Option<u64>, u64)>,
    /// How many steps it took.
    pub steps: usize,
}

fn mix(a: u64, b: u64) -> u64 {
    let mut x = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
fn text(s: &str) -> u64 {
    s.bytes().fold(7, |h, b| mix(h, b as u64))
}

enum Flow {
    On,
    Break,
    Continue,
    Return(Option<u64>),
    Goto(String),
}

/// `Err(true)`: out of steps. `Err(false)`: something the interpreter doesn't do.
type R<T> = Result<T, bool>;

struct Run<'a> {
    cx: &'a Cx,
    addresses: &'a dyn Fn(&str) -> i64,
    seed: u64,
    /// Memory of small numbers only.
    calm: bool,
    memory: HashMap<u32, u8>,
    digest: u64,
    vars: HashMap<String, V>,
    types: HashMap<*const E, Option<Ty>>,
    shared: &'a [i64],
    in_memory: &'a dyn Fn(&str) -> bool,
    calls: Vec<(u64, Vec<u64>, u64)>,
    left: usize,
}

enum Place {
    Var(String),
    At(u32),
}

fn fit(v: i64, t: &Ty) -> i64 {
    if t.ptr > 0 || !t.dims.is_empty() {
        return v as i32 as i64;
    }
    match t.base.as_str() {
        "s8" => v as i8 as i64,
        "u8" => v as u8 as i64,
        "s16" => v as i16 as i64,
        "u16" => v as u16 as i64,
        "s64" | "u64" => v,
        _ => v as i32 as i64,
    }
}

impl<'a> Run<'a> {
    fn ty(&mut self, e: &E) -> R<Ty> {
        let cx = self.cx;
        self.types.entry(e as *const E).or_insert_with(|| cx.ty(e)).clone().ok_or_else(|| false)
    }

    /// What memory holds before anything is written: mostly small numbers, some addresses.
    fn fresh(&self, at: u32) -> u8 {
        let h = mix(self.seed, (at >> 2) as u64);
        let small = |n: u64| (h >> 8 >> (n * 8)) as u32 % 4;
        let word: u32 = match h % if self.calm { 5 } else { 8 } {
            0 | 1 | 2 => small(0) + (h >> 60) as u32 % 3,
            3 => small(0) << 16 | small(1),
            4 => small(0) << 24 | small(1) << 16 | small(2) << 8 | small(3),
            5 => u32::MAX,
            6 => 0x3F80_0000 + small(0) * 0x40_0000,
            _ => 0x5000_0000 + (h >> 20) as u32 % 0x1000 * 0x1000,
        };
        word.to_be_bytes()[(at & 3) as usize]
    }
    fn get(&self, at: u32) -> u8 {
        self.memory.get(&at).copied().unwrap_or_else(|| self.fresh(at))
    }
    fn set(&mut self, at: u32, v: u8) {
        let (new, old) = (self.fresh(at), self.get(at));
        let one = |b: u8| if b == new { 0 } else { mix(at as u64, b as u64) };
        self.digest = self.digest.wrapping_sub(one(old)).wrapping_add(one(v));
        self.memory.insert(at, v);
    }
    fn load(&self, at: u32, t: &Ty) -> R<V> {
        if !t.dims.is_empty() {
            return Ok(V::I(at as i32 as i64));
        }
        let z = self.cx.unit.size(t).ok_or_else(|| false)?;
        let bytes: Vec<u8> = (0..z as u32).map(|k| self.get(at.wrapping_add(k))).collect();
        if t.ptr == 0 && self.cx.unit.record(t).is_some() {
            return Ok(V::B(bytes));
        }
        let raw = bytes.iter().fold(0u64, |a, b| a << 8 | *b as u64);
        Ok(match t.base.as_str() {
            _ if t.ptr > 0 => V::I(raw as i32 as i64),
            "f32" => V::F(f32::from_bits(raw as u32) as f64),
            "f64" => V::F(f64::from_bits(raw)),
            _ => V::I(fit(raw as i64, t)),
        })
    }
    fn store(&mut self, at: u32, t: &Ty, v: &V) -> R<()> {
        let z = self.cx.unit.size(t).ok_or_else(|| false)? as usize;
        let bytes = match v {
            V::B(b) if b.len() == z => b.clone(),
            V::B(_) => return Err(false),
            V::F(f) if z == 4 => (*f as f32).to_bits().to_be_bytes().to_vec(),
            V::F(f) => f.to_bits().to_be_bytes().to_vec(),
            V::I(i) => i.to_be_bytes()[8 - z.min(8)..].to_vec(),
        };
        for (k, b) in bytes.into_iter().enumerate() {
            self.set(at.wrapping_add(k as u32), b);
        }
        Ok(())
    }
    /// The value as the type holds it.
    fn convert(&self, v: V, t: &Ty) -> R<V> {
        Ok(match (v, t.is_float()) {
            (V::B(b), _) => V::B(b),
            (V::F(f), true) => V::F(if t.base == "f32" { f as f32 as f64 } else { f }),
            (V::I(i), true) => V::F(if t.base == "f32" { i as f32 as f64 } else { i as f64 }),
            (V::F(f), false) => V::I(fit(f as i64, t)),
            (V::I(i), false) => V::I(fit(i, t)),
        })
    }

    fn place(&mut self, e: &E) -> R<(Place, Ty)> {
        let t = self.ty(e)?;
        Ok(match e {
            E::Id(n) if self.cx.is_local(n) && !(self.in_memory)(n) => (Place::Var(n.clone()), t),
            E::Id(n) => (Place::At((self.addresses)(n) as u32), t),
            E::Un("*", p) => {
                let V::I(a) = self.eval(p)? else { return Err(false) };
                (Place::At(a as u32), t)
            }
            E::Index(a, k) => {
                let (V::I(a), V::I(k)) = (self.eval(a)?, self.eval(k)?) else { return Err(false) };
                let z = self.cx.unit.size(&t).ok_or_else(|| false)?;
                (Place::At((a + k * z) as u32), t)
            }
            E::Mem(a, m, arrow) => {
                let (at, r) = if *arrow {
                    let V::I(v) = self.eval(a)? else { return Err(false) };
                    (v as u32, self.ty(a)?.inner().ok_or_else(|| false)?)
                } else {
                    let (Place::At(v), t) = self.place(a)? else { return Err(false) };
                    (v, t)
                };
                let off = self.cx.unit.record(&r).and_then(|r| r.members.iter().find(|x| x.name == *m)).ok_or_else(|| false)?.at;
                (Place::At(at.wrapping_add(off as u32)), t)
            }
            _ => return Err(false),
        })
    }
    fn read(&mut self, p: &Place, t: &Ty) -> R<V> {
        match p {
            Place::At(a) => self.load(*a, t),
            Place::Var(n) => {
                if let Some(v) = self.vars.get(n) {
                    return Ok(v.clone());
                }
                // never set: the same in both programs
                let h = mix(self.seed ^ 5, text(n));
                self.convert(V::I((h % 4) as i64), t)
            }
        }
    }
    fn write(&mut self, p: &Place, t: &Ty, v: V) -> R<V> {
        let v = self.convert(v, t)?;
        match p {
            Place::At(a) => self.store(*a, t, &v)?,
            Place::Var(n) => {
                self.vars.insert(n.clone(), v.clone());
            }
        }
        Ok(v)
    }

    fn truth(&mut self, e: &E) -> R<bool> {
        Ok(match self.eval(e)? {
            V::I(i) => i != 0,
            V::F(f) => f != 0.0,
            V::B(_) => return Err(false),
        })
    }

    fn eval(&mut self, e: &E) -> R<V> {
        self.left = self.left.checked_sub(1).ok_or(true)?;
        Ok(match e {
            E::Num(v, _) => V::I(*v as i32 as i64),
            // (`0.1f` is the nearest float, as a local that holds it is)
            E::Flt(s) if s.ends_with(['f', 'F']) => V::F(s.trim_end_matches(['f', 'F']).parse::<f32>().map_err(|_| false)? as f64),
            E::Flt(s) => V::F(s.parse().map_err(|_| false)?),
            E::Str(s) => V::I((0x6000_0000 + text(s) % 0x100000 * 64) as i64),
            E::Id(n) if n == "NULL" => V::I(0),
            E::Id(n) => {
                if self.ty(e).map_or(true, |t| t.func.is_some() && t.ptr == 0) {
                    if self.cx.is_local(n) {
                        return Err(false);
                    }
                    return Ok(V::I((0x0100_0000 + text(n) % 0xF00000) as i64));
                }
                let (p, t) = self.place(e)?;
                self.read(&p, &t)?
            }
            E::Un("*", _) | E::Index(..) | E::Mem(..) => {
                let (p, t) = self.place(e)?;
                self.read(&p, &t)?
            }
            E::Un("&", a) => match self.place(a) {
                Ok((Place::At(a), _)) => V::I(a as i32 as i64),
                Err(true) => return Err(true),
                _ if matches!(&**a, E::Id(n) if !self.cx.is_local(n)) => self.eval(a)?,
                _ => return Err(false),
            },
            E::Un("!", a) => V::I(!self.truth(a)? as i64),
            E::Un("-", a) => match self.eval(a)? {
                V::I(i) => V::I(-i as i32 as i64),
                V::F(f) => V::F(-f),
                _ => return Err(false),
            },
            E::Un("~", a) => match self.eval(a)? {
                V::I(i) => V::I(!i),
                _ => return Err(false),
            },
            E::Un(op @ ("++" | "--"), a) | E::Post(op, a) => {
                let (p, t) = self.place(a)?;
                let was = self.read(&p, &t)?;
                let one = if t.is_float() { 1 } else { self.cx.unit_of(a).ok_or_else(|| false)? };
                let by = one * if *op == "++" { 1 } else { -1 };
                let new = match &was {
                    V::I(i) => V::I(i + by),
                    V::F(f) => V::F(f + by as f64),
                    _ => return Err(false),
                };
                let new = self.write(&p, &t, new)?;
                if matches!(e, E::Post(..)) {
                    was
                } else {
                    new
                }
            }
            E::Un(..) => return Err(false),
            E::Bin("&&", a, b) => V::I((self.truth(a)? && self.truth(b)?) as i64),
            E::Bin("||", a, b) => V::I((self.truth(a)? || self.truth(b)?) as i64),
            E::Bin(op, a, b) => {
                let (x, y) = (self.eval(a)?, self.eval(b)?);
                self.binary(op, a, b, x, y)?
            }
            E::Asg("=", a, b) => {
                let v = self.eval(b)?;
                let (p, t) = self.place(a)?;
                self.write(&p, &t, v)?
            }
            E::Asg(op, a, b) => {
                let y = self.eval(b)?;
                let (p, t) = self.place(a)?;
                let x = self.read(&p, &t)?;
                let v = self.binary(&op[..op.len() - 1], a, b, x, y)?;
                self.write(&p, &t, v)?
            }
            E::Tern(c, a, b) => {
                if self.truth(c)? {
                    self.eval(a)?
                } else {
                    self.eval(b)?
                }
            }
            E::Call(f, args) => {
                let who = match &**f {
                    E::Id(n) if !self.cx.is_local(n) => text(n),
                    f => match self.eval(f)? {
                        V::I(i) => i as u64,
                        _ => return Err(false),
                    },
                };
                let mut given = vec![];
                for a in args {
                    given.push(match self.eval(a)? {
                        V::I(i) => i as u32 as u64,
                        V::F(f) => (f as f32).to_bits() as u64 | 1 << 40,
                        V::B(b) => b.iter().fold(3, |h, b| mix(h, *b as u64)),
                    });
                }
                self.calls.push((who, given, self.digest));
                let n = mix(self.seed ^ 77, self.calls.len() as u64);
                // the callee may write any global the function reads
                for (k, at) in self.shared.iter().enumerate() {
                    let h = mix(n, k as u64);
                    if h % 5 == 0 {
                        for b in 0..4 {
                            let v = if b == 3 { (h >> 8) as u8 % 5 } else { 0 };
                            self.set((*at as u32).wrapping_add(b), v);
                        }
                    }
                }
                match self.cx.ty(e) {
                    Some(t) if t.ptr > 0 => V::I(if n % 5 == 0 { 0 } else { 0x4000_0000 + (n >> 8) as i64 % 0x1000 * 0x1000 }),
                    Some(t) if t.is_float() => V::F((n % 7) as f64 - 2.0),
                    _ => V::I((n % 4) as i64 - (n % 32 == 0) as i64),
                }
            }
            E::Cast(t, a) => {
                let v = self.eval(a)?;
                let t = self.cx.unit.plain(t);
                if t.ptr == 0 && t.base == "void" {
                    return Ok(V::I(0));
                }
                self.convert(v, &t)?
            }
            E::SizeOf(t) => V::I(self.cx.unit.size(t).ok_or_else(|| false)?),
            E::Comma(a, b) => {
                self.eval(a)?;
                self.eval(b)?
            }
            E::Init(_) => return Err(false),
        })
    }

    fn binary(&mut self, op: &str, a: &E, b: &E, x: V, y: V) -> R<V> {
        if let (V::I(i), V::I(j)) = (&x, &y) {
            let (i, j) = (*i, *j);
            let (ta, tb) = (self.ty(a)?, self.ty(b)?);
            let address = |t: &Ty| t.ptr > 0 || !t.dims.is_empty();
            let unsigned = |t: &Ty| address(t) || t.base == "u32";
            let u = unsigned(&ta) || unsigned(&tb);
            let (p, q) = (i as u32 as u64, j as u32 as u64);
            if matches!(op, "+" | "-") && (address(&ta) || address(&tb)) {
                if address(&ta) && address(&tb) {
                    return Ok(V::I((i - j) / self.cx.unit_of(a).ok_or_else(|| false)?));
                }
                let (ka, kb) = (if address(&tb) { self.cx.unit_of(b).ok_or_else(|| false)? } else { 1 }, if address(&ta) { self.cx.unit_of(a).ok_or_else(|| false)? } else { 1 });
                let v = if op == "+" { i * ka + j * kb } else { i * ka - j * kb };
                return Ok(V::I(v as i32 as i64));
            }
            let truth = |b: bool| V::I(b as i64);
            return Ok(match op {
                "==" => truth(p == q),
                "!=" => truth(p != q),
                "<" => truth(if u { p < q } else { i < j }),
                ">" => truth(if u { p > q } else { i > j }),
                "<=" => truth(if u { p <= q } else { i <= j }),
                ">=" => truth(if u { p >= q } else { i >= j }),
                _ => V::I(match op {
                    "+" => i.wrapping_add(j),
                    "-" => i.wrapping_sub(j),
                    "*" => i.wrapping_mul(j),
                    "/" | "%" if j == 0 => 0,
                    "/" => if u { (p / q) as i64 } else { i / j },
                    "%" => if u { (p % q) as i64 } else { i % j },
                    "<<" => ((p as u32) << (j & 31)) as i64,
                    ">>" if ta.base == "u32" && ta.ptr == 0 => (p as u32 >> (j & 31)) as i64,
                    ">>" => i >> (j & 31),
                    "&" => i & j,
                    "|" => i | j,
                    "^" => i ^ j,
                    _ => return Err(false),
                } as i32 as i64),
            });
        }
        let f = |v: &V| match v {
            V::I(i) => Ok(*i as f64),
            V::F(f) => Ok(*f),
            V::B(_) => Err(false),
        };
        let (p, q) = (f(&x)?, f(&y)?);
        let single = !matches!((self.ty(a)?.base.as_str(), self.ty(b)?.base.as_str()), ("f64", _) | (_, "f64"));
        let truth = |b: bool| V::I(b as i64);
        let v = match op {
            "==" => return Ok(truth(p == q)),
            "!=" => return Ok(truth(p != q)),
            "<" => return Ok(truth(p < q)),
            ">" => return Ok(truth(p > q)),
            "<=" => return Ok(truth(p <= q)),
            ">=" => return Ok(truth(p >= q)),
            "+" => p + q,
            "-" => p - q,
            "*" => p * q,
            "/" => p / q,
            _ => return Err(false),
        };
        Ok(V::F(if single { v as f32 as f64 } else { v }))
    }

    fn list(&mut self, body: &[S]) -> R<Flow> {
        let mut k = 0;
        while k < body.len() {
            let f = self.one(&body[k])?;
            match f {
                Flow::On => k += 1,
                Flow::Goto(l) => match find(body, &l) {
                    // into this list, or into a statement of it
                    Some(at) => {
                        let f = self.enter(&body[at], &l)?;
                        match f {
                            Flow::On => k = at + 1,
                            Flow::Goto(m) if find(body, &m).is_some() => {
                                // jump again from here
                                k = body.len();
                                let mut next = m;
                                loop {
                                    let Some(at) = find(body, &next) else { return Ok(Flow::Goto(next)) };
                                    self.left = self.left.checked_sub(1).ok_or(true)?;
                                    match self.enter(&body[at], &next)? {
                                        Flow::On => {
                                            k = at + 1;
                                            break;
                                        }
                                        Flow::Goto(m) => next = m,
                                        f => return Ok(f),
                                    }
                                }
                            }
                            f => return Ok(f),
                        }
                    }
                    None => return Ok(Flow::Goto(l)),
                },
                f => return Ok(f),
            }
        }
        Ok(Flow::On)
    }

    /// Goes on from label `l`, which is this statement or inside it.
    fn enter(&mut self, s: &S, l: &str) -> R<Flow> {
        if matches!(s, S::Label(x) if x == l) {
            return Ok(Flow::On);
        }
        let b = bodies(s).into_iter().find(|b| find(b, l).is_some()).ok_or_else(|| false)?;
        let at = find(b, l).ok_or_else(|| false)?;
        let mut f = self.enter(&b[at], l)?;
        if matches!(f, Flow::On) {
            f = self.list(&b[at + 1..])?;
        }
        if let Flow::Goto(m) = &f {
            if find(b, m).is_some() {
                let m = m.clone();
                return self.enter(s, &m);
            }
        }
        match s {
            S::If(..) | S::Block(_) => Ok(f),
            // (a tail another case shares)
            S::Switch(..) => Ok(if matches!(f, Flow::Break) { Flow::On } else { f }),
            S::Loop(_) => match f {
                Flow::On | Flow::Continue => self.one(s),
                Flow::Break => Ok(Flow::On),
                f => Ok(f),
            },
            _ => Err(false),
        }
    }

    fn one(&mut self, s: &S) -> R<Flow> {
        self.left = self.left.checked_sub(1).ok_or(true)?;
        Ok(match s {
            S::Expr(e) => {
                self.eval(e)?;
                Flow::On
            }
            S::Decl(v) => {
                if v.iter().any(|v| v.init.is_some()) {
                    return Err(false);
                }
                Flow::On
            }
            S::If(c, a, b) => {
                if self.truth(c)? {
                    self.list(a)?
                } else {
                    self.list(b)?
                }
            }
            S::Loop(b) => loop {
                match self.list(b)? {
                    Flow::On | Flow::Continue => {}
                    Flow::Break => break Flow::On,
                    f => break f,
                }
                self.left = self.left.checked_sub(1).ok_or(true)?;
            },
            S::While(c, b) => loop {
                if !self.truth(c)? {
                    break Flow::On;
                }
                match self.list(b)? {
                    Flow::On | Flow::Continue => {}
                    Flow::Break => break Flow::On,
                    f => break f,
                }
            },
            S::Do(b, c) => loop {
                match self.list(b)? {
                    Flow::On | Flow::Continue => {}
                    Flow::Break => break Flow::On,
                    f => break f,
                }
                if !self.truth(c)? {
                    break Flow::On;
                }
            },
            S::For(a, c, n, b) => {
                if let Some(a) = a {
                    self.eval(a)?;
                }
                loop {
                    if let Some(c) = c {
                        if !self.truth(c)? {
                            break Flow::On;
                        }
                    }
                    match self.list(b)? {
                        Flow::On | Flow::Continue => {}
                        Flow::Break => break Flow::On,
                        f => break f,
                    }
                    if let Some(n) = n {
                        self.eval(n)?;
                    }
                    self.left = self.left.checked_sub(1).ok_or(true)?;
                }
            }
            S::Switch(e, b) => {
                let V::I(v) = self.eval(e)? else { return Err(false) };
                let mut at = None;
                for (k, s) in b.iter().enumerate() {
                    if let S::Case(c) = s {
                        let hit = match c {
                            E::Bin("...", x, y) => {
                                let (V::I(x), V::I(y)) = (self.eval(x)?, self.eval(y)?) else { return Err(false) };
                                (x..=y).contains(&v)
                            }
                            c => self.eval(c)? == V::I(v),
                        };
                        if hit {
                            at = Some(k);
                            break;
                        }
                    }
                }
                let at = at.or_else(|| b.iter().position(|s| *s == S::Default));
                match at.map_or(Ok(Flow::On), |k| self.list(&b[k..]))? {
                    Flow::Break => Flow::On,
                    f => f,
                }
            }
            S::Case(_) | S::Default | S::Label(_) => Flow::On,
            S::Goto(l) => Flow::Goto(l.clone()),
            S::Break => Flow::Break,
            S::Continue => Flow::Continue,
            S::Return(None) => Flow::Return(None),
            S::Return(Some(e)) => Flow::Return(match self.eval(e)? {
                V::I(i) => Some(i as u32 as u64),
                V::F(f) => Some((f as f32).to_bits() as u64),
                V::B(_) => return Err(false),
            }),
            S::Block(b) => self.list(b)?,
            S::Raw(_) => return Err(false),
        })
    }
}

/// The statement of `body` that is label `l` or holds it.
fn find(body: &[S], l: &str) -> Option<usize> {
    body.iter().position(|s| {
        let mut y = false;
        each(std::slice::from_ref(s), &mut |x| y |= matches!(x, S::Label(m) if m == l));
        y
    })
}

pub struct Setting<'a> {
    pub cx: &'a Cx,
    pub params: &'a [Var],
    pub body: &'a [S],
    /// Where each global is.
    pub addresses: &'a dyn Fn(&str) -> i64,
    /// Locals that live in memory.
    pub in_memory: &'a dyn Fn(&str) -> bool,
}

/// Made-up states from this one on hold small numbers only: a loop over a count read from memory comes to its end.
pub const CALM: u64 = 1_000;

/// What the function does from one made-up state; `None` when the interpreter can't say. The flag: it came to an end.
pub fn run(s: &Setting, seed: u64, shared: &[i64], steps: usize) -> Option<Trace> {
    let mut r = Run {
        cx: s.cx,
        addresses: s.addresses,
        seed: mix(seed, 99),
        calm: seed >= CALM,
        memory: HashMap::new(),
        digest: 0,
        vars: HashMap::new(),
        types: HashMap::new(),
        shared,
        in_memory: s.in_memory,
        calls: vec![],
        left: steps,
    };
    for (k, p) in s.params.iter().enumerate() {
        let h = mix(seed ^ 3, k as u64);
        let was_pointer = p.ty.ptr > 0;
        let v = if was_pointer { 0x2000_0000 + k as i64 * 0x10_0000 } else { h as i64 % 4 };
        let t = s.cx.name_type(&p.name)?;
        let v = r.convert(V::I(v.abs()), &t).ok()?;
        if (s.in_memory)(&p.name) {
            let at = (s.addresses)(&p.name) as u32;
            r.store(at, &t, &v).ok()?;
        } else {
            r.vars.insert(p.name.clone(), v);
        }
    }
    let end = match r.list(s.body) {
        Ok(Flow::Return(v)) => Some((v, r.digest)),
        Ok(Flow::On) => Some((None, r.digest)),
        Ok(_) => return None,
        Err(true) => None,
        Err(false) => return None,
    };
    Some(Trace { calls: r.calls, end, steps: steps - r.left })
}

/// Whether two runs from one state did the same, as far as both got.
pub fn same(a: &Trace, b: &Trace) -> bool {
    if a.end.is_some() && b.end.is_some() {
        return a.calls == b.calls && a.end == b.end;
    }
    let n = a.calls.len().min(b.calls.len());
    a.calls[..n] == b.calls[..n]
}
