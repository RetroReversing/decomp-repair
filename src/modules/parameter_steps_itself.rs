//! parameter_steps_itself: a local that takes a parameter over is the parameter, and the loop it steps through is a `while`.
//!
//! ```text
//! if (n != 0) {                           at = 0;
//!     at = 0; left = n; py = y;           while (n != 0) {
//!     do {                                    k = g(at, n);
//!         k = g(at, left);          ->        n -= k; y += H;
//!         left -= k; py += H;             }
//!     } while (left != 0);
//! }
//! ```
//!
//! A draft names each register the target keeps a stepped parameter in, and the parameter only where it is copied. The
//! copy then has a pseudo of its own beside the parameter's, set after whatever stands above it, and the turned loop's
//! first test reads the one while its last reads the other, so no family that knows `if (c) do .. while (c);` sees a
//! loop. All copies go in one child, then with the loops, then the loops alone.
//!
//! Why no rule: that the parameter is not read once the copy is made, and the local not before, is a question about the
//! whole function. `parameter_copy_drop` does a copy at the head of the function whose local is never written.
use super::c_tree::{bodies_mut, each, each_expr, id, map_body, own, read, rewritten, subst, uses, walk, Ty, Var, E, S};
use super::loop_tree::{addressed, frame_members, pure};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "parameter_steps_itself";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// How often a name is written in each statement, in the order of the text.
fn mentions(body: &[S], name: &str) -> Vec<usize> {
    let mut out = vec![];
    each(body, &mut |s| {
        let mut n = 0;
        for e in own(s) {
            walk(e, &mut |e| n += usize::from(matches!(e, E::Id(x) if x == name)));
        }
        if let S::Decl(vars) = s {
            n += vars.iter().filter(|v| v.init.as_ref().is_some_and(|e| uses(e, name))).count();
        }
        out.push(n);
    });
    out
}

/// The statements that stand in a loop, by their place in the text.
fn looped(body: &[S]) -> Vec<bool> {
    fn go(body: &[S], inside: bool, out: &mut Vec<bool>) {
        for s in body {
            out.push(inside);
            let turns = matches!(s, S::Loop(_) | S::While(..) | S::For(..)) || matches!(s, S::Do(_, e) if !matches!(e, E::Num(0, _)));
            for b in super::c_tree::bodies(s) {
                go(b, inside || turns, out);
            }
        }
    }
    let mut out = vec![];
    go(body, false, &mut out);
    out
}

fn copy(s: &S) -> Option<(&str, &str)> {
    match s {
        S::Expr(E::Asg("=", a, b)) => match (&**a, &**b) {
            (E::Id(v), E::Id(p)) => Some((v, p)),
            _ => None,
        },
        _ => None,
    }
}

fn without(list: &mut Vec<S>, v: &str, p: &str) {
    list.retain(|s| copy(s) != Some((v, p)));
    for s in list.iter_mut() {
        if let S::Decl(vars) = s {
            vars.retain(|x| x.name != v);
        }
        bodies_mut(s).into_iter().for_each(|b| without(b, v, p));
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// Every copy of a parameter whose two names never live together, dropped. Whether there was one.
fn taken_over(body: &mut Vec<S>, params: &[Var], locals: &BTreeMap<String, Ty>, same: &dyn Fn(&Ty, &Ty) -> bool) -> bool {
    let mut fixed = addressed(body);
    fixed.extend(frame_members(body));
    let mut any = false;
    loop {
        let inside = looped(body);
        let mut candidates = vec![];
        let mut k = 0;
        each(body, &mut |s| {
            if let Some((v, p)) = copy(s) {
                candidates.push((v.to_string(), p.to_string(), k));
            }
            k += 1;
        });
        let good = candidates.into_iter().find(|(v, p, at)| {
            let (Some(param), Some(ty)) = (params.iter().find(|x| x.name == *p), locals.get(v)) else { return false };
            let (reads, sets) = (mentions(body, p), mentions(body, v));
            !inside[*at]
                && same(&param.ty, ty)
                && !fixed.contains(v)
                && !fixed.contains(p)
                && reads[at + 1..].iter().all(|n| *n == 0)
                && sets[..*at].iter().all(|n| *n == 0)
        });
        let Some((v, p, _)) = good else { return any };
        without(body, &v, &p);
        map_body(body, &mut |e| subst(e, &v, &id(&p)));
        any = true;
    }
}

/// `if (c) { starts; do { .. } while (c); }` as the starts and `while (c) { .. }`, where the starts mean nothing to the rest.
fn plain(list: &mut Vec<S>, whole: &dyn Fn(&str) -> usize) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < list.len() {
        for b in bodies_mut(&mut list[k]) {
            any |= plain(b, whole);
        }
        let new = match &list[k] {
            S::If(c, then, other) if other.is_empty() && pure(c) => match then.split_last() {
                Some((S::Do(body, again), starts)) if c == again && !matches!(c, E::Num(..)) => {
                    let inside = |n: &str| mentions(then, n).iter().sum::<usize>();
                    let start = |s: &S| match s {
                        S::Expr(E::Asg("=", a, v)) => matches!(&**a, E::Id(n) if pure(v) && !uses(c, n) && inside(n) == whole(n)),
                        _ => false,
                    };
                    let mut own_continue = false;
                    each(body, &mut |s| own_continue |= matches!(s, S::Continue));
                    (starts.iter().all(start) && !own_continue).then(|| {
                        let mut out = starts.to_vec();
                        out.push(S::While(c.clone(), body.clone()));
                        out
                    })
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(new) = new {
            let n = new.len();
            list.splice(k..=k, new);
            k += n;
            any = true;
        } else {
            k += 1;
        }
    }
    any
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut names: BTreeSet<String> = func.params.iter().map(|p| p.name.clone()).collect();
    let mut locals: BTreeMap<String, Ty> = BTreeMap::new();
    let mut bad = false;
    each(&func.body, &mut |s| match s {
        S::Raw(_) | S::Goto(_) | S::Label(_) => bad = true,
        S::Decl(vars) => {
            for v in vars {
                bad |= !names.insert(v.name.clone());
                if v.storage.is_empty() && v.init.is_none() && !v.ty.quals.contains("volatile") && v.ty.dims.is_empty() {
                    locals.insert(v.name.clone(), v.ty.clone());
                }
            }
        }
        _ => {}
    });
    if bad {
        return vec![];
    }
    let same = |a: &Ty, b: &Ty| {
        let (a, b) = (unit.plain(a), unit.plain(b));
        a.ptr == b.ptr && a.base == b.base && a.dims == b.dims && !a.quals.contains("volatile")
    };
    let loops = |body: &[S]| {
        let from = body.to_vec();
        let mut out = body.to_vec();
        let whole = |n: &str| {
            let mut k = 0;
            each_expr(&from, &mut |e| k += usize::from(matches!(e, E::Id(x) if x == n)));
            k
        };
        plain(&mut out, &whole).then_some(out)
    };
    let mut kids: Vec<Vec<S>> = vec![];
    let mut taken = func.body.clone();
    if taken_over(&mut taken, &func.params, &locals, &same) {
        kids.push(taken.clone());
        kids.extend(loops(&taken));
    }
    kids.extend(loops(&func.body));
    let mut out: Vec<(Text, Text)> = vec![];
    for body in kids {
        let text = rewritten(source, &unit, &func, &body);
        if !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "parameter_steps_itself.variants" {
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

    const DRAFT: &str = "void f(s32 n, s32 y) {\n    s32 at;\n    s32 left;\n    s32 py;\n    s32 k;\n\n    if (n != 0) {\n        at = 0;\n        left = n;\n        py = y;\n        do {\n            k = g(at, left);\n            at += k;\n            left -= k;\n            py += H;\n        } while (left != 0);\n    }\n    h();\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn copies_are_the_parameters_and_the_loop_a_while() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    if (n != 0) {\n        at = 0;\n        do {\n            k = g(at, n);\n            at += k;\n            n -= k;\n            y += H;\n        } while (n != 0);"), "{}", out[0]);
        assert!(out[1].contains("    at = 0;\n    while (n != 0) {\n        k = g(at, n);"), "{}", out[1]);
        assert!(!out[0].contains("left") && !out[0].contains("py"));
    }

    #[test]
    fn a_parameter_read_later_or_of_another_width_stays() {
        assert!(all(&DRAFT.replace("h();", "h(n, y);")).is_empty());
        assert!(all(&DRAFT.replace("s32 n, s32 y", "u16 n, u16 y")).is_empty());
        // copied anew on every turn of an outer loop
        assert!(all(&DRAFT.replace("    if (n", "    while (q()) {\n    if (n").replace("    h();", "    }")).is_empty());
    }

    #[test]
    fn a_start_read_after_the_loop_stays_in_the_guard() {
        let out = all(&DRAFT.replace("h();", "h(at);"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        } while (n != 0);"));
    }
}
