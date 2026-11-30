//! Rust-only repair: rewrite m2c's backward constant-fill `do { *p = V; i--; p -= 4; } while (i >= 0);`
//! into a forward `for` loop.
//!
//! GCC 2.7.2 strength-reduces `for (i = 0; i < N; i++) arr[i] = VAL;` into a countdown loop
//! from `N - 1` down to `0` stepping a pointer backwards.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "reverse_const_fill_to_forward_for",
    families: &["reverse_const_fill_to_forward_for"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "reverse_const_fill_to_forward_for";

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
        r"do\s*\{{\s*\*({IDENT})\s*=\s*(-?(?:0x[0-9A-Fa-f]+|[0-9]+))\s*;\s*({IDENT})\s*-=\s*1\s*;\s*\1\s*-=\s*(4|1)\s*;\s*\}}\s*while\s*\(\s*\3\s*>=\s*0\s*\)\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let ptr = to_string(group(clean, &m, 1));
        let val = to_string(group(clean, &m, 2));
        let idx = to_string(group(clean, &m, 3));
        let repl = format!("for (; {idx} >= 0; {idx}--, {ptr}--) {{ *{ptr} = {val}; }}");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reverse_const_fill_to_forward_for.variants" => {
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
    fn rewrites_reverse_const_fill() {
        let src = cs("void func(s32 *p) {\n    s32 i = 11;\n    do { *p = -1; i -= 1; p -= 4; } while (i >= 0);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("for (; i >= 0; i--, p--) { *p = -1; }")));
    }
}
