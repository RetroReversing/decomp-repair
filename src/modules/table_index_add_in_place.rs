//! Rust-only repair: a table entry read through an integer index local and a symbol's address (`x = *(s32 *)(i + D_tab);`,
//! `*(s32 *)((i * 4) + D_tab)`), with the address built in the index itself first (`i <<= 2; i += (s32)D_tab;
//! x = *(s32 *)i;`).
//!
//! An SN64 GCC 2.7.2 renderer loop (1,083 instructions, `-O2`) loads a descriptor from a table of pointers in two places;
//! the target adds the table's address, held in a saved register for the whole loop, into the index's own register
//! (`sll $v1, $v1, 2; addu $v1, $v1, $s6; lw $v0, 0($v1)`). Written as one address expression, combine folds the symbol
//! into the load (`lw $v0, %lo(D_tab)($v1)` after a `lui`), and the register that held it goes to another value, which
//! swapped two saved registers through the loop. An add into the index is a set of its own, so the symbol stays a
//! loop-invariant pseudo and the load takes the sum (455 -> 60). No family wrote the add in place: the address families
//! (`integer_pointer_sum`, `ptr_add_int_cast_commute`) recast or reorder the operands and keep one expression.
//!
//! A site: `X = *(T *)(A);` where `A` is `i + S`, `S + i`, `(i * 2^k) + S` or `(i << k) + S`, `i` an integer local and
//! `S` a symbol with no local declaration, and `i` read nowhere after the statement before it is set again (an `else` of
//! the `if` holding the statement is not after it; in a loop, `i` is also set first in the loop body). Each site is a child, and all sites together.
use super::renderer_loop_shapes::{
    apply, assigned_at, close, declaration, function, identifier, indent_of, innermost_loop, literal, occurrences,
    skip_ws, statement_end, statement_start, token_end, word_at, Function, INT_TYPES,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "table_index_add_in_place";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// `(index, shift, symbol)` of an address expression (spaces removed).
fn address(squeezed: &str) -> Option<(String, u32, String)> {
    let (left, right) = squeezed.split_once('+')?;
    let scaled = |t: &str| -> Option<(String, u32)> {
        let inner = t.strip_prefix('(')?.strip_suffix(')')?;
        if let Some((i, n)) = inner.split_once('*') {
            let n = literal(n)?;
            return (n > 1 && n & (n - 1) == 0 && identifier(i)).then(|| (i.to_string(), n.trailing_zeros()));
        }
        let (i, k) = inner.split_once("<<")?;
        let k = literal(k)?;
        ((1..31).contains(&k) && identifier(i)).then(|| (i.to_string(), k as u32))
    };
    if identifier(left) && identifier(right) {
        return Some((left.to_string(), 0, right.to_string()));
    }
    let (i, k) = scaled(left)?;
    identifier(right).then(|| (i, k, right.to_string()))
}

/// Whether `i` may be changed at `stmt` (its start) .. `stop`: the next mention after is a plain assignment (or there is
/// none), and inside a loop the body's first mention of `i` is an assignment before the statement.
fn free_after(f: &Function, i: &str, stmt: usize, stop: usize) -> bool {
    let b = f.clean.as_bytes();
    // an `else` of the `if` that holds the statement is not reached from it
    let mut skip = (0, 0);
    if let Some(open) = (f.open..stmt).rev().find(|&k| b[k] == b'{' && close(b, k).is_some_and(|e| e > stmt)) {
        let shut = close(b, open).unwrap_or(stop);
        let after = skip_ws(b, shut);
        if word_at(b, after, "else") {
            let body = skip_ws(b, after + 4);
            skip = (after, if b.get(body) == Some(&b'{') { close(b, body).unwrap_or(after) } else { statement_end(b, body, f.end).unwrap_or(after) });
        }
    }
    if let Some(&next) = occurrences(b, stop, f.end, i).iter().find(|&&o| !(skip.0..skip.1).contains(&o)) {
        if !(assigned_at(b, next, i.len()) && statement_start(b, next) == next) {
            return false;
        }
    }
    match innermost_loop(b, f.open, f.end, stmt) {
        None => true,
        Some((_, open, _, _)) => occurrences(b, open, stmt, i)
            .first()
            .is_some_and(|&first| assigned_at(b, first, i.len()) && statement_start(b, first) == first),
    }
}

/// The edits for the site whose `*(` is at `star`.
fn site(f: &Function, star: usize) -> Option<Vec<(usize, usize, String)>> {
    let b = f.clean.as_bytes();
    let cast_end = close(b, star + 1)?;
    if !f.clean[star + 1..cast_end].trim_end_matches(')').trim_end().ends_with('*') {
        return None;
    }
    let paren = skip_ws(b, cast_end);
    let paren_end = close(b, paren)?;
    let squeezed: String = f.clean[paren + 1..paren_end - 1].split_whitespace().collect();
    let (mut i, k, mut sym) = address(&squeezed)?;
    let int_local = |n: &str| declaration(f, n).is_some_and(|(ty, ..)| INT_TYPES.contains(&ty.as_str()));
    if k == 0 && !int_local(&i) {
        std::mem::swap(&mut i, &mut sym);
    }
    if !int_local(&i) || declaration(f, &sym).is_some() {
        return None;
    }
    // the statement: `X = *(T *)(A);`, the load its whole value
    let stmt = statement_start(b, star);
    let lhs_end = token_end(b, stmt);
    if lhs_end == stmt || !assigned_at(b, stmt, lhs_end - stmt) || skip_ws(b, skip_ws(b, lhs_end) + 1) != star {
        return None;
    }
    let semi = statement_end(b, stmt, f.end)?;
    if skip_ws(b, paren_end) != semi || !free_after(f, &i, stmt, semi + 1) {
        return None;
    }
    let ind = indent_of(&f.text, stmt);
    let mut steps = String::new();
    if k > 0 {
        steps.push_str(&format!("{i} <<= {k};\n{ind}"));
    }
    steps.push_str(&format!("{i} += (s32){sym};\n{ind}"));
    Some(vec![(stmt, stmt, steps), (paren, paren_end, i)])
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let b = f.clean.as_bytes();
    let sites: Vec<Vec<(usize, usize, String)>> =
        (f.open..f.end).filter(|&at| b[at] == b'*' && b.get(at + 1) == Some(&b'(')).filter_map(|at| site(&f, at)).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |edits: Vec<(usize, usize, String)>| {
        if let Some(child) = apply(&f.text, edits) {
            let item = (cs(FAMILY), cs(&child));
            if !out.contains(&item) {
                out.push(item);
            }
        }
    };
    for s in &sites {
        push(s.clone());
    }
    if sites.len() > 1 {
        push(sites.into_iter().flatten().collect());
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_index_add_in_place.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn adds_the_table_address_into_the_index() {
        let src = "void f(s32 *p) {\n    s32 t;\n    s32 d;\n\n    do {\n        t = p[0];\n        t = (s32)((u32)t << 2);\n        d = *(s32 *)(t + D_tab);\n        g(d);\n        t = p[1];\n        d = *(s32 *)((t * 4) + D_tab);\n        p++;\n    } while (d);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3, "{out:#?}");
        assert!(out[0].contains("        t = (s32)((u32)t << 2);\n        t += (s32)D_tab;\n        d = *(s32 *)t;\n        g(d);"), "{}", out[0]);
        assert!(out[1].contains("        t = p[1];\n        t <<= 2;\n        t += (s32)D_tab;\n        d = *(s32 *)t;\n"), "{}", out[1]);
        assert!(out[2].contains("d = *(s32 *)t;\n        g(d);") && out[2].contains("t <<= 2;"), "{}", out[2]);
    }

    #[test]
    fn an_else_arm_that_reads_the_index_is_not_after_the_site() {
        let src = "void f(s32 *p) {\n    s32 t;\n    s32 d;\n\n    t = p[0];\n    if (t >= 0x27) {\n        t = (s32)((u32)t << 2);\n        d = *(s32 *)(t + D_tab);\n        g(d);\n    } else {\n        d = *(s32 *)((t * 4) + D_tab);\n        h(d);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3, "{out:#?}");
        assert!(out[0].contains("        t += (s32)D_tab;\n        d = *(s32 *)t;\n        g(d);\n    } else {\n        d = *(s32 *)((t * 4)"), "{}", out[0]);
    }

    #[test]
    fn keeps_an_index_read_again() {
        let src = "void f(s32 *p) {\n    s32 t;\n    s32 d;\n\n    t = p[0];\n    d = *(s32 *)(t + D_tab);\n    g(d, t);\n}\n";
        assert!(run(src).is_empty());
        // in a loop, read at the top of the body before it is set
        let looped = "void f(s32 *p) {\n    s32 t;\n    s32 d;\n\n    t = 0;\n    do {\n        g(t);\n        t = p[0];\n        d = *(s32 *)(t + D_tab);\n    } while (d);\n}\n";
        assert!(run(looped).is_empty());
        // a local array is not a symbol
        let local = "void f(s32 *p) {\n    s32 t;\n    s32 tab;\n    s32 d;\n\n    t = p[0];\n    d = *(s32 *)(t + tab);\n}\n";
        assert!(run(local).is_empty());
    }
}
