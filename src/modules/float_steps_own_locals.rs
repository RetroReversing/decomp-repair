//! float_steps_own_locals: a float worked out in steps on one local, each step on a local of its own.
//!
//! ```text
//! b = d * 0.5f;                              u_1 = f(a) * 0.5f;
//! u = f(a) * 0.5f;                           u_2 = s * (u_1 * c + 0.2f) * 0.01f;
//! u = s * (u * c + 0.2f) * 0.01f;            u_3 = x * u_2;
//! u = x * u;                          ->     b = d * 0.5f;
//! u += f(b) * 0.5f * c;                      u_4 = f(b) * 0.5f;
//!                                            u = u_3 + u_4 * c;
//! ```
//!
//! GCC gives a register to a local, not to a value. A local set again from itself is one register for the whole chain, and
//! `expand_binop` puts the operand that is also the target first, so `u = x * u` is computed as `u * x`; under
//! `-ffast-math`, `fold` regroups a long product as well. With a local for each step every value is set once and dies in
//! the next step: local-alloc ties them into one register all the same, and the operands stay as they were written. One
//! step split alone is mostly worse, so every chain of the function is split in one child. A second child also computes
//! what the chain reads first in its middle there (a value set above the chain's first call is kept in another register
//! across it), and a third gives a call's own product, `f(b) * 0.5f` in `.. + f(b) * 0.5f * c`, a local too.
//!
//! A rule can't say it: how many steps a chain has, which reads each fresh name takes and where a value above it is first
//! read are worked out over the statements of the block.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "float_steps_own_locals";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Names = BTreeSet<String>;

/// The local a statement sets and the value it gives it, `u += v;` as `u = u + v;`.
fn set(s: &S) -> Option<(&str, E)> {
    let S::Expr(E::Asg(op, a, v)) = s else { return None };
    let E::Id(n) = &**a else { return None };
    let op = match *op {
        "=" => return Some((n, (**v).clone())),
        "+=" => "+",
        "-=" => "-",
        "*=" => "*",
        "/=" => "/",
        _ => return None,
    };
    Some((n, bin(op, (**a).clone(), (**v).clone())))
}

/// Whether the statement changes `n` other than by [`set`], or in a way that isn't followed.
fn writes_inside(s: &S, n: &str) -> bool {
    let mut k = 0;
    each_expr(std::slice::from_ref(s), &mut |e| {
        k += matches!(e, E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if **a == id(n)) as usize;
    });
    k > set(s).map_or(0, |(m, _)| (m == n) as usize)
}

fn mentions(s: &S, n: &str) -> bool {
    let mut any = false;
    each_expr(std::slice::from_ref(s), &mut |e| any |= *e == id(n));
    any
}

/// No call, no write and no read of memory: it can stand anywhere its operands hold the same.
fn still(e: &E, locals: &Names) -> bool {
    let mut good = true;
    walk(e, &mut |x| good &= match x {
        E::Id(n) => locals.contains(n),
        E::Num(..) | E::Flt(_) | E::Bin(..) | E::Cast(..) | E::Un("-", _) => true,
        _ => false,
    });
    good
}

struct Splitter<'a> {
    floats: &'a Names,
    /// Scalar locals nothing takes the address of, the fresh ones too.
    locals: Names,
    taken: Names,
    fresh: Vec<(String, String)>,
    sink: bool,
    products: bool,
    chains: usize,
}

impl Splitter<'_> {
    fn name(&mut self, of: &str) -> String {
        let mut k = 1;
        while self.taken.contains(&format!("{of}_{k}")) {
            k += 1;
        }
        let made = format!("{of}_{k}");
        self.taken.insert(made.clone());
        self.locals.insert(made.clone());
        self.fresh.push((made.clone(), of.to_string()));
        made
    }

    /// The statements of one chain on `n` that starts at `from`: `n = E` without `n`, then `n` from itself, with nothing
    /// but plain statements between.
    fn chain(&self, b: &[S], from: usize) -> Option<(String, Vec<usize>)> {
        let (n, v) = set(&b[from])?;
        if !self.floats.contains(n) || uses(&v, n) || writes_inside(&b[from], n) {
            return None;
        }
        let mut steps = vec![from];
        for (k, s) in b.iter().enumerate().skip(from + 1) {
            if !matches!(s, S::Expr(_)) || writes_inside(s, n) {
                break;
            }
            match set(s) {
                Some((m, v)) if m == n && uses(&v, n) => steps.push(k),
                // a new value: what follows is another chain
                Some((m, _)) if m == n => break,
                _ => {}
            }
        }
        (steps.len() > 1).then(|| (n.to_string(), steps))
    }

    /// `f(b) * 0.5f` in `prev + f(b) * 0.5f * c`: the call with its literal, on a local of its own before the step.
    fn product(&mut self, e: E, n: &str, found: &mut Option<S>) -> E {
        if found.is_some() {
            return e;
        }
        match e {
            E::Bin("*", a, b) => {
                let inner = matches!(&*a, E::Bin("*", f, k) if matches!(**f, E::Call(..)) && matches!(**k, E::Flt(_) | E::Num(..)));
                if inner && still(&b, &self.locals) {
                    let own = self.name(n);
                    *found = Some(asg(id(&own), *a));
                    return bin("*", id(&own), *b);
                }
                E::Bin("*", a, b)
            }
            E::Bin(op @ ("+" | "-"), a, b) if still(&a, &self.locals) => {
                let b = self.product(*b, n, found);
                bin(op, *a, b)
            }
            e => e,
        }
    }

    fn list(&mut self, b: &mut Vec<S>) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| self.list(x));
        }
        let mut at = 0;
        while at < b.len() {
            let Some((n, steps)) = self.chain(b, at) else {
                at += 1;
                continue;
            };
            self.chains += 1;
            let last = *steps.last().unwrap();
            let mut now = n.clone();
            for k in at..=last {
                let old = std::mem::replace(&mut b[k], S::Break);
                b[k] = if steps.contains(&k) {
                    let value = subst(set(&old).unwrap().1, &n, &id(&now));
                    // the last value is the one the rest of the function reads
                    now = if k == last { n.clone() } else { self.name(&n) };
                    asg(id(&now), value)
                } else {
                    let mut one = vec![old];
                    map_body(&mut one, &mut |e| subst(e, &n, &id(&now)));
                    one.remove(0)
                };
            }
            let mut end = last;
            if self.products {
                if let S::Expr(E::Asg("=", a, v)) = b[last].clone() {
                    let mut found = None;
                    let v = self.product(*v, &n, &mut found);
                    if let Some(own) = found {
                        b[last] = S::Expr(E::Asg("=", a, Box::new(v)));
                        b.insert(last, own);
                        end += 1;
                    }
                }
            }
            if self.sink {
                self.sunk(b, at, end);
            }
            at = end + 1;
        }
    }

    /// The values set right above `b[from..=to]` and first read in its middle, computed where they are read.
    fn sunk(&self, b: &mut Vec<S>, from: usize, to: usize) {
        for k in (0..from).rev() {
            let Some((n, v)) = set(&b[k]) else { break };
            let n = n.to_string();
            if !matches!(&b[k], S::Expr(E::Asg("=", ..))) || !self.locals.contains(&n) || uses(&v, &n) || !still(&v, &self.locals) {
                continue;
            }
            let Some(first) = (k + 1..=to).find(|&j| mentions(&b[j], &n)).filter(|&j| j > from) else { continue };
            let operand = |s: &S| {
                let mut any = false;
                walk(&v, &mut |e| if let E::Id(m) = e { any |= set(s).map_or(false, |x| x.0 == m) || writes_inside(s, m) });
                any
            };
            if b[k + 1..first].iter().any(|s| !matches!(s, S::Expr(_)) || operand(s)) {
                continue;
            }
            let s = b.remove(k);
            b.insert(first - 1, s);
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut raw = false;
    let mut vars: Vec<Var> = func.params.clone();
    let mut taken: Names = lex(source).unwrap_or_default().into_iter().filter_map(|t| if let T::Id(n) = t.0 { Some(n) } else { None }).collect();
    taken.extend(unit.globals.keys().cloned());
    taken.extend(unit.typedefs.keys().cloned());
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    let mut twice: Names = Names::new();
    let mut seen: Names = Names::new();
    for v in &vars {
        if !seen.insert(v.name.clone()) {
            twice.insert(v.name.clone());
        }
    }
    let mut addressed = Names::new();
    each_expr(&func.body, &mut |e| if let E::Un("&", a) = e { if let E::Id(n) = &**a { addressed.insert(n.clone()); } });
    if raw {
        return vec![];
    }
    let scalar = |v: &&Var| v.ty.dims.is_empty() && v.ty.func.is_none() && !v.ty.quals.contains("volatile") && v.storage != "static" && !addressed.contains(&v.name) && !twice.contains(&v.name) && unit.record(&v.ty).is_none();
    let locals: Names = vars.iter().filter(scalar).map(|v| v.name.clone()).collect();
    let floats: Names = vars.iter().filter(scalar).filter(|v| v.ty.ptr == 0 && unit.plain(&v.ty).is_float()).map(|v| v.name.clone()).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (sink, products) in [(false, false), (true, false), (true, true), (false, true)] {
        let mut body = func.body.clone();
        let mut s = Splitter { floats: &floats, locals: locals.clone(), taken: taken.clone(), fresh: vec![], sink, products, chains: 0 };
        s.list(&mut body);
        if s.chains == 0 {
            return vec![];
        }
        let made: Vec<Var> = s.fresh.iter().map(|(own, of)| Var { ty: Ty { quals: String::new(), ..vars.iter().find(|v| v.name == *of).unwrap().ty.clone() }, name: own.clone(), init: None, storage: String::new() }).collect();
        // after the declarations: the locals the draft has keep their places
        let head = body.iter().position(|s| !matches!(s, S::Decl(_))).unwrap_or(body.len());
        body.insert(head, S::Decl(made));
        let text = rewritten(source, &unit, &func, &body);
        if !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_steps_own_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("f32 f(f32);\nf32 g(f32 a, f32 d, f32 c, f32 x) {{\n    f32 b, u;\n\n{body}    return u;\n}}\n");
        variants(&cs(&source), &cs("g"), &[]).into_iter().map(|c| c.1.into_iter().collect()).collect()
    }

    #[test]
    fn every_step_has_its_local_and_what_it_reads_late_is_worked_out_there() {
        let out = run("    b = d * 0.5f;\n    u = f(a) * 0.5f;\n    u = x * u;\n    u += f(b) * 0.5f * c;\n");
        assert_eq!(out.len(), 4, "{}", out.join("\n---\n"));
        assert!(out[0].contains("    b = d * 0.5f;\n    u_1 = f(a) * 0.5f;\n    u_2 = x * u_1;\n    u = u_2 + f(b) * 0.5f * c;\n"), "{}", out[0]);
        assert!(out[1].contains("    u_1 = f(a) * 0.5f;\n    u_2 = x * u_1;\n    b = d * 0.5f;\n    u = u_2 + f(b) * 0.5f * c;\n"), "{}", out[1]);
        assert!(out[2].contains("    u_2 = x * u_1;\n    b = d * 0.5f;\n    u_3 = f(b) * 0.5f;\n    u = u_2 + u_3 * c;\n"), "{}", out[2]);
    }

    #[test]
    fn a_chain_ends_at_a_new_value_and_at_a_branch() {
        assert!(run("    u = f(a);\n    u = f(c);\n").is_empty());
        assert!(run("    u = f(a);\n    if (c > 0.0f) {\n        u = u * x;\n    }\n").is_empty());
        let two = run("    u = f(a);\n    u = u * x;\n    b = u;\n    u = f(c);\n    u = u * b;\n");
        assert!(two[0].contains("u_1 = f(a);\n    u = u_1 * x;\n    b = u;\n    u_2 = f(c);\n    u = u_2 * b;\n"), "{}", two[0]);
    }

    #[test]
    fn a_value_whose_operands_change_or_an_addressed_local_stays() {
        let out = run("    b = d * 0.5f;\n    u = f(a);\n    d = 1.0f;\n    u += f(b);\n");
        assert!(out.iter().all(|t| t.contains("b = d * 0.5f;\n    u_1 = f(a);\n    d = 1.0f;\n")), "{}", out.join("\n---\n"));
        assert!(run("    u = f(a);\n    h(&u);\n    u = u * x;\n").is_empty());
    }
}
