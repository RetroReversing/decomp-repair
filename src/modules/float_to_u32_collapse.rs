//! Rust-only repair: collapse m2c's expanded float-to-unsigned-int (`(u32)f`) branch.
//!
//! GCC MIPS lowers `(u32)f` into a comparison against `2147483648.0f` (`2.1474836e9f`), subtracting it
//! and ORing `0x80000000` on the high path. m2c decompiles that sequence back into an explicit
//! `if (x >= 2.1474836e9f) { v = (s32)(x - 2.1474836e9f) | 0x80000000; ... } else { v = (s32)x; ... }`.
//! Collapsing it back to `(u32)x` lets GCC regenerate the exact `bc1tl`/`trunc.w.s`/`lui 0x8000; or` sequence.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_to_u32_collapse",
    families: &["float_to_u32_collapse"],
    needs: &["source", "name"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_to_u32_collapse";
const THRESH: &str = r"(?:2\.1474836\d*e\+?0*9f?|2147483648\.0*f?)";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let pat = re(&format!(
        r"(?s)([ \t]*)if\s*\(\s*({IDENT})\s*>=\s*{THRESH}\s*\)\s*\{{\s*({IDENT})\s*=\s*\(\s*s32\s*\)\s*\(\s*\2\s*-\s*{THRESH}\s*\)\s*\|\s*0x80000000U?\s*;([^}}]*)\}}\s*else\s*\{{\s*\3\s*=\s*(?:\(\s*(?:u32|unsigned\s+int)\s*\)\s*)?\(\s*s32\s*\)\s*\2\s*;([^}}]*)\}}"
    ));

    for m in finditer(&pat, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let fvar = to_string(group(clean, &m, 2));
        let ivar = to_string(group(clean, &m, 3));
        let tail_a = to_string(group(clean, &m, 4)).trim().to_string();
        let tail_b = to_string(group(clean, &m, 5)).trim().to_string();
        if tail_a != tail_b {
            continue;
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if tail_a.is_empty() {
            let repl = format!("{indent}{ivar} = (u32){fvar};");
            push(edit(source, &[(ms, me, cs(&repl))]));
        } else {
            // Variant 1: assign `ivar = (u32)fvar;` then run the shared tail.
            let repl1 = format!("{indent}{ivar} = (u32){fvar};\n{indent}{tail_a}");
            push(edit(source, &[(ms, me, cs(&repl1))]));
            // Variant 2: inline `(u32)fvar` directly into the shared tail (matches when `ivar` is u16,
            // which would otherwise optimize away `| 0x80000000`).
            let inlined = tail_a.replace(&ivar, &format!("(u32){fvar}"));
            if inlined != tail_a {
                push(edit(source, &[(ms, me, cs(&format!("{indent}{inlined}")))]));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_to_u32_collapse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// m2c writes `(u32) (s32) x` for the low arm when the destination is declared `u32`.
    #[test]
    fn a_u32_cast_low_arm_collapses_too() {
        let source = cs("void f(f32 x) {\n    u32 v;\n    if (x >= 2.1474836e9f) {\n        v = (s32) (x - 2.1474836e9f) | 0x80000000;\n        g(v);\n    } else {\n        v = (u32) (s32) x;\n        g(v);\n    }\n}\n");
        let out: Vec<String> = variants(&source, &cs("f")).into_iter().map(|(_, c)| to_string(&c)).collect();
        assert!(out.iter().any(|c| c.contains("v = (u32)x;\n    g(v);")), "{out:?}");
    }

    #[test]
    fn collapses_expanded_float_to_u32_with_tail_call() {
        let src = cs(
            "void func(void *arg0) {\n\
                 f32 temp_fv1;\n\
                 u16 var_a1;\n\
                 temp_fv1 = M2C_FIELD(arg0, f32 *, 0x120);\n\
                 if (temp_fv1 >= 2.1474836e9f) {\n\
                     var_a1 = (s32) (temp_fv1 - 2.1474836e9f) | 0x80000000;\n\
                     func_80021BEC(arg0, var_a1 & 0xFFFF);\n\
                 } else {\n\
                     var_a1 = (s32) temp_fv1;\n\
                     func_80021BEC(arg0, var_a1 & 0xFFFF);\n\
                 }\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("func_80021BEC(arg0, (u32)temp_fv1 & 0xFFFF);")));
    }
}
