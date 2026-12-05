//! Rust-only repair: rewrite `-1` to `0xFF` and `s8` parameter to `u8` in `memset`-like calls.
//!
//! When m2c types a byte-fill callee as `void func(s8 *, s8, s32)` and passes `-1`, GCC emits
//! `addiu $a1, $zero, -1` instead of `addiu $a1, $zero, 0xff`. Retyping the `s8` parameter to
//! `u8` and passing `0xFF` matches the target (exact 0-score match on A Bug's Life `func_80048338`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arg_neg1_to_u8_ff",
    families: &["call_arg_neg1_to_u8_ff"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arg_neg1_to_u8_ff";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    // Find prototypes like `void func(s8 *, s8, s32);` (second param `s8`)
    let proto_re = re(&format!(
        r"\b({IDENT})\s*\(\s*([^,;\n]+),\s*s8\s*,([^;\n]+)\)\s*;"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();

    for pm in finditer(&proto_re, clean, 0, part.opening) {
        let callee = to_string(group(clean, &pm, 1));
        let p1 = to_string(group(clean, &pm, 2));
        let p3 = to_string(group(clean, &pm, 3));
        let call_re = re(&format!(
            r"\b{callee}\s*\(\s*([^,;\n]+),\s*-1\s*,([^;\n]+)\)"
        ));
        let calls = finditer(&call_re, clean, part.opening, part.end);
        if calls.is_empty() {
            continue;
        }
        let mut edits = vec![(
            pm[0].unwrap(),
            pm[1].unwrap(),
            cs(&format!("{callee}({p1}, u8,{p3});")),
        )];
        for cm in &calls {
            let a1 = to_string(group(clean, cm, 1));
            let a3 = to_string(group(clean, cm, 2));
            edits.push((
                cm[0].unwrap(),
                cm[1].unwrap(),
                cs(&format!("{callee}({a1}, 0xFF,{a3})")),
            ));
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_neg1_to_u8_ff.variants" => {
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
    fn rewrites_neg1_s8_arg_to_u8_ff() {
        let src = cs(
            "void fill(s8 *, s8, s32);\nvoid func(s8 *p) {\n    fill(p, -1, 0x100);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("fill(s8 *, u8, s32);") && s.contains("fill(p, 0xFF, 0x100)")
        }));
    }
}
