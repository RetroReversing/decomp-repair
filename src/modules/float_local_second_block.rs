//! float_local_second_block: a float local that lives in one block, used in a later one by a value the compiler folds away.
//!
//! ```text
//! d = 728.0f - c;                                  d = 728.0f;
//! r = f(d * k);                                    d -= c;
//! a->y = b + s - sqrtf(N - d * d);                 r = f(d * k);
//! q = t ? g(c) : h(c);                     ->      a->y = b + s - sqrtf(N - (d *= d));
//! e->y = b + s - sqrtf(M - c * c);                 q = t ? g(c) : h(c);
//!                                                  d = -sqrtf(M - c * c);
//!                                                  e->y = b + s + d;
//! ```
//!
//! GCC 2.x hands out registers twice: local-alloc gives them to the values of one block first, global-alloc gives the others
//! what is left. Of two values that live in one block, the one with more uses for its length takes the first register, and
//! no spelling inside the block changes that. A use in another block makes the value global, so it is served later. When the
//! target shows no other value in its register there, that use left nothing behind: `d = -E; X + d` is `X - E`, which
//! combine writes as one `sub.s`, after flow has counted `d` in two blocks. The last use in place and a definition in two
//! steps change how often the local is set, which is what global-alloc weighs, and only the three together may be right, so
//! each place has a child with the first, with two and with all.
//!
//! A rule can't say it: the local must live in one block and be dead at a place in a later one, found over the
//! statements, and how the last use and the definition change goes into the same child.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "float_local_second_block";
const PLACES: usize = 6;
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 150,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn mentions(s: &S, n: &str) -> bool {
    let mut any = false;
    each_expr(std::slice::from_ref(s), &mut |e| any |= matches!(e, E::Id(m) if m == n));
    any
}

/// Whether the statement ends a block somewhere inside.
fn branches(s: &S) -> bool {
    let mut any = !matches!(s, S::Expr(_) | S::Decl(_));
    each_expr(std::slice::from_ref(s), &mut |e| any |= matches!(e, E::Tern(..) | E::Bin("&&" | "||", ..)));
    any
}

fn count(e: &E, f: &dyn Fn(&E) -> bool) -> usize {
    let mut n = 0;
    walk(e, &mut |x| n += f(x) as usize);
    n
}

fn writes(e: &E) -> bool {
    count(e, &|x| matches!(x, E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Comma(..))) > 0
}

fn calls(e: &E) -> usize {
    count(e, &|x| matches!(x, E::Call(..)))
}

/// Worked out in double, or by a call whose type isn't known: a float local would round it.
fn wide(e: &E) -> bool {
    match e {
        E::Cast(..) | E::Id(_) | E::Mem(..) | E::Index(..) | E::Un("*", _) | E::Num(..) => false,
        E::Flt(t) => !t.ends_with(['f', 'F']),
        E::Call(f, _) => !matches!(&**f, E::Id(n) if matches!(n.as_str(), "sqrtf" | "fabsf" | "__builtin_fabsf" | "__builtin_sqrtf")),
        e => kids(e).into_iter().any(wide),
    }
}

/// The `k`th `X - E` of a value as `X + d`, and its `E`. Not in what is only sometimes worked out.
fn turned(e: E, k: &mut usize, d: &str, got: &mut Option<E>) -> E {
    match e {
        E::Bin("-", a, b) if got.is_none() => {
            if !matches!(*b, E::Num(..) | E::Flt(_)) && !writes(&b) && !wide(&b) {
                if *k == 0 {
                    *got = Some(*b);
                    return bin("+", *a, id(d));
                }
                *k -= 1;
            }
            let a = turned(*a, k, d, got);
            let b = turned(*b, k, d, got);
            bin("-", a, b)
        }
        E::Tern(..) | E::Bin("&&" | "||", ..) => e,
        e => map_kids(e, &mut |x| turned(x, k, d, got)),
    }
}

struct Search<'a> {
    d: &'a str,
    unit: &'a Unit,
    floats: &'a BTreeSet<String>,
    /// How many places were passed, and the one to change.
    seen: usize,
    want: usize,
    done: bool,
}

impl Search<'_> {
    /// Whether subtracting `e` is float arithmetic, as far as its text says.
    fn float(&self, e: &E) -> bool {
        let mut any = false;
        walk(e, &mut |x| any |= match x {
            E::Id(n) => self.floats.contains(n),
            E::Flt(_) => true,
            E::Cast(t, _) => self.unit.plain(t).is_float() && t.ptr == 0,
            _ => false,
        });
        any
    }

    fn list(&mut self, b: &mut Vec<S>) {
        let mut at = 0;
        while at < b.len() && !self.done {
            if let S::Expr(E::Asg(op, to, v)) = &b[at] {
                let (op, to, v) = (*op, (**to).clone(), (**v).clone());
                let mut which = 0;
                loop {
                    let mut got = None;
                    let value = turned(v.clone(), &mut { which }, self.d, &mut got);
                    let Some(e) = got else { break };
                    which += 1;
                    // the value moves above the rest of the statement: nothing there may write, nor call beside its own call
                    let rest = calls(&v) + calls(&to) - calls(&e);
                    if writes(&v) || writes(&to) || calls(&e) > 0 && rest > 0 || rest > 0 && !still(&e) || !self.float(&e) {
                        continue;
                    }
                    if self.seen == self.want {
                        b[at] = S::Expr(E::Asg(op, Box::new(to), Box::new(value)));
                        b.insert(at, asg(id(self.d), un("-", e)));
                        self.done = true;
                        return;
                    }
                    self.seen += 1;
                }
            }
            for x in bodies_mut(&mut b[at]) {
                self.list(x);
            }
            at += 1;
        }
    }
}

/// Reads no memory, so a call before it changes nothing.
fn still(e: &E) -> bool {
    count(e, &|x| matches!(x, E::Mem(..) | E::Index(..) | E::Un("*", _) | E::Call(..))) == 0
}

/// `d * d`, the last read of `d` in the run, as `d *= d`.
fn squared(b: &mut [S], d: &str) -> bool {
    fn go(e: E, d: &str, hit: &mut bool) -> E {
        match e {
            E::Bin("*", a, b) if *a == id(d) && *b == id(d) => {
                *hit = true;
                E::Asg("*=", a, b)
            }
            e => map_kids(e, &mut |x| go(x, d, hit)),
        }
    }
    let Some(last) = b.iter().rposition(|s| mentions(s, d)) else { return false };
    let S::Expr(e) = &b[last] else { return false };
    if count(e, &|x| *x == id(d)) != 2 {
        return false;
    }
    let mut hit = false;
    let new = go(e.clone(), d, &mut hit);
    b[last] = S::Expr(new);
    hit
}

/// `d = K - c;` as `d = K; d -= c;`.
fn staged(b: &mut Vec<S>, d: &str) -> bool {
    let Some(at) = b.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(d))) else { return false };
    let S::Expr(E::Asg(_, _, v)) = &b[at] else { return false };
    let E::Bin(op @ ("-" | "+"), k, c) = &**v else { return false };
    let step = if *op == "-" { "-=" } else { "+=" };
    if uses(v, d) || writes(v) || wide(k) || wide(c) {
        return false;
    }
    let new = [asg(id(d), (**k).clone()), S::Expr(E::Asg(step, Box::new(id(d)), c.clone()))];
    b.splice(at..=at, new);
    true
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut barred = false;
    let mut addressed = BTreeSet::new();
    let mut vars: Vec<&Var> = func.params.iter().collect();
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter()),
        S::Raw(_) | S::Label(_) | S::Goto(_) => barred = true,
        _ => {}
    });
    each_expr(&func.body, &mut |e| if let E::Un("&", a) = e { if let E::Id(n) = &**a { addressed.insert(n.clone()); } });
    if barred {
        return vec![];
    }
    let single = |v: &&&Var| v.ty.ptr == 0 && v.ty.dims.is_empty() && v.ty.func.is_none() && unit.plain(&v.ty).is_float();
    let floats: BTreeSet<String> = vars.iter().filter(single).map(|v| v.name.clone()).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for v in vars.iter().filter(single) {
        let d = &v.name;
        let twice = vars.iter().filter(|w| w.name == *d).count() > 1;
        if twice || addressed.contains(d) || v.ty.quals.contains("volatile") || v.storage == "static" || v.init.is_some() || unit.size(&v.ty) != Some(4) || func.params.iter().any(|p| p.name == *d) {
            continue;
        }
        let at: Vec<usize> = (0..func.body.len()).filter(|&k| !matches!(func.body[k], S::Decl(_)) && mentions(&func.body[k], d)).collect();
        let (Some(&first), Some(&last)) = (at.first(), at.last()) else { continue };
        // one block, from its set to its last read, and a block's end between it and what follows
        if first == last || !matches!(&func.body[first], S::Expr(E::Asg("=", a, _)) if **a == id(d)) || func.body[first..=last].iter().any(branches) {
            continue;
        }
        let Some(end) = (last + 1..func.body.len()).find(|&k| branches(&func.body[k])) else { continue };
        for want in 0..PLACES {
            let mut tail = func.body[end..].to_vec();
            let mut s = Search { d, unit: &unit, floats: &floats, seen: 0, want, done: false };
            s.list(&mut tail);
            if !s.done {
                break;
            }
            for (square, stage) in [(false, false), (true, false), (true, true), (false, true)] {
                let mut head = func.body[..end].to_vec();
                if square && !squared(&mut head[..=last], d) || stage && !staged(&mut head, d) {
                    continue;
                }
                head.extend(tail.iter().cloned());
                let text = rewritten(source, &unit, &func, &head);
                if out.len() < LIMIT && !out.iter().any(|o| o.1 == text) {
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_local_second_block.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("typedef struct {{ f32 x; f32 y; f32 z; }} V;\nf32 f(f32);\nf32 sqrtf(f32);\nvoid g(V *a, V *b, f32 c, s32 t) {{\n    f32 d;\n    f32 r;\n\n{body}}}\n");
        variants(&cs(&source), &cs("g"), &[]).into_iter().map(|c| c.1.into_iter().collect()).collect()
    }

    const HEAD: &str = "    d = 7.0f - c;\n    r = f(d * 0.5f);\n    a->y = b->y - sqrtf(9.0f - d * d);\n";

    #[test]
    fn the_local_holds_a_folded_value_in_a_later_block() {
        let out = run(&format!("{HEAD}    r = t ? f(r) : f(c);\n    a->z = b->z + r - sqrtf(8.0f - c * c);\n"));
        let tail = "    d = -sqrtf(8.0f - c * c);\n    a->z = b->z + r + d;\n";
        assert!(out[0].contains(tail) && out[0].contains("    d = 7.0f - c;\n") && out[0].contains("9.0f - d * d"), "{}", out[0]);
        assert!(out[1].contains(tail) && out[1].contains("9.0f - (d *= d)"), "{}", out[1]);
        assert!(out[2].contains(tail) && out[2].contains("    d = 7.0f;\n    d -= c;\n") && out[2].contains("(d *= d)"), "{}", out[2]);
        // the subtraction inside the root is a second place
        assert_eq!(out.len(), 8);
        assert!(out[4].contains("    d = -(c * c);\n    a->z = b->z + r - sqrtf(8.0f + d);\n"), "{}", out[4]);
    }

    #[test]
    fn not_where_it_is_still_read_or_in_the_same_block() {
        assert!(run(&format!("{HEAD}    a->z = b->z - sqrtf(8.0f - c * c);\n")).is_empty());
        assert!(run(&format!("{HEAD}    r = t ? f(r) : f(c);\n    a->z = b->z - sqrtf(8.0f - c * c);\n    a->x = d;\n")).is_empty());
    }

    #[test]
    fn not_a_value_a_call_could_change_nor_one_worked_out_in_double() {
        let after = |s: &str| run(&format!("{HEAD}    r = t ? f(r) : f(c);\n{s}"));
        assert!(after("    a->z = f(r) - (f32) b->x;\n").is_empty());
        assert!(after("    a->z = r - sqrt(c);\n").is_empty());
        assert!(after("    a->z = r - 2.0f;\n").is_empty());
        assert!(!after("    a->z = r - c;\n").is_empty());
    }
}
