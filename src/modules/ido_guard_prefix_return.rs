//! Rust-only repair: a `void` function whose body ends in one `if (A && B && C) { BODY }`, written with only the
//! leading tests as one early return, `if (!A || !B) { return; } if (C) { BODY }`, alone and together with the search
//! scaffolding that imitated the reload that guard causes (`*&arg0 - 1`, read back as the narrow value the function
//! tests everywhere else, `(u8) arg0 - 1`).
//!
//! IDO 5.3 `-O1` (no uopt) keeps every variable in its stack home, and ugen remembers which register holds a value it
//! loaded until a store, a call or a label (hypothesis from the output, IDO has no source). `if (c) return;` leaves a
//! label after its jump, so what follows the guard reloads; a conditional branch's fall-through keeps the memory, so
//! the tests inside one condition (and the `if` after the guard) reuse their loads. `ido_guard_return_split` writes
//! every conjunct as a guard of its own, which reloads between each pair of tests and after the last one; a target
//! that reuses the first tests' load, reuses the global the last test loaded, yet reloads the parameter for the body
//! had the parameter tests in one guard and the global's test as the `if` around the body.
//!
//! Case: a 210-instruction N64 sorter (IDO 5.3 `-O1 -mips1 -G 0`), `void f(s32 arg0)` whose saved best was
//! `if ((u8) arg0 != 0 && (u8) arg0 < 0xC9 && G != NULL) { g(G, 0, *&arg0 - 1, 0); ... }` at 200: one row, the target's
//! `lbu $a2, 0x3b($sp)` where `*&arg0` gives `lw $a2, 0x38($sp)`. `(u8) arg0 - 1` alone 495 (it reuses the first
//! test's register and reorders the call), the guard on the first two tests alone 200, the two together 0; every
//! conjunct its own guard (`ido_guard_return_split`) 1015, all three tests in one guard 300 (the body reloads `G`).
//! Families:
//! * `ido_guard_prefix_return`: the first k tests (each k short of all of them) as one early return, the rest kept as
//!   the `if` around the body; also all of them in one guard, the body unwrapped;
//! * `ido_guard_prefix_return_narrow`: the same with every `*&v` in the function read as `(T) v`, T the narrow cast
//!   the function applies to `v` most often (plain `v` when there is none); one child, since each part alone is worse.

use super::csource::strip;
use super::ido_guard_return_split::{append_unwrapped_block, conjuncts, is_ident, last_if, negated, st, Text};
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_guard_prefix_return",
    families: &["ido_guard_prefix_return", "ido_guard_prefix_return_narrow"],
    needs: &["source", "name"],
    order: 88,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_guard_prefix_return";
const FAMILY_NARROW: &str = "ido_guard_prefix_return_narrow";

/// A negated test as one operand of `||`: grouped when it has a top-level operator `||` would bind tighter than.
fn disjunct(term: &[char]) -> Text {
    let n = negated(term, false);
    let mut depth = 0i64;
    let mut loose = false;
    for (i, &c) in n.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 {
            // `||`, `?:` or an assignment (an `=` that is no part of `==`, `!=`, `<=`, `>=`)
            let assignment = c == '='
                && n.get(i + 1) != Some(&'=')
                && !(i > 0 && matches!(n[i - 1], '=' | '!' | '<' | '>'));
            loose |= c == '|' && n.get(i + 1) == Some(&'|') || c == '?' || assignment;
        }
    }
    if !loose {
        return n;
    }
    let mut out = vec!['('];
    out.extend(n);
    out.push(')');
    out
}

/// The function with its last `if`'s first `k` tests split off into one early return (all of them: the block
/// unwrapped).
fn split_prefix(source: &[char], name: &[char], k: usize) -> Option<Text> {
    let at = last_if(source, name)?;
    let base = at.paren_open + 1;
    let cond = &source[base..at.paren_close];
    let clean_cond = &at.clean[base..at.paren_close];
    // a top-level `||` or `?:` would change meaning once split at `&&`
    let mut depth = 0i64;
    for (i, &c) in clean_cond.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '?' if depth == 0 => return None,
            '|' if depth == 0 && clean_cond.get(i + 1) == Some(&'|') => return None,
            _ => {}
        }
    }
    let terms = conjuncts(clean_cond);
    if terms.len() < 2 || k == 0 || k > terms.len() || terms.iter().any(|&(a, b)| strip(&clean_cond[a..b]).is_empty()) {
        return None;
    }
    let indent = at.indent.clone();
    let mut out: Text = source[..at.if_at].to_vec();
    out.extend(cs("if ("));
    for (i, &(a, b)) in terms[..k].iter().enumerate() {
        if i > 0 {
            out.extend(cs(" || "));
        }
        out.extend(disjunct(&cond[a..b]));
    }
    out.extend(cs(") {\n"));
    out.extend_from_slice(&indent);
    out.extend(cs("    return;\n"));
    out.extend_from_slice(&indent);
    out.extend(cs("}\n"));
    let out = if k == terms.len() {
        append_unwrapped_block(source, &at, out)
    } else {
        let mut out = out;
        out.extend_from_slice(&indent);
        out.extend(cs("if ("));
        out.extend_from_slice(strip(&cond[terms[k].0..]));
        out.push(')');
        out.extend_from_slice(&source[at.paren_close + 1..]);
        out
    };
    (out != source).then_some(out)
}

/// Every `*&v` in the function (a reload a search spelled out) read as the narrow value the function tests elsewhere,
/// `(T) v`, or as `v` when it never casts `v`.
fn narrow_reloads(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let (opening, end) = (part.opening, part.end.min(source.len()));
    let clean = &part.clean[..end];
    let reload = re(r"\*\s*&\s*([A-Za-z_]\w*)\b(?!\s*(?:\.|->|\[|\())");
    let mut hits = vec![];
    let mut at = opening;
    while let Some(m) = reload.search(clean, at) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        at = me;
        // a unary `*`: not the product `a *&b` (which is no reload)
        let before = (opening..ms).rev().find(|&i| !clean[i].is_whitespace());
        if before.is_some_and(|i| is_ident(clean[i]) || matches!(clean[i], ')' | ']')) {
            continue;
        }
        hits.push((ms, me, st(&clean[m[2].unwrap()..m[3].unwrap()])));
    }
    if hits.is_empty() {
        return None;
    }
    let mut out = source[..opening].to_vec();
    let mut pos = opening;
    for (ms, me, var) in hits {
        let cast = re(&format!(
            r"\(\s*((?:unsigned\s+|signed\s+)?(?:u8|s8|u16|s16|char|short))\s*\)\s*{var}\b(?!\s*(?:\.|->|\[|\())"
        ));
        let mut counts: Vec<(String, usize)> = vec![];
        for c in cast.find_all(&clean[opening..]) {
            let ty = st(&clean[opening + c[2].unwrap()..opening + c[3].unwrap()]);
            match counts.iter_mut().find(|(t, _)| *t == ty) {
                Some(e) => e.1 += 1,
                None => counts.push((ty, 1)),
            }
        }
        // the most frequent cast; the first one written on a tie
        let best = counts.iter().fold(None::<&(String, usize)>, |b, e| match b {
            Some(b) if b.1 >= e.1 => Some(b),
            _ => Some(e),
        });
        out.extend_from_slice(&source[pos..ms]);
        match best {
            Some((ty, _)) => out.extend(format!("({ty}) {var}").chars()),
            None => out.extend(var.chars()),
        }
        pos = me;
    }
    out.extend_from_slice(&source[pos..]);
    (out != source).then_some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |family: &str, cand: Text| {
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(family), cand));
        }
    };
    let Some(at) = last_if(source, name) else { return out };
    let n = conjuncts(&at.clean[at.paren_open + 1..at.paren_close]).len();
    for k in 1..=n.min(8) {
        let Some(guarded) = split_prefix(source, name, k) else { continue };
        push(FAMILY, guarded.clone());
        if let Some(narrow) = narrow_reloads(&guarded, name) {
            push(FAMILY_NARROW, narrow);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_guard_prefix_return.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the shape of the case above, cut down to one loop
    const BEFORE: &str = concat!(
        "extern s32 *G;\n",
        "void g(s32 a, u8 b, u8 c, u8 d);\n",
        "\n",
        "void f(s32 arg0) {\n",
        "    register s32 i;\n",
        "\n",
        "    if (((u8) arg0 != 0) && ((u8) arg0 < 0xC9) && (G != NULL)) {\n",
        "        g((s32) G, 0, *&arg0 - 1, 0);\n",
        "        for (i = 0; i < (u8) arg0; i++) {\n",
        "            g((s32) G, i, i, 1);\n",
        "        }\n",
        "    }\n",
        "}\n",
    );

    fn children(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, c)| (st(&f), st(&c))).collect()
    }

    #[test]
    fn the_parameter_tests_as_one_guard_with_the_narrow_reload() {
        let res = children(BEFORE);
        let want = concat!(
            "    if ((u8) arg0 == 0 || (u8) arg0 >= 0xC9) {\n",
            "        return;\n",
            "    }\n",
            "    if ((G != NULL)) {\n",
            "        g((s32) G, 0, (u8) arg0 - 1, 0);\n",
        );
        assert!(res.iter().any(|(f, c)| f == FAMILY_NARROW && c.contains(want)), "{res:#?}");
        // the guard alone keeps the reload as it was
        assert!(res.iter().any(|(f, c)| f == FAMILY
            && c.contains("    if ((u8) arg0 == 0 || (u8) arg0 >= 0xC9) {\n")
            && c.contains("*&arg0 - 1")), "{res:#?}");
    }

    #[test]
    fn one_test_and_all_tests_in_one_guard() {
        let res = children(BEFORE);
        assert!(res.iter().any(|(_, c)| c.contains("    if ((u8) arg0 == 0) {\n        return;\n    }\n    if (((u8) arg0 < 0xC9) && (G != NULL)) {\n")), "{res:#?}");
        let all = res.iter().find(|(f, c)| f == FAMILY && c.contains("G == NULL) {")).map(|(_, c)| c.clone()).expect("all in one guard");
        assert!(all.contains("    if ((u8) arg0 == 0 || (u8) arg0 >= 0xC9 || G == NULL) {\n        return;\n    }\n    g((s32) G, 0, *&arg0 - 1, 0);\n    for (i = 0;"), "{all}");
        assert!(all.ends_with("    }\n}\n"), "{all}");
    }

    #[test]
    fn declines_what_it_cannot_split() {
        // one test only: nothing to split off that ido_guard_return_split does not already write
        assert!(children("void f(u8 *p) {\n    if (p[0] == 3) {\n        p[1] = 0;\n    }\n}\n").is_empty());
        // not void, an else, a statement after the if, a top-level `||`
        assert!(children("s32 f(u8 *p) {\n    if (p && p[0] == 3) {\n        p[1] = 0;\n    }\n}\n").is_empty());
        assert!(children("void f(u8 *p) {\n    if (p && p[0]) {\n        p[1] = 0;\n    } else {\n        p[1] = 1;\n    }\n}\n").is_empty());
        assert!(children("void f(u8 *p) {\n    if (p && p[0]) {\n        p[1] = 0;\n    }\n    p[2] = 1;\n}\n").is_empty());
        assert!(children("void f(u8 *p) {\n    if (p && p[0] || p[1]) {\n        p[1] = 0;\n    }\n}\n").is_empty());
    }

    #[test]
    fn reload_without_a_cast_and_a_product_untouched() {
        let src = "void f(s32 a, s32 b) {\n    if (a && b) {\n        g(*&a + 1, b *&a);\n    }\n}\n";
        let res = children(src);
        let narrow = res.iter().find(|(f, _)| f == FAMILY_NARROW).map(|(_, c)| c.clone()).expect("narrow child");
        assert!(narrow.contains("g(a + 1, b *&a);"), "{narrow}");
        // a member through the address is no plain reload
        let member = "void f(S s, s32 b) {\n    if ((u8) s.x && b) {\n        g(*&s.x);\n    }\n}\n";
        assert!(children(member).iter().all(|(f, _)| f != FAMILY_NARROW));
    }

    #[test]
    fn disjunct_groups_a_loose_operand() {
        assert_eq!(st(&disjunct(&cs("a == 1"))), "a != 1");
        assert_eq!(st(&disjunct(&cs("p"))), "!p");
        assert_eq!(st(&disjunct(&cs("(x = f()) != 0"))), "(x = f()) == 0");
    }
}
