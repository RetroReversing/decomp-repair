//! Forward gotos inside nested `if`s, written as the conditions they were: `&&`, `||` and an early way out.
//!
//! m2c writes the tests of one condition as nested `if`s whose shared arm stands once, behind a label:
//!
//! ```c
//! // joined else                                     // joined tests
//! v = T + 1;                                         if (d == -1) { x = U; if (x != d) { goto M; } }
//! if (T == 2) {                                      if (d == 1) { x = U; if (x != d) { M: Z } }
//!     if (A) { X } else { v = T + 1; goto L; }         ->  if ((d == -1 && U != d) || (d == 1 && U != d)) { Z }
//! } else { L: T = v; switch (v) { .. } }
//!   ->  if (T == 2 && A) { X } else { T++; switch (T) { .. } }
//!                                                    // a leave round an else
//!                                                    if (C) { if (A) { S; goto L; } } else { L: Y } LEAVE
//!                                                      ->  if (C) { if (!A) { LEAVE } S } Y LEAVE
//! ```
//!
//! Further children go on from there: a `switch` on the value just stepped whose one case only stores a constant back to it, as
//! `if (++T == 7) { T = 6; } else { switch (T) { .. } }`, and a local set to one of two values for one call, as that call's `c ? b : a`.
//!
//! With them go what m2c's walk left in the conditions: a value tested against the local another test compared with a constant (`U != d` after
//! `d == -1`), a pointer set inside a test for one reading, and `x / 21 * 21 != x - 6` for `x % 21 != 6`.
//!
//! Only a label with one goto is taken, and only where the goto ends its arm. What stands between a test and the goto must be settings
//! of locals without calls. Why no rule: the arms are blocks of any size, and the label's other ways in have to be counted.
//! Case: a menu's input handler, 982 instructions (KMC GCC 2.7.2 -O2): 10564 -> 5450.
use super::c_tree::*;
use super::slot_cursor_packets::{assigned, effects, sets, unread};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "body_gotos_to_conditions";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 57,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// The label an arm ends by jumping to, and what it does before.
fn jump(arm: &[S]) -> Option<(&[S], &str)> {
    match arm.split_last()? {
        (S::Goto(l), before) => Some((before, l)),
        _ => None,
    }
}

/// The opposite of a test, the settings before it left alone.
fn opposite(e: &E) -> E {
    match e {
        E::Comma(a, b) => E::Comma(a.clone(), Box::new(opposite(b))),
        E::Bin("&&", a, b) => bin("||", opposite(a), opposite(b)),
        E::Bin("||", a, b) => bin("&&", opposite(a), opposite(b)),
        e => not(e),
    }
}

fn both(a: &E, b: E) -> E {
    bin("&&", a.clone(), b)
}

/// A condition with the locals set just before it replaced by their values.
fn staged(before: &[S], c: &E) -> Option<E> {
    let mut c = c.clone();
    for s in before.iter().rev() {
        let (n, v) = sets(s).filter(|(_, v)| !effects(v))?;
        c = subst(c, n, v);
    }
    (!effects(&c)).then_some(c)
}

struct Pass {
    /// How often each label is jumped to.
    jumps: BTreeMap<String, usize>,
    made: usize,
}

impl Pass {
    fn once(&self, l: &str) -> bool {
        self.jumps.get(l) == Some(&1)
    }

    /// `if (c) { if (a) { X } else { goto L; } } else { L: Y }`, with either arm of the inner test jumping.
    fn joined_else(&self, before: &[S], s: &S) -> Option<S> {
        let S::If(c, arm, other) = s else { return None };
        let ([S::If(a, x, y)], Some((S::Label(l), rest))) = (arm.as_slice(), other.split_first()) else { return None };
        let (test, stay, (extra, to)) = match (jump(x), jump(y)) {
            (None, Some(j)) => (a.clone(), x, j),
            (Some(j), None) => (opposite(a), y, j),
            _ => return None,
        };
        // what the jumping arm sets first was set to the same before the outer test
        let again = extra.iter().all(|s| {
            sets(s).is_some_and(|(n, v)| {
                let from = before.iter().rev().take_while(|b| sets(b).is_some_and(|(_, v)| !effects(v)));
                !effects(v) && !uses(v, n) && from.clone().any(|b| b == s) && !from.take_while(|b| *b != s).any(|b| sets(b).is_some_and(|(m, _)| m == n || uses(v, m)))
            })
        });
        if to != l || !self.once(l) || !again || effects(c) || effects(a) || rest.is_empty() {
            return None;
        }
        Some(S::If(both(c, test), stay.clone(), rest.to_vec()))
    }

    /// `if (a) { if (p) { goto M; } } if (b) { if (q) { M: Z } }`
    fn joined_tests(&self, s: &S, next: &S) -> Option<S> {
        let (S::If(a, first, none), S::If(b, second, none_either)) = (s, next) else { return None };
        if !none.is_empty() || !none_either.is_empty() {
            return None;
        }
        let part = |arm: &[S]| match arm.split_last() {
            Some((S::If(p, x, y), before)) if y.is_empty() => staged(before, p).map(|p| (p, x.clone(), before.to_vec())),
            _ => None,
        };
        let ((p, x, staging), (q, z, again)) = (part(first)?, part(second)?);
        let ([S::Goto(l)], Some((S::Label(m), body))) = (x.as_slice(), z.split_first()) else { return None };
        // the arm reads the locals either way sets: they must be the same
        if l != m || !self.once(l) || effects(a) || effects(b) || staging != again {
            return None;
        }
        let written = staging.iter().flat_map(assigned).collect::<Vec<_>>();
        if written.iter().any(|n| uses(b, n)) {
            return None;
        }
        let told = |test: &E, then: E| match test {
            E::Bin("==", n, k) if matches!((&**n, &**k), (E::Id(_), E::Num(..))) => map_equal(then, n, k),
            _ => then,
        };
        Some(S::If(bin("||", both(a, told(a, p)), both(b, told(b, q))), [staging, body.to_vec()].concat(), vec![]))
    }

    /// `if (c) { if (a) { S; goto L; } } else { L: Y } LEAVE`
    fn leave(&self, s: &S, after: &[S]) -> Option<Vec<S>> {
        let S::If(c, arm, other) = s else { return None };
        let ((S::If(a, x, y), before), Some((S::Label(l), rest))) = (arm.split_last()?, other.split_first()) else { return None };
        let (work, to) = jump(x)?;
        let ends = |s: &S| matches!(s, S::Break | S::Continue | S::Return(_) | S::Goto(_));
        if to != l || !self.once(l) || !y.is_empty() || after.len() != 1 || !ends(&after[0]) {
            return None;
        }
        let out = S::If(opposite(a), after.to_vec(), vec![]);
        Some([vec![S::If(c.clone(), [before.to_vec(), vec![out], work.to_vec()].concat(), vec![])], rest.to_vec()].concat())
    }

    fn list(&mut self, body: &mut Vec<S>) {
        for s in body.iter_mut() {
            for b in bodies_mut(s) {
                self.list(b);
            }
        }
        let mut k = 0;
        while k < body.len() {
            if let Some(s) = self.joined_else(&body[..k], &body[k]) {
                body[k] = s;
                self.made += 1;
            } else if let Some(s) = body.get(k + 1).and_then(|n| self.joined_tests(&body[k], n)) {
                body.splice(k..k + 2, [s]);
                self.made += 1;
            } else if let Some(with) = self.leave(&body[k], &body[k + 1..]) {
                body.splice(k..k + 1, with);
                self.made += 1;
            }
            k += 1;
        }
    }
}

fn map_equal(e: E, from: &E, to: &E) -> E {
    if e == *from {
        return to.clone();
    }
    map_kids(e, &mut |k| map_equal(k, from, to))
}

/// `(p = &X, .. *p ..)` with nothing else reading `p`, as the test on `X` itself.
fn pointer_in_place(e: E, all: &[S]) -> E {
    let e = map_kids(e, &mut |k| pointer_in_place(k, all));
    if let E::Comma(first, then) = &e {
        if let E::Asg("=", to, value) = &**first {
            if let E::Id(p) = &**to {
                let mut inside = 0;
                walk(then, &mut |x| inside += usize::from(matches!(x, E::Id(n) if n == p)));
                if !effects(value) && !effects(then) && reads(all, p) == inside + 1 {
                    return subst((**then).clone(), p, value);
                }
            }
        }
    }
    e
}

/// `*(s32 *) &T[i]` as the record's first member, `T[i].m0`: the compiler keeps a read of a member apart from one of a plain `s32`.
fn first_member(e: E, unit: &Unit) -> E {
    fn typed(e: &E, unit: &Unit) -> Option<Ty> {
        match e {
            E::Id(n) => unit.globals.get(n).cloned(),
            E::Index(a, _) => typed(a, unit)?.inner(),
            _ => None,
        }
    }
    let e = map_kids(e, &mut |k| first_member(k, unit));
    if let E::Un("*", p) = &e {
        if let E::Cast(t, a) = &**p {
            if let E::Un("&", x) = &**a {
                let member = typed(x, unit).and_then(|t| unit.record(&t)).and_then(|r| r.members.first());
                if let (Some(m), Some(to)) = (member.filter(|m| m.at == 0), t.inner()) {
                    if m.ty == to {
                        return E::Mem(x.clone(), m.name.clone(), false);
                    }
                }
            }
        }
    }
    e
}

/// `x / K * K != x - R` is `x % K != R`.
fn remainder(e: E, unit: &Unit) -> E {
    let e = map_kids(e, &mut |k| remainder(k, unit));
    if let E::Bin(op @ ("==" | "!="), a, b) = &e {
        if let (E::Bin("*", whole, k), E::Bin("-", x, r)) = (&**a, &**b) {
            if let E::Bin("/", y, by) = &**whole {
                if x == y && fold(k, unit).is_some_and(|v| v != 0 && fold(by, unit) == Some(v)) && fold(r, unit).is_some() && !effects(x) {
                    return bin(op, bin("%", (**x).clone(), (**by).clone()), (**r).clone());
                }
            }
        }
    }
    e
}

fn reads(body: &[S], n: &str) -> usize {
    let mut count = 0;
    each_expr(body, &mut |e| count += usize::from(matches!(e, E::Id(x) if x == n)));
    count
}

/// `v = T + 1; if (c) { X } else { T = v; switch (v) ..`, where nothing else reads `v`: the arm steps `T` itself.
fn stepped(body: &mut Vec<S>, all: &[S], unit: &Unit) {
    for k in 0..body.len() {
        for b in bodies_mut(&mut body[k]) {
            stepped(b, all, unit);
        }
        if k == 0 {
            continue;
        }
        let Some((v, value)) = sets(&body[k - 1]).map(|(n, v)| (n.to_string(), v.clone())) else { continue };
        let E::Bin("+", place, one) = &value else { continue };
        let place = (**place).clone();
        let S::If(c, x, y) = &mut body[k] else { continue };
        let Some(S::Expr(E::Asg("=", to, from))) = y.first() else { continue };
        if fold(one, unit) != Some(1) || **to != place || **from != id(&v) || uses(c, &v) || reads(x, &v) > 0 {
            continue;
        }
        // every read of the local is in the arm, and the arm leaves both alone after the store
        let inside = reads(y, &v);
        let set_again = y[1..].iter().any(|s| assigned(s).contains(&v));
        if inside + 1 != reads(all, &v) - others_set(all, &v, &value) || set_again {
            continue;
        }
        y[0] = S::Expr(E::Post("++", Box::new(place.clone())));
        let mut rest = y.split_off(1);
        map_first(&mut rest, &v, &place);
        y.extend(rest);
    }
}

/// How many settings of `n` to `value` there are besides the first.
fn others_set(all: &[S], n: &str, value: &E) -> usize {
    let mut count: usize = 0;
    each(all, &mut |s| count += usize::from(sets(s).is_some_and(|(m, v)| m == n && v == value)));
    count.saturating_sub(1)
}

fn map_first(body: &mut Vec<S>, n: &str, by: &E) {
    map_body(body, &mut |e| subst(e, n, by));
}

/// `T++; switch (T) { .. case 7: T = 6; break; }` as `if (++T == 7) { T = 6; } else { switch (T) { .. } }`.
fn last_case_first(body: &mut Vec<S>, unit: &Unit, made: &mut usize) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            last_case_first(b, unit, made);
        }
    }
    for k in 1..body.len() {
        let S::Expr(E::Post(op @ ("++" | "--"), place)) = &body[k - 1] else { continue };
        let (op, place) = (*op, (**place).clone());
        let S::Switch(on, arms) = &body[k] else { continue };
        if *on != place {
            continue;
        }
        let starts: Vec<usize> = (0..arms.len()).filter(|&i| matches!(arms[i], S::Case(_) | S::Default)).collect();
        let found = starts.iter().enumerate().find_map(|(i, &at)| {
            let S::Case(value) = &arms[at] else { return None };
            let end = starts.get(i + 1).copied().unwrap_or(arms.len());
            let arm = &arms[at + 1..end];
            let store = match arm {
                [s] if end == arms.len() => s,
                [s, S::Break] => s,
                _ => return None,
            };
            let S::Expr(E::Asg("=", to, v)) = store else { return None };
            // no case above runs into it
            let alone = at == 0 || matches!(arms[at - 1], S::Break | S::Return(_) | S::Continue | S::Goto(_));
            (alone && **to == place && fold(v, unit).is_some()).then(|| (at, end, value.clone(), store.clone()))
        });
        let Some((at, end, value, store)) = found else { continue };
        if starts.len() < 3 || arms.contains(&S::Default) {
            continue;
        }
        let mut arms = arms.clone();
        arms.drain(at..end);
        let test = bin("==", E::Un(op, Box::new(place.clone())), value);
        body[k] = S::If(test, vec![store], vec![S::Switch(place, arms)]);
        body.remove(k - 1);
        *made += 1;
        return;
    }
}

/// `v = a; if (c) { v = b; } .. f(.., v, ..);` as `f(.., c ? b : a, ..)`, where only that call reads `v`.
fn choice_argument(body: &mut Vec<S>, all: &[S], made: &mut usize) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            choice_argument(b, all, made);
        }
    }
    let mut k = 0;
    while k + 2 < body.len() {
        let choice = match (&body[k], &body[k + 1]) {
            (first, S::If(c, arm, other)) if other.is_empty() && arm.len() == 1 => match (sets(first), sets(&arm[0])) {
                (Some((n, a)), Some((m, b))) if n == m && ![a, b, c].iter().any(|e| effects(e) || uses(e, n)) => Some((n.to_string(), E::Tern(Box::new(c.clone()), Box::new(b.clone()), Box::new(a.clone())))),
                _ => None,
            },
            _ => None,
        };
        // straight after it, so that nothing the values read changes in between
        let fits = choice.filter(|(n, _)| {
            let mut argument = 0;
            each_expr(&body[k + 2..k + 3], &mut |e| {
                if let E::Call(_, args) = e {
                    argument += args.iter().filter(|a| **a == id(n)).count();
                }
            });
            argument == 1 && matches!(body[k + 2], S::Expr(_)) && reads(all, n) == 3
        });
        if let Some((n, value)) = fits {
            let mut with = vec![body[k + 2].clone()];
            map_first(&mut with, &n, &value);
            body.splice(k..k + 3, with);
            *made += 1;
        }
        k += 1;
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    if !text.contains("goto ") {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name.iter().collect::<String>()) else { return vec![] };
    let mut jumps = BTreeMap::new();
    each(&func.body, &mut |s| {
        if let S::Goto(l) = s {
            *jumps.entry(l.clone()).or_insert(0) += 1;
        }
    });
    let mut pass = Pass { jumps, made: 0 };
    let mut body = func.body.clone();
    pass.list(&mut body);
    if pass.made == 0 {
        return vec![];
    }
    let all = body.clone();
    map_body(&mut body, &mut |e| first_member(remainder(pointer_in_place(e, &all), &unit), &unit));
    let all = body.clone();
    stepped(&mut body, &all, &unit);
    let mut locals = BTreeSet::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            locals.extend(v.iter().filter(|v| v.ty.dims.is_empty() && v.storage.is_empty()).map(|v| v.name.clone()));
        }
    });
    unread(&mut body, &locals);
    let mut stages = vec![body.clone()];
    for step in 0..2 {
        let mut made = 0;
        if step == 0 {
            last_case_first(&mut body, &unit, &mut made);
        } else {
            let all = body.clone();
            choice_argument(&mut body, &all, &mut made);
        }
        if made > 0 {
            stages.push(body.clone());
        }
    }
    stages.reverse();
    stages.into_iter().map(|body| (cs(FAMILY), rewritten(source, &unit, &func, &body))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "body_gotos_to_conditions.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(body: &str) -> Vec<String> {
        let source = format!("extern int T;\ntypedef struct {{ int m0; }} Row;\nextern int U;\nextern Row R[4];\nextern int A;\nint g(int, int);\nvoid f(int c, int d) {{\n    int v;\n    int *p;\n    int x;\n{body}\n}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|(_, t)| t.iter().collect::<String>().split_once("int d) {").unwrap().1.lines().filter(|l| !l.trim_start().starts_with("int ")).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    const ELSE: &str = "v = T + 1; if (T == 2) { if (A) { T++; } else { v = T + 1; goto L; } } else { L: T = v; switch (v) { case 4: g(1, 1); break; case 5: g(2, 1); break; case 7: T = 6; break; } }";

    #[test]
    fn an_else_reached_from_the_inner_test_is_one_condition() {
        let got = children(ELSE);
        assert_eq!(got.len(), 2);
        assert!(got[1].contains("if (T == 2 && A) { T++; } else { T++; switch (T) { case 4: g(1, 1); break;"), "{}", got[1]);
        assert!(got[0].contains("else if (++T == 7) { T = 6; } else { switch (T) { case 4: g(1, 1); break; case 5: g(2, 1); break; } }"), "{}", got[0]);
        // another way in, a local that differs on the way, a statement at the label's place
        assert!(children(&format!("{ELSE} if (c) {{ goto L; }}")).is_empty());
        assert!(children(&ELSE.replace("else { v = T + 1;", "else { v = T + 2;")).is_empty());
        assert!(children(&ELSE.replace("else { L: T", "else { g(0, 0); L: T")).is_empty());
    }

    #[test]
    fn two_tests_of_one_arm_are_an_or() {
        let source = "if (d == -1) { x = U; if (x != d) { goto M; } } if (d == 1) { x = U; if (x != d) { M: if (x == 0) { v = d; if (c) { v = -d; } g(c, v); } } }";
        let got = children(source);
        assert_eq!(got.len(), 2);
        assert!(got[1].starts_with("if ((d == -1 && U != -1) || (d == 1 && U != 1)) { x = U; if (x == 0) { v = d;"), "{}", got[1]);
        assert!(got[0].contains("g(c, c ? -d : d);"), "{}", got[0]);
        assert!(children(&source.replacen("x = U;", "x = A;", 1)).is_empty());
    }

    #[test]
    fn a_way_out_round_an_else_is_taken_early() {
        let source = "while (c) { if (d) { if (T != 2 || (p = (int *) &R[c], *p / 21 * 0x15 != *p - 6)) { g(1, 2); goto L; } } else { L: g(3, 4); } break; }";
        assert_eq!(children(source), ["while (c) { if (d) { if (T == 2 && R[c].m0 % 21 == 6) { break; } g(1, 2); } g(3, 4); break; } }"]);
        assert!(children(&source.replace("} break; }", "} g(5, 6); break; }")).is_empty());
    }
}
