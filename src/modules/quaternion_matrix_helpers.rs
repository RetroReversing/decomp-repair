//! Rust-only repair: a quaternion turned about an axis and made into a matrix, from m2c's loose frame floats back to the helpers inlined there.
//!
//! ```text
//! c = cosf(h); s = sinf(h);                                static inline void turnY(Quat *out, f32 half) { .. }
//! sp78 = sp28; .. sp84 = sp34;                             static inline void quatToMtx(Quat *q, f32 m[4][4]) { .. }
//! a = c * sp84 - s * sp7C; .. t = 2.0f * b; ..       ->    turnY(&q28, h);
//! sp38 = 1.0f - u - v; .. sp74 = 1.0f;                     quatToMtx(&q28, m38);
//! ```
//!
//! m2c shows every float of the frame by itself, and the two helpers' thirty products in the scheduler's order through as many
//! temporaries. What they are is told by value: the straight run is evaluated for a few made-up quaternions, and what it stores is compared
//! with the products a turn about x, y or z and a quaternion's matrix (or its transpose) are. Nothing is said about names, order or temporaries,
//! and one differing sign is no match.
//!
//! In the same child, as the run's temporaries are read below it and the frame is wrong until all of it is typed:
//! - the quaternion, the matrices and the points (three floats passed by address) are objects, in place of the slots;
//! - a temporary that held an element is that element where it is read later;
//! - a matrix's stores stand row by row, the constants of a scaled copy's fourth column read from the matrix copied.
//! `scaled_matrix_copy_two_cursors` and `transform_rows_accumulated_by_column` then read those.
//!
//! Why no rule: the products are recognised by what they evaluate to, through locals set in any order.
use super::c_tree::*;
use super::draft_tree::*;
use super::loop_tree::{addressed, pure, writes};
use super::RustRepairMeta;
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 59,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "quaternion_matrix_helpers";
const TRIES: usize = 6;
type Text = Vec<char>;
type Value = [f64; TRIES];
type Env = BTreeMap<String, Value>;

/// Where m2c's `sp1A0` is.
fn slot(name: &str) -> Option<i64> {
    let digits = name.strip_prefix("sp")?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c))).then(|| i64::from_str_radix(digits, 16).ok())?
}

/// A made-up value for something the run only reads: the same for the same text.
fn made_up(text: &str) -> Value {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    std::array::from_fn(|_| {
        h ^= h << 13;
        h ^= h >> 7;
        h ^= h << 17;
        (h % 2_000_003) as f64 / 1_000_000.0 - 1.0
    })
}

fn value(e: &E, env: &Env) -> Value {
    match e {
        E::Num(v, _) => [*v as f64; TRIES],
        E::Flt(t) => t.trim_end_matches(['f', 'F']).parse::<f64>().map_or_else(|_| made_up(t), |v| [v; TRIES]),
        E::Id(n) => env.get(n).copied().unwrap_or_else(|| made_up(n)),
        E::Cast(t, a) if t.is_float() => value(a, env),
        E::Un("-", a) => value(a, env).map(|v| -v),
        E::Bin(op @ ("+" | "-" | "*" | "/"), a, b) => {
            let (a, b) = (value(a, env), value(b, env));
            std::array::from_fn(|k| match *op {
                "+" => a[k] + b[k],
                "-" => a[k] - b[k],
                "*" => a[k] * b[k],
                _ => a[k] / b[k],
            })
        }
        e => made_up(&show(e)),
    }
}

fn same(a: &Value, b: &Value) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

/// What a helper does to the quaternion: about which axis, on which side, and with which sign.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Turn {
    axis: usize,
    after: bool,
    back: bool,
}

const PARTS: [&str; 4] = ["x", "y", "z", "w"];

impl Turn {
    /// (the other member, whether it is subtracted) in `c * q.part .. s * q.other`.
    fn term(&self, part: usize) -> (usize, bool) {
        let a = self.axis;
        let (other, minus) = if part == 3 {
            (a, true)
        } else if part == a {
            (3, false)
        } else if part == (a + 1) % 3 {
            ((a + 2) % 3, !self.after)
        } else {
            ((a + 1) % 3, self.after)
        };
        (other, minus != self.back)
    }

    fn turned(&self, q: &[Value; 4], c: &Value, s: &Value) -> [Value; 4] {
        std::array::from_fn(|p| {
            let (o, minus) = self.term(p);
            std::array::from_fn(|k| c[k] * q[p][k] + if minus { -s[k] } else { s[k] } * q[o][k])
        })
    }

    fn name(&self) -> String {
        format!("quatTurn{}{}{}", ["X", "Y", "Z"][self.axis], if self.after { "After" } else { "" }, if self.back { "Back" } else { "" })
    }

    fn text(&self, name: &str, quat: &str, cos: &str, sin: &str) -> String {
        let mut t = format!("static inline void {name}({quat} *out, f32 half) {{\n    f32 c = {cos}(half);\n    f32 s = {sin}(half);\n    {quat} q = *out;\n\n");
        for p in [3, 0, 1, 2] {
            let (o, minus) = self.term(p);
            t.push_str(&format!("    out->{0} = c * q.{0} {1} s * q.{2};\n", PARTS[p], if minus { "-" } else { "+" }, PARTS[o]));
        }
        t.push_str("}\n");
        t
    }
}

/// The matrix of a quaternion, by rows; its transpose with `over`.
fn matrix_of(q: &[Value; 4], over: bool) -> [[Value; 4]; 4] {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            std::array::from_fn(|k| {
                let (r, c) = if over { (c, r) } else { (r, c) };
                let (x, y, z, w) = (q[0][k], q[1][k], q[2][k], q[3][k]);
                [
                    [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y), 0.0],
                    [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x), 0.0],
                    [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y), 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ][r][c]
            })
        })
    })
}

fn matrix_text(name: &str, quat: &str, over: bool) -> String {
    let rows = [["1.0f - yy - zz", "xy + wz", "xz - wy"], ["xy - wz", "1.0f - xx - zz", "yz + wx"], ["xz + wy", "yz - wx", "1.0f - xx - yy"]];
    let mut t = format!("static inline void {name}({quat} *q, f32 m[4][4]) {{\n");
    for a in ["x", "y", "z"] {
        t.push_str(&format!("    f32 {a}2 = 2.0f * q->{a};\n"));
    }
    for (a, b) in [("w", "x"), ("w", "y"), ("w", "z"), ("x", "x"), ("x", "y"), ("x", "z"), ("y", "y"), ("y", "z"), ("z", "z")] {
        t.push_str(&format!("    f32 {a}{b} = q->{a} * {b}2;\n"));
    }
    t.push('\n');
    for r in 0..4 {
        for c in 0..4 {
            let v = if r < 3 && c < 3 { if over { rows[c][r] } else { rows[r][c] } } else if r == c { "1.0f" } else { "0.0f" };
            t.push_str(&format!("    m[{r}][{c}] = {v};\n"));
        }
    }
    t.push_str("}\n");
    t
}

/// What was found, for the declarations and the names.
#[derive(Default)]
struct Found {
    quats: BTreeSet<i64>,
    matrices: BTreeSet<i64>,
    turns: Vec<(Turn, String, String)>,
    made: Vec<bool>,
    /// Temporaries that held an element, by the slot of it.
    held: BTreeMap<String, i64>,
    /// The slots of the copies the helpers make of the quaternion.
    copies: BTreeSet<i64>,
}

fn sp(at: i64) -> String {
    format!("sp{at:X}")
}

struct Frame {
    floats: BTreeSet<String>,
    slots: BTreeSet<i64>,
}

fn quat(env: &Env, at: i64) -> [Value; 4] {
    std::array::from_fn(|p| value(&id(&sp(at + 4 * p as i64)), env))
}

/// Finds the helpers in a list and puts their calls there.
fn helpers_in(body: &mut Vec<S>, f: &Frame, found: &mut Found) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| helpers_in(b, f, found));
    }
    let call = |s: &S| -> Option<(String, String, E)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let mut v = &**v;
        while let E::Cast(t, x) = v {
            if !t.is_float() {
                return None;
            }
            v = x;
        }
        let (E::Id(n), E::Call(g, args)) = (&**a, v) else { return None };
        match (&**g, &args[..]) {
            (E::Id(g), [h]) if f.floats.contains(n) && pure(h) => Some((n.clone(), g.clone(), h.clone())),
            _ => None,
        }
    };
    let plain = |s: &S| matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if f.floats.contains(n)) && pure(v));
    let mut k = 0;
    while k + 6 < body.len() {
        let (Some((c, cos, h)), Some((s, sin, g))) = (call(&body[k]), call(&body[k + 1])) else {
            k += 1;
            continue;
        };
        if h != g || cos == sin || c == s {
            k += 1;
            continue;
        }
        let end = (k + 2..body.len()).find(|j| !plain(&body[*j])).unwrap_or(body.len());
        let (mut env, mut set) = (Env::new(), BTreeSet::new());
        let mut hit: Option<(usize, i64, Turn, Option<(i64, bool)>, Env)> = None;
        for j in k + 2..end {
            let S::Expr(E::Asg(_, a, v)) = &body[j] else { unreachable!() };
            let E::Id(n) = &**a else { unreachable!() };
            let v = value(v, &env);
            env.insert(n.clone(), v);
            set.insert(n.clone());
            let Some(at) = slot(n).filter(|at| f.slots.contains(at)) else { continue };
            // the last store of a turned quaternion
            for q in [at, at - 4, at - 8, at - 12] {
                if !(0..4).all(|p| f.slots.contains(&(q + 4 * p)) && set.contains(&sp(q + 4 * p))) || hit.as_ref().map_or(false, |h| h.3.is_none() && h.1 == q) {
                    continue;
                }
                let (old, new) = (quat(&Env::new(), q), quat(&env, q));
                let (cv, sv) = (value(&id(&c), &Env::new()), value(&id(&s), &Env::new()));
                for turn in (0..3).flat_map(|axis| [(false, false), (false, true), (true, false), (true, true)].map(|(after, back)| Turn { axis, after, back })) {
                    let right = turn.turned(&old, &cv, &sv);
                    if right.iter().zip(&new).all(|(a, b)| same(a, b)) {
                        hit = Some((j + 1, q, turn, None, env.clone()));
                    }
                }
            }
            // the last store of its matrix
            if let Some((_, q, turn, None, _)) = hit.clone() {
                for m in (0..16).map(|k| at - 4 * k) {
                    if (0..16).all(|k| f.slots.contains(&(m + 4 * k)) && set.contains(&sp(m + 4 * k))) {
                        let new = quat(&env, q);
                        let rows: [[Value; 4]; 4] = std::array::from_fn(|r| quat(&env, m + 16 * r as i64));
                        for over in [false, true] {
                            if matrix_of(&new, over).iter().flatten().zip(rows.iter().flatten()).all(|(a, b)| same(a, b)) {
                                hit = Some((j + 1, q, turn, Some((m, over)), env.clone()));
                            }
                        }
                    }
                }
            }
        }
        let Some((stop, q, turn, matrix, env)) = hit else {
            k += 1;
            continue;
        };
        // what the run leaves in temporaries is an element of the two, or nothing below may read it
        let (mut held, mut lost) = (BTreeMap::new(), BTreeSet::new());
        for (n, v) in &env {
            let own = slot(n).map_or(false, |at| (q..q + 16).contains(&at) || matrix.map_or(false, |(m, _)| (m..m + 64).contains(&at)));
            if own {
                continue;
            }
            let places = matrix.iter().flat_map(|(m, _)| (0..16).map(move |k| m + 4 * k)).chain((0..4).map(|p| q + 4 * p));
            let constant = v.iter().all(|x| x == &v[0]);
            match places.into_iter().find(|at| !constant && same(&env[&sp(*at)], v)) {
                Some(at) => {
                    held.insert(n.clone(), at);
                }
                None => {
                    lost.insert(n.clone());
                }
            }
        }
        let mut read = BTreeSet::new();
        body[stop..].iter().for_each(|s| each_expr(std::slice::from_ref(s), &mut |e| if let E::Id(n) = e { read.insert(n.clone()); }));
        lost.insert(c.clone());
        lost.insert(s.clone());
        lost.retain(|n| read.contains(n) && body[stop..].iter().any(|b| read_first(std::slice::from_ref(b), n)));
        if !lost.is_empty() {
            k += 1;
            continue;
        }
        let mut calls = vec![S::Expr(E::Call(id(&turn.name()).into(), vec![un("&", id(&sp(q))), h]))];
        found.quats.insert(q);
        if !found.turns.iter().any(|t| t.0 == turn) {
            found.turns.push((turn, cos.clone(), sin.clone()));
        }
        if let Some((m, over)) = matrix {
            calls.push(S::Expr(E::Call(id(if over { "quatToMtxAcross" } else { "quatToMtx" }).into(), vec![un("&", id(&sp(q))), id(&sp(m))])));
            found.matrices.insert(m);
            if !found.made.contains(&over) {
                found.made.push(over);
            }
        }
        found.held.extend(held);
        let old = quat(&Env::new(), q);
        let own = |at: i64| (q..q + 16).contains(&at) || matrix.map_or(false, |(m, _)| (m..m + 64).contains(&at));
        found.copies.extend(env.iter().filter_map(|(n, v)| slot(n).filter(|at| !own(*at) && old.iter().any(|o| same(o, v)))));
        body.splice(k..stop, calls);
        k += 1;
    }
}

/// Whether the local is read in `b` with a value from before it.
fn read_first(b: &[S], n: &str) -> bool {
    let mut first = None;
    each(b, &mut |s| {
        for e in own(s) {
            if let E::Asg("=", a, v) = e {
                if **a == id(n) {
                    if first.is_none() {
                        first = Some(uses(v, n));
                    }
                    continue;
                }
            }
            if first.is_none() && uses(e, n) {
                first = Some(true);
            }
        }
    });
    first == Some(true)
}

/// A place in the frame: m2c's slots, and what it writes as bytes from the address of one whose type it does not know.
fn frame_place(e: &E, unknown: &BTreeSet<String>, points: &BTreeMap<String, i64>) -> Option<i64> {
    fn address(e: &E, unknown: &BTreeSet<String>, points: &BTreeMap<String, i64>) -> Option<i64> {
        match e {
            E::Cast(t, a) if t.ptr > 0 => address(a, unknown, points),
            E::Un("&", a) => if let E::Id(n) = &**a { slot(n).filter(|_| unknown.contains(n)) } else { None },
            E::Id(n) => points.get(n).copied(),
            E::Bin("+", a, b) => if let E::Num(k, _) = **b { Some(address(a, unknown, points)? + k) } else { None },
            _ => None,
        }
    }
    match e {
        E::Un("*", a) => address(a, unknown, points),
        E::Un("&", _) | E::Bin("+", ..) => address(e, unknown, points),
        _ => None,
    }
}

/// The locals set once and read once, in the same list, written where they are read.
fn once(body: &mut Vec<S>, floats: &BTreeSet<String>, whole: &BTreeMap<String, (usize, usize)>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| once(b, floats, whole));
    }
    let mut k = 0;
    while k < body.len() {
        let taken = (|| {
            let S::Expr(E::Asg("=", a, v)) = &body[k] else { return None };
            let E::Id(n) = &**a else { return None };
            // as many reads as writes, and this one's read comes next in this list
            if !floats.contains(n) || slot(n).is_some() || whole.get(n).map_or(true, |(w, r)| w != r) || !pure(v) {
                return None;
            }
            let mut inputs = vec![];
            walk(v, &mut |x| if matches!(x, E::Id(_) | E::Index(..) | E::Mem(..)) { inputs.push(x.clone()) });
            for j in k + 1..body.len() {
                let S::Expr(E::Asg("=", to, w)) = &body[j] else { return None };
                let mut reads = 0;
                walk(w, &mut |x| reads += (*x == **a) as usize);
                if reads == 1 && pure(w) {
                    return Some((j, n.clone(), (**v).clone()));
                }
                if reads > 0 || **to == **a || inputs.contains(to) || !pure(w) {
                    return None;
                }
            }
            None
        })();
        match taken {
            Some((j, n, v)) => {
                if let S::Expr(E::Asg(_, _, w)) = &mut body[j] {
                    **w = subst((**w).clone(), &n, &v);
                }
                body.remove(k);
            }
            None => k += 1,
        }
    }
}

fn element(e: &E) -> Option<(&str, i64, i64)> {
    match e {
        E::Index(a, c) => match (&**a, &**c) {
            (E::Index(m, r), E::Num(c, _)) => match (&**m, &**r) {
                (E::Id(m), E::Num(r, _)) => Some((m, *r, *c)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// A matrix's stores row by row, and a scaled copy's fourth column from the matrix copied.
fn rows(body: &mut Vec<S>, matrices: &BTreeSet<String>) {
    for s in body.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| rows(b, matrices));
    }
    let store = |s: &S| -> Option<(String, i64, i64, E)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let (m, r, c) = element(a)?;
        (matrices.contains(m) && pure(v)).then(|| (m.to_string(), r, c, (**v).clone()))
    };
    let mut k = 0;
    while k < body.len() {
        let Some((m, ..)) = store(&body[k]) else {
            k += 1;
            continue;
        };
        let end = (k..body.len()).find(|j| store(&body[*j]).map_or(true, |x| x.0 != m || uses(&x.3, &m))).unwrap_or(body.len());
        let mut all: Vec<(i64, i64, E)> = body[k..end].iter().map(|s| store(s).map(|x| (x.1, x.2, x.3)).unwrap()).collect();
        let distinct: BTreeSet<(i64, i64)> = all.iter().map(|x| (x.0, x.1)).collect();
        if distinct.len() == all.len() && all.len() > 2 {
            all.sort_by_key(|x| (x.0, x.1));
            // `out[r][c] = in[r][c] * k` in the first three columns
            let from: BTreeSet<Option<String>> = all.iter().filter(|x| x.1 < 3 && x.0 < 3).map(|x| {
                if let E::Bin("*", a, _) = &x.2 { element(a).filter(|(_, r, c)| (*r, *c) == (x.0, x.1)).map(|e| e.0.to_string()) } else { None }
            }).collect();
            if let (1, Some(Some(src))) = (from.len(), from.iter().next()) {
                for x in all.iter_mut().filter(|x| x.1 == 3 && x.0 < 3) {
                    if matches!(&x.2, E::Flt(t) if t.trim_end_matches('f').parse() == Ok(0.0)) {
                        x.2 = E::Index(E::Index(id(src).into(), num(x.0).into()).into(), num(3).into());
                    }
                }
            }
            let written: Vec<S> = all.into_iter().map(|(r, c, v)| asg(E::Index(E::Index(id(&m).into(), num(r).into()).into(), num(c).into()), v)).collect();
            body.splice(k..end, written);
        }
        k = end.max(k + 1);
    }
}

/// The matrices that lie above a helper's copy of the quaternion in the frame: the helper was expanded first, so each is declared in
/// a block opened below it.
fn late(body: &mut Vec<S>, found: &Found, locals: &mut Vec<Var>) -> bool {
    let Some(copy) = found.copies.iter().next() else { return false };
    let mut any = false;
    for m in found.matrices.iter().filter(|m| *m > copy) {
        let name = format!("m{m:X}");
        let names = |s: &S| {
            let mut n = false;
            each_expr(std::slice::from_ref(s), &mut |e| n |= matches!(e, E::Id(x) if *x == name));
            n
        };
        let (Some(first), Some(last)) = (body.iter().position(|s| names(s)), body.iter().rposition(|s| names(s))) else { continue };
        let helper = body[..first].iter().any(|s| {
            let mut n = false;
            each_expr(std::slice::from_ref(s), &mut |e| n |= matches!(e, E::Id(x) if x.starts_with("quatTurn")));
            n
        });
        let mut label = false;
        each(&body[first..=last], &mut |s| label |= matches!(s, S::Label(_) | S::Case(_) | S::Default));
        let Some(at) = locals.iter().position(|v| v.name == name) else { continue };
        if !helper || label || body[first..=last].iter().any(|s| matches!(s, S::Decl(_))) {
            continue;
        }
        let mut inner = vec![S::Decl(vec![locals.remove(at)])];
        inner.extend(body.drain(first..=last));
        body.insert(first, S::Block(inner));
        any = true;
    }
    any
}

fn typed(source: &[char], header: &[char], name: &str) -> Option<Vec<Text>> {
    let mut d = load_up_to(source, header, name, 30000)?;
    let keep = addressed(&d.body);
    let single = |v: &Var| v.ty.ptr == 0 && v.ty.dims.is_empty() && v.init.is_none() && !v.ty.quals.contains("volatile");
    let floats: BTreeSet<String> = d.locals.iter().filter(|v| single(v) && d.cx.unit.plain(&v.ty).base == "f32").map(|v| v.name.clone()).collect();
    let unknown: BTreeSet<String> = d.locals.iter().filter(|v| single(v) && slot(&v.name).is_some()).map(|v| v.name.clone()).collect();
    let slots: BTreeSet<i64> = floats.iter().filter_map(|n| slot(n)).collect();
    let frame = Frame { floats: floats.clone(), slots: slots.clone() };
    let mut found = Found::default();
    let mut body = std::mem::take(&mut d.body);
    helpers_in(&mut body, &frame, &mut found);
    if found.quats.is_empty() || found.made.is_empty() {
        return None;
    }

    // `p = &spB8 + 4;`, m2c's bytes from a slot it has no type for
    let mut points: BTreeMap<String, i64> = BTreeMap::new();
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&body, &mut |e| if let E::Asg(_, a, _) = e { if let E::Id(n) = &**a { *sets.entry(n.clone()).or_default() += 1; } });
    each_expr(&body, &mut |e| {
        if let E::Asg("=", a, v) = e {
            if let (E::Id(n), Some(at)) = (&**a, frame_place(v, &unknown, &points)) {
                if sets[n] == 1 && d.cx.name_type(n).map_or(false, |t| t.ptr > 0) {
                    points.insert(n.clone(), at);
                }
            }
        }
    });

    // the other matrices: sixteen floats from a slot passed by address, words known by their address among them
    let mut words: BTreeSet<i64> = slots.clone();
    each_expr(&body, &mut |e| {
        if let E::Asg("=", a, _) = e {
            words.extend(frame_place(a, &unknown, &points));
            if let E::Id(n) = &**a {
                words.extend(slot(n).filter(|_| unknown.contains(n)));
            }
        }
    });
    let mut passed: BTreeSet<i64> = BTreeSet::new();
    each_expr(&body, &mut |e| {
        if let E::Call(_, args) = e {
            for a in args {
                if let E::Un("&", a) = a {
                    if let E::Id(n) = &**a {
                        passed.extend(slot(n).filter(|_| unknown.contains(n)));
                    }
                }
            }
        }
    });
    passed.extend(found.matrices.iter().chain(&found.quats));
    let mut vectors: BTreeSet<i64> = BTreeSet::new();
    for at in &passed {
        if found.quats.contains(at) || found.matrices.contains(at) {
            continue;
        }
        let next = passed.range(at + 1..).next().copied().unwrap_or(i64::MAX);
        let run = (0..).take_while(|k| words.contains(&(at + 4 * k)) && at + 4 * k < next).count();
        match run {
            16.. => {
                found.matrices.insert(*at);
            }
            3 => {
                vectors.insert(*at);
            }
            _ => {}
        }
    }

    let taken: BTreeSet<String> = lex(source)?.into_iter().chain(lex(header)?).filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    let free = |stem: &str| std::iter::once(stem.to_string()).chain((2..).map(|k| format!("{stem}_{k}"))).find(|n| !taken.contains(n)).unwrap();
    let (quat_type, vec_type) = (free("Quat"), free("Vec3f"));
    let object = |at: i64| -> Option<E> {
        let part = |s: i64, stem: &str| E::Mem(id(&format!("{stem}{s:X}")).into(), PARTS[((at - s) / 4) as usize].into(), false);
        if let Some(s) = found.quats.range(..=at).next_back().filter(|s| at - **s < 16) {
            return Some(part(*s, "q"));
        }
        if let Some(s) = vectors.range(..=at).next_back().filter(|s| at - **s < 12) {
            return Some(part(*s, "v"));
        }
        let s = found.matrices.range(..=at).next_back().filter(|s| at - **s < 64)?;
        let k = (at - s) / 4;
        Some(E::Index(E::Index(id(&format!("m{s:X}")).into(), num(k / 4).into()).into(), num(k % 4).into()))
    };
    fn go(e: E, f: &dyn Fn(&E) -> Option<E>) -> E {
        match f(&e) {
            Some(e) => e,
            None => map_kids(e, &mut |k| go(k, f)),
        }
    }
    let place = |e: &E| -> Option<E> {
        match e {
            E::Un("&", a) => {
                let E::Id(n) = &**a else { return None };
                let at = slot(n).filter(|_| unknown.contains(n))?;
                if found.quats.contains(&at) {
                    Some(un("&", id(&format!("q{at:X}"))))
                } else if vectors.contains(&at) {
                    Some(un("&", id(&format!("v{at:X}"))))
                } else if found.matrices.contains(&at) {
                    Some(id(&format!("m{at:X}")))
                } else {
                    object(at).map(|e| un("&", e))
                }
            }
            E::Un("*", _) => object(frame_place(e, &unknown, &points)?),
            E::Id(n) if found.held.contains_key(n) => object(found.held[n]),
            E::Id(n) => {
                let at = slot(n).filter(|_| unknown.contains(n))?;
                if found.matrices.contains(&at) && !slots.contains(&at) {
                    return None;
                }
                object(at)
            }
            // the call the matrix was found for passes it by name
            E::Call(f, args) if matches!(&**f, E::Id(n) if n.starts_with("quatToMtx")) => {
                let [q, E::Id(m)] = &args[..] else { return None };
                let E::Un("&", q) = q else { return None };
                let E::Id(q) = &**q else { return None };
                Some(E::Call(f.clone(), vec![un("&", id(&format!("q{:X}", slot(q)?))), id(&format!("m{:X}", slot(m)?))]))
            }
            _ => None,
        }
    };
    // a temporary set again below is no element there
    let again = writes(&body).0;
    if found.held.keys().any(|n| again.contains(n)) {
        return None;
    }
    map_body(&mut body, &mut |e| go(e, &place));
    let gone: BTreeSet<String> = points.keys().cloned().collect();
    fn clear(b: &mut Vec<S>, f: &dyn Fn(&str) -> bool) {
        b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, v)) if matches!(&**a, E::Id(n) if f(n)) && pure(v)));
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| clear(x, f)));
    }
    clear(&mut body, &|n| gone.contains(n));

    let count = |body: &[S]| -> BTreeMap<String, (usize, usize)> {
        let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        each_expr(body, &mut |e| match e {
            E::Asg("=", a, _) if matches!(**a, E::Id(_)) => {
                let E::Id(n) = &**a else { return };
                let c = out.entry(n.clone()).or_default();
                c.0 += 1;
                // (its own name is walked as an expression too)
                c.1 = c.1.wrapping_sub(1);
            }
            E::Id(n) => {
                let c = out.entry(n.clone()).or_default();
                c.1 = c.1.wrapping_add(1);
            }
            _ => {}
        });
        out
    };
    let whole = count(&body);
    let unread: BTreeSet<String> = floats.iter().filter(|n| !keep.contains(*n) && whole.get(*n).map_or(false, |c| c.1 == 0)).cloned().collect();
    clear(&mut body, &|n| unread.contains(n));
    let whole = count(&body);
    once(&mut body, &floats, &whole);
    // `(f32) ((f64) a * k)` where a float is stored is `a * k`
    map_body(&mut body, &mut |e| match e {
        E::Asg("=", a, v) if element(&a).is_some() => {
            let v = match *v {
                E::Cast(t, x) if t == Ty::of("f32") => match *x {
                    E::Bin("*", p, k) => match *p {
                        E::Cast(t, p) if t == Ty::of("f64") => E::Bin("*", p, k),
                        p => E::Bin("*", p.into(), k),
                    },
                    x => cast(Ty::of("f32"), x),
                },
                v => v,
            };
            E::Asg("=", a, v.into())
        }
        e => e,
    });
    let names: BTreeSet<String> = found.matrices.iter().map(|m| format!("m{m:X}")).collect();
    rows(&mut body, &names);

    let mut declared: Vec<(i64, Var)> = vec![];
    let var = |ty: Ty, name: String| Var { ty, name, init: None, storage: String::new() };
    declared.extend(found.quats.iter().map(|s| (*s, var(Ty::of(&quat_type), format!("q{s:X}")))));
    declared.extend(vectors.iter().map(|s| (*s, var(Ty::of(&vec_type), format!("v{s:X}")))));
    declared.extend(found.matrices.iter().map(|s| (*s, var(Ty { dims: vec![4, 4], ..Ty::of("f32") }, format!("m{s:X}")))));
    declared.sort_by_key(|d| d.0);
    if declared.iter().any(|d| taken.contains(&d.1.name)) || taken.iter().any(|n| n.starts_with("quatTurn") || n.starts_with("quatToMtx")) {
        return None;
    }
    let mut locals: Vec<Var> = declared.into_iter().map(|d| d.1).collect();
    locals.extend(std::mem::take(&mut d.locals));
    d.locals = locals;
    d.body = body;
    d.above.push(format!("typedef struct {{ f32 x; f32 y; f32 z; f32 w; }} {quat_type};"));
    if !vectors.is_empty() {
        d.above.push(format!("typedef struct {{ f32 x; f32 y; f32 z; }} {vec_type};"));
    }
    for (t, cos, sin) in &found.turns {
        d.above.push(t.text(&t.name(), &quat_type, cos, sin));
    }
    for over in &found.made {
        d.above.push(matrix_text(if *over { "quatToMtxAcross" } else { "quatToMtx" }, &quat_type, *over));
    }
    let flat = render(source, &d);
    let mut out = vec![];
    if late(&mut d.body, &found, &mut d.locals) {
        out.push(render(source, &d));
    }
    out.push(flat);
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    typed(source, header, &name).unwrap_or_default().into_iter().map(|t| (super::cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "quaternion_matrix_helpers.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(body: &str) -> Option<String> {
        let source = format!("typedef float f32; typedef double f64; typedef int s32;\nf32 co(f32); f32 si(f32); void draw(void *); void use(void *); extern s32 on;\nvoid f(f32 h, f32 k, f32 *to) {{\n{body}\n}}\n");
        let found = variants(&source.chars().collect::<Vec<_>>(), &['f'], &[]);
        found.into_iter().next().map(|v| v.1.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
    }

    const LOCALS: &str = "f32 sp10; f32 sp14; f32 sp18; f32 sp1C; f32 sp20; f32 sp24; f32 sp28; f32 sp2C; f32 sp30; f32 sp34; f32 sp38; f32 sp3C; f32 sp40; f32 sp44; f32 sp48; f32 sp4C; f32 sp50; f32 sp54; f32 sp58; f32 sp5C;\nf32 c; f32 s; f32 a; f32 b; f32 d; f32 e; f32 X; f32 Y; f32 Z; f32 t;\nuse(&sp10);\n";
    const TURN: &str = "c = co(h); s = si(h); a = s * sp18 + c * sp10; b = c * sp14 + s * sp1C; d = c * sp18 - s * sp10; e = c * sp1C - s * sp14; sp14 = b; sp10 = a; sp1C = e; sp18 = d;\n";
    const MATRIX: &str = "X = 2.0f * a; Y = 2.0f * b; Z = 2.0f * d; sp20 = 1.0f - b * Y - d * Z; sp24 = a * Y + e * Z; sp28 = a * Z - e * Y; sp2C = 0.0f; sp30 = a * Y - e * Z; sp34 = 1.0f - a * X - d * Z; sp38 = b * Z + e * X; sp3C = 0.0f; sp40 = a * Z + e * Y; sp44 = b * Z - e * X; t = 1.0f - a * X - b * Y; sp48 = t; sp4C = 0.0f; sp50 = 0.0f; sp54 = 0.0f; sp58 = 0.0f; sp5C = 1.0f;\n";

    #[test]
    fn a_turn_and_its_matrix_are_the_helpers_calls() {
        let t = child(&format!("{LOCALS}{TURN}{MATRIX}to[0] = t * k; to[1] = sp54; draw(&sp20);")).unwrap();
        assert!(t.contains("quatTurnY(&q10, h); quatToMtx(&q10, m20); to[0] = m20[2][2] * k; to[1] = m20[3][1]; draw(m20);"), "{t}");
        assert!(t.contains("out->w = c * q.w - s * q.y; out->x = c * q.x + s * q.z; out->y = c * q.y + s * q.w; out->z = c * q.z - s * q.x;"), "{t}");
        assert!(t.contains("Quat q10; f32 m20[4][4];") && t.contains("use(&q10);"), "{t}");
    }

    #[test]
    fn one_wrong_sign_is_no_helper() {
        let turn = TURN.replace("c * sp18 - s * sp10", "c * sp18 + s * sp10");
        assert_eq!(child(&format!("{LOCALS}{turn}{MATRIX}draw(&sp20);")), None);
        let matrix = MATRIX.replace("sp44 = b * Z - e * X", "sp44 = b * Z + e * X");
        assert_eq!(child(&format!("{LOCALS}{TURN}{matrix}draw(&sp20);")), None);
    }

    #[test]
    fn a_temporary_read_below_that_is_no_element_keeps_the_run() {
        assert_eq!(child(&format!("{LOCALS}{TURN}{MATRIX}to[0] = X; draw(&sp20);")), None);
    }

    #[test]
    fn a_scaled_copy_stands_by_rows_with_its_fourth_column() {
        let more = LOCALS.replace("f32 c;", "f32 sp60; f32 sp64; f32 sp68; f32 sp6C; f32 sp70; f32 sp74; f32 sp78; f32 sp7C; f32 sp80; f32 sp84; f32 sp88; f32 sp8C; f32 sp90; f32 sp94; f32 sp98; f32 sp9C; f32 c;");
        let copy = "sp74 = sp34 * k; sp60 = sp20 * k; sp6C = 0.0f; sp64 = sp24 * k; sp68 = sp28 * k; sp70 = sp30 * k; sp78 = sp38 * k; sp7C = 0.0f; sp80 = sp40 * k; sp84 = sp44 * k; sp88 = t * k; sp8C = 0.0f; sp90 = to[0]; sp94 = to[1]; sp98 = to[2]; sp9C = 1.0f; draw(&sp60);";
        let t = child(&format!("{more}{TURN}{MATRIX}{copy}")).unwrap();
        assert!(t.contains("m60[0][0] = m20[0][0] * k; m60[0][1] = m20[0][1] * k; m60[0][2] = m20[0][2] * k; m60[0][3] = m20[0][3]; m60[1][0]"), "{t}");
        assert!(t.contains("m60[2][3] = m20[2][3]; m60[3][0] = to[0];") && t.contains("draw(m60);"), "{t}");
    }

    #[test]
    fn a_matrix_above_the_helper_s_copy_is_declared_below_the_helper() {
        let more = LOCALS.replace("f32 c;", "f32 sp60; f32 sp64; f32 sp68; f32 sp6C; f32 sp70; f32 sp74; f32 sp78; f32 sp7C; f32 sp80; f32 sp84; f32 sp88; f32 sp8C; f32 sp90; f32 sp94; f32 sp98; f32 sp9C; f32 spA0; f32 spA4; f32 spA8; f32 spAC; f32 c;");
        let turn = "c = co(h); s = si(h); sp60 = sp10; sp64 = sp14; sp68 = sp18; sp6C = sp1C; a = s * sp68 + c * sp60; b = c * sp64 + s * sp6C; d = c * sp68 - s * sp60; e = c * sp6C - s * sp64; sp14 = b; sp10 = a; sp1C = e; sp18 = d;\n";
        let copy = "sp70 = sp20 * k; sp74 = sp24 * k; sp78 = sp28 * k; sp7C = 0.0f; sp80 = sp30 * k; sp84 = sp34 * k; sp88 = sp38 * k; sp8C = 0.0f; sp90 = sp40 * k; sp94 = sp44 * k; sp98 = t * k; sp9C = 0.0f; spA0 = to[0]; spA4 = to[1]; spA8 = to[2]; spAC = 1.0f; draw(&sp70); on = 1;";
        let t = child(&format!("{more}{turn}{MATRIX}{copy}")).unwrap();
        assert!(t.contains("quatToMtx(&q10, m20); { f32 m70[4][4]; m70[0][0] = m20[0][0] * k;") && t.contains("draw(m70); } on = 1;"), "{t}");
    }
}
