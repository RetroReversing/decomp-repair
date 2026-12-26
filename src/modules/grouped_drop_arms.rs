//! Rust-only repair: one early way out that many tests share, kept once for each pointer the tests are about.
//!
//! ```text
//! for (..) {                                        for (..) {
//!     if (p == NULL || (p->f & 1) || !(p->f & 4)        if (p == NULL) { drop(c); continue; }
//!         || q == NULL || (q->f & 1)) {         ->      if (p->f & 1) goto drop_1;
//!         drop(c);                                      if (!(p->f & 4)) { drop_1: drop(c); continue; }
//!     } else {                                          if (q == NULL) goto drop_2;
//!         WORK                                          if (q->f & 1) { drop_2: drop(c); continue; }
//!     }                                                 WORK
//! }                                                 }
//! ```
//!
//! Also from the `else if` ladder with the same arm repeated. Written as one condition or as a ladder, GCC 2.7.2 merges
//! the tests on a bit of one word and keeps one block for the arm; the target has one block per group of tests, entered
//! by the group's earlier tests, so the source had gotos (a macro or an inlined check gives the same). A group starts
//! at a test of a pointer against NULL, or where the tests turn to another variable: both are offered. Case: the
//! contact loop of an N64 collision step (KMC GCC 2.7.2 -O2 -g), 2130 from the one condition and 2920 from the ladder,
//! 0 with the groups.
//!
//! A JSON rule cannot say it: the number of tests is open, they are sorted by what they read, and which jump leaves the
//! arm (`continue`, `return`, a label) depends on the statement's place in the function.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "grouped_drop_arms",
    families: &["grouped_drop_arms"],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "grouped_drop_arms";
const FEWEST: usize = 4;

/// How control goes on after a statement that ends its list.
#[derive(Clone, Copy, PartialEq)]
enum Exit {
    Continue,
    Return,
    /// Something follows: a label of its own.
    Label,
}

/// The tests that all lead to `arm`, and what runs when none holds.
struct Ladder {
    tests: Vec<E>,
    arm: Vec<S>,
    work: Vec<S>,
}

fn terms(e: &E, out: &mut Vec<E>) {
    match e {
        E::Bin("||", a, b) => {
            terms(a, out);
            terms(b, out);
        }
        e => out.push(e.clone()),
    }
}

fn plain_arm(arm: &[S]) -> bool {
    let mut free = true;
    each(arm, &mut |s| free &= matches!(s, S::Expr(_)));
    free && (1..=3).contains(&arm.len())
}

fn ladder(s: &S) -> Option<Ladder> {
    let S::If(c, a, b) = s else { return None };
    // `if (p) { ladder } else { arm }`
    if let ([inner @ S::If(..)], true) = (&a[..], plain_arm(b)) {
        if let Some(l) = ladder(inner).filter(|l| l.arm == *b) {
            let mut tests = vec![];
            terms(&not(c), &mut tests);
            tests.extend(l.tests);
            return Some(Ladder { tests, ..l });
        }
    }
    if !plain_arm(a) || b.is_empty() {
        return None;
    }
    let mut tests = vec![];
    terms(c, &mut tests);
    if let [inner @ S::If(..)] = &b[..] {
        if let Some(l) = ladder(inner).filter(|l| l.arm == *a) {
            tests.extend(l.tests);
            return Some(Ladder { tests, ..l });
        }
    }
    Some(Ladder { tests, arm: a.clone(), work: b.clone() })
}

/// The variable a test reads first.
fn root(e: &E) -> Option<String> {
    let mut found = None;
    walk(e, &mut |x| {
        if let (E::Id(n), None) = (x, &found) {
            if n != "NULL" {
                found = Some(n.clone());
            }
        }
    });
    found
}

fn null_test(e: &E) -> bool {
    match e {
        E::Un("!", p) => matches!(**p, E::Id(_)),
        E::Bin("==", p, z) => matches!(**p, E::Id(_)) && (matches!(**z, E::Num(0, _)) || matches!(&**z, E::Id(n) if n == "NULL")),
        _ => false,
    }
}

/// The ways to cut the tests into groups: how many each has.
fn groupings(tests: &[E]) -> Vec<Vec<usize>> {
    let cut = |starts: &dyn Fn(usize) -> bool| {
        let mut out = vec![0usize];
        for k in 0..tests.len() {
            if k > 0 && starts(k) {
                out.push(0);
            }
            *out.last_mut().unwrap() += 1;
        }
        out
    };
    let nulls = |k: usize| null_test(&tests[k]);
    let mut out: Vec<Vec<usize>> = vec![];
    // the first pointer's own test apart: an `if` around the rest
    let all = [cut(&|k| nulls(k) || k == 1 && nulls(0)), cut(&nulls), cut(&|k| root(&tests[k]) != root(&tests[k - 1]))];
    for g in all {
        if g.len() > 1 && g.iter().any(|&n| n > 1) && !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

fn labels(body: &[S]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    each(body, &mut |s| {
        if let S::Label(l) = s {
            out.insert(l.clone());
        }
    });
    out
}

fn written(l: &Ladder, groups: &[usize], exit: Exit, taken: &BTreeSet<String>) -> Vec<S> {
    let mut free = (1..).map(|k| format!("drop_{k}")).filter(|n| !taken.contains(n));
    let end = "drop_end".to_string();
    let leave = match exit {
        Exit::Continue => S::Continue,
        Exit::Return => S::Return(None),
        Exit::Label => S::Goto(end.clone()),
    };
    let mut out = vec![];
    let mut at = 0;
    for &n in groups {
        let tests = &l.tests[at..at + n];
        at += n;
        let mut arm = l.arm.clone();
        arm.push(leave.clone());
        if n > 1 {
            let label = free.next().unwrap();
            out.extend(tests[..n - 1].iter().map(|t| S::If(t.clone(), vec![S::Goto(label.clone())], vec![])));
            arm.insert(0, S::Label(label));
        }
        out.push(S::If(tests[n - 1].clone(), arm, vec![]));
    }
    out.extend(l.work.clone());
    if exit == Exit::Label {
        out.push(S::Label(end));
        out.push(S::Expr(E::Id(String::new())));
    }
    out
}

/// Every ladder's place, with how control leaves it.
fn places(list: &[S], exit: Exit, path: &mut Vec<(usize, usize)>, out: &mut Vec<(Vec<(usize, usize)>, usize, Exit)>) {
    for (k, s) in list.iter().enumerate() {
        let here = if k + 1 == list.len() { exit } else { Exit::Label };
        if ladder(s).is_some_and(|l| l.tests.len() >= FEWEST) {
            out.push((path.clone(), k, here));
            continue;
        }
        let inner = match s {
            S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => Exit::Continue,
            S::If(..) | S::Block(_) => here,
            _ => Exit::Label,
        };
        for (b, body) in bodies(s).into_iter().enumerate() {
            path.push((k, b));
            places(body, inner, path, out);
            path.pop();
        }
    }
}

fn at<'a>(list: &'a mut Vec<S>, path: &[(usize, usize)]) -> &'a mut Vec<S> {
    match path.first() {
        None => list,
        Some(&(k, b)) => at(bodies_mut(&mut list[k]).swap_remove(b), &path[1..]),
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    let name: String = name.iter().collect();
    let Some(part) = super::integer_repair_support::view(source, &cs(&name)) else { return vec![] };
    let clean: String = part.clean[part.opening..part.end].iter().collect();
    if clean.matches("if").count() < FEWEST && clean.matches("||").count() + 1 < FEWEST {
        return vec![];
    }
    let Some((_, func)) = read(source, header, &name) else { return vec![] };
    let end = if func.ret == Ty::of("void") { Exit::Return } else { Exit::Label };
    let mut found = vec![];
    places(&func.body, end, &mut vec![], &mut found);
    let taken = labels(&func.body);
    if taken.contains("drop_end") {
        return vec![];
    }
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (path, k, exit) in found.into_iter().take(4) {
        let mut body = func.body.clone();
        let Some(l) = ladder(&at(&mut body, &path)[k]) else { continue };
        for groups in groupings(&l.tests) {
            let mut body = func.body.clone();
            at(&mut body, &path).splice(k..k + 1, written(&l, &groups, exit, &taken));
            let mut t: String = source[..part.opening].iter().collect();
            t.push_str("{\n");
            print(&body, 1, &mut t);
            t.push('}');
            t.extend(&source[func.end..]);
            let t = cs(&t);
            if !out.iter().any(|x| x.1 == t) {
                out.push((FAMILY, t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "grouped_drop_arms.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const HEAD: &str = "typedef struct Rec { s32 f; } Rec;\nvoid drop(s32);\nvoid work(Rec *, Rec *);\n";

    #[test]
    fn one_condition_has_a_drop_for_each_pointer() {
        let out = run(&format!("{HEAD}void f(Rec *p, Rec *q, s32 n) {{\n    s32 i;\n\n    for (i = 0; i < n; i++) {{\n        if (p == NULL || (p->f & 1) || !(p->f & 4) || q == NULL || (q->f & 1)) {{\n            drop(i);\n        }} else {{\n            work(p, q);\n        }}\n    }}\n}}\n"));
        assert_eq!(out.len(), 2, "{out:?}");
        let t = &out[0];
        assert!(t.contains("        if (p == NULL) {\n            drop(i);\n            continue;\n        }\n        if (p->f & 1) {\n            goto drop_1;\n        }\n        if (!(p->f & 4)) {\ndrop_1:\n            drop(i);\n            continue;\n        }\n"), "{t}");
        assert!(t.contains("goto drop_2;") && t.contains("        }\n        work(p, q);\n    }\n}\n"), "{t}");
    }

    #[test]
    fn a_ladder_of_equal_arms_leaves_by_return_or_a_label() {
        let ladder = "    if (p != NULL) {\n        if (p->f & 1) {\n            drop(1);\n        } else if (q == NULL) {\n            drop(1);\n        } else if (q->f & 1) {\n            drop(1);\n        } else {\n            work(p, q);\n        }\n    } else {\n        drop(1);\n    }\n";
        let out = run(&format!("{HEAD}void f(Rec *p, Rec *q) {{\n{ladder}}}\n"));
        assert!(out[0].contains("drop(1);\n        return;\n    }\n    work(p, q);\n}"), "{}", out[0]);
        let out = run(&format!("{HEAD}s32 f(Rec *p, Rec *q) {{\n{ladder}    return 1;\n}}\n"));
        assert!(out[0].contains("goto drop_end;\n    }\n    work(p, q);\ndrop_end:\n    ;\n    return 1;"), "{}", out[0]);
        // other arms are no ladder
        assert!(run(&format!("{HEAD}s32 f(Rec *p, Rec *q) {{\n{}    return 1;\n}}\n", ladder.replacen("drop(1)", "drop(2)", 1))).is_empty());
    }
}
