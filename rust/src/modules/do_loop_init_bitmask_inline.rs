//! Rust-only repair: inline a `0 & mask` loop-carried bitmask temporary into the loop body.
//!
//! Rewrites:
//!   var = 0 & mask;
//!   do {
//!       idx += 1;
//!       ... + var ...;
//!       var = idx & mask;
//!   } while (cond);
//! into:
//!   do {
//!       ... + (idx & mask) ...;
//!       idx += 1;
//!   } while (cond);
//! (exact 0-score match on A Bug's Life `func_8002B708`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "do_loop_init_bitmask_inline",
    families: &["do_loop_init_bitmask_inline"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "do_loop_init_bitmask_inline";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*0\s*&\s*([0-9A-Fa-fx]+)\s*;\n([ \t]*)do\s*\{{\n([ \t]*)({IDENT})\s*\+=\s*1\s*;\n([^\n;]+;\n)[ \t]*\2\s*=\s*\6\s*&\s*\3\s*;\n([ \t]*)\}}\s*while"
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 2));
        let mask = to_string(group(clean, &m, 3));
        let do_indent = to_string(group(clean, &m, 4));
        let body_indent = to_string(group(clean, &m, 5));
        let idx = to_string(group(clean, &m, 6));
        let stmt = to_string(group(clean, &m, 7));
        let close_indent = to_string(group(clean, &m, 8));
        if !stmt.contains(&var) {
            continue;
        }
        let new_stmt = stmt.replace(&var, &format!("({idx} & {mask})"));
        let repl = format!(
            "{do_indent}do {{\n{new_stmt}{body_indent}{idx} += 1;\n{close_indent}}} while"
        );
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "do_loop_init_bitmask_inline.variants" => {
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
    fn inlines_loop_bitmask_temp() {
        let src = cs(
            "void func(s32 s2) {\n    s32 i = 0;\n    u8 a3;\n    a3 = 0 & 1;\n    do {\n        i += 1;\n        foo(s2 + a3);\n        a3 = i & 1;\n    } while (i < 5);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("foo(s2 + (i & 1));\n        i += 1;")));
    }
}
