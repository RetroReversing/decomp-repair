//! Rust-only repair: rewrite `M2C_FIELD` vtable cursor dispatches that advance
//! a word cursor `*arg1` across 1 or 2 `f32` arguments into typed cursor-advance
//! + vtable call form.
//!
//! Matches `func_80001084` (1-float) and `func_800010D8` (2-float) under
//! `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_cursor_vtable_dispatch",
    families: &["float_cursor_vtable_dispatch"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_cursor_vtable_dispatch";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__fcv_p") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match 1-float cursor advance:
    //   `p = *arg1; idx = *p; *arg1 = p + 1; f = *(f32 *)(*arg1); *arg1 = p + 2;`
    // or m2c's `M2C_FIELD` equivalent where `*arg1` is advanced by 4 then 4 (or 8).
    let pat1 = re(&format!(
        r"({IDENT})\s*=\s*\*({IDENT})\s*;\s*\*({IDENT})\s*=\s*{IDENT}\s*\+\s*1\s*;\s*({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\(\*?{IDENT}(?:\s*\+\s*1)?\)\s*;\s*\*{IDENT}\s*=\s*{IDENT}\s*\+\s*2\s*;"
    ));
    for m in finditer(&pat1, clean, part.opening, part.end) {
        let p = to_string(group(clean, &m, 1));
        let cur = to_string(group(clean, &m, 2));
        let fvar = to_string(group(clean, &m, 4));
        let repl = cs(&format!(
            "{{ s32 *__fcv_p = *{cur}; *{cur} = __fcv_p + 1; {fvar} = *(f32 *)(*{cur}); *{cur} = __fcv_p + 2; {p} = __fcv_p; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    // Match 2-float cursor advance:
    //   `f1 = *(f32 *)(p + 1); f2 = *(f32 *)(p + 2); *arg1 = p + 3;`
    let pat2 = re(&format!(
        r"({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\(({IDENT})\s*\+\s*1\)\s*;\s*({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\({IDENT}\s*\+\s*2\)\s*;\s*\*({IDENT})\s*=\s*{IDENT}\s*\+\s*3\s*;"
    ));
    for m in finditer(&pat2, clean, part.opening, part.end) {
        let f1 = to_string(group(clean, &m, 1));
        let p = to_string(group(clean, &m, 2));
        let f2 = to_string(group(clean, &m, 3));
        let cur = to_string(group(clean, &m, 4));
        let repl = cs(&format!(
            "{{ s32 *__fcv_p = {p}; *{cur} = __fcv_p + 1; {f1} = *(f32 *)(*{cur}); *{cur} = __fcv_p + 2; {f2} = *(f32 *)(*{cur}); *{cur} = __fcv_p + 3; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cursor_vtable_dispatch.variants" => {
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
    fn rewrites_two_float_cursor_advance() {
        let src = cs(
            "s32 func(void *arg0, s32 **arg1) {\n    s32 *p = *arg1;\n    f32 f1, f2;\n    f1 = *(f32 *)(p + 1);\n    f2 = *(f32 *)(p + 2);\n    *arg1 = p + 3;\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("*arg1 = __fcv_p + 1; f1 = *(f32 *)(*arg1);")));
    }
}
