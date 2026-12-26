//! Rust-only repair: a row's byte offset written as an element counter times the row's size, on the counter that the loops
//! before it used and nothing reads any more.
//!
//! ```text
//! for (i = 0; i < 2; i++) { .. }                    for (i = 0; i < 2; i++) { .. }
//! if (n > 0) {                                      i = 0;
//!     o = 0;                                        if (n > 0) {
//!     do {                                              do {
//!         *(f32 *) (p->rows + o) = t;       ->              *(f32 *) (p->rows + i * 0x24) = t;
//!         ..                                                ..
//!         o += 0x24;                                        i++;
//!     } while (o != n * 0x24);                          } while (i != n);
//! }                                                 }
//! ```
//!
//! IDO's strength reduction makes the offset, the product of the bound and the `!=` out of `i`, and m2c gives the offset a
//! name of its own. Written back on a counter of its own it changes nothing: uopt orders its candidates by the variable, and
//! only the counter the earlier loops already used gives every later one the number the target has. A Nintendo 64 script
//! loader (IDO 5.3 `-O2 -mips2`, 740 instructions, a 29-way switch in the loop) goes from 2912 to 1028 with the old counter
//! and to 2917 with a new one; the zero above the guard makes it 728. The condition stays `!=` when it is one: with `<` the
//! same source is at 15457. A counter narrower than a word is widened, as the sum of a halfword would need a shift.
//!
//! A JSON rule cannot do it: that every use of the counter comes before the offset's first, over a body with nested blocks and
//! a switch, is an order over the whole function (`spare_local` lends a local inside one site only), and the offset's reads
//! are anywhere in the loop. `m2c_ido_guarded_row_offset_counter_for` needs a counter stepped beside the offset.
use super::c_tree::*;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "row_offset_old_counter";
const COUNTERS: usize = 3;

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

fn is(e: &E, name: &str) -> bool {
    matches!(e, E::Id(n) if n == name)
}

/// `v < n * size` or `v != n * size`: the operator and `n`.
fn bound<'a>(e: &'a E, v: &str, size: i64) -> Option<(&'static str, &'a E)> {
    let E::Bin(op @ ("<" | "!="), a, b) = e else { return None };
    let E::Bin("*", n, k) = &**b else { return None };
    (is(a, v) && matches!(&**k, E::Num(k, _) if *k == size) && !uses(n, v)).then_some((*op, &**n))
}

/// `e` with the offset `v` as `c * size`.
fn scaled(e: E, v: &str, c: &str, size: i64) -> E {
    if let Some((op, n)) = bound(&e, v, size) {
        return bin(op, id(c), n.clone());
    }
    match &e {
        E::Asg("=", a, b) if is(a, v) && matches!(&**b, E::Num(0, _)) => E::Asg("=", Box::new(id(c)), b.clone()),
        E::Asg("+=", a, _) if is(a, v) => E::Post("++", Box::new(id(c))),
        E::Id(n) if n == v => bin("*", id(c), E::Num(size, format!("0x{size:X}"))),
        _ => map_kids(e, &mut |e| scaled(e, v, c, size)),
    }
}

/// The offset's zero, the first statement under `if (n > 0)`, above that guard.
fn zero_first(body: &mut Vec<S>, c: &str) -> bool {
    for at in 0..body.len() {
        let mut taken = None;
        if let S::If(E::Bin(">", _, z), then, other) = &mut body[at] {
            let zero = matches!(then.first(), Some(S::Expr(E::Asg("=", a, b))) if is(a, c) && matches!(&**b, E::Num(0, _)));
            if zero && other.is_empty() && matches!(&**z, E::Num(0, _)) && matches!(then.get(1), Some(S::Do(..))) {
                taken = Some(then.remove(0));
            }
        }
        if let Some(s) = taken {
            body.insert(at, s);
            return true;
        }
        if bodies_mut(&mut body[at]).into_iter().any(|b| zero_first(b, c)) {
            return true;
        }
    }
    false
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

/// The step of an offset that is set to 0 once, stepped once and compared with a multiple of the step once.
fn step(all: &[&E], v: &str) -> Option<i64> {
    let (mut zeros, mut steps, mut size) = (0, 0, 0);
    for e in all {
        match e {
            E::Asg("=", a, b) if is(a, v) => {
                matches!(&**b, E::Num(0, _)).then_some(())?;
                zeros += 1;
            }
            E::Asg("+=", a, b) if is(a, v) => {
                let E::Num(k, _) = &**b else { return None };
                size = *k;
                steps += 1;
            }
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) if is(a, v) => return None,
            _ => {}
        }
    }
    let bounds = all.iter().filter(|e| bound(e, v, size).is_some()).count();
    (zeros == 1 && steps == 1 && bounds == 1 && size > 1).then_some(size)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let all = || -> Option<Vec<(Text, Text)>> {
        let part = view(source, name)?;
        let n: String = name.iter().collect();
        let (_, func) = read(source, header, &n)?;
        let mut jumps = false;
        let mut locals = vec![];
        each(&func.body, &mut |s| {
            jumps |= matches!(s, S::Label(_) | S::Raw(_));
            if let S::Decl(v) = s {
                locals.extend(v.iter().cloned());
            }
        });
        if jumps {
            return None;
        }
        // every expression in the order it is written, the parts after the whole
        let mut order: Vec<&E> = vec![];
        each_expr(&func.body, &mut |e| order.push(e));
        let text: String = source.iter().collect();
        let word = |t: &Ty| *t == Ty::of("s32") || *t == Ty::of("int");
        let narrow = |t: &Ty| ["s16", "u16", "s8", "u8", "u32"].iter().any(|n| *t == Ty::of(n));
        let mut out = vec![];
        for v in locals.iter().filter(|v| word(&v.ty) && v.init.is_none()) {
            let Some(size) = step(&order, &v.name) else { continue };
            let first = order.iter().position(|e| is(e, &v.name))?;
            let mut old: Vec<(usize, &Var)> = locals
                .iter()
                .filter(|c| c.name != v.name && (word(&c.ty) || narrow(&c.ty)) && locals.iter().filter(|x| x.name == c.name).count() == 1)
                .filter_map(|c| {
                    let last = order.iter().rposition(|e| is(e, &c.name))?;
                    let counts = order.iter().filter(|e| matches!(e, E::Post("++", a) | E::Un("++", a) if is(a, &c.name)) || matches!(e, E::Asg("+=", a, k) if is(a, &c.name) && matches!(&**k, E::Num(1, _)))).count();
                    let held = order.iter().any(|e| matches!(e, E::Un("&", a) if is(a, &c.name)));
                    (last < first && counts > 0 && !held).then_some((counts, c))
                })
                .collect();
            old.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
            for (_, c) in old.into_iter().take(COUNTERS) {
                let mut body = func.body.clone();
                each_mut(&mut body, &mut |s| {
                    if let S::Decl(all) = s {
                        all.retain(|x| x.name != v.name);
                        for x in all.iter_mut().filter(|x| x.name == c.name && !word(&x.ty)) {
                            x.ty = Ty::of("s32");
                        }
                    }
                });
                drop_empty(&mut body);
                map_top(&mut body, &mut |e| scaled(e, &v.name, &c.name, size));
                let mut up = body.clone();
                let mut children = vec![];
                if zero_first(&mut up, &c.name) {
                    children.push(up);
                }
                children.push(body);
                for mut body in children {
                    as_fields(&mut body, &text);
                    let mut t: String = source[..part.opening].iter().collect();
                    t.push_str("{\n");
                    print(&body, 1, &mut t);
                    t.push('}');
                    t.extend(&source[func.end..]);
                    out.push((cs(FAMILY), cs(&t)));
                }
            }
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
        "row_offset_old_counter.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOAD: &str = "void f(s32 *p, s32 n) {\n    s16 i;\n    s32 o;\n    for (i = 0; i < 2; i++) {\n        g(i);\n    }\n    if (n > 0) {\n        o = 0;\n        do {\n            h(*p + o);\n            o += 0x24;\n        } while (o != n * 0x24);\n    }\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_offset_is_the_earlier_loops_counter_times_the_row() {
        let found = texts(LOAD);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], "void f(s32 *p, s32 n) { s32 i; for (i = 0; i < 2; i++) { g(i); } i = 0; if (n > 0) { do { h(*p + i * 0x24); i++; } while (i != n); } }");
        assert!(found[1].contains("if (n > 0) { i = 0; do {"));
    }

    #[test]
    fn a_counter_read_later_and_another_step_are_left() {
        assert!(texts(&LOAD.replace("h(*p + o);", "h(*p + o + i);")).is_empty());
        assert!(texts(&LOAD.replace("n * 0x24", "n * 0x20")).is_empty());
        assert!(texts(&LOAD.replace("h(*p + o);", "o -= g(0);")).is_empty());
    }
}
