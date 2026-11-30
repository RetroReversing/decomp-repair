//! Rust-only repair: rewrite `u16`-indexed global function-table cursor dispatches
//! with 1–3 `f32` arguments into typed cursor-advance + table call form.
//!
//! Matches `func_8001EB24`, `func_8001EB74`, and `func_8001EBD8` under
//! `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_fntable_float_cursor_dispatch",
    families: &["global_fntable_float_cursor_dispatch"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_fntable_float_cursor_dispatch";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__gfcd_p") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match 3-float cursor advance:
    //   `f1 = *(f32 *)(p + 1); f2 = *(f32 *)(p + 2); f3 = *(f32 *)(p + 3); *arg1 = p + 4;`
    let pat3 = re(&format!(
        r"({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\(({IDENT})\s*\+\s*1\)\s*;\s*({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\({IDENT}\s*\+\s*2\)\s*;\s*({IDENT})\s*=\s*\*\(f32\s*\*\)\s*\({IDENT}\s*\+\s*3\)\s*;\s*\*({IDENT})\s*=\s*{IDENT}\s*\+\s*4\s*;"
    ));
    for m in finditer(&pat3, clean, part.opening, part.end) {
        let f1 = to_string(group(clean, &m, 1));
        let p = to_string(group(clean, &m, 2));
        let f2 = to_string(group(clean, &m, 3));
        let f3 = to_string(group(clean, &m, 4));
        let cur = to_string(group(clean, &m, 5));
        let repl = cs(&format!(
            "{{ s32 *__gfcd_p = {p}; *{cur} = __gfcd_p + 1; {f1} = *(f32 *)(*{cur}); *{cur} = __gfcd_p + 2; {f2} = *(f32 *)(*{cur}); *{cur} = __gfcd_p + 3; {f3} = *(f32 *)(*{cur}); *{cur} = __gfcd_p + 4; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_fntable_float_cursor_dispatch.variants" => {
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
    fn rewrites_three_float_cursor_advance() {
        let src = cs(
            "s32 func(void *arg0, s32 **arg1) {\n    s32 *p = *arg1;\n    f32 f1, f2, f3;\n    f1 = *(f32 *)(p + 1);\n    f2 = *(f32 *)(p + 2);\n    f3 = *(f32 *)(p + 3);\n    *arg1 = p + 4;\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("*arg1 = __gfcd_p + 3; f3 = *(f32 *)(*arg1);")));
    }
}
