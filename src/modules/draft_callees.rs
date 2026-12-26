//! Which call of the target each function a draft calls is, where the two have different names for it: a project renames its
//! functions, and a listing keeps the names it was split with. For `typed_draft`, `frame_homes_draft`, `typed_record_loops`.
use super::c_tree::*;
use std::collections::{BTreeMap, BTreeSet};

/// The address a splitter's name for a function carries: `sub_08001234`, `func_80001234`.
fn address(n: &str) -> Option<u32> {
    let h = ["sub_", "func_"].iter().find_map(|p| n.strip_prefix(p))?;
    (h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

/// What the target calls, in its order; None for a call through a register.
fn called(asm: &str) -> Vec<Option<String>> {
    asm.lines()
        .filter_map(|l| {
            let mut w = l.rsplit("*/").next().unwrap_or(l).split_whitespace();
            match (w.next()?, w.next()) {
                ("bl" | "jal", Some(n)) => Some(Some(n.to_string())),
                ("blx" | "jalr", Some(_)) => Some(None),
                _ => None,
            }
        })
        .collect()
}

/// The draft's calls in the order they run, and whether that order is sure where it matters.
struct Order<'a> {
    calls: Vec<Option<String>>,
    sure: bool,
    local: &'a dyn Fn(&str) -> bool,
    known: &'a dyn Fn(&str) -> bool,
}

impl Order<'_> {
    /// Parts that a compiler may lay out in another order: two of them with calls are fine only when all have known names.
    fn any_order(&mut self, parts: Vec<Box<dyn Fn(&mut Self) + '_>>) {
        let from = self.calls.len();
        let mut with = 0;
        for p in &parts {
            let n = self.calls.len();
            p(self);
            with += (self.calls.len() > n) as usize;
        }
        let known = self.calls[from..].iter().all(|c| c.as_ref().map_or(false, |n| (self.known)(n)));
        self.sure &= with < 2 || known;
    }

    fn expr(&mut self, e: &E) {
        match e {
            E::Bin("&&" | "||", a, b) | E::Comma(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            E::Tern(a, b, c) => {
                self.expr(a);
                self.any_order(vec![Box::new(|o| o.expr(b)), Box::new(|o| o.expr(c))]);
            }
            e => {
                self.any_order(kids(e).into_iter().map(|k| Box::new(move |o: &mut Self| o.expr(k)) as Box<dyn Fn(&mut Self)>).collect());
                if let E::Call(f, _) = e {
                    self.calls.push(if let E::Id(n) = &**f { Some(n.clone()).filter(|n| !(self.local)(n)) } else { None });
                }
            }
        }
    }

    fn body(&mut self, b: &[S]) {
        for s in b {
            match s {
                S::If(c, x, y) => {
                    self.expr(c);
                    self.any_order(vec![Box::new(|o| o.body(x)), Box::new(|o| o.body(y))]);
                }
                S::While(c, x) => self.any_order(vec![Box::new(|o| o.expr(c)), Box::new(|o| o.body(x))]),
                S::For(a, c, n, x) => {
                    a.iter().for_each(|e| self.expr(e));
                    self.any_order(vec![Box::new(|o| c.iter().for_each(|e| o.expr(e))), Box::new(|o| o.body(x)), Box::new(|o| n.iter().for_each(|e| o.expr(e)))]);
                }
                S::Loop(x) => {
                    // `while (c)` is this with its exit first, and a compiler may put that last
                    let exit = |s: &S| matches!(s, S::If(_, a, b) if [a, b].iter().any(|v| matches!(v.last(), Some(S::Break | S::Goto(_) | S::Return(_)))));
                    let (test, rest) = x.split_at(x.iter().position(exit).map_or(0, |k| k + 1));
                    self.any_order(vec![Box::new(|o| o.body(test)), Box::new(|o| o.body(rest))]);
                }
                S::Do(x, c) => {
                    self.body(x);
                    self.expr(c);
                }
                S::Switch(e, x) => {
                    self.expr(e);
                    let arms = x.split(|s| matches!(s, S::Case(_) | S::Default));
                    self.any_order(arms.map(|a| Box::new(move |o: &mut Self| o.body(a)) as Box<dyn Fn(&mut Self)>).collect());
                }
                s => {
                    own(s).into_iter().for_each(|e| self.expr(e));
                    bodies(s).into_iter().for_each(|b| self.body(b));
                }
            }
        }
    }
}

/// The target's name for each function the draft calls: the same name, else the one with the address the draft's name carries,
/// else the call at the same place. That last needs as many calls in both, every known call where the target has it, and one
/// name for one name throughout. A function that is in doubt is left out.
pub fn listed(body: &[S], local: &dyn Fn(&str) -> bool, asm: &str) -> BTreeMap<String, String> {
    let target = called(asm);
    let names: BTreeSet<&String> = target.iter().flatten().collect();
    let find = |n: &str| -> Option<String> {
        if let Some(n) = names.iter().find(|x| **x == n) {
            return Some(n.to_string());
        }
        let at = address(n)?;
        let mut same = names.iter().filter(|x| address(x) == Some(at));
        same.next().filter(|_| same.next().is_none()).map(|x| x.to_string())
    };
    let known = |n: &str| find(n).is_some();
    let mut order = Order { calls: vec![], sure: true, local, known: &known };
    order.body(body);
    let (calls, sure) = (order.calls, order.sure);
    let mut out: BTreeMap<String, String> = calls.iter().flatten().filter_map(|n| Some((n.clone(), find(n)?))).collect();
    if !sure || calls.len() != target.len() {
        return out;
    }
    let taken: BTreeSet<String> = out.values().cloned().collect();
    let (mut new, mut back, mut unnamed): (BTreeMap<&String, &String>, BTreeMap<&String, &String>, BTreeSet<&String>) = Default::default();
    for (c, t) in calls.iter().zip(&target) {
        let fits = match (c, t) {
            (Some(c), Some(t)) if out.contains_key(c) => out[c] == *t,
            (_, Some(t)) if taken.contains(t) => false,
            (Some(c), Some(t)) => (address(c).is_none() || address(t).is_none()) && *new.entry(c).or_insert(t) == t && *back.entry(t).or_insert(c) == c,
            (None, t) => {
                // through a pointer, which may be a call of a helper in the target
                unnamed.extend(t);
                true
            }
            (Some(_), None) => false,
        };
        if !fits {
            return out;
        }
    }
    if back.keys().any(|t| unnamed.contains(*t)) {
        return out;
    }
    let new: Vec<(String, String)> = new.into_iter().map(|(c, t)| (c.clone(), t.clone())).collect();
    out.extend(new);
    out
}

#[cfg(test)]
mod tests {
    use super::super::draft_frame::moved_arguments;
    use super::super::draft_tree::{load, Draft};
    use super::*;

    const HEAD: &str = "typedef int s32; typedef unsigned char u8;\n";

    fn draft(body: &str) -> Draft {
        let c: Vec<char> = format!("void f(s32 a, s32 b, void (*go)(s32)) {{\n    s32 t;\n{body}}}\n").chars().collect();
        load(&c, &HEAD.chars().collect::<Vec<_>>(), "f").unwrap()
    }

    fn pairs(body: &str, asm: &str) -> String {
        let d = draft(body);
        listed(&d.body, &|n| d.cx.is_local(n), asm).iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn by_name_and_by_the_address_in_the_name() {
        assert_eq!(pairs("    feed(a);\n    feed(b);\n    sub_08001234(a);\n", "    bl feed\n    bl func_08001234\n"), "feed=feed sub_08001234=func_08001234");
        // other addresses are other functions
        assert_eq!(pairs("    sub_08001234(a);\n", "    bl sub_08001238\n"), "");
    }

    #[test]
    fn by_the_place_among_the_other_calls() {
        let asm = "    bl sub_08001000\n    bl drop\n    bl sub_08002000\n    bl sub_08003000\n";
        assert_eq!(pairs("    t = feed(a);\n    drop(t);\n    wash(t);\n    if (b) {\n        go(b);\n    }\n", asm), "drop=drop feed=sub_08001000 wash=sub_08002000");
        // what is called in an argument runs first
        assert_eq!(pairs("    wash(feed(a));\n", "    jal func_80001000\n     nop\n    jal func_80002000\n"), "feed=func_80001000 wash=func_80002000");
    }

    #[test]
    fn nothing_where_the_place_is_in_doubt() {
        let asm = "    bl sub_08001000\n    bl drop\n    bl sub_08002000\n";
        // a call more, a call less, the known one elsewhere
        assert_eq!(pairs("    feed(a);\n    drop(a);\n    wash(a);\n    wash(b);\n", asm), "drop=drop");
        assert_eq!(pairs("    feed(a);\n    drop(a);\n", asm), "drop=drop");
        assert_eq!(pairs("    drop(a);\n    feed(a);\n    wash(a);\n", asm), "drop=drop");
        // one name for two, two for one
        assert_eq!(pairs("    feed(a);\n    drop(a);\n    feed(b);\n", asm), "drop=drop");
        assert_eq!(pairs("    feed(a);\n    drop(a);\n    wash(b);\n", "    bl sub_08001000\n    bl drop\n    bl sub_08001000\n"), "drop=drop");
        // two arms, two operands, a loop's test and its body
        let two = "    bl sub_08001000\n    bl sub_08002000\n";
        assert_eq!(pairs("    if (a) {\n        feed(a);\n    } else {\n        wash(a);\n    }\n", two), "");
        assert_eq!(pairs("    t = feed(a) + wash(a);\n", two), "");
        assert_eq!(pairs("    while (feed(a)) {\n        wash(a);\n    }\n", two), "");
        // a call through a pointer can't be the function that has a name elsewhere
        assert_eq!(pairs("    feed(a);\n    go(a);\n", "    bl sub_08001000\n    bl sub_08001000\n"), "");
    }

    #[test]
    fn an_argument_too_many_for_a_renamed_function() {
        let left = |body: &str, asm: &str| {
            let mut d = draft(body);
            moved_arguments(&mut d, asm)
        };
        let body = "    s32 temp_r5;\n    temp_r5 = b;\n    feed(a, temp_r5);\n    drop(a);\n";
        let asm = "    adds r0, r5, #0\n    bl sub_08001000\n    bl drop\n";
        assert_eq!(left(body, asm), ["feed"]);
        assert_eq!(left(&body.replace("feed", "sub_08001000"), asm), ["sub_08001000"]);
        // one call more in the target, and it could be either
        assert!(left(body, &format!("{asm}    bl sub_08002000\n")).is_empty());
    }
}
