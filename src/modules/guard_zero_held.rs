//! The zero a guard has just tested, used for the zeros stored under it: `if (a == 0 && (z = *p) == 0) { ... o->m = z; }`.
//!
//! Under the guard the tested value is known to be 0, and it is in a register. Where the target stores that register and never loads
//! a 0 of its own, the source held the value in a local. GCC's own cse does the same for a value it follows into the block, but
//! not past a call or a label. Offered for every zero stored under the guard together, then one at a time.
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, Edit};
use super::scoped_locals::read;
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guard_zero_held";
const LIMIT: usize = 24;
/// Zeros of one guard offered one at a time.
const SINGLE: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_zero_held",
    families: &["guard_zero_held"],
    needs: &["source", "name"],
    order: 188,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let fresh = (1..).map(|k| format!("tested_{k}")).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
    let equal = re(r"\A\s*(.*[^\s=!<>])\s*==\s*0\s*\Z");
    let zero = re(&format!(r"(?<![=!<>])=\s*(0[uU]?)\s*;|(?<=[(,])\s*(0)\s*(?=[,)])"));
    let mut out: Vec<(usize, Text)> = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, l.part.opening, l.part.end) {
        let open = m[1].unwrap() - 1;
        let Some(past) = close_paren(clean, open) else { continue };
        let Some(brace) = (past..clean.len()).find(|&k| !py_isspace(clean[k])).filter(|&k| clean[k] == '{') else { continue };
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        // the parts of a plain `&&` chain
        let (mut parts, mut depth, mut from, mut plain) = (vec![], 0i32, open + 1, true);
        for k in open + 1..past - 1 {
            depth += matches!(clean[k], '(' | '[') as i32 - matches!(clean[k], ')' | ']') as i32;
            if depth == 0 && clean[k] == '&' && clean[k + 1] == '&' {
                parts.push((from, k));
                from = k + 2;
            }
            plain &= depth != 0 || !(clean[k] == '?' || clean[k] == '|' && clean[k + 1] == '|');
        }
        parts.push((from, past - 1));
        if !plain {
            continue;
        }
        let zeros: Vec<(usize, usize)> = finditer(&zero, clean, brace, end)
            .iter()
            .filter_map(|z| z[2].zip(z[3]).or(z[4].zip(z[5])))
            // the tail of a one-shot loop is no zero of the program's
            .filter(|z| re(r"\bwhile\s*\(\s*\Z").search(slice(clean, 0, z.0), z.0.saturating_sub(12)).is_none())
            .filter(|z| !l.vars.iter().any(|v| !v.param && v.statement.0 <= z.0 && z.0 < v.statement.1))
            .collect();
        if zeros.is_empty() {
            continue;
        }
        for (a, z) in parts {
            let text = slice(clean, a, z);
            let Some(e) = equal.match_at(text, 0) else { continue };
            let value = (a + e[2].unwrap(), a + e[3].unwrap());
            // a load, not a plain local: that one is held already
            if re(&format!(r"\A{IDENT}\Z")).match_at(&clean[value.0..value.1], 0).is_some_and(|_| l.known(&clean[value.0..value.1], value.0).is_some()) || !clean[value.0..value.1].iter().any(|c| c.is_alphabetic()) {
                continue;
            }
            let held: String = l.part.source[value.0..value.1].iter().collect();
            let mut plans: Vec<(usize, Vec<(usize, usize)>)> = vec![(0, zeros.clone())];
            // those of one block, the statements of one helper written out
            let place = |at: usize| (brace..at).rev().scan(0i32, |d, k| { *d += (clean[k] == '}') as i32 - (clean[k] == '{') as i32; Some((k, *d)) }).find(|&(_, d)| d < 0).map_or(brace, |b| b.0);
            for z in &zeros {
                let together: Vec<(usize, usize)> = zeros.iter().copied().filter(|o| place(o.0) == place(z.0)).collect();
                if together.len() > 1 && together.len() < zeros.len() && !plans.iter().any(|p| p.1 == together) {
                    plans.push((1, together));
                }
            }
            if zeros.len() > 1 {
                plans.extend(zeros.iter().take(SINGLE).enumerate().map(|(k, z)| (1 + k, vec![*z])));
            }
            for (rank, plan) in plans {
                let mut edits: Vec<Edit> = vec![(l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    s32 {fresh};"))), (value.0, value.1, cs(&format!("({fresh} = {held})")))];
                edits.extend(plan.iter().map(|&(s, e)| (s, e, cs(&fresh))));
                out.push((rank, edit(source, &edits)));
            }
        }
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().take(LIMIT).map(|o| (cs(FAMILY), o.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_zero_held.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_zeros_under_the_guard_are_the_value_it_tested() {
        let out = all("void f(T *o, s32 *p) {\n    if (*p == 0 && o->k == 0) {\n        o->a = 0;\n        do { g(o, 0); } while (0);\n        o->b = 1;\n    }\n    o->c = 0;\n}\n");
        assert!(out[0].contains("if ((tested_1 = *p) == 0 && o->k == 0)") && out[0].contains("o->a = tested_1;\n        do { g(o, tested_1); } while (0);") && out[0].contains("o->c = 0;"), "{}", out[0]);
        assert!(out.iter().any(|t| t.contains("(tested_1 = o->k) == 0") && t.contains("o->a = 0;\n        do { g(o, tested_1);")), "{out:#?}");
    }

    #[test]
    fn the_zeros_of_one_block_go_together() {
        let out = all("void f(T *o, s32 *p) {\n    if (*p == 0) {\n        { o->a = 0; o->b = 0; }\n        o->c = 0;\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("{ o->a = tested_1; o->b = tested_1; }\n        o->c = 0;")), "{out:#?}");
    }

    #[test]
    fn a_test_that_does_not_say_zero_gives_nothing() {
        assert!(all("void f(T *o) {\n    if (o->a == 0 || o->b == 0) {\n        o->c = 0;\n    }\n    if (o->a == 0x10) {\n        o->c = 0;\n    }\n}\n").is_empty());
    }
}
