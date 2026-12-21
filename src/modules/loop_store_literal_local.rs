//! Rust-only repair: a literal a loop stores to a global and compares it with (`D_x = 0xF0;` twice and `if (D_x == 0xF0)`),
//! written as a local set once at the top of the function (`s32 cap = 0xF0;`), and in a second child also the global's
//! m2c negation through a volatile cast (`*(volatile s32 *)&D_x = (s32)(0u - (u32)D_x);`) written plainly (`D_x = -D_x;`).
//!
//! An SN64 GCC 2.7.2 renderer loop (1,083 instructions, `-O2`) holds the 0xF0 in a saved register for the whole loop
//! (`addiu $s7, $zero, 0xF0` in the preheader, then `sw $s7` and `beq .., $s7`). With literals, cse makes each one an
//! immediate at its use and nothing is held; a local set once is a pseudo of its own that lives across the loop, and
//! gets the register. The volatile negation m2c writes for `D_x = -D_x` re-reads the global through a cast the target
//! never had: the local alone gave 1360 -> 910, the plain negation alone 1360 -> 1700, and the two together 655, so the
//! second child takes both. No family offered either step: `loop_call_constant_local` reads call arguments only, and the
//! volatile families drop the cast without the local.
//!
//! For each global (an identifier with no local declaration) assigned one literal at least twice, or once and compared
//! (`==`/`!=`) with it, with one of those inside a loop: every such store and comparison names the local instead.
//!
//! One more child also names the local at every other store of that literal to a global (or a constant element or member
//! of one) in the same outermost loop. In a 204-instruction N64 main loop the 1 is stored to three globals: with literals
//! loop.c merges them with an inner loop's own 1 into one saved register, and the sites only help together (775 as
//! literals, 115 for the one global, 220 and 425 with one more, 0 with all).
use super::renderer_loop_shapes::{
    apply, assigned_at, close, declaration, declarations_end, fresh, function, identifier, indent_of, innermost_loop, literal,
    loops, occurrences, skip_ws, statement_end, statement_start, token_end, Function, TYPES,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_store_literal_local";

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

/// The literal spans (start, end) a global `g` is assigned or compared with, keyed by value, and the positions inside loops.
fn sites(f: &Function, g: &str) -> Vec<(i64, usize, usize, bool, bool)> {
    let b = f.clean.as_bytes();
    let mut out = vec![];
    for at in occurrences(b, f.open, f.end, g) {
        let after = skip_ws(b, at + g.len());
        let (op_len, store) = if assigned_at(b, at, g.len()) {
            (1, true)
        } else if b.get(after..after + 2).is_some_and(|o| o == b"==" || o == b"!=") {
            (2, false)
        } else {
            continue;
        };
        let lit_at = skip_ws(b, after + op_len);
        let lit_end = token_end(b, lit_at);
        let Some(v) = literal(&f.clean[lit_at..lit_end]) else { continue };
        let next = skip_ws(b, lit_end);
        if store && b.get(next) != Some(&b';') || !store && !matches!(b.get(next), Some(b')') | Some(b'&') | Some(b'|')) {
            continue;
        }
        let looped = innermost_loop(b, f.open, f.end, at).is_some();
        out.push((v, lit_at, lit_end, store, looped));
    }
    out
}

/// `*(volatile T *)&g = (T)(0u - (u32)g);` (spaces aside): the statement's span and `g = -g;` for it.
fn volatile_negations(f: &Function, g: &str) -> Vec<(usize, usize, String)> {
    let b = f.clean.as_bytes();
    let mut out = vec![];
    for at in occurrences(b, f.open, f.end, g) {
        let start = statement_start(b, at);
        let Some(semi) = statement_end(b, start, f.end) else { continue };
        let squeezed: String = f.clean[start..=semi].split_whitespace().collect();
        let neg = ["s32", "int", "s16", "u32", "u16"].iter().any(|t| {
            [format!("*(volatile{t}*)&{g}=({t})(0u-(u32){g});"), format!("*(volatile{t}*)&{g}=({t})(0-{g});")]
                .contains(&squeezed)
        });
        if neg && !out.iter().any(|e: &(usize, usize, String)| e.0 == start) {
            out.push((start, semi + 1, format!("{g} = -{g};")));
        }
    }
    out
}

/// Whether `name` is a parameter or declared in the body, alone or in a list (`s32 i, name;`).
fn local_name(f: &Function, name: &str) -> bool {
    let b = f.clean.as_bytes();
    let head = f.clean[..f.open].rfind([';', '}']).map_or(0, |p| p + 1);
    !occurrences(b, head, f.open, name).is_empty()
        || occurrences(b, f.open, f.end, name).into_iter().any(|at| {
            let start = statement_start(b, at);
            let word = token_end(b, start);
            let next = b.get(skip_ws(b, word)).copied().unwrap_or(b';');
            // `T name`, `T *name`, `T a, name`: two names in a row, or a `*` after the first, start a declaration
            start < at && (TYPES.contains(&&f.clean[start..word]) || word > start && (next == b'*' || super::renderer_loop_shapes::is_ident(next)))
        })
}

/// Whether the source declares the global as a float or a pointer, where an integer local is another program or a warning.
fn float_or_pointer(f: &Function, name: &str) -> bool {
    let b = f.clean.as_bytes();
    occurrences(b, 0, f.open, name).into_iter().any(|at| {
        let head = f.clean[..at].trim_end();
        head.ends_with('*') || ["f32", "f64", "float", "double"].iter().any(|t| head.ends_with(t))
    })
}

/// The literals of value `v` stored as whole statements to a global, its constant element or its member inside `b[from..to]`.
fn other_stores(f: &Function, v: i64, from: usize, to: usize) -> Vec<(usize, usize)> {
    let b = f.clean.as_bytes();
    let mut out = vec![];
    for eq in (from..to).filter(|&i| b[i] == b'=' && b[i + 1] != b'=') {
        let start = statement_start(b, eq);
        let root = token_end(b, start);
        if start < from || !identifier(&f.clean[start..root]) {
            continue;
        }
        let mut at = skip_ws(b, root);
        loop {
            if b[at] == b'[' {
                let Some(end) = close(b, at) else { break };
                if literal(&f.clean[at + 1..end - 1]).is_none() {
                    break;
                }
                at = skip_ws(b, end);
            } else if b[at] == b'.' {
                at = skip_ws(b, token_end(b, skip_ws(b, at + 1)));
            } else {
                break;
            }
        }
        let lit = skip_ws(b, eq + 1);
        let end = token_end(b, lit);
        let name = &f.clean[start..root];
        if at == eq && literal(&f.clean[lit..end]) == Some(v) && b.get(skip_ws(b, end)) == Some(&b';')
            && !local_name(f, name) && !float_or_pointer(f, name)
        {
            out.push((lit, end));
        }
    }
    out
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let b = f.clean.as_bytes();
    let mut globals: Vec<String> = vec![];
    let mut i = f.open;
    while i < f.end {
        let e = token_end(b, i);
        if e > i && (i == 0 || !super::renderer_loop_shapes::is_ident(b[i - 1])) {
            let word = &f.clean[i..e];
            if identifier(word) && !globals.iter().any(|g| g == word) && declaration(&f, word).is_none()
                && assigned_at(b, i, word.len())
            {
                globals.push(word.to_string());
            }
            i = e;
        } else {
            i += 1;
        }
    }
    let local = fresh(&f.text, "cap");
    let decl_at = declarations_end(&f);
    let indent = indent_of(&f.text, decl_at);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for g in globals {
        let found = sites(&f, &g);
        let mut values: Vec<i64> = vec![];
        for &(v, ..) in &found {
            let of: Vec<_> = found.iter().filter(|s| s.0 == v).collect();
            let stores = of.iter().filter(|s| s.3).count();
            if !values.contains(&v) && stores >= 1 && of.len() >= 2 && of.iter().any(|s| s.4) {
                values.push(v);
            }
        }
        for v in values {
            let lit = found.iter().find(|s| s.0 == v).map(|s| f.text[s.1..s.2].to_string()).unwrap();
            let ty = if v > 0x7FFF_FFFF { "u32" } else { "s32" };
            let mut edits: Vec<(usize, usize, String)> =
                found.iter().filter(|s| s.0 == v).map(|s| (s.1, s.2, local.clone())).collect();
            edits.push((decl_at, decl_at, format!("{ty} {local} = {lit};\n{indent}")));
            if let Some(child) = apply(&f.text, edits.clone()) {
                out.push((cs(FAMILY), cs(&child)));
            }
            let around = loops(b, f.open, f.end);
            let outermost = found.iter().filter(|s| s.0 == v).filter_map(|s| {
                around.iter().filter(|l| l.1 < s.1 && s.1 < l.2).max_by_key(|l| l.2 - l.1)
            });
            let mut every = edits.clone();
            for l in outermost {
                for (start, end) in other_stores(&f, v, l.1, l.2) {
                    if !every.iter().any(|e| e.0 == start) {
                        every.push((start, end, local.clone()));
                    }
                }
            }
            if every.len() > edits.len() {
                if let Some(child) = apply(&f.text, every) {
                    out.push((cs(FAMILY), cs(&child)));
                }
            }
            let negations = volatile_negations(&f, &g);
            if !negations.is_empty() {
                edits.extend(negations);
                if let Some(child) = apply(&f.text, edits) {
                    out.push((cs(FAMILY), cs(&child)));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_store_literal_local.variants" => {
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

    const SRC: &str = "void f(void) {\n    s32 i;\n\n    i = 0;\n    do {\n        if (D_lim >= 0xF1) {\n            D_lim = 0xF0;\n        }\n        if (D_lim == 0xF0) {\n            *(volatile s32 *)&D_lim = (s32)(0u - (u32)D_lim);\n        }\n        i += 1;\n    } while (i < 4);\n    D_lim = 0xF0;\n}\n";

    #[test]
    fn holds_the_stored_and_compared_literal_in_a_local() {
        let out = run(SRC);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].starts_with("void f(void) {\n    s32 i;\n\n    s32 cap = 0xF0;\n    i = 0;\n"), "{}", out[0]);
        assert!(out[0].contains("D_lim = cap;\n        }\n        if (D_lim == cap) {\n            *(volatile"), "{}", out[0]);
        assert!(out[0].contains("    } while (i < 4);\n    D_lim = cap;\n"), "{}", out[0]);
        assert!(out[0].contains("D_lim >= 0xF1"), "{}", out[0]);
        assert!(out[1].contains("if (D_lim == cap) {\n            D_lim = -D_lim;\n        }"), "{}", out[1]);
    }

    #[test]
    fn needs_a_loop_and_two_uses_of_the_value() {
        assert!(run("void f(void) {\n    D_lim = 0xF0;\n    if (D_lim == 0xF0) {\n        g();\n    }\n}\n").is_empty());
        assert!(run("void f(void) {\n    s32 i;\n    do {\n        D_lim = 0xF0;\n        i++;\n    } while (i);\n}\n").is_empty());
        // a local is not a global
        assert!(run("void f(void) {\n    s32 x;\n    do {\n        x = 5;\n        if (x == 5) g();\n    } while (h());\n}\n").is_empty());
    }

    const PHASES: &str = "extern s16 gPhase;\nextern u8 gSlots[];\nextern f32 gScale;\nextern s32 *gNext;\n\nvoid f(void) {\n    s32 i, n;\n\n    gPhase = 0;\n    while (1) {\n        gBusy = 0;\n        if (step()) {\n            gBusy = 1;\n        }\n        while (gLeft) {\n            if (work() != 1) {\n                break;\n            }\n        }\n        if (gBusy == 1) {\n            n = 1;\n        }\n        gPhase = 1;\n        gSlots[0] = 1;\n        gMenu.open = 1;\n        gSlots[n] = 1;\n        gSlots[1] = 2;\n        gScale = 1;\n        gNext = 1;\n        send(1);\n    }\n}\n";

    #[test]
    fn also_names_the_local_at_the_loops_other_global_stores() {
        let out = run(PHASES);
        assert_eq!(out.len(), 2, "{out:#?}");
        assert!(out[0].contains("gBusy = cap;") && out[0].contains("gPhase = 1;\n        gSlots[0] = 1;"), "{}", out[0]);
        assert!(out[1].contains("            gBusy = cap;\n") && out[1].contains("if (gBusy == cap) {\n            n = 1;"), "{}", out[1]);
        assert!(out[1].contains("        gPhase = cap;\n        gSlots[0] = cap;\n        gMenu.open = cap;\n        gSlots[n] = 1;\n        gSlots[1] = 2;\n        gScale = 1;\n        gNext = 1;\n        send(1);\n"), "{}", out[1]);
        // before the loop, and the inner loop's compare with a call's result
        assert!(out[1].contains("    gPhase = 0;\n    while (1) {") && out[1].contains("work() != 1"), "{}", out[1]);
    }

    #[test]
    fn other_stores_need_a_global_that_qualifies() {
        // nothing is stored and compared, so there is no local to share
        assert!(run(&PHASES.replace("gBusy == 1", "gBusy")).is_empty());
        // no other store: today's child only
        let alone = PHASES.replace("        gPhase = 1;\n        gSlots[0] = 1;\n        gMenu.open = 1;\n", "");
        assert_eq!(run(&alone).len(), 1);
    }
}
