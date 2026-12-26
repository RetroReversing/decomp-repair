//! Rust-only repair: what the arms of a `switch` name anew for a narrow value they get from a call, in the local the `switch`
//! was on.
//!
//! ```text
//! t1 = (u32) next(p, 2);                       kind = next(p, 2);
//! kind = (s16) t1;                             q->kind = (s8) kind;
//! q->kind = (s8) t1;                           switch (kind) {
//! switch (kind) {                              case 1:
//! case 1:                             ->           kind = next(p, 2);
//!     t2 = (u32) next(p, 2);                       q->a = (s16) kind;
//!     q->a = (s16) t2;                             break;
//!     break;                                   case 2:
//! case 2:                                          kind = next(p, 2);
//!     t3 = (s16) (u32) next(p, 2);                 q->b = (s32) kind;
//!     q->b = (s32) t3;                             break;
//!     break;                                   }
//! }
//! ```
//!
//! A reader of tagged records takes the tag into a halfword and then, in the arm, takes the record's first halfword into the
//! same local. The compiler splits the uses into webs and m2c names each one, with the call's full width. A `u32` keeps the
//! store from the value as the call left it and drops the two shifts that a halfword gets, and each name is a candidate of
//! its own for IDO's uopt. A Nintendo 64 script loader (IDO 5.3 `-O2 -mips2`, a 29-way switch, eight arms) is 0 with the
//! one local and 1752 with a `u32` per arm.
//!
//! A JSON rule cannot do it: which names may go is decided by every read of each of them over the whole function (only as a
//! halfword or less) and by the arm it lives in, and all have to go in one child. `merge_disjoint_temporaries` joins locals of
//! one type and leaves the `u32`s.
//! What runs is the same: a read is taken only when it keeps no more than the halfword has, and an arm that reads the
//! `switch` value itself is left.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "switch_value_local_reused";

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

fn is(e: &E, name: &str) -> bool {
    matches!(e, E::Id(n) if n == name)
}

fn width(t: &Ty) -> Option<i64> {
    let of = |names: &[&str]| names.iter().any(|n| *t == Ty::of(n));
    match () {
        _ if of(&["s8", "u8", "char"]) => Some(1),
        _ if of(&["s16", "u16", "short"]) => Some(2),
        _ if of(&["s32", "u32", "int"]) => Some(4),
        _ => None,
    }
}

/// The call under the casts of `e`.
fn call(e: &E) -> Option<&E> {
    match e {
        E::Cast(t, a) if width(t).is_some() => call(a),
        E::Call(..) => Some(e),
        _ => None,
    }
}

/// How often `name` is read in `e` as no more than a halfword, and in all; the target of a plain assignment is neither.
fn reads(e: &E, name: &str, kinds: &dyn Fn(&str) -> Option<Ty>, narrow: &mut usize, all: &mut usize) {
    match e {
        E::Cast(t, a) if is(a, name) && width(t).is_some_and(|w| w <= 2) => {
            *narrow += 1;
            *all += 1;
        }
        E::Asg("=", a, b) => {
            if is(b, name) {
                *all += 1;
                let to = match &**a {
                    E::Id(n) => kinds(n).as_ref().and_then(width),
                    _ => None,
                };
                *narrow += usize::from(to.is_some_and(|w| w <= 2));
            } else {
                reads(b, name, kinds, narrow, all);
            }
            if !is(a, name) {
                reads(a, name, kinds, narrow, all);
            }
        }
        E::Id(n) if n == name => *all += 1,
        _ => kids(e).into_iter().for_each(|k| reads(k, name, kinds, narrow, all)),
    }
}

/// The statements' own expressions, whole, in the order they are written.
fn tops<'a>(body: &'a [S], out: &mut Vec<&'a E>) {
    for s in body {
        out.extend(own(s));
        for b in bodies(s) {
            tops(b, out);
        }
    }
}

/// `e` with every one of `names` as `t`, and the call it was set from without its casts.
fn renamed(e: E, names: &[String], t: &str) -> E {
    let mine = |e: &E| matches!(e, E::Id(n) if names.contains(n));
    match &e {
        E::Asg("=", a, b) if mine(a) => match call(b) {
            Some(c) => E::Asg("=", Box::new(id(t)), Box::new(renamed(c.clone(), names, t))),
            None => map_kids(e, &mut |e| renamed(e, names, t)),
        },
        E::Id(_) if mine(&e) => id(t),
        _ => map_kids(e, &mut |e| renamed(e, names, t)),
    }
}

/// `t = (s16) t;`, left of the copy into `t`, goes.
fn drop_copies(body: &mut Vec<S>, t: &str) {
    body.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, b)) if is(a, t) && (is(b, t) || matches!(&**b, E::Cast(ty, c) if is(c, t) && width(ty) == Some(2)))));
    for s in body {
        for b in bodies_mut(s) {
            drop_copies(b, t);
        }
    }
}

/// Every `switch` on a local, with the statements before it in its block.
fn switches<'a>(body: &'a [S], out: &mut Vec<(&'a [S], &'a str, &'a [S], &'a [S])>) {
    for (at, s) in body.iter().enumerate() {
        if let S::Switch(E::Id(t), arms) = s {
            out.push((&body[..at], t, arms, &body[at + 1..]));
        }
        for b in bodies(s) {
            switches(b, out);
        }
    }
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
        let mut locals: Vec<Var> = vec![];
        let mut raw = false;
        each(&func.body, &mut |s| {
            raw |= matches!(s, S::Raw(_));
            if let S::Decl(v) = s {
                locals.extend(v.iter().cloned());
            }
        });
        if raw {
            return None;
        }
        let kinds = |n: &str| locals.iter().find(|v| v.name == n).map(|v| v.ty.clone());
        let single = |n: &str| locals.iter().filter(|v| v.name == n).count() == 1;
        let mut whole = vec![];
        tops(&func.body, &mut whole);
        let count = |list: &[&E], name: &str| {
            let mut n = 0;
            for e in list {
                walk(e, &mut |e| n += usize::from(is(e, name)));
            }
            n
        };
        let mut found = vec![];
        switches(&func.body, &mut found);
        let mut out = vec![];
        for (before, t, arms, after) in found {
            if !single(t) || kinds(t).as_ref().and_then(width) != Some(2) {
                continue;
            }
            let mut late = vec![];
            tops(after, &mut late);
            if count(&late, t) > 0 {
                continue;
            }
            // the arms, and the statements before the `switch` that its value came from
            let mut parts: Vec<Vec<&E>> = vec![];
            let mut at = 0;
            for (i, s) in arms.iter().enumerate() {
                let opens = matches!(s, S::Case(_) | S::Default) && (i == 0 || matches!(arms[i - 1], S::Break | S::Return(_) | S::Goto(_)));
                if opens && i > at {
                    let mut list = vec![];
                    tops(&arms[at..i], &mut list);
                    parts.push(list);
                    at = i;
                }
            }
            let mut list = vec![];
            tops(&arms[at..], &mut list);
            parts.push(list);
            parts.retain(|p| count(p, t) == 0);
            let copied = before.iter().rposition(|s| matches!(s, S::Expr(E::Asg("=", a, b)) if is(a, t) && matches!(&**b, E::Cast(..) | E::Id(_))));
            if let Some(i) = copied.filter(|i| *i > 0) {
                let mut list = vec![];
                tops(&before[i - 1..], &mut list);
                parts.push(list);
            }
            let mut names: Vec<String> = vec![];
            for p in &parts {
                let mut free = 0;
                let mut here: Vec<(usize, &Var)> = locals.iter().filter_map(|v| Some((p.iter().position(|e| uses(e, &v.name))?, v))).collect();
                here.sort_by_key(|(at, _)| *at);
                for (first, v) in here {
                    let last = p.iter().rposition(|e| uses(e, &v.name))?;
                    let set = matches!(p[first], E::Asg("=", a, b) if is(a, &v.name) && call(b).is_some_and(|c| !uses(c, &v.name)));
                    let Some(w) = width(&v.ty).filter(|w| *w >= 2) else { continue };
                    if v.name == t || !single(&v.name) || !set || first < free || names.contains(&v.name) || count(p, &v.name) != count(&whole, &v.name) {
                        continue;
                    }
                    let (mut narrow, mut total) = (0, 0);
                    p.iter().for_each(|e| reads(e, &v.name, &kinds, &mut narrow, &mut total));
                    let sets = count(p, &v.name) - total;
                    if sets == 1 && total > 0 && (narrow == total || (w == 2 && Some(&v.ty) == kinds(t).as_ref())) {
                        names.push(v.name.clone());
                        free = last + 1;
                    }
                }
            }
            if names.is_empty() {
                continue;
            }
            let mut body = func.body.clone();
            each_mut(&mut body, &mut |s| {
                if let S::Decl(all) = s {
                    all.retain(|v| !names.contains(&v.name));
                }
            });
            drop_empty(&mut body);
            map_top(&mut body, &mut |e| renamed(e, &names, t));
            drop_copies(&mut body, t);
            as_fields(&mut body, &source.iter().collect::<String>());
            let mut text: String = source[..part.opening].iter().collect();
            text.push_str("{\n");
            print(&body, 1, &mut text);
            text.push('}');
            text.extend(&source[func.end..]);
            out.push((cs(FAMILY), cs(&text)));
        }
        Some(out)
    };
    all().unwrap_or_default()
}

fn each_mut(body: &mut Vec<S>, f: &mut dyn FnMut(&mut S)) {
    for s in body {
        f(s);
        for b in bodies_mut(s) {
            each_mut(b, f);
        }
    }
}

fn drop_empty(body: &mut Vec<S>) {
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    for s in body {
        for b in bodies_mut(s) {
            drop_empty(b);
        }
    }
}

/// `f` over the statements' own expressions, whole.
fn map_top(body: &mut Vec<S>, f: &mut dyn FnMut(E) -> E) {
    each_mut(body, &mut |s| {
        let mut one = |e: &mut E| *e = f(std::mem::replace(e, E::Num(0, String::new())));
        match s {
            S::Expr(e) | S::If(e, ..) | S::While(e, _) | S::Do(_, e) | S::Switch(e, _) | S::Return(Some(e)) => one(e),
            S::For(a, b, c, _) => [a, b, c].into_iter().flatten().for_each(one),
            S::Decl(v) => v.iter_mut().filter_map(|v| v.init.as_mut()).for_each(one),
            _ => {}
        }
    });
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_value_local_reused.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOAD: &str = "void f(s32 *p, s32 *q) {\n    u32 t1;\n    s16 kind;\n    u32 t2;\n    s16 t3;\n    t1 = (u32) next(p);\n    kind = (s16) t1;\n    q[0] = (s8) t1;\n    switch (kind) {\n    case 1:\n        t2 = (u32) next(p);\n        q[1] = (s16) t2;\n        break;\n    case 2:\n        t3 = (s16) (u32) next(p);\n        q[2] = (s32) t3;\n        break;\n    default:\n        g(kind);\n        break;\n    }\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_arms_take_their_halfwords_into_the_switch_value() {
        let found = texts(LOAD);
        assert_eq!(found, vec!["void f(s32 *p, s32 *q) { s16 kind; kind = next(p); q[0] = (s8) kind; switch (kind) { case 1: kind = next(p); q[1] = (s16) kind; break; case 2: kind = next(p); q[2] = (s32) kind; break; default: g(kind); break; } }"]);
    }

    #[test]
    fn a_whole_read_and_a_value_used_later_stay() {
        // the word is stored whole in one arm; that name stays, the others go
        let found = texts(&LOAD.replace("(s16) t2", "t2"));
        assert!(found[0].contains("t2 = (u32) next(p); q[1] = t2;") && !found[0].contains("t3"));
        assert!(texts(&LOAD.replace("        break;\n    }\n}", "        break;\n    }\n    g(kind);\n}")).is_empty());
    }
}
