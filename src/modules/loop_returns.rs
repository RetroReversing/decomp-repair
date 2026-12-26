//! The ways out of a function that m2c wrote as one: `if (ok) { ... } return v;` around everything as early returns, a
//! loop's end as its count, and what follows a search loop in the loop where it is found. For `typed_record_loops`.
//!
//! ```c
//! v = 0; if (f() == 0) { ...                      if (f() != 0) { return 0; } ...
//!     while (1) { ... v = 0; if (g()) { break; }  for (i = 0; i < 8; i++) { ... if (g()) { return 0; } }
//!         if (i + 1 >= 8) { TAIL; break; } i++; } ->  TAIL
//! } return v;                                      return 0;
//! ```
use super::c_tree::*;
use super::loop_inductions::{has_continue, step_of};
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::BTreeSet;

struct Early<'a> {
    cx: &'a Cx,
    /// The local the function returns; `None` in a function that returns nothing.
    value: Option<String>,
}

/// Rewrites the structured body (no labels left). False when that changes nothing.
pub fn leave_early(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let (mut looped, mut plain) = (false, true);
    each(body, &mut |s| {
        looped |= matches!(s, S::Loop(_));
        plain &= !matches!(s, S::Goto(_) | S::Label(_) | S::While(..) | S::Do(..) | S::For(..) | S::Decl(_));
    });
    if !looped || !plain {
        return false;
    }
    let value = match body.last() {
        Some(S::Return(Some(E::Id(n)))) if cx.is_local(n) && !keep.contains(n) => Some(n.clone()),
        Some(S::Return(Some(_))) => return false,
        Some(S::Return(None)) => None,
        _ if ends(body) => return false,
        _ => None,
    };
    let before = body.clone();
    let e = Early { cx, value };
    let mut list = body.clone();
    if matches!(list.last(), Some(S::Return(_))) {
        list.pop();
    }
    let mut new = e.finish(list, None);
    if new.last() == Some(&S::Return(None)) {
        new.pop();
    }
    if before.last() == Some(&S::Return(None)) {
        new.push(S::Return(None));
    }
    let changed = new != before;
    *body = new;
    changed
}

impl Early<'_> {
    fn ret(&self, known: &Option<E>) -> S {
        S::Return(self.value.as_ref().map(|v| known.clone().unwrap_or_else(|| id(v))))
    }

    fn is_value(&self, e: &E) -> bool {
        matches!((e, &self.value), (E::Id(n), Some(v)) if n == v)
    }

    /// What the returned local holds after `s`, given what it held before.
    fn after(&self, s: &S, known: Option<E>) -> Option<E> {
        if let S::Expr(E::Asg("=", a, v)) = s {
            if self.is_value(a) {
                return matches!(**v, E::Num(..)).then(|| (**v).clone());
            }
        }
        match &self.value {
            Some(v) if writes(std::slice::from_ref(s)).0.contains(v) => None,
            _ => known,
        }
    }

    /// `list` and the function's return after it, every path ending in a `return` of its own.
    fn finish(&self, list: Vec<S>, mut known: Option<E>) -> Vec<S> {
        let mut out: Vec<S> = vec![];
        let n = list.len();
        for k in 0..n {
            let last = k + 1 == n;
            match &list[k] {
                S::Return(e) => {
                    let own = e.as_ref().map_or(true, |e| self.is_value(e));
                    out.push(if own { self.ret(&known) } else { S::Return(e.clone()) });
                    return out;
                }
                S::If(c, a, b) if last && pure(c) | self.value.as_ref().map_or(true, |v| !writes(&[S::Expr(c.clone())]).0.contains(v)) => {
                    let (mut a, mut b) = (self.finish(a.clone(), known.clone()), self.finish(b.clone(), known));
                    if self.value.is_none() {
                        for x in [&mut a, &mut b] {
                            if x.last() == Some(&S::Return(None)) {
                                x.pop();
                            }
                        }
                        out.push(S::If(c.clone(), a, b));
                        out.push(S::Return(None));
                    } else if a.len() > 2 && b.len() <= 2 {
                        out.push(S::If(not(c), b, vec![]));
                        out.extend(a);
                    } else {
                        out.push(S::If(c.clone(), a, vec![]));
                        out.extend(b);
                    }
                    return out;
                }
                S::Switch(x, arms) if last => {
                    if let Some(arms) = self.arms(arms, &known) {
                        out.push(S::Switch(x.clone(), arms));
                        out.push(self.ret(&known));
                        return out;
                    }
                }
                S::Loop(b) => {
                    if let Some((b, tail)) = self.search(b, &list[k + 1..]).or_else(|| last.then(|| self.last_loop(b, &known)).flatten()) {
                        out.push(S::Loop(b));
                        out.extend(tail);
                        return out;
                    }
                }
                _ => {}
            }
            known = self.after(&list[k], known);
            out.push(list[k].clone());
        }
        if !ends(&out) {
            out.push(self.ret(&known));
        }
        out
    }

    /// The arms of a switch nothing follows. `None` when one falls into the next.
    fn arms(&self, arms: &[S], known: &Option<E>) -> Option<Vec<S>> {
        let mut out = vec![];
        let mut k = 0;
        while k < arms.len() {
            let head = arms[k..].iter().take_while(|s| matches!(s, S::Case(_) | S::Default)).count();
            let next = (k + head..arms.len()).find(|&j| matches!(arms[j], S::Case(_) | S::Default)).unwrap_or(arms.len());
            let arm = &arms[k + head..next];
            if head == 0 || !ends(arm) && next < arms.len() {
                return None;
            }
            out.extend(arms[k..k + head].iter().cloned());
            let whole = arm.last() == Some(&S::Break);
            let arm = &arm[..arm.len() - usize::from(whole)];
            if breaks(arm) {
                return None;
            }
            let mut made = self.finish(arm.to_vec(), known.clone());
            if made.last() == Some(&S::Return(None)) {
                made.pop();
                made.push(S::Break);
            }
            out.extend(made);
            k = next;
        }
        Some(out)
    }

    /// `while (1) { if (found) { break; } if (i + 1 >= n) { return; } i++; } REST`: REST is the found arm.
    fn search(&self, b: &[S], rest: &[S]) -> Option<(Vec<S>, Vec<S>)> {
        if rest.is_empty() || count_breaks(b) != 1 {
            return None;
        }
        let at = b.iter().position(|s| matches!(s, S::If(_, a, e) if *a == [S::Break] && e.is_empty()))?;
        let mut b = b.to_vec();
        if let S::If(_, a, _) = &mut b[at] {
            *a = self.finish(rest.to_vec(), None);
        }
        self.around(&mut b, None);
        self.counted(&b)
    }

    /// A loop the function ends with: each `break` is a return, and the one at the end of the count follows the loop.
    fn last_loop(&self, b: &[S], known: &Option<E>) -> Option<(Vec<S>, Vec<S>)> {
        let mut b = b.to_vec();
        let known = known.clone().filter(|_| self.value.as_ref().map_or(true, |v| !writes(&b).0.contains(v)));
        self.around(&mut b, known);
        self.counted(&b)
    }

    /// The returns in place of this loop's `break`s.
    fn around(&self, b: &mut Vec<S>, mut known: Option<E>) {
        let first = known.clone();
        for k in 0..b.len() {
            match &mut b[k] {
                S::Break => {
                    b.truncate(k);
                    *b = self.finish(std::mem::take(b), first);
                    return;
                }
                S::If(_, x, y) => {
                    self.around(x, known.clone());
                    self.around(y, known.clone());
                }
                S::Block(x) => self.around(x, known.clone()),
                _ => {}
            }
            known = self.after(&b[k], known);
        }
    }

    /// `if (i + 1 >= n) { TAIL } i += 1;` at the end of a loop with no other way on, as `i += 1; if (i >= n) { break; }`
    /// and TAIL after the loop.
    fn counted(&self, b: &[S]) -> Option<(Vec<S>, Vec<S>)> {
        let n = b.len();
        if n < 3 || has_continue(b) || count_breaks(b) != 0 {
            return None;
        }
        let (test, step, before) = match step_of(&b[n - 1], self.cx) {
            Some(s) => (&b[n - 2], s, true),
            None => (&b[n - 1], step_of(&b[n - 2], self.cx)?, false),
        };
        let step_at = if before { n - 1 } else { n - 2 };
        let (S::If(c, tail, other), (i, by)) = (test, step) else { return None };
        if !other.is_empty() || !ends(tail) || self.cx.vars.get(&i).map_or(true, |t| t.ptr > 0) {
            return None;
        }
        let mut counts = false;
        each_expr(tail, &mut |e| counts |= *e == id(&i));
        let E::Bin(op @ ("<" | ">=" | ">" | "<=" | "==" | "!="), x, bound) = c else { return None };
        if counts || uses(bound, &i) || !pure(bound) {
            return None;
        }
        if self.cx.lin(x) != (Lin { t: vec![(id(&i), 1)], c: if before { by } else { 0 } }) {
            return None;
        }
        let mut out = b[..n - 2].to_vec();
        out.push(b[step_at].clone());
        out.push(S::If(bin(op, id(&i), (**bound).clone()), vec![S::Break], vec![]));
        Some((out, tail.clone()))
    }
}

/// `G = &t[i]; t[i].m = 1;` as `G = &t[i]; G->m = 1;`: m2c names the pointer once (`temp = ..; G = temp; temp->m = 1;`),
/// GCC 2.7.2 reads the stored global from the register just the same, and keeps the sum where `t[i].m` is one address.
pub fn through_stored(body: &mut Vec<S>, cx: &Cx) -> bool {
    fn swap(e: E, g: &str, from: &Lin, cx: &Cx, any: &mut bool) -> E {
        if matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..)) {
            if let Some((at, ty)) = cx.address(&e) {
                let off = at.add(from, -1);
                if off.t.is_empty() && ty.dims.is_empty() {
                    *any = true;
                    return un("*", cast(ty.pointer(), bin("+", cast(Ty::to("u8"), id(g)), num(off.c))));
                }
            }
        }
        map_kids(e, &mut |k| swap(k, g, from, cx, any))
    }
    let mut any = false;
    for k in 0..body.len() {
        for b in bodies_mut(&mut body[k]) {
            any |= through_stored(b, cx);
        }
        let S::Expr(E::Asg("=", g, v)) = &body[k] else { continue };
        let E::Id(g) = &**g else { continue };
        let from = cx.lin(v);
        if cx.is_local(g) || cx.name_type(g).map_or(true, |t| t.ptr == 0 || !t.dims.is_empty()) || from.t.len() < 2 && !cx.loads(v) || uses(v, g) {
            continue;
        }
        let g = g.clone();
        for s in &mut body[k + 1..] {
            let S::Expr(e @ E::Asg(..)) = s else { break };
            let mut stop = false;
            walk(e, &mut |x| stop |= matches!(x, E::Call(..)));
            if stop || writes(&[S::Expr(e.clone())]).0.contains(&g) {
                break;
            }
            *e = swap(e.clone(), &g, &from, cx, &mut any);
        }
    }
    any
}

/// `if (x >= 2) { if (x < 4) { A } } else { B }` on an unsigned value as `switch (x) { case 0: case 1: B case 2: case 3: A }`:
/// GCC tests a run of cases with one arm by its ends.
pub fn range_switches(body: &mut Vec<S>, cx: &Cx) -> usize {
    let mut n = 0;
    for s in body.iter_mut() {
        if let Some(new) = range_switch(s, cx) {
            *s = new;
            n += 1;
        }
        for b in bodies_mut(s) {
            n += range_switches(b, cx);
        }
    }
    n
}

/// A test of an unsigned value against a small constant, as "below k" or its opposite.
fn below<'a>(c: &'a E, cx: &Cx) -> Option<(&'a E, i64, bool)> {
    let E::Bin(op @ ("<" | ">=" | ">" | "<="), x, k) = c else { return None };
    let E::Num(k, suffix) = &**k else { return None };
    let unsigned = suffix.contains(['u', 'U']) || cx.ty(x).map_or(false, |t| t.ptr == 0 && t.base == "u32");
    if !unsigned || !pure(x) || matches!(**x, E::Num(..)) || cx.ty(x).map_or(true, |t| t.is_float()) {
        return None;
    }
    Some(match *op {
        "<" => (x, *k, true),
        ">=" => (x, *k, false),
        "<=" => (x, k + 1, true),
        _ => (x, k + 1, false),
    })
}

fn range_switch(s: &S, cx: &Cx) -> Option<S> {
    const MOST: i64 = 8;
    let S::If(c, ..) = s else { return None };
    let (x, ..) = below(c, cx)?;
    fn ends_of(s: &[S], x: &E, cx: &Cx, out: &mut BTreeSet<i64>) {
        if let [S::If(c, a, b)] = s {
            if let Some((_, k, _)) = below(c, cx).filter(|t| t.0 == x) {
                out.insert(k);
                ends_of(a, x, cx, out);
                ends_of(b, x, cx, out);
            }
        }
    }
    fn leaf<'a>(s: &'a [S], x: &E, cx: &Cx, v: i64) -> &'a [S] {
        if let [S::If(c, a, b)] = s {
            if let Some((_, k, under)) = below(c, cx).filter(|t| t.0 == x) {
                return leaf(if (v < k) == under { a } else { b }, x, cx, v);
            }
        }
        s
    }
    let whole = std::slice::from_ref(s);
    let mut at = BTreeSet::new();
    ends_of(whole, x, cx, &mut at);
    let top = *at.last()?;
    if at.len() < 2 || top > MOST || *at.first()? < 1 {
        return None;
    }
    let other = leaf(whole, x, cx, top);
    let mut cases: Vec<(Vec<i64>, &[S])> = vec![];
    for v in 0..top {
        let to = leaf(whole, x, cx, v);
        if to == other {
            continue;
        }
        match cases.iter_mut().find(|c| c.1 == to) {
            Some(c) => c.0.push(v),
            None => cases.push((vec![v], to)),
        }
    }
    let plain = |b: &[S]| {
        let mut y = !breaks(b);
        each(b, &mut |s| y &= !matches!(s, S::Label(_) | S::Decl(_)));
        y
    };
    if cases.len() < 2 || !cases.iter().all(|c| plain(c.1)) || !plain(other) {
        return None;
    }
    if !other.is_empty() {
        cases.push((vec![], other));
    }
    let mut out = vec![];
    for (k, b) in cases {
        out.extend(k.iter().map(|k| S::Case(num(*k))));
        if k.is_empty() {
            out.push(S::Default);
        }
        out.extend(b.iter().cloned());
        if !ends(b) {
            out.push(S::Break);
        }
    }
    Some(S::Switch(x.clone(), out))
}

#[cfg(test)]
mod tests {
    use crate::modules::typed_record_loops::variants;

    fn run(source: &str, asm: &str) -> Vec<String> {
        let cs = |s: &str| s.chars().collect::<Vec<char>>();
        variants(&cs(source), &cs("func_1"), &[], &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    /// `if (ok) { .. while (1) { .. if (count done) { TAIL; break; } i++; } } return v;`: returns where the guards fail,
    /// the tail after a counted loop. `v = 0` read by the last return stays there, `0x30 / 4` is a step of 0x30 bytes, a
    /// `u16` counter the target never cuts is a word, and so is what it stores through `char` arrays.
    #[test]
    fn guards_return_and_the_tail_follows_the_loop() {
        let made = run(r#"extern char D_80200000[];
extern char D_80200004[];
extern char D_80200008[];
s32 func_2(void);
void func_3(s32);
s32 func_1(s32 arg0) {
    s32 *var_s0;
    s32 temp_s1;
    s32 var_v0;
    u16 var_s1;
    u32 var_s2;

    var_s1 = 0;
    do {
        temp_s1 = var_s1 * 0x30;
        *(D_80200008 + temp_s1) = (s32) var_s1;
        var_s1 += 1;
    } while (var_s1 < 8U);
    if (func_2() != 0) {
        var_v0 = 0;
    } else {
        func_3(arg0);
        var_v0 = 0;
        if (func_2() == 0) {
            var_s2 = 0;
            var_s0 = (s32 *) D_80200004;
loop_4:
            *var_s0 = var_s2;
            var_v0 = 0;
            if (func_2() == 0) {
                func_3(1);
                var_s2 += 1;
                var_s0 += 0x30 / 4;
                if (var_s2 >= 8U) {
                    func_3(2);
                    var_v0 = 1;
                } else {
                    goto loop_4;
                }
            }
        }
    }
    return var_v0;
}
"#, "sw $s1, %lo(D_80200008)($at)
sw $s2, %lo(D_80200004)($at)
addiu $s1, $s1, 0x1
addiu $s0, $s0, 0x30
sltiu $v0, $s1, 0x8
");
        let one = made.iter().find(|t| t.contains("return 1;")).unwrap_or_else(|| panic!("{made:?}"));
        for part in ["if (func_2() != 0) {\n        return 0;\n    }\n    func_3(arg0);", "        if (func_2() != 0) {\n            return 0;\n        }\n        func_3(1);\n    }\n    func_3(2);\n    return 1;\n}", "s32 unk0;\n    s32 unk4;\n    u8 pad8[0x28];"] {
            assert!(one.contains(part), "{part}: {one}");
        }
        for part in ["while", "u16", "goto", "var_v0"] {
            assert!(!one.contains(part), "{part}: {one}");
        }
    }

    /// A search loop's rest stands where the element is found, the pointer just stored in a global is read from there,
    /// and two ranges of an unsigned value are a switch.
    #[test]
    fn a_search_loop_holds_what_follows_it() {
        let made = run(r#"typedef struct { s16 unk0; s16 unk2; s32 unk4; } Item;
extern Item D_80200000[];
extern s32 *D_80200100;
extern s32 D_80200104;
extern s32 D_80200108;
void func_3(s32);
void func_1(s32 arg0) {
    s32 *temp_v0;
    s32 *var_v0;
    u32 var_a1;

    if ((u32) D_80200104 >= 2U) {
        if ((u32) D_80200104 < 4U) {
            func_3(3);
        }
    } else {
        var_a1 = 0;
        var_v0 = (s32 *) D_80200000;
loop_5:
        if (*(s16 *) ((s8 *) var_v0 + 2) != arg0) {
            var_a1 += 1;
            var_v0 = (s32 *) ((s8 *) var_v0 + 8);
            if (var_a1 >= 0xDU) {
                return;
            }
            goto loop_5;
        }
        temp_v0 = (s32 *) ((s8 *) D_80200000 + var_a1 * 8);
        D_80200100 = temp_v0;
        *(s32 *) ((s8 *) temp_v0 + 4) = 1;
        D_80200108 = 1;
    }
}
"#, "sltiu $v0, $a1, 0xD\n");
        let one = made.iter().find(|t| t.contains("case 3:") && t.contains("0xDU; var_a1++) {")).unwrap_or_else(|| panic!("{made:?}"));
        for part in ["case 0:\n    case 1:\n", "].unk2 == arg0) {\n", "D_80200108 = 1;\n                return;\n            }\n        }\n        break;\n"] {
            assert!(one.contains(part), "{part}: {one}");
        }
        assert!(!one.contains("goto") && !one.contains("].unk4 = 1;"), "{one}");
    }

    /// `*(M2C_UNK *) ((s8 *) &D_80200004 + off)` has the width of the target's load.
    #[test]
    fn a_symbol_behind_a_cast_has_the_targets_width() {
        let made = run(r#"typedef s32 M2C_UNK;
extern M2C_UNK D_80200000;
extern M2C_UNK D_80200004;
extern s32 D_80200100;
void func_1(s32 arg0) {
    s32 var_a1;
    s32 var_v1;

    var_a1 = 0;
    var_v1 = 0;
loop_1:
    if (*((M2C_UNK *)((s8 *)&D_80200004 + var_v1)) == arg0) {
        *((M2C_UNK *)((s8 *)&D_80200000 + var_v1)) = 1;
    }
    var_a1 += 1;
    var_v1 += 0x48;
    if (var_a1 < 0xD) {
        goto loop_1;
    }
}
"#, "lh $v0, %lo(D_80200004)($v0)\nsw $v0, %lo(D_80200000)($at)\n");
        assert!(made.iter().any(|t| t.contains("s16 unk4;") && t.contains("].unk4 == arg0")), "{made:?}");
    }

    /// A counter cut to a halfword in the target stays one.
    #[test]
    fn a_cut_counter_stays_a_halfword() {
        let source = r#"extern s32 D_80200000[];
void func_1(void) {
    u16 var_v0;

    var_v0 = 0;
    do {
        D_80200000[var_v0] = 1;
        var_v0 += 1;
    } while (var_v0 < 8U);
}
"#;
        let made = run(source, "addiu $v0, $v0, 0x1\nandi $v1, $v0, 0xFFFF\n");
        assert!(made.iter().all(|t| t.contains("u16 var_v0;")), "{made:?}");
    }
}
