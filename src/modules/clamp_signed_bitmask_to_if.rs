//! Rust-only repair: rewrite m2c's branchless clamp `t = x & ((s32) ~x >> 0x1F);` into `if (x < 0) x = 0;`.
//!
//! GCC 2.7.2 compiles `if (x < 0) x = 0;` into `nor/sra/and`, which m2c decompiles as
//! `x & ((s32) ~x >> 0x1F)`. Restoring the `if` lets GCC regenerate the exact clamp cleanly.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_signed_bitmask_to_if",
    families: &["clamp_signed_bitmask_to_if"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "clamp_signed_bitmask_to_if";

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
        r"({IDENT})\s*=\s*({IDENT})\s*&\s*\(\s*\(s32\)\s*~\2\s*>>\s*(?:0x1F|31)\s*\)\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let dst = to_string(group(clean, &m, 1));
        let src = to_string(group(clean, &m, 2));
        let repl = format!("{dst} = {src}; if ({dst} < 0) {{ {dst} = 0; }}");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_signed_bitmask_to_if.variants" => {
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
    fn rewrites_branchless_clamp_to_if() {
        let src = cs("s16 func(s16 x) {\n    s16 t;\n    t = x & ((s32) ~x >> 0x1F);\n    return t;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("t = x; if (t < 0) { t = 0; }")));
    }
}
