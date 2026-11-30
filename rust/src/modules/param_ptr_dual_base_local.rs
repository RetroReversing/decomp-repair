//! Rust-only repair: split a pointer parameter used with two different row offsets in a loop
//! into a local base copy (`base2 = arg0;`).
//!
//! When an in-place 2D buffer transform computes both `src = arg0 + y * stride1` and
//! `dst = arg0 + y * stride2`, GCC often keeps a second register copy (`move $t6, $a0`)
//! for one of the two base pointers.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_ptr_dual_base_local",
    families: &["param_ptr_dual_base_local"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_ptr_dual_base_local";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);
    if body_str.contains("__repair_base2_") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match two consecutive row-pointer assignments from the same base:
    // `p1 = base + off1; p2 = base + off2;`
    let pat = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*\+\s*({IDENT})\s*;\s*({IDENT})\s*=\s*\2\s*\+\s*({IDENT})\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let p1 = to_string(group(clean, &m, 1));
        let base = to_string(group(clean, &m, 2));
        let off1 = to_string(group(clean, &m, 3));
        let p2 = to_string(group(clean, &m, 4));
        let off2 = to_string(group(clean, &m, 5));
        if off1 == off2 {
            continue;
        }
        let alias = format!("__repair_base2_{base}");
        let insert_pos = part.opening + 1;
        let decl = format!("\n    __typeof__({base}) {alias} = {base};");
        let repl1 = format!("{p1} = {alias} + {off1}; {p2} = {base} + {off2};");
        push(edit(
            source,
            &[
                (insert_pos, insert_pos, cs(&decl)),
                (m[0].unwrap(), m[1].unwrap(), cs(&repl1)),
            ],
        ));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_ptr_dual_base_local.variants" => {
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
    fn splits_dual_base_pointer() {
        let src = cs("void func(s32 arg0, s32 a, s32 b) {\n    s32 p1, p2;\n    p1 = arg0 + a;\n    p2 = arg0 + b;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__repair_base2_arg0 = arg0;") && to_string(t).contains("p1 = __repair_base2_arg0 + a;")));
    }
}
