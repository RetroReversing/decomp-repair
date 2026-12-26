//! Rust-only repair: every nested guard that ends in the function's `return X;`, in both arms of an `if` too, written as
//! the early return it was, and what several arms then end with written once.
//!
//! ```text
//! if (a) {                                         if (a) {
//!     if (!(x < lo) && !(hi < x)) {                    if (x < lo || hi < x) {
//!         S;                                               return r;
//!         if (y < h) {                                 }
//!             T;                                       S;
//!         }                              ->            if (!(y < h)) {
//!     }                                                    return r;
//! } else if (b) {                                      }
//!     ..                                               T;
//! }                                                } else if (b) {
//! return r;                                            ..
//!                                                  }
//!                                                  return r;
//! ```
//!
//! m2c knows no early return where every failed test goes on to one block at the end, so it nests what the game wrote flat.
//! The value matters when it is a record returned through memory or a local set on the way: each `return` copies it, and
//! jump2 merges the copies, with other registers than one copy that all paths reach. A Nintendo 64 line-against-box test
//! (KMC GCC 2.7.2 `-O2`, a record of three floats) is 0 with a return at each test and 3230 with all of them jumping to
//! one. `guard_tail_return_hoist` turns the guards at the function's own level round, not those in the arms, which have
//! to change together; `guard_ladder_early_exit` wants a label.
//!
//! A JSON rule has no nesting: how deep the guards go and in how many arms differs per function.
//! What runs is the same: a turned test returns exactly where falling out of its block led. Orderings are turned as
//! `!(a < b)`, which is right for a float that is not a number.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "nested_tail_guards_return";
const LEAST: usize = 2;
const MOST: usize = 40;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// `!e`, without turning an ordering round.
fn negated(e: &E) -> E {
    match e {
        E::Un("!", a) => (**a).clone(),
        E::Bin("&&", a, b) => bin("||", negated(a), negated(b)),
        E::Bin("||", a, b) => bin("&&", negated(a), negated(b)),
        E::Bin("==", a, b) => E::Bin("!=", a.clone(), b.clone()),
        E::Bin("!=", a, b) => E::Bin("==", a.clone(), b.clone()),
        _ => un("!", e.clone()),
    }
}

/// Puts `found` with the declarations `body` starts with; `None` when a name there has another type.
fn declare(body: &mut Vec<S>, found: Vec<Var>) -> Option<()> {
    let at = body.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    for v in found.into_iter().rev() {
        let mine = body[..at].iter().find_map(|s| match s {
            S::Decl(all) => all.iter().find(|x| x.name == v.name),
            _ => None,
        });
        match mine {
            Some(x) if x.ty == v.ty && x.init.is_none() && v.init.is_none() => {}
            Some(_) => return None,
            None => body.insert(at, S::Decl(vec![v])),
        }
    }
    Some(())
}

/// Turns the guards at the end of `body`, which `leave` follows.
fn turned(body: &mut Vec<S>, leave: &S, count: &mut usize) -> Option<()> {
    let Some(last) = body.pop() else { return Some(()) };
    match last {
        S::If(c, a, b) if a.is_empty() && !b.is_empty() => {
            body.push(S::If(negated(&c), b, vec![]));
            turned(body, leave, count)?;
        }
        S::If(c, mut a, b) if b.is_empty() => {
            *count += 1;
            body.push(S::If(negated(&c), vec![leave.clone()], vec![]));
            turned(&mut a, leave, count)?;
            // what the block declared now stands behind a statement
            let mut held = vec![];
            for s in a {
                match s {
                    S::Decl(v) if v.iter().all(|v| v.init.is_none()) => held.extend(v),
                    S::Decl(_) | S::Raw(_) => return None,
                    s => body.push(s),
                }
            }
            declare(body, held)?;
        }
        S::If(c, mut a, mut b) => {
            turned(&mut a, leave, count)?;
            turned(&mut b, leave, count)?;
            body.push(S::If(c, a, b));
        }
        s => body.push(s),
    }
    Some(())
}

/// The statements all arms of an `if` end with, once after it; not for the function's own `if`s unless `outer`.
fn shared_ends(body: &mut Vec<S>, outer: bool, moved: &mut usize) -> Option<()> {
    let mut out = vec![];
    let mut held = vec![];
    for mut s in std::mem::take(body) {
        for b in bodies_mut(&mut s) {
            shared_ends(b, true, moved)?;
        }
        let mut after = vec![];
        if let (true, S::If(_, a, b)) = (outer, &mut s) {
            let same = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y && !matches!(x, S::Return(_) | S::Decl(_))).count();
            let mut same = same.min(a.len().min(b.len()).max(1) - 1);
            // a guard stays with what it guards: the shared part starts at a plain statement
            while same > 0 && !matches!(a[a.len() - same], S::Expr(_)) {
                same -= 1;
            }
            if same > 0 {
                after = a.split_off(a.len() - same);
                b.truncate(b.len() - same);
                *moved += 1;
                let mut names = vec![];
                each_expr(&after, &mut |e| {
                    if let E::Id(n) = e {
                        names.push(n.clone());
                    }
                });
                let mut both = [vec![], vec![]];
                for (arm, found) in [a, b].into_iter().zip(&mut both) {
                    for s in arm.iter_mut() {
                        if let S::Decl(v) = s {
                            found.extend(v.iter().filter(|v| names.contains(&v.name)).cloned());
                            v.retain(|v| !names.contains(&v.name));
                        }
                    }
                    arm.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
                }
                let [first, second] = both;
                if first != second || first.iter().any(|v| v.init.is_some()) {
                    return None;
                }
                held.extend(first);
            }
        }
        out.push(s);
        out.extend(after);
    }
    *body = out;
    declare(body, held)
}

/// `*(T *) ((s8 *) p + K)` in m2c's spelling, which other repairs read.
fn as_fields(body: &mut Vec<S>, text: &str) {
    if !text.contains("define M2C_FIELD") {
        return;
    }
    fn one(e: E) -> E {
        let e = map_kids(e, &mut one);
        if let E::Un("*", p) = &e {
            if let E::Cast(t, a) = &**p {
                if let E::Bin("+", b, k) = &**a {
                    if let E::Cast(c, b) = &**b {
                        if *c == Ty::to("s8") {
                            return E::Id(format!("M2C_FIELD({}, {}, {})", show(b), t.declare("").trim(), show(k)));
                        }
                    }
                }
            }
        }
        e
    }
    map_body(body, &mut one);
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let all = || -> Option<Vec<(Text, Text)>> {
        let part = view(source, name)?;
        let n: String = name.iter().collect();
        let (_, func) = read(source, header, &n)?;
        let mut body = func.body.clone();
        let mut names = vec![];
        each(&body, &mut |s| {
            if let S::Decl(v) = s {
                names.extend(v.iter().map(|v| v.name.clone()));
            }
        });
        let leave = match body.last() {
            Some(S::Return(Some(E::Id(x)))) if names.contains(x) => body.pop()?,
            Some(S::Return(Some(E::Num(..)))) => body.pop()?,
            Some(S::Return(None)) => body.pop()?,
            Some(S::If(..)) if func.ret == Ty::of("void") => S::Return(None),
            _ => return None,
        };
        let mut count = 0;
        turned(&mut body, &leave, &mut count)?;
        if count < LEAST || count > MOST {
            return None;
        }
        let write = |body: &[S]| {
            let mut body = body.to_vec();
            if !matches!(leave, S::Return(None)) {
                body.push(leave.clone());
            }
            as_fields(&mut body, &source.iter().collect::<String>());
            let mut t: String = source[..part.opening].iter().collect();
            t.push_str("{\n");
            print(&body, 1, &mut t);
            t.push('}');
            t.extend(&source[func.end..]);
            (cs(FAMILY), cs(&t))
        };
        let mut out = vec![];
        for outer in [false, true] {
            let mut once = body.clone();
            let mut moved = 0;
            if shared_ends(&mut once, outer, &mut moved).is_some() && moved > 0 {
                let child = write(&once);
                if !out.contains(&child) {
                    out.push(child);
                }
            }
        }
        out.push(write(&body));
        Some(out)
    };
    all().unwrap_or_default()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_tail_guards_return.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn turns_the_guards_of_both_arms_and_writes_equal_ends_once() {
        let found = texts("s32 f(f32 x, f32 y, s32 k) {\n    s32 r;\n    r = 0;\n    if (k & 1) {\n        if (!(x < 1.0f) && !(2.0f < x)) {\n            g(1);\n            if (k & 4) {\n                if (x <= y) {\n                } else {\n                    r = 1;\n                }\n            } else if (!(3.0f < y)) {\n                r = 1;\n            }\n        }\n    } else if (k != 2) {\n        g(2);\n    }\n    return r;\n}\n");
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0],
            "s32 f(f32 x, f32 y, s32 k) { s32 r; r = 0; if (k & 1) { if (x < 1.0f || 2.0f < x) { return r; } g(1); if (k & 4) { if (x <= y) { return r; } } else if (3.0f < y) { return r; } r = 1; } else { if (k == 2) { return r; } g(2); } return r; }"
        );
        assert_eq!(found[1].matches("r = 1;").count(), 2);
        // a block's own local moves up with the block it was in
        let found = texts("void f(s32 a, s32 b) {\n    if (a) {\n        g(1);\n        if (b) {\n            s32 t;\n            t = g(2);\n            g(t);\n        }\n    }\n}\n");
        assert_eq!(found, vec!["void f(s32 a, s32 b) { s32 t; if (!a) { return; } g(1); if (!b) { return; } t = g(2); g(t); }"]);
    }

    #[test]
    fn leaves_one_guard_and_a_computed_result() {
        assert!(texts("void f(s32 a) {\n    if (a) {\n        g(a);\n    }\n}\n").is_empty());
        assert!(texts("s32 f(s32 a, s32 b) {\n    if (a) {\n        g(a);\n        if (b) {\n            g(b);\n        }\n    }\n    return a + b;\n}\n").is_empty());
    }

    #[test]
    fn an_ordering_is_not_turned_round() {
        let found = texts("void f(f32 a, f32 b) {\n    if (a < b) {\n        g(1);\n        if (b < a) {\n            g(2);\n        }\n    }\n}\n");
        assert_eq!(found, vec!["void f(f32 a, f32 b) { if (!(a < b)) { return; } g(1); if (!(b < a)) { return; } g(2); }"]);
    }
}
