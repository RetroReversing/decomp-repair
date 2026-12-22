//! Rust-only repair: hoist a constant pointer offset `(s8 *)ptr + K` out of a guarded loop
//! when target computes `addiu $reg, $v0, K` before the loop guard.
//!
//! Matches `func_800299DC` where `(s8 *)temp_v0 + 4` was inside the inner loop instead of
//! hoisted before `if (temp_t0 != 0)`.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hoist_loop_base_ptr_offset",
    families: &["hoist_loop_base_ptr_offset"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "hoist_loop_base_ptr_offset";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__loop_base") || !body.contains("if (") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let if_re = re(r"\bif\s*\([^)]+\)\s*\{");
    let offset_re = re(&format!(
        r"\(\s*s8\s*\*\s*\)\s*({IDENT})\s*\+\s*(\d+)"
    ));

    for im in finditer(&if_re, clean, part.opening, part.end) {
        let if_pos = im[0].unwrap();
        let after_if = to_string(&source[if_pos..part.end]);
        let after_chars = cs(&after_if);
        for om in finditer(&offset_re, &after_chars, 0, after_chars.len()) {
            let ptr = to_string(group(&after_chars, &om, 1));
            let k = to_string(group(&after_chars, &om, 2));
            // the pointer has to be set where the hoisted copy is taken, and stay as it is from there on
            let changes = re(&format!(
                r"(?<![\w.>]){ptr}\s*(?:(?:[-+*/%|&^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{ptr}(?![\w\[.]|\s*->)"
            ));
            if changes.search(&after_chars, 0).is_some() {
                continue;
            }
            let set_before = re(&format!(r"(?<![\w.>]){ptr}\s*=(?!=)")).search(&clean[part.opening..if_pos], 0).is_some()
                || re(&format!(r"\b{ptr}\s*[,)]")).search(&clean[..part.opening], 0).is_some();
            if !set_before {
                continue;
            }
            let full_match = to_string(&after_chars[om[0].unwrap()..om[1].unwrap()]);
            let new_after = after_if.replace(&full_match, "__loop_base");
            if new_after != after_if {
                let mut cand = String::new();
                cand.push_str(&to_string(&source[..if_pos]));
                cand.push_str(&format!("{{ s8 *__loop_base = (s8 *){ptr} + {k};\n    "));
                cand.push_str(&new_after);
                cand.push_str(" }");
                cand.push_str(&to_string(&source[part.end..]));
                push(cs(&cand));
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoist_loop_base_ptr_offset.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_the_loop_reassigns_is_not_hoisted() {
        let src = cs("void func(s32 n, s32 *p, u32 *base) {\n    u32 *t;\n    if (n != 0) {\n        do {\n            t = base + n;\n            *p = (s32)((s8 *) t + 4 + n);\n        } while (--n);\n    }\n}\n");
        assert!(variants(&src, &cs("func")).is_empty());
    }

    #[test]
    fn hoists_base_ptr_offset_before_loop_guard() {
        let src = cs(
            "void func(u32 *temp_v0, s32 n, s32 *p) {\n    if (n != 0) {\n        *p = (s32)((s8 *) temp_v0 + 4 + (*p << 6));\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("s8 *__loop_base = (s8 *)temp_v0 + 4;")));
    }
}
