//! Rust-only repair: a loop's pointer or counter step (`p += 0x54;` in the straight-line tail of a `do { } while` body)
//! read into a copy behind a one-shot loop first (`do { old = p; } while (0);`) and set from the copy where the step was
//! (`p = old + 0x54;`), the copy at the start of the tail and, in a second child, just before the step.
//!
//! An SN64 GCC 2.7.2 renderer loop (1,083 instructions, `-O2`) walks an array of 0x54-byte records with a pointer it
//! hands to a dozen calls and dereferences forty times. Written as `p += 0x54`, strength_reduce makes the pointer a
//! basic induction variable and combines every address taken from it into new registers (60 -> about 17,000). Set from
//! a copy it is no induction variable, as in the target. The one-shot loop is a scheduling barrier (sched.c makes the
//! insn after a NOTE_INSN_LOOP_BEG depend on everything before it in the block): at the start of the tail it holds the
//! latch's loads in the order the target issues them, which a barrier right before the step did not (60 -> 0). No family
//! wrote the copy: `loop_tail_update_order` and `induction_step_fences` move or fence the step and keep `+=`.
//!
//! The step: `x += K;` or `x = x + K;` (K a literal, x a local with a declaration) at the top level of a `do` loop's
//! body, after its last compound statement and its last label.
use super::renderer_loop_shapes::{
    apply, close, declaration, declarations_end, fresh, function, indent_of, is_ident, literal, loops, skip_ws,
    statement_end, token_end, word_at, Function,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "induction_copy_barrier";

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

/// Where the straight-line tail of the body `b[open+1..end-1]` starts: past its last top-level compound statement (and
/// a `while (..);` or label that follows it).
fn tail_start(b: &[u8], open: usize, end: usize) -> usize {
    let mut at = open + 1;
    let mut i = open + 1;
    while i < end - 1 {
        match b[i] {
            b'(' | b'[' => i = close(b, i).unwrap_or(end),
            b'{' => {
                i = close(b, i).unwrap_or(end);
                at = skip_ws(b, i);
                if word_at(b, at, "while") {
                    if let Some(semi) = statement_end(b, at, end) {
                        at = semi + 1;
                    }
                }
                continue;
            }
            _ => i += 1,
        }
    }
    skip_ws(b, at)
}

/// A label (`name:`) at `at`.
fn label_at(b: &[u8], at: usize) -> Option<usize> {
    let e = token_end(b, at);
    let colon = skip_ws(b, e);
    (e > at && b.get(colon) == Some(&b':') && b.get(colon + 1) != Some(&b':') && !word_at(b, at, "default"))
        .then(|| skip_ws(b, colon + 1))
}

/// `(x, K text, step start, step end past `;`)` for each step statement in `b[from..to]`.
fn steps(f: &Function, from: usize, to: usize) -> Vec<(String, String, usize, usize)> {
    let b = f.clean.as_bytes();
    let mut out = vec![];
    let mut at = skip_ws(b, from);
    while at < to {
        let Some(semi) = statement_end(b, at, to) else { break };
        let squeezed: String = f.clean[at..semi].split_whitespace().collect();
        let e = token_end(b, at);
        let x = &f.clean[at..e];
        let k = squeezed
            .strip_prefix(&format!("{x}+="))
            .or_else(|| squeezed.strip_prefix(&format!("{x}={x}+")))
            .filter(|k| literal(k).is_some());
        if let Some(k) = k {
            if e > at && (at == 0 || !is_ident(b[at - 1])) && declaration(f, x).is_some() {
                out.push((x.to_string(), k.to_string(), at, semi + 1));
            }
        }
        at = skip_ws(b, semi + 1);
    }
    out
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let b = f.clean.as_bytes();
    let decl_at = declarations_end(&f);
    let decl_indent = indent_of(&f.text, decl_at);
    let old = fresh(&f.text, "old");
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (start, open, end, _) in loops(b, f.open, f.end) {
        if !word_at(b, start, "do") {
            continue;
        }
        // past the last label of the tail: a jump to it must not skip the copy
        let mut tail = tail_start(b, open, end);
        let mut at = tail;
        while at < end - 1 {
            if let Some(past) = label_at(b, at) {
                tail = past;
                at = past;
                continue;
            }
            match statement_end(b, at, end - 1) {
                Some(semi) => at = skip_ws(b, semi + 1),
                None => break,
            }
        }
        for (x, k, at, stop) in steps(&f, tail, end - 1) {
            let Some((ty, ..)) = declaration(&f, &x) else { continue };
            let ind = indent_of(&f.text, at);
            let barrier = format!("do {{ {old} = {x}; }} while (0);\n{ind}");
            for place in [tail, at] {
                let step = format!("{x} = {old} + {k};");
                let mut edits =
                    vec![(decl_at, decl_at, format!("{ty}{}{old};\n{decl_indent}", if ty.ends_with('*') { "" } else { " " }))];
                if place == at {
                    edits.push((at, stop, format!("{barrier}{step}")));
                } else {
                    edits.push((place, place, barrier.clone()));
                    edits.push((at, stop, step));
                }
                if let Some(child) = apply(&f.text, edits) {
                    let item = (cs(FAMILY), cs(&child));
                    if !out.contains(&item) {
                        out.push(item);
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "induction_copy_barrier.variants" => {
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

    const SRC: &str = "void f(s32 *q) {\n    void *p;\n    s32 i;\n\n    p = q;\n    i = 0;\n    do {\n        if (g(p) != 0) {\n            h(p);\n        }\n        t = q[0];\n        p += 0x54;\n        i += 1;\n    } while (i < 4);\n}\n";

    #[test]
    fn copies_the_step_behind_a_one_shot_loop() {
        let out = run(SRC);
        assert_eq!(out.len(), 4, "{out:#?}");
        assert!(out[0].starts_with("void f(s32 *q) {\n    void *p;\n    s32 i;\n\n    void *old;\n    p = q;"), "{}", out[0]);
        assert!(out[0].contains("        }\n        do { old = p; } while (0);\n        t = q[0];\n        p = old + 0x54;\n        i += 1;\n"), "{}", out[0]);
        assert!(out[1].contains("        t = q[0];\n        do { old = p; } while (0);\n        p = old + 0x54;\n"), "{}", out[1]);
        assert!(out[2].contains("    s32 old;\n") && out[2].contains("i = old + 1;"), "{}", out[2]);
    }

    #[test]
    fn needs_the_step_in_the_tail_without_a_label() {
        assert!(run("void f(void) {\n    s32 i;\n    do {\n        i += 1;\n        if (g()) {\n            h();\n        }\n    } while (i < 4);\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 i;\n    do {\n        if (g()) {\n            goto next;\n        }\n        h();\nnext:\n        i += 1;\n    } while (i < 4);\n}\n").len() == 1);
        assert!(run("void f(void) {\n    s32 i;\n    do {\n        if (g()) {\n            goto next;\n        }\n        h();\n        i += 1;\nnext:\n        k();\n    } while (i < 4);\n}\n").is_empty());
        // not a loop
        assert!(run("void f(void) {\n    s32 i;\n    i += 1;\n}\n").is_empty());
    }
}
