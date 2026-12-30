//! parallel_block_local_merge: two locals of one type that play the same part in two sibling blocks (each set first by
//! an expression of the same shape, `a = K1 / x;` and `b = K2 / y;`, `b` first mentioned after `a`'s last), written as
//! one local.
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1290 -> 910): two projection blocks each divide
//! a constant by a depth into their own local. One local set in both blocks is one pseudo with two sets and more
//! references, which global.c ranks and colours as the target has it; `source_variable_reuse` offers reusing a name
//! but did not pair these two.
//!
//! Pointer locals too (`T *name;`), and two pointer locals of different pointee types when both are set from a call to
//! the same function (`v = func(8);` in one block, `w = func(0xC);` in a later one): the merged local keeps the first's
//! type. An SN64 GCC 2.8.1 effect handler (1387 instructions, `-O2 -mfp64`) fetched a vertex buffer that way in two
//! sections (`s16 *` and `void *` in m2c's draft); as one local the second section's pointer outranked the loop's
//! address induction value in global.c and took `$s0` as in the target (the last 34 register rows -> 0, byte-identical
//! in the app). Such pairs are offered before the plain ones, which can fill the limit in a large function.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parallel_block_local_merge",
    families: &["parallel_block_local_merge"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "parallel_block_local_merge";
const LIMIT: usize = 12;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .collect()
}

/// The expression with every local and every number replaced by a placeholder.
fn shape(expr: &str, locals: &[String]) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            if word.chars().next().unwrap().is_ascii_digit() {
                out.push('#');
            } else if locals.contains(word) {
                out.push('$');
            } else {
                out.push_str(word);
            }
            word.clear();
        }
    };
    for c in expr.chars() {
        if is_ident_char(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            if !c.is_whitespace() {
                out.push(c);
            }
        }
    }
    flush(&mut word, &mut out);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    // top-level `T name;` declarations: (type, name, line span)
    let mut decls: Vec<(String, String, usize, usize)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        if let Some(body) = t.strip_suffix(';') {
            // `T name;` or `T *name;` (`T* name`, `T * name`): the pointer's type is written `T *`
            let stars = body.matches('*').count();
            let spaced = body.replace('*', " ");
            let w: Vec<&str> = spaced.split_whitespace().collect();
            if stars <= 1 && w.len() == 2 && is_ident(w[0]) && is_ident(w[1]) && w[0] != "return" && w[0] != "goto" {
                let ty = if stars == 1 { format!("{} *", w[0]) } else { w[0].to_string() };
                decls.push((ty, w[1].to_string(), at, at + line.len()));
            }
        }
        at += line.len();
    }
    let names: Vec<String> = decls.iter().map(|d| d.1.clone()).collect();
    // first assignment of each local after its declaration: (position, shape)
    let first_set = |n: &str, decl_end: usize| -> Option<(usize, usize, String)> {
        let m = mentions(&text, n);
        let used: Vec<usize> = m.into_iter().filter(|&p| p >= decl_end).collect();
        let first = *used.first()?;
        let rest = &text[first + n.len()..];
        let rhs = rest.trim_start().strip_prefix("= ")?;
        let end = rhs.find(';')?;
        Some((first, *used.last()?, shape(&rhs[..end], &names)))
    };
    // a call's shape: the callee's name and its opening parenthesis
    let callee = |shape: &str| -> Option<String> {
        let open = shape.find('(')?;
        let head = &shape[..open];
        (is_ident(head) && head != "sizeof").then(|| head.to_string())
    };
    // Where each local is first given a value, worked out once: asked of every pair, it scanned the whole text each time.
    let sets: Vec<_> = decls.iter().map(|(_, n, _, end)| first_set(n, *end)).collect();
    // The pairs that qualify, the pointers from one callee first; a child is written only when it is one of those returned.
    let mut pairs: Vec<(usize, usize, usize)> = vec![];
    for (ia, (ta, a, _, _)) in decls.iter().enumerate() {
        let Some((_, a_last, a_shape)) = &sets[ia] else { continue };
        if !a_shape.contains('$') && !a_shape.contains('#') {
            continue;
        }
        for (ib, (tb, b, _, _)) in decls.iter().enumerate() {
            if a == b {
                continue;
            }
            let Some((b_first, _, b_shape)) = &sets[ib] else { continue };
            if b_first <= a_last || a_shape != b_shape {
                continue;
            }
            // two pointers from the same callee may differ in pointee type; anything else must have one type
            let same_call_pointers = ta.ends_with('*') && tb.ends_with('*') && callee(a_shape).is_some();
            if ta != tb && !same_call_pointers {
                continue;
            }
            pairs.push((if same_call_pointers { 0 } else { 1 }, ia, ib));
        }
    }
    pairs.sort_by_key(|(rank, _, _)| *rank);
    let mut out: Vec<String> = vec![];
    for (_, ia, ib) in pairs {
        if out.len() >= LIMIT {
            break;
        }
        let a = &decls[ia].1;
        let (_, b, bstart, bend) = &decls[ib];
        let mut child = text.clone();
        for p in mentions(&text, b).into_iter().rev() {
            if p >= *bend {
                child.replace_range(p..p + b.len(), a);
            }
        }
        child.replace_range(*bstart..*bend, "");
        let whole = format!("{pre}{child}{post}");
        if whole != src && !out.contains(&whole) {
            out.push(whole);
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), cs(&t))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parallel_block_local_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    f32 a;\n    f32 b;\n    f32 x;\n    f32 y;\n    if (p) {\n        a = *(f32 *)0x2181A0 / x;\n        g(a);\n    }\n    if (q) {\n        b = *(f32 *)0x2181A8 / y;\n        g(b * b);\n    }\n}\n";

    #[test]
    fn merges_the_two_block_locals() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(k[0], "void f(void) {\n    f32 a;\n    f32 x;\n    f32 y;\n    if (p) {\n        a = *(f32 *)0x2181A0 / x;\n        g(a);\n    }\n    if (q) {\n        a = *(f32 *)0x2181A8 / y;\n        g(a * a);\n    }\n}\n");
    }

    #[test]
    fn pointer_locals_from_one_callee_merge_first() {
        let src = "void f(void) {\n    s16 *v;\n    void *w;\n    f32 a;\n    f32 b;\n    f32 x;\n    if (p) {\n        v = alloc(8);\n        v[0] = 1;\n    }\n    if (q) {\n        a = 1.0f / x;\n        g(a);\n    }\n    if (r) {\n        b = 2.0f / x;\n        g(b);\n        w = alloc(0xC);\n        h(w);\n        w = (char *)w + 0x40;\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(k[0].contains("    s16 *v;\n    f32 a;") && k[0].contains("v = alloc(0xC);\n        h(v);\n        v = (char *)v + 0x40;"), "{}", k[0]);
        assert!(k[1].contains("a = 2.0f / x;"), "{}", k[1]);
        // pointers set from different callees, or a pointer and a scalar, are not merged
        assert!(kids(&src.replace("w = alloc(0xC);", "w = other(0xC);")).iter().all(|t| t.contains("void *w;")));
        assert!(kids("void f(void) {\n    s16 *v;\n    s32 w;\n    if (p) {\n        v = alloc(8);\n        g(v);\n    }\n    if (q) {\n        w = alloc(8);\n        g(w);\n    }\n}\n").is_empty());
    }

    #[test]
    fn overlapping_or_unlike_locals_are_left_alone() {
        assert!(kids(&SRC.replace("g(b * b);", "g(b * a);")).is_empty());
        assert!(kids(&SRC.replace("b = *(f32 *)0x2181A8 / y;", "b = y + 1.0f;")).is_empty());
    }
}
