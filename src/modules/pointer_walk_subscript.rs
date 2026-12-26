//! pointer_walk_subscript: a pointer m2c starts at a scaled place and steps by one element a pass, as an index into its base.
//!
//! ```text
//! if (node != NULL) {
//!     p = head->depth * 2 + out;                 for (i = head->depth; node != NULL; i--) {
//!     do {                                           ((u16 *) out)[i] = node->key;
//!         *p = node->key;                  ->        node = node->next;
//!         node = node->next;                     }
//!         p = (u16 *) ((s8 *) p - 2);
//!     } while (node != NULL);
//! }
//! ```
//!
//! The loop's end has nothing to do with the pointer, so no counter stands beside it and the rules for counted walks never see it. GCC
//! 2.7.2 keeps the index in a register of its own (`lhu $s2; sll; addu; .. addiu $s2, $s2, -1` or the pointer made of it), where the
//! draft's pointer has only the sum. The first child has an index of its own; the second counts with a local the function's `for` loops
//! set for themselves, which is often the source's one `i`. Each comes again with the function's one-member records as plain pointers
//! (`one_member_record_plain`): the store of a found length just before such a loop is where the two meet.
//!
//! Why no rule: the start is read as a sum of scaled terms, and every use of the pointer has to be a read at its own place before the step.
use super::c_tree::{bin, bodies_mut, cast, each_expr, id, map_body, map_kids, num, show, Ty, Var, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_inductions::step_of;
use super::loop_types::{Cx, Lin};
use super::one_member_record_plain::plain;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "pointer_walk_subscript";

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

fn mentions(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += matches!(e, E::Id(x) if x == name) as usize);
    n
}

fn of(e: &E) -> [S; 1] {
    [S::Expr(e.clone())]
}

fn pure(e: &E) -> bool {
    let mut ok = true;
    each_expr(&of(e), &mut |x| ok &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    ok
}

/// The walk's pointer, what it is an index into, the index it starts at and its step in elements.
struct Walk {
    pointer: String,
    base: E,
    element: Ty,
    start: E,
    step: i64,
}

fn walk(start: &S, body: &[S], cond: &E, cx: &Cx) -> Option<Walk> {
    let S::Expr(E::Asg("=", p, from)) = start else { return None };
    let E::Id(p) = &**p else { return None };
    let ty = cx.vars.get(p)?;
    if ty.ptr == 0 || !ty.dims.is_empty() || ty.func.is_some() || !pure(from) {
        return None;
    }
    let element = ty.inner()?;
    let size = cx.unit.size(&element).filter(|s| *s > 0)?;
    // one step, the last mention of the pointer; what comes before it reads its own place
    let at = body.iter().position(|s| matches!(step_of(s, cx), Some((n, _)) if n == *p))?;
    let by = step_of(&body[at], cx)?.1;
    if by.abs() != size || mentions(&body[at + 1..], p) > 0 || mentions(&of(cond), p) > 0 {
        return None;
    }
    let (mut read, mut way_out) = (0, false);
    each_expr(&body[..at], &mut |e| read += matches!(e, E::Un("*", x) if matches!(&**x, E::Id(n) if n == p)) as usize);
    super::c_tree::each(body, &mut |s| way_out |= matches!(s, S::Continue | S::Goto(_) | S::Label(_)));
    if read == 0 || read != mentions(&body[..at], p) || way_out {
        return None;
    }
    // base + size * index
    let sum = cx.lin(from);
    let (scaled, rest): (Vec<_>, Vec<_>) = sum.t.iter().cloned().partition(|x| x.1 % size == 0);
    let [(base, 1)] = &rest[..] else { return None };
    if scaled.is_empty() || size == 1 || sum.c % size != 0 {
        return None;
    }
    let start = Lin { t: scaled.into_iter().map(|(e, k)| (e, k / size)).collect(), c: sum.c / size };
    Some(Walk { pointer: p.clone(), base: base.clone(), element, start: start.show(), step: by / size })
}

/// The walk's loop with `index` for the pointer; `test`: what stood around the loop asked the loop's own question.
fn written(w: &Walk, body: &[S], cond: &E, index: &str, test: bool, cx: &Cx) -> Vec<S> {
    let at = body.iter().position(|s| matches!(step_of(s, cx), Some((n, _)) if n == w.pointer)).unwrap_or(0);
    let mut body = body.to_vec();
    body.remove(at);
    let same = cx.ty(&w.base).map_or(false, |t| t.ptr == 1 && t.inner().as_ref() == Some(&w.element));
    let base = if same { w.base.clone() } else { cast(w.element.pointer(), w.base.clone()) };
    let place = E::Index(Box::new(base), Box::new(id(index)));
    fn put(e: E, p: &str, place: &E) -> E {
        match map_kids(e, &mut |x| put(x, p, place)) {
            E::Un("*", x) if matches!(&*x, E::Id(n) if n == p) => place.clone(),
            e => e,
        }
    }
    map_body(&mut body, &mut |e| put(e, &w.pointer, &place));
    let start = E::Asg("=", Box::new(id(index)), Box::new(w.start.clone()));
    let step = E::Post(if w.step < 0 { "--" } else { "++" }, Box::new(id(index)));
    if test {
        return vec![S::For(Some(start), Some(cond.clone()), Some(step), body)];
    }
    body.insert(at, S::Expr(step));
    vec![S::Expr(start), S::Do(body, cond.clone())]
}

/// Rewrites the first walk of a list or of the lists inside it.
fn rewrite(list: &mut Vec<S>, index: &str, cx: &Cx, total: &dyn Fn(&str) -> usize) -> bool {
    for i in 0..list.len() {
        let found = match &list[i..] {
            [S::If(test, inside, other), ..] if other.is_empty() => match &inside[..] {
                [start, S::Do(body, cond)] if show(test) == show(cond) => walk(start, body, cond, cx).filter(|w| total(&w.pointer) == mentions(inside, &w.pointer)).map(|w| (written(&w, body, cond, index, true, cx), 1)),
                _ => None,
            },
            [start, S::Do(body, cond), ..] => walk(start, body, cond, cx).filter(|w| total(&w.pointer) == mentions(&list[i..i + 2], &w.pointer)).map(|w| (written(&w, body, cond, index, false, cx), 2)),
            _ => None,
        };
        if let Some((new, n)) = found {
            list.splice(i..i + n, new);
            return true;
        }
        if bodies_mut(&mut list[i]).into_iter().any(|b| rewrite(b, index, cx, total)) {
            return true;
        }
    }
    false
}

/// Integer locals that only `for` loops use, each setting it first: free wherever no such loop runs.
fn loop_counters(d: &Draft) -> Vec<String> {
    fn inside(list: &[S], name: &str) -> usize {
        list.iter()
            .map(|s| match s {
                S::For(Some(E::Asg("=", a, v)), ..) if matches!(&**a, E::Id(n) if n == name) && mentions(&of(v), name) == 0 => mentions(std::slice::from_ref(s), name),
                s => super::c_tree::bodies(s).into_iter().map(|b| inside(b, name)).sum(),
            })
            .sum()
    }
    let word = |v: &&Var| v.ty.ptr == 0 && v.ty.dims.is_empty() && v.ty.base == "s32" && v.storage.is_empty();
    d.locals.iter().filter(word).map(|v| v.name.clone()).filter(|n| mentions(&d.body, n) > 0 && inside(&d.body, n) == mentions(&d.body, n)).collect()
}

/// Whether the loop with this counter runs around the walk.
fn around(list: &[S], counter: &str, new: &dyn Fn(&mut Vec<S>) -> bool) -> bool {
    list.iter().any(|s| match s {
        S::For(Some(E::Asg("=", a, _)), _, _, b) if matches!(&**a, E::Id(n) if n == counter) => new(&mut b.clone()),
        s => super::c_tree::bodies(s).into_iter().any(|b| around(b, counter, new)),
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let load = || load_plain(source, header, &name);
    let Some(first) = load() else { return vec![] };
    let counts = |body: &[S]| {
        let body = body.to_vec();
        move |n: &str| mentions(&body, n)
    };
    let total = counts(&first.body);
    let mut index = "walk_i".to_string();
    while first.cx.vars.contains_key(&index) || first.cx.unit.globals.contains_key(&index) {
        index.push('_');
    }
    if !rewrite(&mut first.body.clone(), &index, &first.cx, &total) {
        return vec![];
    }
    let mut names = vec![index.clone()];
    names.extend(loop_counters(&first).into_iter().filter(|c| !around(&first.body, c, &|b| rewrite(b, c, &first.cx, &total))).take(1));
    let mut out: Vec<(Text, Text)> = vec![];
    for i in names {
        for flat in [false, true] {
            let Some(mut d) = load() else { continue };
            if !rewrite(&mut d.body, &i, &d.cx, &total) || flat && plain(&mut d) == 0 {
                continue;
            }
            if i == index {
                d.locals.push(Var { name: i.clone(), ty: Ty::of("s32"), storage: String::new(), init: None });
            }
            out.push((cs(FAMILY), render(source, &d)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "pointer_walk_subscript.variants" {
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

    const DRAFT: &str = "typedef struct Node { struct Node *next; u16 depth; u16 key; } Node;\ntypedef struct { s32 unk0; } Rec_len;\nextern Node *gHead;\nvoid f(s32 out, Rec_len *len, s32 n) {\n    Node *node;\n    u16 *p;\n    s32 i;\n    node = gHead;\n    len->unk0 = gHead->depth + 1;\n    if (node != NULL) {\n        p = gHead->depth * 2 + out;\n        do {\n            *p = node->key;\n            node = node->next;\n            p = (u16 *) ((s8 *) p - 2);\n        } while (node != NULL);\n    }\n    for (i = 0; i < n; i++) {\n        g(i);\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_list_written_backwards_counts_down() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 4, "{out:#?}");
        assert!(out[0].contains("for (walk_i = gHead->depth; node != NULL; walk_i--) {") && out[0].contains("((u16 *) out)[walk_i] = node->key;") && !out[0].contains("p = "), "{}", out[0]);
        assert!(out[1].contains("s32 *len") && out[1].contains("*len = gHead->depth + 1;"), "{}", out[1]);
        assert!(out[2].contains("for (i = gHead->depth; node != NULL; i--) {"), "{}", out[2]);
    }

    #[test]
    fn a_loop_without_the_test_around_it_stays_a_do_loop() {
        let out = all("extern u16 *gKeys;\ns32 h(void);\nvoid f(s32 n) {\n    u16 *p;\n    p = &gKeys[n + 1];\n    do {\n        *p = 3;\n        p += 1;\n    } while (h() != 0);\n}\n");
        assert!(out[0].contains("walk_i = n + 1;") && out[0].contains("gKeys[walk_i] = 3;") && out[0].contains("walk_i++;\n    } while (h() != 0);"), "{}", out[0]);
    }

    #[test]
    fn a_pointer_read_otherwise_stays() {
        assert!(all(&DRAFT.replace("node = node->next;", "node = node->next;\n            g(p);")).is_empty());
        assert!(all(&DRAFT.replace("g(i);", "g(*p);")).is_empty());
        assert!(all(&DRAFT.replace("p - 2)", "p - 4)")).is_empty());
    }
}
