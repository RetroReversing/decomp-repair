//! A float absolute value written as an `if`/`else` (`if (t > 0.0) { d = t; } else { d = -t; }`), its operand merged
//! with another float local whose life never overlaps it, and its arms exchanged under the opposite test, as one child.
//!
//! A 559-instruction terrain-grid builder (SN64 GCC 2.7.2, `-O2 -mips3`) kept the abs operand in `$f12` and the result in
//! `$f2`: `bc1t L; mov.s $f2,$f12; neg.s $f2,$f12; L:`. Its source had one float temporary for the view-side value and
//! for each later vertex-normal length, which is also `sqrtf`'s argument (so `$f12`), and the negation first under the
//! test `!(t > 0.0)`. Each half alone changed nothing (915 -> 910 for the merge, 915 for the arm swap); together they
//! were exact (910 -> 0). The two families that make the halves (`float_local_merge`, `else_single_arm_swap`) exist,
//! but a greedy chain takes the merge that scores best alone (the operand with the first normal's `nx`, 915 -> 20)
//! and never reaches 0 from there: only the merge with the call argument's local pairs with the swap.
//! (Why the arm order and the shared temporary decide `$f2`/`$f12` and reorg's slot fill is a hypothesis from the
//! diff, not checked in the compiler source.)
//!
//! One child per `float_local_merge` merge that the abs operand takes part in, with that abs's arms swapped.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_abs_merged_arm_swap",
    families: &["float_abs_merged_arm_swap"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_abs_merged_arm_swap";
const LIMIT: usize = 12;
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(ident_char)
}

fn word_at(t: &[char], i: usize, w: &str) -> bool {
    let w: Vec<char> = w.chars().collect();
    i + w.len() <= t.len()
        && t[i..i + w.len()] == w[..]
        && (i == 0 || !ident_char(t[i - 1]))
        && t.get(i + w.len()).map_or(true, |&c| !ident_char(c))
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Index just past the bracket that closes the one at `i`.
fn close(t: &[char], i: usize, end: usize) -> Option<usize> {
    let (open, shut) = (t[i], if t[i] == '(' { ')' } else { '}' });
    let mut depth = 0i64;
    for k in i..end {
        if t[k] == open {
            depth += 1;
        } else if t[k] == shut {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// `d = t;` -> (d, t), with `t` either a name or `-name`.
fn assignment(body: &str) -> Option<(String, String)> {
    let body = body.trim();
    let body = body.strip_suffix(';')?.trim();
    let (lhs, rhs) = body.split_once('=')?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if !ident(lhs) || rhs.starts_with('=') {
        return None;
    }
    Some((lhs.to_string(), rhs.replace(' ', "")))
}

/// An abs `if`: (start of the condition, end, its arms' spans, operand). Both arms one assignment to the same
/// local, one of the operand and one of its negation.
struct Abs {
    cond: (usize, usize),
    then_: (usize, usize),
    else_: (usize, usize),
    operand: String,
}

fn abs_ifs(t: &[char], top: usize, end: usize) -> Vec<Abs> {
    let mut out = vec![];
    for i in top..end {
        if !word_at(t, i, "if") {
            continue;
        }
        let p = skip_ws(t, i + 2, end);
        if t.get(p) != Some(&'(') {
            continue;
        }
        let Some(pc) = close(t, p, end) else { continue };
        let a = skip_ws(t, pc, end);
        if t.get(a) != Some(&'{') {
            continue;
        }
        let Some(ac) = close(t, a, end) else { continue };
        let e = skip_ws(t, ac, end);
        if !word_at(t, e, "else") {
            continue;
        }
        let b = skip_ws(t, e + 4, end);
        if t.get(b) != Some(&'{') {
            continue;
        }
        let Some(bc) = close(t, b, end) else { continue };
        let (Some((d1, r1)), Some((d2, r2))) = (assignment(&s(&t[a + 1..ac - 1])), assignment(&s(&t[b + 1..bc - 1])))
        else {
            continue;
        };
        if d1 != d2 {
            continue;
        }
        let operand = if r2 == format!("-{r1}") {
            r1
        } else if r1 == format!("-{r2}") {
            r2
        } else {
            continue;
        };
        if !ident(&operand) || operand == d1 || !s(&t[p + 1..pc - 1]).contains(operand.as_str()) {
            continue;
        }
        out.push(Abs { cond: (p + 1, pc - 1), then_: (a + 1, ac - 1), else_: (b + 1, bc - 1), operand });
    }
    out
}

fn mentions(t: &[char], name: &str) -> usize {
    (0..t.len()).filter(|&i| word_at(t, i, name)).count()
}

/// `!(c)`, or the plain opposite of a lone `==`/`!=`.
fn negate(c: &str) -> String {
    let c = c.trim();
    if let Some(inner) = c.strip_prefix("!(").and_then(|r| r.strip_suffix(')')) {
        if close(&cs(&c[1..]), 0, c.len() - 1) == Some(c.len() - 1) {
            return inner.to_string();
        }
    }
    format!("!({c})")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let before = abs_ifs(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    if before.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (_, merged) in super::float_local_merge::variants(source, name) {
        if out.len() >= LIMIT {
            break;
        }
        let Some(mp) = view(&merged, name) else { continue };
        let after = abs_ifs(&mp.clean, mp.opening + 1, mp.end.saturating_sub(1));
        let (body_before, body_after) = (part.body(), mp.body());
        for abs in &after {
            // only an abs whose operand took part in the merge: it kept its name and absorbed another local (more
            // mentions), or it was renamed to the local it merged with (its old name is gone)
            let kept = before.iter().any(|b| b.operand == abs.operand)
                && mentions(body_after, &abs.operand) > mentions(body_before, &abs.operand);
            let renamed = before.iter().any(|b| b.operand != abs.operand && mentions(body_after, &b.operand) == 0)
                && mentions(body_before, &abs.operand) > 0;
            if !kept && !renamed {
                continue;
            }
            let cond = negate(&s(&merged[abs.cond.0..abs.cond.1]));
            let edits = vec![
                (abs.cond.0, abs.cond.1, cs(&cond)),
                (abs.then_.0, abs.then_.1, merged[abs.else_.0..abs.else_.1].to_vec()),
                (abs.else_.0, abs.else_.1, merged[abs.then_.0..abs.then_.1].to_vec()),
            ];
            let child = (cs(FAMILY), edit(&merged, &edits));
            if !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_abs_merged_arm_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    f32 side;\n    f32 d;\n    f32 len;\n    f32 nx;\n    side = a * c + b * s;\n    if (side > 0.0) {\n        d = side;\n    } else {\n        d = -side;\n    }\n    if (d < k) {\n        nx = (f32)g();\n        len = nx * nx + 1.0f;\n        len = sqrtf(len);\n        out(nx / len);\n    }\n}\n";

    #[test]
    fn merges_the_operand_and_swaps_its_arms_in_one_child() {
        let res = variants(&cs(SRC), &cs("f"));
        assert!(!res.is_empty());
        let texts: Vec<String> = res.iter().map(|(_, t)| s(t)).collect();
        // the merge with the call argument's local and the negation first, as one child
        assert!(texts.iter().any(|t| t.contains("if (!(side > 0.0)) {\n        d = -side;\n    } else {\n        d = side;\n    }")
            && t.contains("side = sqrtf(side);")
            && !t.contains("f32 len;")));
        for t in &texts {
            assert!(t.contains("if (!(side > 0.0))"), "{t}");
        }
    }

    #[test]
    fn declines_without_an_abs_or_a_merge() {
        let no_abs = SRC.replace("d = -side;", "d = 0.0f;");
        assert!(variants(&cs(&no_abs), &cs("f")).is_empty());
        let only = "void f(void) {\n    f32 side;\n    f32 d;\n    side = g();\n    if (side > 0.0) { d = side; } else { d = -side; }\n    out(d);\n}\n";
        assert!(variants(&cs(only), &cs("f")).iter().all(|(_, t)| s(t).contains("if (!(side > 0.0))")));
    }

    #[test]
    fn negates_back_an_already_negated_test() {
        assert_eq!(negate("!(t > 0.0)"), "t > 0.0");
        assert_eq!(negate("t > 0.0"), "!(t > 0.0)");
        assert_eq!(negate("!(a) && (b)"), "!(!(a) && (b))");
    }
}
