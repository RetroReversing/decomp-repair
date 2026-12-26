//! retry_goto_endless_for: a search loop that m2c wrote as a jump back to its test, with the counted loop inside it.
//!
//! ```text
//! again:                                    for (;;) {
//!     if (head != NULL) {                       if (head == NULL) {
//!         ..                                        *n = 0;
//!         while (1) {                               return 0;
//!             if (a) {                          }
//!                 if (!f()) break;              ..
//!                 ..                            for (i = 0; i < 8; i++) {
//!             }                                     if (a) {
//!             if (i + 1 >= 8) goto again;               if (!f()) { *n = 0; return 0; }
//!             i += 1;                                   ..
//!         }                                         }
//!     }                                         }
//!     *n = 0;                               }
//!     return 0;
//! ```
//!
//! What stands after the test returns, so each way there gets its own copy, as the source had it. A block that two arms of
//! the counted loop's last `if` jump into moves out behind it, and the arms that went past it `continue`.
//!
//! Why no rule: each jump is rewritten by what encloses it (the inner loop or the outer one), at any depth.
use super::c_tree::{bodies, bodies_mut, each, id, not, own, read, rewritten, uses, E, S};
use super::loop_tree::{breaks, ends, size, writes};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "retry_goto_endless_for";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn jumps(body: &[S], l: &str) -> usize {
    let mut n = 0;
    each(body, &mut |s| n += matches!(s, S::Goto(g) if g == l) as usize);
    n
}

fn looped(s: &S) -> bool {
    matches!(s, S::Loop(_) | S::While(..) | S::Do(..) | S::For(..))
}

/// The body of a `while (1)`.
fn forever(s: &S) -> Option<&Vec<S>> {
    match s {
        S::Loop(b) | S::While(E::Num(1, _), b) | S::For(None, None, None, b) => Some(b),
        _ => None,
    }
}

/// The jumps to `l` in the loop's own body `continue` it.
fn again(body: &mut Vec<S>, l: &str) {
    for s in body.iter_mut() {
        if matches!(s, S::Goto(g) if g == l) {
            *s = S::Continue;
        } else if !looped(s) && !matches!(s, S::Switch(..)) {
            bodies_mut(s).into_iter().for_each(|b| again(b, l));
        }
    }
}

/// In the last inner loop, whose end is the outer one's: a jump to `l` leaves it, and what left it goes to `rest`.
fn leaves(body: &mut Vec<S>, l: &str, rest: &[S]) {
    let mut k = 0;
    while k < body.len() {
        if matches!(body[k], S::Break) {
            body.splice(k..=k, rest.iter().cloned());
            k += rest.len();
            continue;
        }
        if matches!(&body[k], S::Goto(g) if g == l) {
            body[k] = S::Break;
        } else if !looped(&body[k]) && !matches!(body[k], S::Switch(..)) {
            bodies_mut(&mut body[k]).into_iter().for_each(|b| leaves(b, l, rest));
        }
        k += 1;
    }
}

fn labelled(s: &[S]) -> bool {
    let mut any = false;
    each(s, &mut |s| any |= matches!(s, S::Label(_) | S::Case(_) | S::Default));
    any
}

fn endless(list: &mut Vec<S>, behind: &[S]) -> bool {
    for k in 0..list.len() {
        let found = match &list[k..] {
            [S::Label(l), S::If(c, a, b), rest @ ..] if b.is_empty() && jumps(a, l) > 0 && jumps(rest, l) == 0 => {
                let rest = if rest.is_empty() { behind } else { rest };
                (ends(rest) && size(rest) <= 4 && !labelled(rest)).then(|| (l.clone(), c.clone(), a.clone(), rest.to_vec()))
            }
            _ => None,
        };
        let Some((l, c, mut a, rest)) = found else { continue };
        let falls = !ends(&a);
        if a.last().is_some_and(|s| forever(s).is_some()) {
            let end = a.len() - 1;
            bodies_mut(&mut a[end]).into_iter().for_each(|b| leaves(b, &l, &rest));
        } else if falls {
            a.extend(rest.iter().cloned());
        }
        again(&mut a, &l);
        if jumps(&a, &l) > 0 {
            return false;
        }
        let mut body = vec![S::If(not(&c), rest, vec![])];
        body.append(&mut a);
        list.truncate(k);
        list.push(S::For(None, None, None, body));
        return true;
    }
    for k in 0..list.len() {
        let after: Vec<S> = if k + 1 < list.len() { list[k + 1..].to_vec() } else { behind.to_vec() };
        if !looped(&list[k]) && bodies_mut(&mut list[k]).into_iter().any(|b| endless(b, &after)) {
            return true;
        }
    }
    false
}

/// `i = 0; .. while (1) { ..; if (i + 1 >= 8) { break; } i += 1; }` as a `for`.
fn counted(list: &mut Vec<S>) -> bool {
    for k in 0..list.len() {
        let head = match forever(&list[k]) {
            Some(b) => match &b[..] {
                [first @ .., S::If(E::Bin(">=", x, most), out, none), S::Expr(step)] if none.is_empty() && matches!(out[..], [S::Break]) => match (&**x, step) {
                    (E::Bin("+", i, one), E::Asg("+=", j, by)) if i == j && one == by && matches!((&**i, &**one), (E::Id(_), E::Num(1, _))) => {
                        let E::Id(n) = &**i else { continue };
                        let steady = matches!(**most, E::Num(..));
                        (steady && !writes(first).0.contains(n)).then(|| (n.clone(), (**most).clone(), first.to_vec()))
                    }
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        if let Some((n, most, body)) = head {
            // its start: a constant above, not looked at in between
            let from = list[..k].iter().rposition(|s| writes(std::slice::from_ref(s)).0.contains(&n));
            let Some(from) = from else { return false };
            let S::Expr(E::Asg("=", a, v)) = &list[from] else { return false };
            let mut read = false;
            each(&list[from + 1..k], &mut |s| own(s).into_iter().for_each(|e| read |= uses(e, &n)));
            if **a != id(&n) || !matches!(**v, E::Num(..)) || read || has_continue(&body) {
                return false;
            }
            let S::Expr(start) = list[from].clone() else { return false };
            let test = E::Bin("<", Box::new(id(&n)), Box::new(most));
            list[k] = S::For(Some(start), Some(test), Some(E::Post("++", Box::new(id(&n)))), body);
            list.remove(from);
            return true;
        }
    }
    list.iter_mut().any(|s| bodies_mut(s).into_iter().any(counted))
}

fn has_continue(body: &[S]) -> bool {
    body.iter().any(|s| matches!(s, S::Continue) || !looped(s) && bodies(s).into_iter().any(|b| has_continue(b)))
}

/// Ends every way out of `arm`: a jump to `l` falls out of it, any other way goes on with the loop.
fn past(arm: &mut Vec<S>, l: &str) {
    match arm.last_mut() {
        Some(S::Goto(g)) if g == l => {
            arm.pop();
        }
        Some(S::If(_, a, b)) => {
            past(a, l);
            past(b, l);
        }
        Some(S::Return(_) | S::Break | S::Continue | S::Goto(_)) => {}
        _ => arm.push(S::Continue),
    }
}

/// The block both arms of a loop's last `if` go to, behind that `if`.
fn shared_end(list: &mut Vec<S>) -> bool {
    let Some(S::If(_, a, b)) = list.last_mut() else { return false };
    for flip in [false, true] {
        let (one, other) = if flip { (&mut *b, &mut *a) } else { (&mut *a, &mut *b) };
        let at = other.iter().position(|s| matches!(s, S::Label(l) if jumps(one, l) > 0 && jumps(other, l) == 0));
        let Some(at) = at else { continue };
        let S::Label(l) = other[at].clone() else { continue };
        if other[at + 1..].is_empty() || at > 0 && ends(&other[..at]) {
            continue;
        }
        let mut arm = one.clone();
        past(&mut arm, &l);
        if jumps(&arm, &l) > 0 {
            continue;
        }
        let tail = other.split_off(at + 1);
        other.pop();
        *one = arm;
        tidy(list);
        list.extend(tail);
        return true;
    }
    shared_end(a) || shared_end(b)
}

/// `if (c) { x } else { continue; }` tests what goes on first, and an arm left empty goes.
fn tidy(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(tidy);
        if let S::If(c, a, b) = &mut list[k] {
            let skip = |b: &[S]| matches!(b, [S::Continue]);
            if skip(b) || a.is_empty() && !b.is_empty() {
                *c = not(c);
                std::mem::swap(a, b);
            }
            if skip(a) && !b.is_empty() {
                let rest = std::mem::take(b);
                let n = rest.len();
                list.splice(k + 1..k + 1, rest);
                k += n;
            }
        }
        k += 1;
    }
}

fn ends_shared(list: &mut Vec<S>) -> bool {
    let mut any = false;
    for s in list.iter_mut() {
        if let S::For(_, _, _, b) = s {
            any |= shared_end(b);
        }
        for b in bodies_mut(s) {
            any |= ends_shared(b);
        }
    }
    any
}

/// `if (p) { ..; for (;;) .. } rest` with a `rest` that returns: the test that fails first.
fn guard_first(list: &mut Vec<S>) {
    let k = list.iter().position(|s| matches!(s, S::If(_, a, b) if b.is_empty() && a.last().and_then(forever).is_some_and(|b| !breaks(b))));
    let Some(k) = k else { return };
    if k + 1 < list.len() && ends(&list[k + 1..]) && size(&list[k + 1..]) <= 4 && !labelled(&list[k + 1..]) {
        let rest = list.split_off(k + 1);
        if let Some(S::If(c, a, _)) = list.pop() {
            list.push(S::If(not(&c), rest, vec![]));
            list.extend(a);
        }
    }
}

pub fn rewrite(source: &[char], header: &[char], name: &str) -> Option<Text> {
    let (unit, func) = read(source, header, name)?;
    let mut body = func.body.clone();
    if !endless(&mut body, &[]) {
        return None;
    }
    while counted(&mut body) {}
    ends_shared(&mut body);
    guard_first(&mut body);
    Some(rewritten(source, &unit, &func, &body))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let n: String = name.iter().collect();
    rewrite(source, header, &n).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "retry_goto_endless_for.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = "s32 find(s32 *n) {\n    s32 i;\n\n    if (first() != 0) {\nagain:\n        if (D_head != NULL) {\n            take();\n            i = 0;\n            if (seen()) {\n                return 1;\n            }\n            while (1) {\n                if (D_open[i] != 0) {\n                    if (!make(i)) {\n                        break;\n                    }\n                    if (old(i)) {\n                        if (better(i)) {\n                            unlink(i);\n                            goto block_9;\n                        }\n                    } else {\n                        begin(i);\nblock_9:\n                        put(i);\n                    }\n                }\n                if (i + 1 >= 8) {\n                    goto again;\n                }\n                i += 1;\n            }\n        }\n    }\n    *n = 0;\n    return 0;\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("find"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_jump_back_is_an_endless_loop_around_a_for() {
        let one = all(SEARCH).remove(0);
        assert!(one.contains("    if (first() == 0) {\n        *n = 0;\n        return 0;\n    }\n    for (; ; ) {\n        if (D_head == NULL) {\n            *n = 0;\n            return 0;\n        }\n"), "{one}");
        assert!(one.contains("        for (i = 0; i < 8; i++) {\n") && !one.contains("goto") && !one.contains("block_9"), "{one}");
        assert!(one.contains("if (!make(i)) {\n                    *n = 0;\n                    return 0;\n"), "{one}");
        assert!(one.contains("continue;") && one.contains("                put(i);\n"), "{one}");
    }

    #[test]
    fn a_counter_that_is_read_first_keeps_its_loop_and_a_tail_that_goes_on_keeps_the_goto() {
        let one = all(&SEARCH.replace("if (seen())", "if (seen(i))")).remove(0);
        assert!(one.contains("while (1)") && one.contains("i += 1;"), "{one}");
        assert!(all(&SEARCH.replace("    return 0;\n}\n", "}\n")).is_empty());
    }
}
