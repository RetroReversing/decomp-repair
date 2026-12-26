//! guarded_search_miss_label: a guarded search loop whose misses all go to one block, as the `for` it was, with the block's label
//! inside the `if` behind it:
//!
//! ```c
//! if (n > 0) {                                   for (i = 0; i < n; i++) {
//!     i = 0;                                         if (c < t[i].first) { goto miss; }
//!     do {                                           if (t[i].last >= c) { break; }
//!         if (c < t[i].first) { goto miss; }     }
//!         if (t[i].last >= c) { break; }         if (i >= n) {
//!         i++;                                   miss:
//!     } while (i < n);                               i = 0;
//!     if (!(i < n)) {                     ->     retry:
//!     miss:                                          c = 22;
//!         i = 0;                                 }
//!         c = 22;                                g = &t[i].g[c];
//!     }                                          if (g->h == 0) {
//!     g = &t[i].g[c];                                i = 0;
//!     if (g->h != 0) { draw(g); continue; }          goto retry;
//!     goto miss;                                 }
//! }                                              draw(g);
//! goto miss;
//! ```
//!
//! The guard is the loop's own entry test: its false way goes to the block the loop falls out to. GCC copies the test in front
//! of the loop and jumps there, and m2c, for whom that is a jump into the middle of the other arm, keeps a `goto` for each way.
//! The last test's miss skips the block's first statement in the target when its delay slot repeats it: a second label under
//! that statement, offered beside a jump to the first.
//!
//! KMC GCC 2.7.2 `-O2`, a text drawer: 2312 -> 2107. A rule can't: where each way of the `if`s goes decides it, over bodies of
//! any length.
use super::c_tree::{asg, bin, bodies, bodies_mut, each, id, not, num, read, rewritten, E, S};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_search_miss_label";

type Text = Vec<char>;

/// Whether control never falls out of the end of `code`.
fn leaves(code: &[S]) -> bool {
    match code.last() {
        Some(S::Goto(_) | S::Continue | S::Break | S::Return(_)) => true,
        Some(S::If(_, a, b)) => leaves(a) && leaves(b),
        _ => false,
    }
}

fn is_num(e: &E, v: i64) -> bool {
    matches!(e, E::Num(n, _) if *n == v)
}

/// `i` of a statement that steps it by one.
fn stepped(s: &S) -> Option<&str> {
    let name = |e: &E| if let E::Id(n) = e { Some(n.clone()) } else { None };
    let S::Expr(e) = s else { return None };
    let (target, one) = match e {
        E::Post("++", x) | E::Un("++", x) => (&**x, true),
        E::Asg("+=", x, k) => (&**x, is_num(k, 1)),
        E::Asg("=", x, sum) => (&**x, matches!(&**sum, E::Bin("+", a, k) if a == x && is_num(k, 1))),
        _ => return None,
    };
    name(target)?;
    match target {
        E::Id(n) if one => Some(n),
        _ => None,
    }
}

/// The loop `do { ..; i++; } while (i < n);` behind `i = 0;`: its counter, bound and body without the step.
fn counted(start: &S, lp: &S) -> Option<(String, E, Vec<S>)> {
    let S::Do(body, E::Bin("<", i, n)) = lp else { return None };
    let (E::Id(i), S::Expr(E::Asg("=", first, zero))) = (&**i, start) else { return None };
    let (step, body) = body.split_last()?;
    if stepped(step)? != i || !matches!(&**first, E::Id(x) if x == i) || !is_num(zero, 0) {
        return None;
    }
    // a `continue` of the do loop passes the step by
    let mut skips = false;
    each(body, &mut |s| skips |= *s == S::Continue);
    (!skips).then(|| (i.clone(), (**n).clone(), body.to_vec()))
}

/// `list` with the guarded search at `at` written as a `for`; `retry` is the second label to use, if any.
fn opened(list: &[S], at: usize, retry: Option<&str>) -> Option<Vec<S>> {
    let S::If(E::Bin(">", bound, zero), inside, none) = &list[at] else { return None };
    let [start, lp, S::If(missed, block, no), rest @ ..] = &inside[..] else { return None };
    let (Some(S::Goto(miss)), true) = (list.get(at + 1), at + 2 == list.len()) else { return None };
    let (i, n, body) = counted(start, lp)?;
    let again = bin("<", id(&i), n.clone());
    let fell = matches!(missed, E::Un("!", t) if **t == again) || matches!(missed, E::Bin(">=", a, b) if **a == id(&i) && **b == n);
    if !none.is_empty() || !no.is_empty() || **bound != n || !is_num(zero, 0) || !fell || block.first() != Some(&S::Label(miss.clone())) || !leaves(rest) {
        return None;
    }
    let mut block = block.clone();
    let mut tail = rest.to_vec();
    // `if (found) { ..; continue; } goto miss;` at the end of the pass: the miss first
    if tail.last() == Some(&S::Goto(miss.clone())) {
        if let Some(S::If(found, a, b)) = tail.iter().rev().nth(1).cloned() {
            if b.is_empty() && a.last() == Some(&S::Continue) {
                let mut back = vec![S::Goto(miss.clone())];
                if let (Some(label), Some(first @ S::Expr(E::Asg(..)))) = (retry, block.get(1).cloned()) {
                    if block.len() < 3 {
                        return None;
                    }
                    block.insert(2, S::Label(label.to_string()));
                    back = vec![first, S::Goto(label.to_string())];
                }
                tail.truncate(tail.len() - 2);
                tail.push(S::If(not(&found), back, vec![]));
                tail.extend_from_slice(&a[..a.len() - 1]);
            }
        }
    }
    if retry.is_some() && block.len() == inside_len(&inside[2]) {
        return None;
    }
    let mut out = list[..at].to_vec();
    let S::Expr(from) = asg(id(&i), num(0)) else { return None };
    out.push(S::For(Some(from), Some(again), Some(E::Post("++", Box::new(id(&i)))), body));
    out.push(S::If(bin(">=", id(&i), n), block, vec![]));
    out.extend(tail);
    Some(out)
}

fn inside_len(s: &S) -> usize {
    if let S::If(_, block, _) = s { block.len() } else { 0 }
}

/// One child for each list of the function that holds such a search, of a loop's body so that running off its end is `continue`.
fn trees(body: &[S], in_loop: bool, retry: Option<&str>) -> Vec<Vec<S>> {
    let mut out = vec![];
    for (at, s) in body.iter().enumerate() {
        if in_loop {
            out.extend(opened(body, at, retry));
        }
        for (k, b) in bodies(s).into_iter().enumerate() {
            for inner in trees(b, matches!(s, S::For(..) | S::Loop(_) | S::While(..)), retry) {
                let mut new = body.to_vec();
                *bodies_mut(&mut new[at])[k] = inner;
                out.push(new);
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !source.windows(5).any(|w| w.iter().copied().eq("goto ".chars())) {
        return vec![];
    }
    let Some((unit, func)) = read(source, &[], &name.iter().collect::<String>()) else { return vec![] };
    let text: String = source.iter().collect();
    let retry = (0..).map(|k| if k == 0 { "retry".to_string() } else { format!("retry_{k}") }).find(|l| !text.contains(l.as_str())).unwrap();
    [Some(retry.as_str()), None]
        .into_iter()
        .flat_map(|r| trees(&func.body, false, r))
        .take(4)
        .map(|body| (cs(FAMILY), rewritten(source, &unit, &func, &body)))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_search_miss_label.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "typedef struct { s16 h; } G;\ntypedef struct { s32 first; s32 last; G *g; } T;\nvoid f(u8 *s, T *t, s32 n) {\n    s32 i;\n    s32 k;\n    s32 c;\n    G *g;\n    for (k = 0; s[k] != 0; k++) {\n        c = s[k];\n        if (n > 0) {\n            i = 0;\n            do {\n                if (c < t[i].first) {\n                    goto miss;\n                }\n                if (t[i].last >= c) {\n                    break;\n                }\n                i++;\n            } while (i < n);\n            if (!(i < n)) {\n            miss:\n                i = 0;\n                c = 22;\n            }\n            g = &t[i].g[c];\n            if (g->h != 0) {\n                draw(g);\n                continue;\n            }\n            goto miss;\n        }\n        goto miss;\n    }\n}\n";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|v| v.1.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_guard_is_the_loops_entry_test() {
        let out = made(DRAFT);
        assert_eq!(out.len(), 2);
        let head = "for (i = 0; i < n; i++) { if (c < t[i].first) { goto miss; } if (t[i].last >= c) { break; } } if (i >= n) { miss: i = 0;";
        assert!(out[0].contains(&format!("{head} retry: c = 22; }} g = &t[i].g[c]; if (g->h == 0) {{ i = 0; goto retry; }} draw(g); }} }}")), "{}", out[0]);
        assert!(out[1].contains(&format!("{head} c = 22; }} g = &t[i].g[c]; if (g->h == 0) {{ goto miss; }} draw(g); }} }}")), "{}", out[1]);
    }

    #[test]
    fn another_way_out_or_bound_stays() {
        assert!(made(&DRAFT.replace("if (n > 0) {", "if (n > 1) {")).is_empty());
        assert!(made(&DRAFT.replace("        goto miss;\n    }\n}\n", "        g2();\n    }\n}\n")).is_empty());
        assert!(made(&DRAFT.replace("                i++;\n", "                i += 2;\n")).is_empty());
        // the pass goes on behind the search instead of leaving
        assert!(made(&DRAFT.replace("            goto miss;\n        }\n        goto miss;", "        }\n        goto miss;")).is_empty());
        assert!(made(&DRAFT.replace("                    break;\n                }\n                i++;", "                    continue;\n                }\n                i++;")).is_empty());
    }
}
