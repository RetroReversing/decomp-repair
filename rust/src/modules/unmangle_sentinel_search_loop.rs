//! Rust-only repair: unmangle an m2c sentinel-terminated linear search loop back into a clean `while` loop.
//!
//! When m2c lifts a loop like `while (*p != target) { if (*p == -1) goto miss; p++; i++; }`
//! (e.g. `func_8001413C` in A Bug's Life), it can split the initial `*p != target` guard and emit
//! a `for (;;)` loop with `(s8 *)p += 4;` and a cached `v = *p;`, dropping the second load of `*p`.
//! Rewriting that shape back into a clean `while (*p != target)` restores the exact GCC codegen.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unmangle_sentinel_search_loop",
    families: &["unmangle_sentinel_search_loop"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unmangle_sentinel_search_loop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"if\s*\(\s*\*({IDENT})\s*!=\s*({IDENT})\s*\)\s*\{{\s*({IDENT})\s*=\s*\*\1\s*;\s*for\s*\(\s*;\s*;\s*\)\s*\{{\s*\(\s*s8\s*\*\s*\)\s*\1\s*\+=\s*4\s*;\s*if\s*\(\s*\3\s*!=\s*(-?[0-9xXa-fA-F]+)\s*\)\s*\{{\s*(?:do\s*\{{\s*)*\3\s*=\s*\*\1\s*;\s*(?:\}}\s*while\s*\(\s*0\s*\)\s*;\s*)*({IDENT})\s*\+=\s*1\s*;\s*if\s*\(\s*\3\s*==\s*\2\s*\)\s*\{{\s*goto\s+{IDENT}\s*;\s*\}}\s*continue\s*;\s*\}}\s*break\s*;\s*\}}\s*goto\s+({IDENT})\s*;\s*\}}"
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let ptr = to_string(group(clean, &m, 1));
        let target = to_string(group(clean, &m, 2));
        let sentinel = to_string(group(clean, &m, 4));
        let idx = to_string(group(clean, &m, 5));
        let miss_label = to_string(group(clean, &m, 6));

        let replacement = format!(
            "while (*{ptr} != {target}) {{\n            if (*{ptr} == {sentinel}) {{\n                goto {miss_label};\n            }}\n            {ptr}++;\n            {idx}++;\n        }}"
        );
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&replacement))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unmangle_sentinel_search_loop.variants" => {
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
    fn unmangles_sentinel_search_loop() {
        let src = cs(
            "void func(s32 *p, s32 arg1) {\n    s32 i = 0;\n    s32 v;\n    if (*p != arg1) {\n        v = *p;\n        for (;;) {\n            (s8 *)p += 4;\n            if (v != -1) {\n                v = *p;\n                i += 1;\n                if (v == arg1) {\n                    goto found;\n                }\n                continue;\n            }\n            break;\n        }\n        goto miss;\n    }\nfound:\n    return;\nmiss:\n    return;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("while (*p != arg1)")));
    }
}
