//! Rust-only repair: collapse an m2c do-while loop-tail step temporary back into the loop variable.
//!
//! m2c emits a `temp` local for a stepped loop variable in `do { ... } while (cond);` loops, sometimes separated from
//! the copy-back by a `goto dummy_label_N; dummy_label_N: ;` fence:
//! ```c
//! temp_t2 = (var_s0 + 1) & 0xFF;
//! goto dummy_label_28047;
//! dummy_label_28047:
//! ;
//! var_s0 = temp_t2;
//! } while (temp_t2 < (s32)gNumEmitters);
//! ```
//! Assigning directly to `var_s0` and testing `var_s0` in the `while` condition removes the extra live temporary
//! (and optionally drops the intervening dummy label fence). On an N64 audio emitter cleanup function (IDO 5.3 -O2),
//! collapsing `temp_t2` into `var_s0` took the function from 25 -> 0.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "do_while_step_temp_collapse",
    families: &["do_while_step_temp_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "do_while_step_temp_collapse";

fn span_contains(spans: &[(usize, usize)], s: usize, e: usize) -> bool {
    spans.iter().any(|&(a, b)| s >= a && e <= b)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_from = part.opening;
    let body_end = part.end;

    // Match:
    //   temp = <rhs>;
    //   <optional goto L; L: ; ... fence>
    //   var = temp;
    //   } while (<cond>);
    let tail_re = re(
        r"([ \t]*)([A-Za-z_]\w*)\s*=\s*([^;\n]+);\s*\n((?:[ \t]*(?:goto\s+[A-Za-z_]\w*\s*;|\b[A-Za-z_]\w*\s*:|;)\s*\n)*)([ \t]*)([A-Za-z_]\w*)\s*=\s*\2\s*;\s*\n([ \t]*\}\s*\n?[ \t]*while\s*\()([^;\n]+)(\)\s*;)",
    );

    let mut out = vec![];
    for m in finditer(&tail_re, clean, body_from, body_end) {
        let indent = text(clean, m[2].unwrap(), m[3].unwrap());
        let temp = text(clean, m[4].unwrap(), m[5].unwrap());
        let rhs = text(clean, m[6].unwrap(), m[7].unwrap());
        let middle = text(clean, m[8].unwrap(), m[9].unwrap());
        let var = text(clean, m[12].unwrap(), m[13].unwrap());
        let while_open = text(clean, m[14].unwrap(), m[15].unwrap());
        let cond = text(clean, m[16].unwrap(), m[17].unwrap());
        let while_close = text(clean, m[18].unwrap(), m[19].unwrap());

        if temp == var {
            continue;
        }
        // `rhs` must reference `var` and `cond` must reference `temp`.
        let var_re = re(&format!(r"\b{}\b", var));
        let temp_re = re(&format!(r"\b{}\b", temp));
        if finditer(&var_re, &cs(&rhs), 0, rhs.len()).is_empty() {
            continue;
        }
        if finditer(&temp_re, &cs(&cond), 0, cond.len()).is_empty() {
            continue;
        }

        // Find optional unique declaration of `temp` in function body.
        let decl_re = re(&format!(
            r"[ \t]*(?:s32|int|u32|unsigned int|s16|u16|s8|u8|unsigned short|unsigned char)\s+{t}\s*;[ \t]*\n?",
            t = temp,
        ));
        let decls = finditer(&decl_re, clean, body_from, body_end);
        let mut owned_spans = vec![(m[0].unwrap(), m[1].unwrap())];
        let decl_span = if decls.len() == 1 {
            let sp = (decls[0][0].unwrap(), decls[0][1].unwrap());
            owned_spans.push(sp);
            Some(sp)
        } else {
            None
        };

        // Ensure `temp` is not used anywhere else in the function body.
        let mut used_elsewhere = false;
        for u in finditer(&temp_re, clean, body_from, body_end) {
            if !span_contains(&owned_spans, u[0].unwrap(), u[1].unwrap()) {
                used_elsewhere = true;
                break;
            }
        }
        if used_elsewhere {
            continue;
        }

        // Replace `temp` with `var` in `cond`.
        let cond_chars = cs(&cond);
        let cond_edits: Vec<(usize, usize, Vec<char>)> = finditer(&temp_re, &cond_chars, 0, cond_chars.len())
            .into_iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap(), cs(&var)))
            .collect();
        let new_cond: String = edit(&cond_chars, &cond_edits).into_iter().collect();

        // Variant 1: preserve any intervening label/goto fence.
        let repl_keep = format!("{indent}{var} = {rhs};\n{middle}{while_open}{new_cond}{while_close}");
        let mut edits_keep = vec![(m[0].unwrap(), m[1].unwrap(), cs(&repl_keep))];
        if let Some((ds, de)) = decl_span {
            edits_keep.push((ds, de, vec![]));
        }
        out.push((cs(FAMILY), edit(source, &edits_keep)));

        // Variant 2: if there was an intervening dummy-label/goto fence, also offer stripping it.
        if !middle.trim().is_empty() {
            let repl_drop = format!("{indent}{var} = {rhs};\n{while_open}{new_cond}{while_close}");
            let mut edits_drop = vec![(m[0].unwrap(), m[1].unwrap(), cs(&repl_drop))];
            if let Some((ds, de)) = decl_span {
                edits_drop.push((ds, de, vec![]));
            }
            out.push((cs(FAMILY), edit(source, &edits_drop)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "do_while_step_temp_collapse.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn collapses_step_temp_across_dummy_label_fence() {
        let src = cs(
            "void f(void) {\n  s32 temp_t2;\n  s32 var_s0;\n  var_s0 = 0;\n  do {\n    use(var_s0);\n    temp_t2 = (var_s0 + 1) & 0xFF;\n    goto dummy_label_28047;\n    dummy_label_28047:\n    ;\n    var_s0 = temp_t2;\n  }\n  while (temp_t2 < 10);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let keep = s(&res[0].1);
        assert!(!keep.contains("temp_t2"), "{keep}");
        assert!(keep.contains("var_s0 = (var_s0 + 1) & 0xFF;"), "{keep}");
        assert!(keep.contains("dummy_label_28047:"), "{keep}");
        assert!(keep.contains("while (var_s0 < 10);"), "{keep}");
        let drop = s(&res[1].1);
        assert!(!drop.contains("temp_t2") && !drop.contains("dummy_label_28047"), "{drop}");
        assert!(drop.contains("var_s0 = (var_s0 + 1) & 0xFF;"), "{drop}");
        assert!(drop.contains("while (var_s0 < 10);"), "{drop}");
    }

    #[test]
    fn collapses_plain_step_temp() {
        let src = cs(
            "void f(void) {\n  s32 t;\n  s32 i = 0;\n  do {\n    t = i + 1;\n    i = t;\n  } while (t < 8);\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let out = s(&res[0].1);
        assert!(!out.contains("s32 t;") && out.contains("i = i + 1;") && out.contains("while (i < 8);"), "{out}");
    }

    #[test]
    fn skips_when_temp_used_elsewhere() {
        let src = cs(
            "void f(void) {\n  s32 t;\n  s32 i = 0;\n  do {\n    t = i + 1;\n    i = t;\n  } while (t < 8);\n  use(t);\n}\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
