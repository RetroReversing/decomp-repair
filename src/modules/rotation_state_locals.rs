//! rotation_state_locals: a vector turned about two axes and back through one local a product, as three locals at a time.
//!
//! ```text
//! x = d.x; x0 = x * cA; t = -sA; z1 = z * cA; ..     x = d.x; y = d.y; z = d.z;
//! s = z1 + z0; z2 = s * u; a = x0 + x1; ..      ->   a = x * cA + z * -sA; b = y * cB + (x * sA + z * cA) * -sB; ..
//! P->y += oy * k; P->vy = oy * v; P->x += ..         x = a * cA + (..) * sA; ..   P->x += x * k; P->y += y * k; ..
//! ```
//!
//! Inlined helpers that turn a vector leave three values alive at a time: the vector, the turned vector, the result. A draft
//! has a local for each product and sum, each its own pseudo, so the registers are others. The three in the middle are
//! the only values all of the results are made from that are neither components read nor results; what is between them
//! (one axis's sum that the next uses twice) is written out where it is used. The stores of the results follow in the
//! order of the members, where the draft has the scheduler's.
//!
//! Why no rule: the sums are expanded through any number of locals in any order, and the middle three are found in the
//! graph of the values.
use super::c_tree::{asg, bin, bodies_mut, each, each_expr, id, map_body, own, read, rewritten, subst, un, walk, Ty, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "rotation_state_locals";
/// The fewest statements the values are spread over, and the most nodes looked at.
const SHORTEST: usize = 8;
const MOST: usize = 200;
/// The longest result written out whole, in nodes, and the most sums the middle is looked for among.
const LONGEST: usize = 600;
const SUMS: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 131,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

#[derive(Clone, PartialEq, Debug)]
enum N {
    Leaf(E),
    Neg(usize),
    Bin(&'static str, usize, usize),
}

#[derive(Default)]
struct Graph {
    nodes: Vec<N>,
}

impl Graph {
    fn add(&mut self, n: N) -> usize {
        if let Some(k) = self.nodes.iter().position(|m| *m == n) {
            return k;
        }
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    /// The value of an expression, or nothing when it has another operation than these.
    fn value(&mut self, e: &E, now: &BTreeMap<String, usize>) -> Option<usize> {
        if self.nodes.len() > MOST {
            return None;
        }
        Some(match e {
            E::Id(n) if now.contains_key(n) => now[n],
            E::Un("-", a) => {
                let a = self.value(a, now)?;
                self.add(N::Neg(a))
            }
            E::Bin(op @ ("+" | "-" | "*"), a, b) => {
                let (a, b) = (self.value(a, now)?, self.value(b, now)?);
                self.add(N::Bin(op, a, b))
            }
            e if pure(e) && matches!(e, E::Id(_) | E::Flt(_) | E::Mem(..)) => self.add(N::Leaf(e.clone())),
            _ => return None,
        })
    }

    fn kids(&self, n: usize) -> Vec<usize> {
        match self.nodes[n] {
            N::Leaf(_) => vec![],
            N::Neg(a) => vec![a],
            N::Bin(_, a, b) => vec![a, b],
        }
    }

    /// Whether `n` is made from any of `from` without going through `stop`.
    fn reaches(&self, n: usize, from: &[usize], stop: &[usize]) -> bool {
        // (a node's parts always come before it)
        let mut yes = vec![false; n + 1];
        for k in 0..=n {
            yes[k] = !stop.contains(&k) && (from.contains(&k) || self.kids(k).iter().any(|k| yes[*k]));
        }
        yes[n]
    }

    /// How long the value is, written out whole.
    fn length(&self, n: usize) -> usize {
        let mut long = vec![1usize; n + 1];
        for k in 0..=n {
            long[k] = self.kids(k).iter().fold(1, |m, k| m.saturating_add(long[*k]));
        }
        long[n]
    }

    /// The value written with `names` for the nodes they hold: held values before sums, a held value before its factor.
    fn show(&self, n: usize, names: &[(usize, String)]) -> E {
        if let Some((_, name)) = names.iter().find(|x| x.0 == n) {
            return id(name);
        }
        let rank = |k: usize| names.iter().position(|x| self.holds(k, x.0)).unwrap_or(names.len());
        let sum = |k: usize| self.inner_sum(k, names);
        match &self.nodes[n] {
            N::Leaf(e) => e.clone(),
            N::Neg(a) => un("-", self.show(*a, names)),
            N::Bin(op, a, b) => {
                let (mut a, mut b) = (*a, *b);
                let turn = match *op {
                    "+" => (sum(b), rank(b)) < (sum(a), rank(a)),
                    "*" => rank(a) == names.len() && rank(b) < names.len(),
                    _ => false,
                };
                if turn {
                    std::mem::swap(&mut a, &mut b);
                }
                bin(op, self.show(a, names), self.show(b, names))
            }
        }
    }

    fn holds(&self, n: usize, what: usize) -> bool {
        self.reaches(n, &[what], &[])
    }

    /// A product with a sum in it that no name holds.
    fn inner_sum(&self, n: usize, names: &[(usize, String)]) -> bool {
        !names.iter().any(|x| x.0 == n) && (matches!(self.nodes[n], N::Bin("+" | "-", ..)) || self.kids(n).iter().any(|k| self.inner_sum(*k, names)))
    }
}

/// Where a member stands beside others: `x`, `y`, `z`, or the number its name ends in.
fn place(m: &str) -> Option<i64> {
    match m {
        "x" => Some(0),
        "y" => Some(1),
        "z" => Some(2),
        _ => {
            let digits: String = m.chars().rev().take_while(|c| c.is_ascii_hexdigit()).collect::<Vec<_>>().into_iter().rev().collect();
            i64::from_str_radix(&digits, 16).ok()
        }
    }
}

/// `v = E;`
fn set(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// A store to a member that reads one of the results: the member, and which.
fn result_store<'a>(s: &'a S, outs: &[String]) -> Option<(&'a E, i64, usize)> {
    let S::Expr(E::Asg("=" | "+=" | "-=", a, v)) = s else { return None };
    let E::Mem(_, m, _) = &**a else { return None };
    let mut read = BTreeSet::new();
    walk(v, &mut |e| if let E::Id(n) = e {
        read.extend(outs.iter().position(|o| o == n));
    });
    (read.len() == 1 && pure(v)).then(|| Some((&**a, place(m)?, *read.first()?)))?
}

struct Made {
    list: Vec<S>,
    /// The names the function needs, and those the run had.
    fresh: Vec<String>,
    gone: BTreeSet<String>,
}

/// The run of `list[from..to]` (its statements in `run`) as states of three.
fn states(list: &[S], from: usize, to: usize, run: &[S], floats: &BTreeMap<String, Ty>, taken: &BTreeSet<String>, outside: &dyn Fn(&str) -> usize) -> Option<Made> {
    let mut g = Graph::default();
    let mut now: BTreeMap<String, usize> = BTreeMap::new();
    let mut order = vec![];
    let set_here: BTreeSet<&str> = run.iter().filter_map(set).map(|s| s.0).collect();
    for (n, e) in run.iter().filter_map(set) {
        let mut early = false;
        walk(e, &mut |e| if let E::Id(x) = e {
            early |= set_here.contains(x.as_str()) && !now.contains_key(x);
        });
        if early || !floats.contains_key(n) {
            return None;
        }
        let v = g.value(e, &now)?;
        now.insert(n.to_string(), v);
        order.push(v);
    }
    // the results: what the statements after the run read, and nothing before it does
    let mut outs: Vec<String> = now.keys().filter(|n| outside(n) > 0).cloned().collect();
    if outs.len() != 3 {
        return None;
    }
    let stores = list[to..].iter().take_while(|s| result_store(s, &outs).is_some()).count();
    let after = &list[to..to + stores];
    let first = |o: &String| after.iter().filter_map(|s| result_store(s, &outs)).filter(|r| outs[r.2] == *o).map(|r| r.1).min();
    let mut placed: Vec<(i64, String)> = outs.iter().map(|o| Some((first(o)?, o.clone()))).collect::<Option<_>>()?;
    placed.sort();
    outs = placed.into_iter().map(|p| p.1).collect();
    let ends: Vec<usize> = outs.iter().map(|o| now[o]).collect();
    if ends.iter().any(|e| g.length(*e) > LONGEST) {
        return None;
    }
    // the components: x, y and z of one record
    let mut inputs: BTreeMap<String, Vec<(i64, usize)>> = BTreeMap::new();
    for (k, n) in g.nodes.iter().enumerate() {
        if let N::Leaf(E::Mem(r, m, _)) = n {
            if let (Some(p), true) = (place(m), ends.iter().any(|e| g.holds(*e, k))) {
                inputs.entry(format!("{r:?}")).or_default().push((p, k));
            }
        }
    }
    let mut parts = inputs.into_values().find(|v| v.len() == 3)?;
    parts.sort();
    let parts: Vec<usize> = parts.into_iter().map(|p| p.1).collect();
    // the middle: three sums, each made of the components, that the results are made of and of nothing else
    let sums: Vec<usize> = (0..g.nodes.len())
        .filter(|&k| {
            let n = if let N::Neg(a) = g.nodes[k] { &g.nodes[a] } else { &g.nodes[k] };
            matches!(n, N::Bin("+" | "-", ..)) && !ends.contains(&k) && g.reaches(k, &parts, &[]) && ends.iter().any(|e| g.holds(*e, k))
        })
        .collect();
    if sums.len() > SUMS {
        return None;
    }
    let mut middle = None;
    for (i, a) in sums.iter().enumerate() {
        for (j, b) in sums.iter().enumerate().skip(i + 1) {
            for c in &sums[j + 1..] {
                let cut = [*a, *b, *c];
                let apart = cut.iter().all(|x| cut.iter().all(|y| x == y || !g.holds(*x, *y)));
                let twice = |n: usize| (0..g.nodes.len()).filter(|&k| ends.iter().any(|e| g.holds(*e, k))).map(|k| g.kids(k).iter().filter(|x| **x == n).count()).sum::<usize>() > 1;
                if apart && cut.iter().all(|n| twice(*n)) && ends.iter().all(|e| !g.reaches(*e, &parts, &cut)) {
                    middle = Some(cut);
                }
            }
        }
    }
    let mut middle = middle?;
    middle.sort_by_key(|n| order.iter().position(|o| o == n));
    let gone: BTreeSet<String> = now.keys().cloned().collect();
    let free = |want: &str| {
        let mut n = want.to_string();
        while taken.contains(&n) && !gone.contains(&n) {
            n.insert_str(0, "turned_");
        }
        n
    };
    let vector = ["x", "y", "z"].map(free);
    let state = ["a", "b", "c"].map(free);
    let held = |nodes: &[usize], names: &[String; 3]| nodes.iter().copied().zip(names.iter().cloned()).collect::<Vec<_>>();
    let (parts, turned) = (held(&parts, &vector), held(&middle, &state));
    let mut out = list[..from].to_vec();
    out.extend(parts.iter().map(|(n, name)| asg(id(name), g.show(*n, &[]))));
    let mut signs = vec![];
    for (n, name) in &turned {
        // a sum turned round is that in a statement of its own, after all three
        let inner = if let N::Neg(a) = g.nodes[*n] {
            signs.push(asg(id(name), un("-", id(name))));
            a
        } else {
            *n
        };
        out.push(asg(id(name), g.show(inner, &parts)));
    }
    out.extend(signs);
    out.extend(ends.iter().zip(&vector).map(|(n, name)| asg(id(name), g.show(*n, &turned))));
    let mut stores: Vec<(i64, S)> = after.iter().filter_map(|s| Some((result_store(s, &outs)?.1, s.clone()))).collect();
    let targets: Vec<&E> = after.iter().filter_map(|s| Some(result_store(s, &outs)?.0)).collect();
    let steady = after.iter().filter_map(|s| if let S::Expr(E::Asg(_, _, v)) = s { Some(v) } else { None }).all(|v| {
        let mut good = true;
        walk(v, &mut |e| good &= !targets.contains(&e));
        good
    });
    if steady && targets.iter().enumerate().all(|(k, t)| !targets[..k].contains(t)) {
        stores.sort_by_key(|s| s.0);
    }
    let mut rest: Vec<S> = stores.into_iter().map(|s| s.1).collect();
    for (old, k) in outs.iter().zip(0..) {
        map_body(&mut rest, &mut |e| subst(e, old, &id(&format!("__result{k}"))));
    }
    for (k, name) in vector.iter().enumerate() {
        map_body(&mut rest, &mut |e| subst(e, &format!("__result{k}"), &id(name)));
    }
    // a result read later than its stores keeps the draft as it is
    let read = |o: &String| after.iter().flat_map(own).map(|e| {
        let mut n = 0;
        walk(e, &mut |e| n += usize::from(matches!(e, E::Id(x) if x == o)));
        n
    }).sum::<usize>();
    if outs.iter().any(|o| read(o) != outside(o)) {
        return None;
    }
    out.extend(rest);
    out.extend_from_slice(&list[to + after.len()..]);
    Some(Made { list: out, fresh: vector.into_iter().chain(state).collect(), gone })
}

fn count(body: &[S], name: &str) -> usize {
    let mut k = 0;
    each_expr(body, &mut |e| k += usize::from(matches!(e, E::Id(x) if x == name)));
    k
}

fn go(list: &mut Vec<S>, whole: &[S], floats: &BTreeMap<String, Ty>, taken: &BTreeSet<String>) -> Option<Made> {
    for k in 0..list.len() {
        let (to, run) = match &list[k] {
            S::Block(b) if b.iter().all(|s| set(s).is_some() || matches!(s, S::Decl(v) if v.iter().all(|v| v.init.is_none()))) => {
                (k + 1, b.iter().filter(|s| set(s).is_some()).cloned().collect::<Vec<_>>())
            }
            s if set(s).is_some() => {
                let n = list[k..].iter().take_while(|s| set(s).is_some()).count();
                (k + n, list[k..k + n].to_vec())
            }
            _ => continue,
        };
        if run.len() >= SHORTEST {
            let outside = |n: &str| count(whole, n) - count(&run, n);
            if let Some(mut made) = states(list, k, to, &run, floats, taken, &outside) {
                *list = std::mem::take(&mut made.list);
                return Some(made);
            }
        }
    }
    list.iter_mut().find_map(|s| bodies_mut(s).into_iter().find_map(|b| go(b, whole, floats, taken)))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut taken: BTreeSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    let mut floats: BTreeMap<String, Ty> = BTreeMap::new();
    let mut bad = false;
    each(&func.body, &mut |s| match s {
        S::Raw(_) => bad = true,
        S::Decl(vars) => {
            for v in vars {
                bad |= !taken.insert(v.name.clone());
                if v.ty.is_float() && v.ty.ptr == 0 && v.ty.dims.is_empty() && v.init.is_none() && v.storage.is_empty() && !v.ty.quals.contains("volatile") {
                    floats.insert(v.name.clone(), v.ty.clone());
                }
            }
        }
        _ => {}
    });
    each_expr(&func.body, &mut |e| if let E::Id(n) = e {
        taken.insert(n.clone());
    });
    if bad || floats.len() < 6 {
        return vec![];
    }
    let mut body = func.body.clone();
    let Some(made) = go(&mut body, &func.body, &floats, &taken) else { return vec![] };
    let Some(ty) = made.gone.iter().find_map(|n| floats.get(n)).cloned() else { return vec![] };
    fn dropped(list: &mut Vec<S>, gone: &BTreeSet<String>) {
        for s in list.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| !gone.contains(&v.name));
            }
            bodies_mut(s).into_iter().for_each(|b| dropped(b, gone));
        }
        list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
    dropped(&mut body, &made.gone);
    let first = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    for (k, n) in made.fresh.iter().enumerate() {
        body.insert(first + k, S::Decl(vec![Var { ty: ty.clone(), name: n.clone(), init: None, storage: String::new() }]));
    }
    vec![(cs(FAMILY), rewritten(source, &unit, &func, &body))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "rotation_state_locals.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURNED: &str = "typedef struct { f32 x, y, z; } V;\ntypedef struct { f32 x, y, z; } P;\nextern f32 CA, SA, CB, SB;\nvoid f(P *p, V *d, f32 k) {\n    f32 x0, x1, y0, y1, z0, z1, s, a, b, c, u, ox, oy, oz;\n\n    x0 = d->x * CA;\n    x1 = d->z * -SA;\n    z0 = d->x * SA;\n    z1 = d->z * CA;\n    s = z1 + z0;\n    y0 = d->y * CB;\n    y1 = d->y * SB;\n    a = x0 + x1;\n    b = -(y0 + s * -SB);\n    c = y1 + s * CB;\n    u = b * -SB + c * CB;\n    ox = a * CA + u * SA;\n    oz = a * -SA + u * CA;\n    oy = b * CB + c * SB;\n    p->y += oy * k;\n    p->x += ox * k;\n    p->z += oz * k;\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn products_are_three_states_of_the_vector() {
        let out = all(TURNED);
        let want = "    x = d->x;\n    y = d->y;\n    z = d->z;\n    a = x * CA + z * -SA;\n    b = y * CB + (x * SA + z * CA) * -SB;\n    c = y * SB + (x * SA + z * CA) * CB;\n    b = -b;\n    x = a * CA + (b * -SB + c * CB) * SA;\n    y = b * CB + c * SB;\n    z = a * -SA + (b * -SB + c * CB) * CA;\n    p->x += x * k;\n    p->y += y * k;\n    p->z += z * k;\n}";
        assert!(out[0].contains(want), "{}", out[0]);
        assert!(!out[0].contains("x0") && !out[0].contains("oz"));
    }

    #[test]
    fn a_result_read_elsewhere_or_a_run_without_a_middle_stays() {
        assert!(all(&TURNED.replace("    p->z += oz * k;\n", "    p->z += oz * k;\n    g(oz);\n")).is_empty());
        assert!(all(&TURNED.replace("    u = b * -SB + c * CB;\n", "    u = b * -SB + d->x * CB;\n")).is_empty());
    }
}
