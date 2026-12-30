//! Float arithmetic as it was written, from a draft that names each operation's register. For `typed_record_loops`.
//!
//! * [`unsigned_conversions`]: `if (K <= x) { v = (s32) (x - K) | 0x80000000; } else { v = (s32) x; }`, which is how MIPS
//!   turns a float into an unsigned word, is `v = (u32) x;`.
//! * [`formulas`]: `k = *(f32 *) 0x80100000; t = x * k; .. y = t + 1.0f;` is `y = x * *(f32 *) 0x80100000 + 1.0f;`: constants
//!   GCC moved out of the loop are where they are used, and so is each product read once.
//! * [`byte_params`]: a word parameter read as `arg2 & 0xFF`, or where a byte is stored, is a `u8` one.
use super::c_tree::*;
use super::loop_inductions::*;
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::BTreeMap;

fn set(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

fn times(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

/// What `cvt.u.s`, had MIPS one, would do. The limit is often a local the draft can't read: the shape says what it is.
pub fn unsigned_conversions(body: &mut Vec<S>, cx: &Cx) -> bool {
    let word = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && t.base == "s32";
    let big = |e: &E| matches!(e, E::Num(0x8000_0000 | -0x8000_0000, _));
    let over = |v: &E| match v {
        E::Bin("|", a, k) if big(k) => match &**a {
            E::Cast(t, x) if word(t) => match &**x {
                E::Bin("-", x, k) => Some(((**x).clone(), (**k).clone())),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    let mut any = false;
    let mut k = 0;
    while k < body.len() {
        bodies_mut(&mut body[k]).into_iter().for_each(|b| any |= unsigned_conversions(b, cx));
        let made = (|| {
            let S::If(c, a, b) = &body[k] else { return None };
            [(a, b, c.clone()), (b, a, opposite(c))].into_iter().find_map(|(high, low, c)| {
                let (at, (v, (x, limit))) = high.iter().enumerate().find_map(|(at, s)| set(s).and_then(|(v, e)| Some((at, (v, over(e)?)))))?;
                let c = match c {
                    E::Un("!", c) => opposite(&c),
                    c => c,
                };
                let tested = c == bin("<=", limit.clone(), x.clone()) || c == bin(">=", x.clone(), limit.clone());
                let from = low.iter().position(|s| set(s).map_or(false, |(n, e)| n == v && matches!(e, E::Cast(t, y) if word(t) && **y == x)))?;
                let rest = |b: &[S], at: usize| [&b[..at], &b[at + 1..]].concat();
                let others = rest(high, at);
                let float = cx.ty(&x).map_or(false, |t| t.is_float());
                // what else the arms do is the same in both, and neither changes nor reads what this one does
                let apart = others.iter().all(|s| set(s).map_or(false, |(n, e)| n != v && pure(e) && !uses(e, v) && !uses(&x, n) && !uses(&limit, n)));
                (tested && float && pure(&x) && pure(&limit) && others == rest(low, from) && apart).then(|| {
                    let mut out = vec![asg(id(v), cast(Ty::of("u32"), x))];
                    out.extend(others);
                    out
                })
            })
        })();
        if let Some(s) = made {
            let n = s.len();
            body.splice(k..k + 1, s);
            k += n - 1;
            any = true;
        }
        k += 1;
    }
    any
}

/// A float read at an address of the program's own data: `*(f32 *) 0x80100000`.
fn literal(e: &E) -> bool {
    let at = |p: &E| matches!(p, E::Num(..)) || matches!(p, E::Cast(t, n) if t.ptr == 1 && matches!(**n, E::Num(..)));
    match e {
        E::Num(..) | E::Flt(_) => true,
        E::Un("*", p) => at(p),
        _ => false,
    }
}

/// Nothing but arithmetic on locals and constants.
fn arithmetic(e: &E, cx: &Cx) -> bool {
    literal(e) || match e {
        E::Id(n) => cx.is_local(n),
        E::Bin("+" | "-" | "*" | "/", a, b) => arithmetic(a, cx) && arithmetic(b, cx),
        E::Un("-", a) => arithmetic(a, cx),
        E::Cast(t, a) => t.ptr == 0 && t.dims.is_empty() && arithmetic(a, cx),
        _ => false,
    }
}

/// Float locals set once, in place of their uses. Whether there was any.
pub fn formulas(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    fn go(b: &mut Vec<S>, whole: &[S], cx: &Cx, keep: &Names) -> bool {
        for k in 0..b.len() {
            if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, whole, cx, keep)) {
                return true;
            }
            let Some((n, v)) = set(&b[k]) else { continue };
            let float = |t: Option<Ty>| t.map_or(false, |t| t.is_float() && t.ptr == 0 && t.dims.is_empty());
            let (n, v) = (n.to_string(), v.clone());
            let ours = cx.is_local(&n) && !cx.func_params.contains(&n) && !keep.contains(&n) && float(cx.vars.get(&n).cloned());
            if !ours || !arithmetic(&v, cx) || cx.ty(&v) != cx.vars.get(&n).cloned() || uses(&v, &n) {
                continue;
            }
            let read = times(&b[k + 1..], &n);
            let (gone, _) = writes(&b[k + 1..]);
            let mut kept = !gone.contains(&n) && read > 0 && read + 1 == times(whole, &n);
            walk(&v, &mut |e| kept &= !matches!(e, E::Id(x) if gone.contains(x)));
            if !kept || read > 1 && !literal(&v) {
                continue;
            }
            b.remove(k);
            map_body(b, &mut |e| subst(e, &n, &v));
            return true;
        }
        false
    }
    let mut any = false;
    // (each pass takes one local away)
    for _ in 0..200 {
        let whole = body.clone();
        if !go(body, &whole, cx, keep) {
            break;
        }
        any = true;
    }
    if any {
        drop_dead(body, &cx.vars, keep);
        guards_in_loops(body, cx);
    }
    any
}

/// Whether only the low byte of `n` matters in `e`; `low`: whether only that of `e` does. Counts the masks.
fn low_byte(e: &E, n: &str, low: bool, cx: &Cx, masks: &mut usize) -> bool {
    let number = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && !t.is_float();
    let byte = |t: Option<Ty>| t.map_or(false, |t| number(&t) && cx.unit.size(&t) == Some(1));
    match e {
        E::Id(x) => x != n || low,
        E::Bin("&", a, k) if **a == id(n) && matches!(**k, E::Num(0xFF, _)) => {
            *masks += 1;
            true
        }
        E::Asg("=", a, v) => low_byte(a, n, false, cx, masks) && low_byte(v, n, byte(cx.ty(a)), cx, masks),
        E::Cast(t, x) => low_byte(x, n, number(t) && (low || cx.unit.size(t) == Some(1)), cx, masks),
        E::Bin("+" | "-" | "*" | "&" | "|" | "^", a, b) => low_byte(a, n, low, cx, masks) && low_byte(b, n, low, cx, masks),
        e => kids(e).into_iter().all(|k| low_byte(k, n, false, cx, masks)),
    }
}

/// The parameters GCC cuts to a byte where they are read. Returns the types they had.
pub fn byte_params(body: &mut Vec<S>, cx: &mut Cx, keep: &Names) -> BTreeMap<String, Ty> {
    let mut had = BTreeMap::new();
    let set = writes(body).0;
    for n in cx.func_params.clone() {
        let word = cx.vars.get(&n).map_or(false, |t| *t == Ty::of("s32") || *t == Ty::of("u32"));
        let (mut masks, mut good) = (0, word && !keep.contains(&n) && !set.contains(&n));
        each(body, &mut |s| own(s).into_iter().for_each(|e| good &= low_byte(e, &n, false, cx, &mut masks)));
        if !good || masks == 0 {
            continue;
        }
        fn whole(e: E, n: &str) -> E {
            match map_kids(e, &mut |k| whole(k, n)) {
                E::Bin("&", a, k) if *a == id(n) && matches!(*k, E::Num(0xFF, _)) => *a,
                e => e,
            }
        }
        map_body(body, &mut |e| whole(e, &n));
        had.extend(cx.vars.insert(n.clone(), Ty::of("u8")).map(|t| (n, t)));
    }
    had
}

#[cfg(test)]
mod tests {
    use crate::modules::typed_record_loops::variants;

    fn run(source: &str) -> Vec<String> {
        let cs = |s: &str| s.chars().collect::<Vec<char>>();
        variants(&cs(source), &cs("func_1"), &[], &[]).into_iter().map(|x| x.1.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    const FORM: &str = "f32 wave(f32);\nvoid func_1(void *arg0, f32 arg1, s32 arg2) {\n    f32 half;\n    f32 limit;\n    f32 scale;\n    f32 turn;\n    f32 level;\n    void *src;\n    void *dst;\n    s32 n;\n    s32 i;\n    s32 v;\n\n    src = *(void **) ((s8 *) arg0 + 8);\n    dst = *(void **) ((s8 *) arg0 + 0xC);\n    n = *(s32 *) ((s8 *) arg0 + 0x10);\n    half = 0.1f;\n    turn = arg1 * half;\n    i = 0;\n    if (n > 0) {\n        limit = 2147483600.0f;\n        scale = 0.7f;\n        do {\n            level = wave(*(f32 *) ((s8 *) src + 0) * scale + turn) * half + (f32) (arg2 & 0xFF);\n            if (limit <= level) {\n                v = (s32) (level - limit) | 0x80000000;\n            } else {\n                v = (s32) level;\n            }\n            *(s8 *) ((s8 *) dst + 2) = v;\n            *(s8 *) ((s8 *) dst + 3) = arg2 - *(s32 *) ((s8 *) src + 4);\n            i += 1;\n            src = (s8 *) src + 8;\n            dst = (s8 *) dst + 4;\n        } while (i < n);\n    }\n}\n";

    #[test]
    fn float_arithmetic_is_written_where_it_is_used() {
        let out = run(FORM);
        let line = "for (i = 0; i < n; i++, src++, dst++) { dst->unk2 = (s32) (u32) (wave(src->unk0 * 0.7f + arg1 * 0.1f) * 0.1f + (f32) arg2); dst->unk3 = arg2 - src->unk4; }";
        assert!(out.iter().any(|t| t.contains(line) && t.contains("f32 arg1, u8 arg2)")), "{out:#?}");
        // a parameter whose high bytes are stored is a word
        let word = FORM.replace("*(s8 *) ((s8 *) dst + 3)", "*(s32 *) ((s8 *) dst + 4)");
        let out = run(&word);
        assert!(!out.is_empty() && out.iter().all(|t| !t.contains("u8 arg2")), "{out:#?}");
        // a product set again in the loop stays in its local
        let again = FORM.replace("            i += 1;\n", "            turn = turn + 1.0f;\n            i += 1;\n");
        assert!(run(&again).iter().all(|t| !t.contains("+ arg1 * 0.1f")));
    }

    #[test]
    fn a_float_cut_to_an_unsigned_word_is_a_cast() {
        assert!(run(FORM).iter().all(|t| t.contains("(u32)") && !t.contains("0x80000000")));
        // arms the other way round are no conversion
        let turned = FORM.replace("limit <= level", "level <= limit");
        assert!(run(&turned).iter().all(|t| t.contains("0x80000000")));
    }
}
