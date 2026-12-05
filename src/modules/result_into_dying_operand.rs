//! A temporary computed from a local that is dead afterwards is written back into that local.
//!
//! `x = A; t = x * B; v = t; if (t < 0) v = t + 0xFFF; ... x = v >> 12;` becomes `x = A; x = x * B; v = x; if (x < 0)
//! v = x + 0xFFF; ... x = v >> 12;`. Decompilers name every value a new temporary, but when the source reused the
//! operand's variable for the result, the compiler's allocator sees one pseudo whose lifetime spans both values and
//! colours it with the operand's register. An SN GCC 2.7.2 -O1 N64 steering function (138 instructions) kept the
//! product in `$v0` where the target kept it in the operand's `$s1` (20); writing the product into the operand's own
//! local put it in `$s1` and only swapped two callee-saved registers (175), which `loop_goto_form` on the function's
//! later `do { if } while (0)` block then closed (0). No family reached the first step: the existing reuse families
//! fold a temporary into a dead local of another value, not into the operand that produced it. Register explanations
//! are hypotheses read from the judge's rows, not from the compiler's source.
//!
//! Faithful only when the operand is not read between the statement and its next assignment (or the end), that next
//! assignment is in the same block, the temporary is never read after it, and both share one declared type.
use super::integer_repair_support::{address_taken, defines_mention, edit, locals_for, view_with_defines, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "result_into_dying_operand";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(x: &[char]) -> String {
    x.iter().collect()
}

fn word(w: &str) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", st(&escape(&cs(w)))))
}

/// Whether the identifier ending at `end` in `text` is assigned there (`=`, not `==`).
fn assigned_at(text: &[char], end: usize) -> bool {
    let after = st(&text[end..]);
    let after = after.trim_start();
    after.starts_with('=') && !after.starts_with("==")
}

/// Whether walking `text` closes a brace it did not open (leaves the block it started in).
fn leaves_block(text: &[char]) -> bool {
    let mut depth = 0i32;
    for &c in text {
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        if depth < 0 {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((part, defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    // A loop or jump could carry the operand's old value back to a read before the statement.
    // A forward `goto` that lands before the statement is fine (an m2c clamp's shared tail); one or a label after it
    // is checked per statement below.
    let loops = re(r"\b(?:for|switch|asm|__asm__)\b|\bwhile\s*\((?!\s*0\s*\))");
    let jumps = re(&format!(r"\bgoto\b|(?<=[;{{}}])\s*{IDENT}\s*:(?![:=])"));
    if loops.search(body, 0).is_some() {
        return vec![];
    }
    let locals = locals_for(&part);
    let type_of = |n: &str| {
        locals.iter().find(|d| st(d.name(&part)) == n).map(|d| st(d.type_(&part)).split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let shape = re(&format!(
        r"(?<=[;{{}}])\s*(?P<all>(?P<t>{IDENT})\s*=(?!=)\s*(?P<x>{IDENT})\s*[*+\-|&^]\s*(?P<rest>[^;{{}}]+?)\s*;)"
    ));
    let g = |k: &str| shape.names[k];
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for hit in finditer(&shape, clean, part.opening, part.end) {
        let t = st(group(clean, &hit, g("t")));
        let x = st(group(clean, &hit, g("x")));
        let rest = st(group(clean, &hit, g("rest")));
        if t == x || word(&t).search(&cs(&rest), 0).is_some() {
            continue;
        }
        match (type_of(&t), type_of(&x)) {
            (Some(a), Some(b)) if a == b => {}
            _ => continue,
        }
        if defines_mention(&defines, &t)
            || defines_mention(&defines, &x)
            || address_taken(&part.body().to_vec(), &cs(&t))
            || address_taken(&part.body().to_vec(), &cs(&x))
        {
            continue;
        }
        let (_, end) = span(&hit, g("all"));
        // The temporary holds only this value: no earlier appearance (besides its declaration) can reach a later read.
        let (ts, te) = span(&hit, g("t"));
        if jumps.search(&clean[ts..part.end], 0).is_some() {
            continue;
        }
        if word(&t).find_all(&clean[part.opening..ts]).iter().any(|m| {
            let e = part.opening + m[1].unwrap();
            !locals.iter().any(|d| d.name_span.1 == e)
        }) {
            continue;
        }
        // The temporary holds only this value: no earlier appearance (besides its declaration) can reach a later read.
        let (body_start, _) = (part.opening, 0);
        if word(&t).find_all(&clean[body_start..ts]).iter().any(|m| {
            let e = body_start + m[1].unwrap();
            !re(r"^\s*;").search(&clean[e..], 0).map_or(false, |_| locals.iter().any(|d| d.name_span.1 == e))
        }) {
            continue;
        }
        // Where the operand is next written: its first later appearance has to be that write, in the same block.
        let after = &clean[end..part.end - 1];
        let mut limit = part.end - 1;
        if let Some(m) = word(&x).search(after, 0) {
            let (s, e) = (end + m[0].unwrap(), end + m[1].unwrap());
            if !assigned_at(clean, e) {
                continue;
            }
            // Never leaving the statement's block on the way, and back at its depth: an unconditional write.
            let between = &clean[end..s];
            let opened = between.iter().filter(|&&c| c == '{').count();
            if leaves_block(between) || opened != between.iter().filter(|&&c| c == '}').count() {
                continue;
            }
            // The rest of that assignment still reads the old value: rename there too.
            limit = match (e..part.end).find(|&k| clean[k] == ';') {
                Some(k) => k,
                None => continue,
            };
        }
        let mut edits = vec![(ts, te, cs(&x))];
        let mut faithful = true;
        for m in word(&t).find_all(&clean[end..part.end]) {
            let (s, e) = (end + m[0].unwrap(), end + m[1].unwrap());
            if s >= limit || assigned_at(clean, e) {
                faithful = false;
                break;
            }
            edits.push((s, e, cs(&x)));
        }
        // Every renamed read sits in the statement's own block, so no path skips the statement and reads it.
        if edits.iter().skip(1).any(|&(s, _, _)| leaves_block(&clean[end..s])) {
            faithful = false;
        }
        if !faithful || edits.len() < 2 {
            continue;
        }
        let child = edit(source, &edits);
        if !out.iter().any(|(_, c)| *c == child) {
            out.push((FAMILY.to_string(), child));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_into_dying_operand.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void g(s32);
void f(u8 *p) {
    s32 x;
    s32 t;
    s32 v;
    x = *(s16 *)(p + 0x222); t = x * *(s32 *)(p + 0x1F4);
    do { v = t; } while (0);
    if (t < 0) {
        v = t + 0xFFF;
    }
    x = v >> 0xC;
    g(x);
}";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_product_into_its_operand() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("x = x * *(s32 *)(p + 0x1F4);"));
        assert!(out[0].contains("do { v = x; } while (0);"));
        assert!(out[0].contains("if (x < 0) {\n        v = x + 0xFFF;"));
        assert!(out[0].contains("x = v >> 0xC;\n    g(x);"));
    }

    #[test]
    fn works_inside_a_define_body_and_when_the_operand_is_never_written_again() {
        let src = SRC.replace("    x = v >> 0xC;\n    g(x);\n", "    g(v);\n");
        assert_eq!(texts(&src).len(), 1);
        let src = SRC.replace("    s32 v;\n", "    s32 v;\n#define w v\n");
        assert_eq!(texts(&src).len(), 1);
    }

    #[test]
    fn declines_when_unfaithful() {
        // The operand is read again before its next write.
        assert!(texts(&SRC.replace("v = t + 0xFFF;", "v = t + x;")).is_empty());
        // The temporary is read after the operand's next write.
        assert!(texts(&SRC.replace("g(x);", "g(t);")).is_empty());
        // The operand's next write is conditional.
        assert!(texts(&SRC.replace("    x = v >> 0xC;\n", "    if (v) { x = v >> 0xC; }\n")).is_empty());
        // Different types, a loop, an address taken.
        assert!(texts(&SRC.replace("    s32 t;", "    s16 t;")).is_empty());
        assert!(texts(&SRC.replace("g(x);", "while (v) v--; g(x);")).is_empty());
        assert!(texts(&SRC.replace("g(x);", "g(x); g(*&t);")).is_empty());
        // A label or jump after the statement could reach it twice or skip it.
        assert!(texts(&SRC.replace("    g(x);", "    if (v) goto out;\n    g(x);\nout:;")).is_empty());
    }

    #[test]
    fn a_forward_goto_before_the_statement_is_fine() {
        let src = SRC.replace("    x = *(s16 *)", "    if (p[0]) goto tail;\n    p[1] = 0;\ntail:\n    x = *(s16 *)");
        assert_eq!(texts(&src).len(), 1);
    }
}
