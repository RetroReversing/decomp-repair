//! Three sums of products over the rows of a matrix, written out from raw offsets, as the small `static inline` function the
//! game called:
//!
//! ```c
//! t = rows[i].unk4;
//! x = ((Rec_a *) p)->m0; y = ((Rec_a *) p)->m4; q = t + 0x34; z = ((Rec_a *) p)->m8;
//! sp18[0] = x * ((Rec_t *) t)->m34 + y * ((Rec_q *) q)->m4 + z * ((Rec_q *) q)->m8;
//! ((Rec_o *) sp18)->m4 = (f32) (x * ((Rec_q *) q)->mC + y * ((Rec_q *) q)->m10 + z * ((Rec_q *) q)->m14);
//! ((Rec_o *) sp18)->m8 = (f32) (x * ((Rec_q *) q)->m18 + y * ((Rec_q *) q)->m1C + z * ((Rec_q *) q)->m20);
//! ```
//!
//! is `row_products((Row_products_vec *) &sp18[0], (Row_products_vec *) p, (f32 *) (rows[i].unk4 + 0x34));`. Inlined, the vector's
//! members are loaded together and the matrix's address is formed once, in the caller's registers; the statements never give that
//! (SN GCC 2.8.1: the matched C of a 350-instruction contact search with its products written out scores 2080, with the helper 0).
//!
//! The members are found by address: what each factor loads, through the locals set just above and the record views a search
//! left, is a base and an offset. One base is the same three floats in every sum, the other is the matrix, whose nine offsets may
//! be rows or columns, with or without a fourth word between, and a translation added last. `point_transform_helper` does the
//! same for statements that already name members of one record type and one matrix array.
//!
//! m2c also writes such a run inside a test, `if (p != NULL && !(x = .., y = .., sp18 = .., sp1C >= k))`: the statements come out
//! of it first.
use super::c_tree::*;
use super::cs;
use super::loop_types::*;
use super::RustRepairMeta;
use std::collections::BTreeMap;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "row_products_helper",
    families: &["row_products_helper"],
    needs: &["source", "name", "header"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "row_products_helper";

/// The statements of `(a, b, c)`, and its value.
fn commas(e: E, out: &mut Vec<S>) -> E {
    match e {
        E::Comma(a, b) => {
            let first = commas(*a, out);
            out.push(S::Expr(first));
            commas(*b, out)
        }
        E::Un("!", a) if matches!(*a, E::Comma(..)) => {
            let last = commas(*a, out);
            not(&last)
        }
        e => e,
    }
}

/// `if (A && (s, t, B)) { .. }` as `if (A) { s; t; if (B) { .. } }`.
fn out_of_tests(body: Vec<S>) -> Vec<S> {
    let mut made = vec![];
    for mut s in body {
        for b in bodies_mut(&mut s) {
            *b = out_of_tests(std::mem::take(b));
        }
        match s {
            S::If(E::Bin("&&", a, b), then, other) if other.is_empty() && matches!(&*b, E::Comma(..) | E::Un("!", _)) => {
                let mut run = vec![];
                let test = commas((*b).clone(), &mut run);
                if run.is_empty() {
                    made.push(S::If(E::Bin("&&", a, b), then, other));
                } else {
                    run.push(S::If(test, then, vec![]));
                    made.push(S::If(*a, run, vec![]));
                }
            }
            S::If(test, then, other) => {
                let test = commas(test, &mut made);
                made.push(S::If(test, then, other));
            }
            s => made.push(s),
        }
    }
    made
}

/// One statement of the run above the sums.
enum Step<'a> {
    Set(&'a str, &'a E),
    Store(&'a E, &'a E),
    /// `(void) &x;`
    Idle(&'a str),
}

fn step<'a>(s: &'a S, cx: &Cx) -> Option<Step<'a>> {
    let S::Expr(e) = s else { return None };
    let calls = |e: &E| {
        let mut any = false;
        walk(e, &mut |k| any |= matches!(k, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
        any
    };
    match e {
        E::Cast(_, a) => match &**a {
            E::Un("&", n) => match &**n {
                E::Id(n) if cx.is_local(n) => Some(Step::Idle(n)),
                _ => None,
            },
            _ => None,
        },
        E::Asg("=", a, v) if !calls(a) && !calls(v) => match &**a {
            E::Id(n) if cx.is_local(n) && !frame_word(n) => Some(Step::Set(n, v)),
            a => Some(Step::Store(a, v)),
        },
        _ => None,
    }
}

/// m2c's `sp1C`: a word of the frame, not a register.
fn frame_word(n: &str) -> bool {
    frame_at(n).is_some()
}

fn frame_at(n: &str) -> Option<i64> {
    i64::from_str_radix(n.strip_prefix("sp")?, 16).ok()
}

/// `e` with the values the locals hold.
fn valued(e: &E, env: &BTreeMap<String, E>, cx: &Cx) -> E {
    match e {
        E::Id(n) => match env.get(n) {
            Some(v) if cx.ty(v) == cx.name_type(n) => v.clone(),
            Some(v) => cast(cx.vars[n].clone(), v.clone()),
            None => e.clone(),
        },
        // the address of a local is no read of it
        E::Un("&", a) if matches!(**a, E::Id(_)) => e.clone(),
        e => map_kids(e.clone(), &mut |k| valued(&k, env, cx)),
    }
}

fn bare(mut e: &E) -> &E {
    while let E::Cast(t, a) = e {
        if *t != Ty::of("f32") {
            break;
        }
        e = a;
    }
    e
}

fn addends<'a>(e: &'a E, out: &mut Vec<&'a E>) {
    match bare(e) {
        E::Bin("+", a, b) => {
            addends(a, out);
            out.push(bare(b));
        }
        e => out.push(e),
    }
}

/// The place a float is loaded from or stored to; a word of the frame by its offset there.
fn place(e: &E, cx: &Cx) -> Option<Lin> {
    if let E::Id(n) = e {
        if let Some(at) = frame_at(n).filter(|_| cx.is_local(n)) {
            return (cx.name_type(n)? == Ty::of("f32")).then(|| Lin { t: vec![(id("the frame"), 1)], c: at });
        }
        // a float that stays in a register has no address
        if cx.is_local(n) {
            return None;
        }
    }
    let (at, t) = cx.address(e)?;
    (cx.unit.plain(&t) == Ty::of("f32")).then_some(at)
}

fn apart(a: &Lin, b: &Lin) -> Option<i64> {
    a.clone().add(b, -1).constant()
}

/// The address of a load, for an argument.
fn pointer(e: &E, ty: &Ty) -> E {
    let mut at = match e {
        E::Un("*", p) => (**p).clone(),
        e => un("&", e.clone()),
    };
    while let E::Cast(t, a) = at {
        if !t.is_ptr() || !matches!(*a, E::Cast(..) | E::Un("&", _) | E::Id(_)) {
            at = E::Cast(t, a);
            break;
        }
        at = *a;
    }
    cast(ty.clone(), at)
}

struct Found {
    /// The helper's statements after its loads.
    sums: String,
    out: E,
    vector: E,
    matrix: E,
}

/// The three stores as one call.
fn products(stores: &[(E, E)], cx: &Cx, vec: &Ty) -> Option<Found> {
    let outs: Vec<Lin> = stores.iter().map(|s| place(&s.0, cx)).collect::<Option<_>>()?;
    let mut sums: Vec<Vec<(&E, &E, Lin, Lin)>> = vec![];
    let mut added: Vec<(&E, Lin)> = vec![];
    for (_, v) in stores {
        let mut parts = vec![];
        addends(v, &mut parts);
        if parts.len() == 4 {
            let last = parts.pop()?;
            added.push((last, place(last, cx)?));
        }
        if parts.len() != 3 {
            return None;
        }
        let mut one = vec![];
        for p in parts {
            let E::Bin("*", a, b) = p else { return None };
            let (a, b) = (bare(a), bare(b));
            one.push((a, b, place(a, cx)?, place(b, cx)?));
        }
        sums.push(one);
    }
    if !added.is_empty() && added.len() != 3 {
        return None;
    }
    // the vector's member of a product is the factor every sum has there
    let mut left = [false; 3];
    for (n, l) in left.iter_mut().enumerate() {
        let every = |at: &Lin| sums.iter().all(|s| s[n].2 == *at || s[n].3 == *at);
        *l = every(&sums[0][n].2);
        if *l == every(&sums[0][n].3) {
            return None;
        }
    }
    let of = |s: usize, n: usize| {
        let (a, b, x, y) = &sums[s][n];
        // (either side in each sum)
        let same = sums[0][n].2 == *x && left[n] || sums[0][n].3 == *x && !left[n];
        if same { ((*a, x), (*b, y), true) } else { ((*b, y), (*a, x), false) }
    };
    let least = |all: &[(&E, &Lin)]| -> Option<(E, Lin)> {
        let mut low = all[0];
        for a in all {
            if apart(a.1, low.1)? < 0 {
                low = *a;
            }
        }
        Some((low.0.clone(), low.1.clone()))
    };
    let vector = least(&(0..3).map(|n| of(0, n).0).collect::<Vec<_>>())?;
    let mut words: Vec<(&E, &Lin)> = (0..9).map(|k| of(k / 3, k % 3).1).collect();
    words.extend(added.iter().map(|a| (a.0, &a.1)));
    let matrix = least(&words)?;
    let name = |at: &Lin, low: &Lin| Some(["x", "y", "z"][match apart(at, low)? { 0 => 0, 4 => 1, 8 => 2, _ => return None }]);
    let element = |at: &Lin| apart(at, &matrix.1).filter(|k| k % 4 == 0 && (0..0x40).contains(k)).map(|k| format!("m[{}]", k / 4));
    let low = {
        let mut low = 0;
        for k in 1..3 {
            if apart(&outs[k], &outs[low])? < 0 {
                low = k;
            }
        }
        low
    };
    // three members and nine elements, each once
    let mut seen = std::collections::BTreeSet::new();
    let mut text = String::new();
    for s in 0..3 {
        let mut line = vec![];
        for n in 0..3 {
            let (v, m, first) = of(s, n);
            let (v, m) = (name(v.1, &vector.1)?, element(m.1)?);
            seen.insert(m.clone());
            if s == 0 {
                seen.insert(v.into());
            }
            line.push(if first { format!("{v} * {m}") } else { format!("{m} * {v}") });
        }
        if let Some(a) = added.get(s) {
            let m = element(&a.1)?;
            seen.insert(m.clone());
            line.push(m);
        }
        let to = name(&outs[s], &outs[low])?;
        seen.insert(format!("->{to}"));
        text += &format!("    out->{to} = {};\n", line.join(" + "));
    }
    if seen.len() != 15 + added.len() {
        return None;
    }
    // what is stored is not read back by the next sum
    if apart(&vector.1, &outs[low]).is_some() || apart(&matrix.1, &outs[low]).is_some() {
        return None;
    }
    Some(Found { sums: text, out: pointer(&stores[low].0, vec), vector: pointer(&vector.0, vec), matrix: pointer(&matrix.0, &Ty::to("f32")) })
}

/// How often `body` reads each local (its address counts, a plain set doesn't).
fn reads(body: &[S], n: &str) -> usize {
    fn go(e: &E, n: &str, k: &mut usize) {
        match e {
            E::Id(x) => *k += (x == n) as usize,
            E::Asg("=", a, v) if matches!(**a, E::Id(_)) => go(v, n, k),
            e => kids(e).into_iter().for_each(|x| go(x, n, k)),
        }
    }
    let mut k = 0;
    each(body, &mut |s| own(s).into_iter().for_each(|e| go(e, n, &mut k)));
    k
}

/// The first run in `list` that is a call; `whole`: how often the function reads each local.
fn one_run(list: &mut Vec<S>, cx: &Cx, vec: &Ty, whole: &dyn Fn(&str) -> usize) -> Option<(String, E)> {
    for from in 0..list.len() {
        if step(&list[from], cx).is_none() || from > 0 && step(&list[from - 1], cx).is_some_and(|s| !matches!(s, Step::Store(..))) {
            continue;
        }
        let mut env: BTreeMap<String, E> = BTreeMap::new();
        let mut stores = vec![];
        let mut to = from;
        while to < list.len() && stores.len() < 3 {
            match step(&list[to], cx) {
                Some(Step::Set(n, v)) => {
                    let v = valued(v, &env, cx);
                    env.insert(n.into(), v);
                }
                Some(Step::Store(a, v)) => stores.push((valued(a, &env, cx), valued(v, &env, cx))),
                Some(Step::Idle(_)) => {}
                None => break,
            }
            to += 1;
        }
        if stores.len() < 3 {
            continue;
        }
        let Some(found) = products(&stores, cx, vec) else { continue };
        let run = list[from..to].to_vec();
        let gone = |n: &str| whole(n) == reads(&run, n);
        let kept: Vec<S> = run
            .iter()
            .filter(|s| match step(s, cx) {
                Some(Step::Set(n, _) | Step::Idle(n)) => !gone(n),
                _ => false,
            })
            .cloned()
            .collect();
        // an argument is written with what the locals held before the run
        let stale = kept.iter().any(|s| matches!(step(s, cx), Some(Step::Set(n, _)) if [&found.out, &found.vector, &found.matrix].iter().any(|e| uses(e, n))));
        if stale {
            continue;
        }
        let call = E::Call(Box::new(id("")), vec![found.out, found.vector, found.matrix]);
        list.splice(from..to, kept.into_iter().chain([S::Expr(call.clone())]));
        return Some((found.sums, call));
    }
    None
}

/// Every run under `list`, each made a call of the function `named` gives for its sums.
fn all_runs(list: &mut Vec<S>, cx: &Cx, vec: &Ty, whole: &dyn Fn(&str) -> usize, named: &mut dyn FnMut(String) -> String) {
    while let Some((sums, call)) = one_run(list, cx, vec, whole) {
        let name = named(sums);
        for s in list.iter_mut() {
            if let S::Expr(e) = s {
                if *e == call {
                    if let E::Call(f, _) = e {
                        **f = id(&name);
                    }
                }
            }
        }
    }
    for s in list {
        for b in bodies_mut(s) {
            all_runs(b, cx, vec, whole, named);
        }
    }
}

/// `sp18`, `sp1C`, `sp20`, or `f32 sp18[3]`, whose address a call takes, as one record.
fn frame_vectors(body: &mut Vec<S>, cx: &Cx, vec: &Ty) {
    let mut heads = vec![];
    each_expr(body, &mut |e| {
        let E::Call(_, a) = e else { return };
        let Some(E::Cast(t, x)) = a.first() else { return };
        let E::Un("&", x) = &**x else { return };
        let x = match &**x {
            E::Index(x, k) if matches!(**k, E::Num(0, _)) => x,
            _ => x,
        };
        if let (true, E::Id(n)) = (t == vec, &**x) {
            if frame_word(n) && cx.is_local(n) && !heads.contains(n) {
                heads.push(n.clone());
            }
        }
    });
    for n in heads {
        let at = frame_at(&n).unwrap();
        let ty = cx.name_type(&n).unwrap();
        let base = Lin::atom(un("&", id(&n)));
        let array = ty.dims.len() == 1 && ty.dims[0] <= 3;
        if ty != Ty::of("f32") && !(array && ty.base == "f32" && ty.ptr == 0) {
            continue;
        }
        let words: Vec<String> = cx.vars.keys().filter(|v| frame_at(v).is_some_and(|k| (at..at + 12).contains(&k))).cloned().collect();
        if words.iter().any(|w| *w != n && cx.name_type(w) != Some(Ty::of("f32"))) {
            continue;
        }
        let member = |k: i64| match k { 0 => Some("x"), 4 => Some("y"), 8 => Some("z"), _ => None };
        fn go(e: E, f: &dyn Fn(&E) -> Option<E>) -> E {
            match f(&e) {
                Some(e) => e,
                None => map_kids(e, &mut |k| go(k, f)),
            }
        }
        let one = |e: &E| -> Option<E> {
            if let E::Cast(t, x) = e {
                if t == vec && matches!(&**x, E::Un("&", x) if **x == id(&n) || matches!(&**x, E::Index(x, _) if **x == id(&n))) {
                    return Some(un("&", id(&n)));
                }
            }
            if let E::Id(w) = e {
                if words.contains(w) && (*w != n || !array) {
                    return Some(E::Mem(Box::new(id(&n)), member(frame_at(w)? - at)?.into(), false));
                }
            }
            if !matches!(e, E::Index(..) | E::Mem(..) | E::Un("*", _)) {
                return None;
            }
            let (x, t) = cx.address(e)?;
            let k = apart(&x, &base).filter(|_| array && t == Ty::of("f32"))?;
            Some(E::Mem(Box::new(id(&n)), member(k)?.into(), false))
        };
        let mut new = body.clone();
        map_body(&mut new, &mut |e| go(e, &one));
        // every use is a member, or the whole
        let mut good = true;
        fn check(e: &E, n: &str, words: &[String], good: &mut bool) {
            match e {
                E::Mem(a, _, false) if **a == id(n) => {}
                E::Un("&", a) if **a == id(n) => {}
                E::Id(x) if x == n || words.contains(x) => *good = false,
                e => kids(e).into_iter().for_each(|k| check(k, n, words, good)),
            }
        }
        each(&new, &mut |s| own(s).into_iter().for_each(|e| check(e, &n, &words, &mut good)));
        if !good {
            continue;
        }
        *body = new;
        for s in body.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| v.name == n || !words.contains(&v.name));
                for v in vars.iter_mut().filter(|v| v.name == n) {
                    v.ty = Ty::of(&vec.base);
                }
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    // nine products
    if source.iter().filter(|c| **c == '*').count() < 9 {
        return vec![];
    }
    let named: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &named) else { return vec![] };
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|v| (v.name.clone(), v.ty.clone())).collect();
    each(&func.body, &mut |s| {
        if let S::Decl(d) = s {
            vars.extend(d.iter().map(|v| (v.name.clone(), v.ty.clone())));
        }
    });
    let cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little: false };
    let whole: String = source.iter().chain(header).collect();
    let mut base = "row_products".to_string();
    while whole.contains(&base) {
        base.push('_');
    }
    let vec = Ty::to(&format!("Vec_{base}"));
    let mut body = out_of_tests(func.body.clone());
    let before = body.clone();
    let mut helpers: Vec<String> = vec![];
    let count = |n: &str| reads(&before, n);
    all_runs(&mut body, &cx, &vec, &count, &mut |sums| {
        let k = helpers.iter().position(|h| *h == sums).unwrap_or_else(|| {
            helpers.push(sums);
            helpers.len() - 1
        });
        if k == 0 { base.clone() } else { format!("{base}_{}", k + 1) }
    });
    if helpers.is_empty() {
        return vec![];
    }
    // the locals the runs were made with
    let after = body.clone();
    for s in &mut body {
        if let S::Decl(d) = s {
            d.retain(|v| !uses_any(&before, &v.name) || uses_any(&after, &v.name));
        }
    }
    let mut text = format!("typedef struct {{\n    f32 x;\n    f32 y;\n    f32 z;\n}} {};\n\n", vec.base);
    for (k, sums) in helpers.iter().enumerate() {
        let name = if k == 0 { base.clone() } else { format!("{base}_{}", k + 1) };
        let v = &vec.base;
        text += &format!("static inline void {name}({v} *out, {v} *v, f32 *m) {{\n    f32 x = v->x;\n    f32 y = v->y;\n    f32 z = v->z;\n\n{sums}}}\n\n");
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut records = body.clone();
    frame_vectors(&mut records, &cx, &vec);
    for b in [records, body] {
        let made = rewritten(source, &cx.unit, &func, &b);
        let made: Text = made[..func.start].iter().copied().chain(text.chars()).chain(made[func.start..].iter().copied()).collect();
        if !out.iter().any(|x| x.1 == made) {
            out.push((cs(FAMILY), made));
        }
    }
    out
}

/// Whether anything names `n`, sets included.
fn uses_any(body: &[S], n: &str) -> bool {
    let mut any = false;
    each_expr(body, &mut |e| any |= matches!(e, E::Id(x) if x == n));
    any
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "row_products_helper.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = "typedef struct { void *a; void *b; } Row;\nextern Row rows[];\ns32 f(void *p, s32 i) {\n    f32 sp18[3];\n    void *t;\n    void *q;\n    f32 x;\n    f32 y;\n    f32 z;\n\n    if (p != NULL) {\n        t = rows[i].b;\n        x = *(f32 *) p;\n        y = *(f32 *) ((s8 *) p + 4);\n        q = t + 0x34;\n        z = *(f32 *) ((s8 *) p + 8);\n        sp18[0] = x * *(f32 *) ((s8 *) t + 0x34) + y * *(f32 *) ((s8 *) q + 4) + z * *(f32 *) ((s8 *) q + 8);\n        sp18[1] = (f32) (x * *(f32 *) ((s8 *) q + 0xC) + y * *(f32 *) ((s8 *) q + 0x10) + z * *(f32 *) ((s8 *) q + 0x14));\n        sp18[2] = x * *(f32 *) ((s8 *) q + 0x18) + y * *(f32 *) ((s8 *) q + 0x1C) + z * *(f32 *) ((s8 *) q + 0x20);\n        if (sp18[1] < -0.5f) {\n            return 1;\n        }\n    }\n    return 0;\n}\n";

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &[]).into_iter().map(|(_, t)| t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn sums_over_rows_become_one_inline_call() {
        let out = run(RUN);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("out->x = x * m[0] + y * m[1] + z * m[2]; out->y = x * m[3] + y * m[4] + z * m[5]; out->z = x * m[6] + y * m[7] + z * m[8]; }"), "{out:#?}");
        assert!(out[0].contains("if (p != NULL) { row_products(&sp18, (Vec_row_products *) p, (f32 *) "), "{out:#?}");
        assert!(out[0].contains("Vec_row_products sp18;") && out[0].contains("if (sp18.y < -0.5f)") && !out[0].contains("void *q;"), "{out:#?}");
        assert!(out[1].contains("f32 sp18[3];") && out[1].contains("row_products((Vec_row_products *) &sp18[0],"), "{out:#?}");
    }

    #[test]
    fn a_run_inside_a_test_comes_out_of_it() {
        let (head, rest) = RUN.split_once("    if (p != NULL) {\n").unwrap();
        let (steps, tail) = rest.split_once("        if (sp18[1] < -0.5f) {\n").unwrap();
        let steps = steps.replace(";\n", ",").replace("        ", " ");
        // of floats, `!(a >= b)` is true of a NaN where `a < b` is not, so only a `!` already there is taken off
        for (test, written) in [("sp18[1] >= -0.5f", "!(sp18.y >= -0.5f)"), ("!(sp18[1] < -0.5f)", "sp18.y < -0.5f")] {
            let src = format!("{head}    if (p != NULL && !({steps} {test})) {{\n{}", tail.replacen("        }\n", "", 1));
            let out = run(&src);
            assert!(out.iter().any(|t| t.contains("if (p != NULL) { row_products(&sp18,") && t.contains(&format!("if ({written}) {{ return 1; }} }}"))), "{src}\n{out:#?}");
        }
    }

    #[test]
    fn frame_words_columns_and_a_translation() {
        let words = RUN.replace("f32 sp18[3];", "f32 sp18;\n    f32 sp1C;\n    f32 sp20;").replace("sp18[0]", "sp18").replace("sp18[1]", "sp1C").replace("sp18[2]", "sp20");
        let out = run(&words);
        assert!(out[0].contains("row_products(&sp18,") && out[0].contains("if (sp18.y < -0.5f)") && !out[0].contains("sp1C"), "{out:#?}");
        let moved = RUN.replace("q + 8);\n", "q + 8) + *(f32 *) ((s8 *) q + 0x24);\n").replace("q + 0x14));", "q + 0x14) + *(f32 *) ((s8 *) q + 0x28));").replace("q + 0x20);", "q + 0x20) + *(f32 *) ((s8 *) q + 0x2C);");
        assert!(run(&moved)[0].contains("out->x = x * m[0] + y * m[1] + z * m[2] + m[9];"));
    }

    #[test]
    fn what_is_no_product_of_one_matrix_stays() {
        // a local the caller still reads keeps its load
        let live = RUN.replace("return 0;", "return x > 1.0f;");
        assert!(run(&live).iter().all(|t| t.contains("x = *(f32 *) p; row_products(")));
        // one element read twice, two matrices, a vector that is not three floats in a row
        assert!(run(&RUN.replace("q + 0x20)", "q + 0x1C)")).is_empty());
        assert!(run(&RUN.replace("z * *(f32 *) ((s8 *) q + 0x20)", "z * *(f32 *) ((s8 *) rows[0].b + 0x20)")).is_empty());
        assert!(run(&RUN.replace("z = *(f32 *) ((s8 *) p + 8)", "z = *(f32 *) ((s8 *) p + 0xC)")).is_empty());
    }
}
