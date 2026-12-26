//! Types and linear sums over a `c_tree` function: what an expression's type is, and an address as
//! base + sum(coefficient * index) + constant in bytes. For `typed_record_loops`.
use super::c_tree::*;
use std::collections::BTreeMap;

pub struct Cx {
    pub unit: Unit,
    /// Locals and parameters.
    pub vars: BTreeMap<String, Ty>,
    pub func_params: Vec<String>,
    /// The low byte of a word comes first.
    pub little: bool,
}

/// A sum in bytes (or units, for integers): each atom's coefficient, and the constant. An address atom is `&symbol`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lin {
    pub t: Vec<(E, i64)>,
    pub c: i64,
}

impl Lin {
    pub fn atom(e: E) -> Lin {
        Lin { t: vec![(e, 1)], c: 0 }
    }
    pub fn add(mut self, o: &Lin, by: i64) -> Lin {
        for (a, k) in &o.t {
            if let Some(x) = self.t.iter_mut().find(|x| x.0 == *a) {
                x.1 += k * by;
            } else {
                self.t.push((a.clone(), k * by));
            }
        }
        self.t.retain(|x| x.1 != 0);
        self.c += o.c * by;
        self
    }
    pub fn scale(mut self, by: i64) -> Lin {
        self.t.iter_mut().for_each(|x| x.1 = x.1.wrapping_mul(by));
        self.t.retain(|x| x.1 != 0);
        self.c = self.c.wrapping_mul(by);
        self
    }
    pub fn constant(&self) -> Option<i64> {
        self.t.is_empty().then_some(self.c)
    }
    pub fn coef(&self, name: &str) -> i64 {
        self.t.iter().find(|x| matches!(&x.0, E::Id(n) if n == name)).map_or(0, |x| x.1)
    }
    /// As an integer expression.
    pub fn show(&self) -> E {
        let mut out: Option<E> = None;
        let mut terms = self.t.clone();
        terms.sort_by_key(|t| t.1 < 0);
        let mut c = self.c;
        if c > 0 && !terms.is_empty() && terms[0].1 < 0 {
            out = Some(num(c));
            c = 0;
        }
        for (a, k) in terms {
            let one = if k.abs() == 1 { a } else { bin("*", a, num(k.abs())) };
            out = Some(match out {
                None if k > 0 => one,
                None => un("-", one),
                Some(o) => bin(if k > 0 { "+" } else { "-" }, o, one),
            });
        }
        match out {
            None => num(c),
            Some(o) if c == 0 => o,
            Some(o) if c > 0 => bin("+", o, num(c)),
            Some(o) => bin("-", o, num(-c)),
        }
    }
}

fn narrow(t: &Ty) -> Option<(i64, bool)> {
    if t.ptr > 0 || !t.dims.is_empty() {
        return None;
    }
    Some(match t.base.as_str() {
        "s8" => (1, true),
        "u8" => (1, false),
        "s16" => (2, true),
        "u16" => (2, false),
        _ => return None,
    })
}

impl Cx {
    pub fn is_local(&self, n: &str) -> bool {
        self.vars.contains_key(n)
    }

    /// Whether the value can change with memory: it reads something other than plain locals.
    pub fn loads(&self, e: &E) -> bool {
        match e {
            E::Un("&", a) => match &**a {
                E::Id(_) => false,
                E::Index(b, k) => self.loads(b) || self.loads(k),
                E::Mem(b, _, false) => self.loads(&un("&", (**b).clone())),
                E::Mem(b, _, true) => self.loads(b),
                E::Un("*", p) => self.loads(p),
                _ => true,
            },
            E::Id(n) => !self.is_local(n) && self.name_type(n).map_or(true, |t| t.dims.is_empty() && t.func.is_none()),
            // an array member is an address: `r->t` in `r->t + i`
            E::Mem(..) if self.ty(e).map_or(false, |t| !t.dims.is_empty()) => self.loads(&un("&", e.clone())),
            E::Un("*", _) | E::Index(..) | E::Mem(..) | E::Call(..) => true,
            e => kids(e).iter().any(|k| self.loads(k)),
        }
    }

    pub fn name_type(&self, n: &str) -> Option<Ty> {
        self.vars.get(n).or_else(|| self.unit.globals.get(n)).map(|t| self.unit.plain(t))
    }

    pub fn ty(&self, e: &E) -> Option<Ty> {
        let u = &self.unit;
        Some(match e {
            E::Num(_, s) => Ty::of(if s.ends_with(['u', 'U']) { "u32" } else { "s32" }),
            E::Flt(s) => Ty::of(if s.ends_with(['f', 'F']) { "f32" } else { "f64" }),
            E::Str(_) => Ty::to("s8"),
            E::Id(n) if n == "NULL" => Ty::to("void"),
            E::Id(n) => {
                let mut t = self.name_type(n)?;
                t.quals.clear();
                t
            }
            E::Un("*", a) => u.plain(&self.ty(a)?.inner()?),
            E::Un("&", a) => {
                let t = self.ty(a)?;
                if t.dims.is_empty() {
                    t.pointer()
                } else {
                    // a pointer to the whole array: only its address is asked for
                    let mut p = t;
                    p.dims.clear();
                    p.pointer()
                }
            }
            E::Un("!", _) => Ty::of("s32"),
            E::Un(_, a) | E::Post(_, a) => self.promoted(a)?,
            E::Bin(op, a, b) => match *op {
                "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => Ty::of("s32"),
                "<<" | ">>" => self.promoted(a)?,
                _ => {
                    let (x, y) = (self.promoted(a)?, self.promoted(b)?);
                    if x.ptr > 0 && y.ptr > 0 {
                        Ty::of("s32")
                    } else if x.ptr > 0 {
                        x
                    } else if y.ptr > 0 {
                        y
                    } else if x.base == "f64" || y.base == "f64" {
                        Ty::of("f64")
                    } else if x.base == "f32" || y.base == "f32" {
                        Ty::of("f32")
                    } else if x.base == "u32" || y.base == "u32" {
                        Ty::of("u32")
                    } else if x.base == "s32" && y.base == "s32" {
                        Ty::of("s32")
                    } else {
                        return None;
                    }
                }
            },
            E::Asg(_, a, _) => self.ty(a)?,
            E::Tern(_, a, b) => {
                let (x, y) = (self.promoted(a)?, self.promoted(b)?);
                if x.ptr > 0 || x.is_float() || !(y.ptr > 0 || y.is_float()) {
                    x
                } else {
                    y
                }
            }
            E::Call(f, _) => {
                let t = match &**f {
                    E::Id(n) => self.name_type(n).unwrap_or(Ty { func: Some(String::new()), ..Ty::of("s32") }),
                    f => self.ty(f)?,
                };
                t.func.as_ref()?;
                let base = t.base.trim_end_matches([' ', '*']).to_string();
                let ptr = t.base.matches('*').count();
                u.plain(&Ty { base, ptr, ..Ty::default() })
            }
            E::Index(a, _) => u.plain(&self.ty(a)?.inner()?),
            E::Mem(a, m, arrow) => {
                let mut t = self.ty(a)?;
                if *arrow {
                    t = t.inner()?;
                }
                u.plain(&u.record(&t)?.members.iter().find(|x| x.name == *m)?.ty)
            }
            E::Cast(t, _) => u.plain(t),
            E::SizeOf(_) => Ty::of("u32"),
            E::Comma(_, b) => self.ty(b)?,
            E::Init(_) => return None,
        })
    }

    /// The type after arrays decay and narrow integers become `s32`.
    pub fn promoted(&self, e: &E) -> Option<Ty> {
        let mut t = self.ty(e)?;
        if !t.dims.is_empty() {
            return t.inner().map(|i| i.pointer_to_row());
        }
        if narrow(&t).is_some() {
            t = Ty::of("s32");
        }
        Some(t)
    }

    /// What adding 1 to a pointer or array expression adds in bytes; 1 for integers.
    pub fn unit_of(&self, e: &E) -> Option<i64> {
        let t = self.ty(e)?;
        if t.ptr == 0 && t.dims.is_empty() {
            return (!t.is_float()).then_some(1);
        }
        if let E::Un("&", a) = e {
            return self.unit.size(&self.ty(a)?);
        }
        let to = t.inner()?;
        // GCC counts a `void *` in bytes
        if to.ptr == 0 && to.dims.is_empty() && to.func.is_none() && to.base == "void" {
            return Some(1);
        }
        self.unit.size(&to).map(|s| s.max(1))
    }

    /// Whether every value of `e` fits the narrow type (so a cast to it changes nothing).
    fn fits(&self, e: &E, to: (i64, bool)) -> bool {
        match e {
            E::Num(v, _) => {
                let bits = to.0 * 8;
                if to.1 {
                    (-(1i64 << (bits - 1))..1i64 << (bits - 1)).contains(v)
                } else {
                    (0..1i64 << bits).contains(v)
                }
            }
            e => self.ty(e).and_then(|t| narrow(&t)).map_or(false, |f| f == to || (f.0 < to.0 && (to.1 || !f.1))),
        }
    }

    pub fn lin(&self, e: &E) -> Lin {
        self.try_lin(e).unwrap_or_else(|| Lin::atom(e.clone()))
    }

    fn try_lin(&self, e: &E) -> Option<Lin> {
        Some(match e {
            E::Num(v, _) => Lin { t: vec![], c: *v },
            E::Id(n) => {
                let t = self.name_type(n);
                if t.as_ref().map_or(false, |t| !t.dims.is_empty() || (t.func.is_some() && t.ptr == 0)) {
                    Lin::atom(un("&", e.clone()))
                } else {
                    Lin::atom(e.clone())
                }
            }
            E::Un("&", a) => self.address(a)?.0,
            // an array member is where it starts, `r->t` in `r->t + i`, and so is a row, `t[i]` of `s32 t[][2]`
            E::Mem(..) | E::Index(..) if self.ty(e).map_or(false, |t| !t.dims.is_empty()) => self.address(e)?.0,
            E::Un("-", a) if !self.ty(a)?.is_float() => self.lin(a).scale(-1),
            E::Cast(t, a) => {
                let t = self.unit.plain(t);
                if self.ty(a).map_or(false, |t| t.is_float()) || t.is_float() || (t.ptr == 0 && self.unit.size(&t) != Some(4) && narrow(&t).is_none()) {
                    return None;
                }
                if let Some(n) = narrow(&t) {
                    let inner = strip_wide(a, self);
                    if self.fits(inner, n) {
                        return Some(self.lin(inner));
                    }
                    return Some(Lin::atom(cast(t, inner.clone())));
                }
                self.lin(a)
            }
            E::Bin(op @ ("+" | "-"), a, b) => {
                let (x, y) = (self.promoted(a)?, self.promoted(b)?);
                if x.is_float() || y.is_float() || (x.ptr > 0 && y.ptr > 0) {
                    return None;
                }
                let (ka, kb) = (if y.ptr > 0 { self.unit_of(b)? } else { 1 }, if x.ptr > 0 { self.unit_of(a)? } else { 1 });
                self.lin(a).scale(ka).add(&self.lin(b).scale(kb), if *op == "+" { 1 } else { -1 })
            }
            E::Bin("*", a, b) => {
                if self.ty(e)?.is_float() {
                    return None;
                }
                let (x, y) = (self.lin(a), self.lin(b));
                match (x.constant(), y.constant()) {
                    (_, Some(k)) => x.scale(k),
                    (Some(k), _) => y.scale(k),
                    _ => return None,
                }
            }
            // `p += 0x330 / 4;`
            E::Bin("/", a, b) => match (self.lin(a).constant()?, self.lin(b).constant()?) {
                (x, y) if y > 0 && x >= 0 && x % y == 0 => Lin { t: vec![], c: x / y },
                _ => return None,
            },
            E::Bin("<<", a, b) => {
                let k = self.lin(b).constant().filter(|k| (0..31).contains(k))?;
                self.lin(a).scale(1 << k)
            }
            E::Bin(">>", a, b) => {
                // (x << 16) >> 14 is (s16) x * 4
                let mut a = &**a;
                while let E::Cast(t, x) = a {
                    if self.unit.plain(t) != Ty::of("s32") {
                        return None;
                    }
                    a = x;
                }
                let (x, up) = match a {
                    E::Bin("<<", x, up) => (x, self.lin(up).constant()?),
                    // the same after the sum was written out
                    E::Bin("*", x, k) if matches!(**k, E::Num(0x10000, _)) => (x, 16),
                    _ => return None,
                };
                let down = self.lin(b).constant()?;
                let ty = match up {
                    16 => "s16",
                    24 => "s8",
                    _ => return None,
                };
                if self.promoted(x)?.base != "s32" || down > up || down < up - 8 {
                    return None;
                }
                self.lin(&cast(Ty::of(ty), (**x).clone())).scale(1 << (up - down))
            }
            _ => return None,
        })
    }

    /// The address and type of an lvalue.
    pub fn address(&self, e: &E) -> Option<(Lin, Ty)> {
        Some(match e {
            E::Id(n) => (Lin::atom(un("&", e.clone())), self.name_type(n)?),
            E::Un("*", p) => (self.lin(p), self.unit.plain(&self.ty(p)?.inner()?)),
            E::Index(a, b) => {
                let t = self.unit.plain(&self.ty(a)?.inner()?);
                let z = self.unit.size(&t)?;
                (self.lin(a).add(&self.lin(b).scale(z), 1), t)
            }
            E::Mem(a, m, arrow) => {
                let (at, t) = if *arrow {
                    (self.lin(a), self.ty(a)?.inner()?)
                } else {
                    self.address(a)?
                };
                let r = self.unit.record(&t)?;
                let m = r.members.iter().find(|x| x.name == *m)?;
                (at.add(&Lin { t: vec![], c: m.at }, 1), self.unit.plain(&m.ty))
            }
            E::Cast(_, a) if matches!(**a, E::Un("*", _)) => return None,
            _ => return None,
        })
    }
}

fn strip_wide<'a>(mut e: &'a E, cx: &Cx) -> &'a E {
    while let E::Cast(t, a) = e {
        let t = cx.unit.plain(t);
        if t.ptr > 0 || !matches!(t.base.as_str(), "s32" | "u32") || cx.ty(a).map_or(true, |t| t.is_float()) {
            break;
        }
        e = a;
    }
    e
}
