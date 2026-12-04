//! Rust-only repair: swap the first two scaled terms in a 3-term linear index expression.
//!
//! Rewrites `(a * C1) + ((b * C2) + c)` or `a * C1 + b * C2 + c` into `(b * C2) + (a * C1) + c`
//! so GCC masks and shifts the two index parameters in the target's register order.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "linear_3d_index_term_order",
    families: &["linear_3d_index_term_order"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "linear_3d_index_term_order";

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

    let num = r"(?:0x[0-9A-Fa-f]+|[0-9]+)";
    let term = format!(r"(?:\(\s*{IDENT}\s*&\s*{num}\s*\)|{IDENT})\s*\*\s*{num}");
    // Nested form: `(term1) + ((term2) + rest)`
    let pat_nested = re(&format!(r"\(\s*({term})\s*\)\s*\+\s*\(\s*\(\s*({term})\s*\)\s*\+"));
    for m in finditer(&pat_nested, clean, part.opening, part.end) {
        let t1 = to_string(group(clean, &m, 1));
        let t2 = to_string(group(clean, &m, 2));
        if t1 != t2 {
            let repl = format!("({t2}) + (({t1}) +");
            push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
        }
    }

    // Flat form: `term1 + term2 +`
    let pat_flat = re(&format!(r"({term})\s*\+\s*({term})\s*\+"));
    for m in finditer(&pat_flat, clean, part.opening, part.end) {
        let t1 = to_string(group(clean, &m, 1));
        let t2 = to_string(group(clean, &m, 2));
        if t1 != t2 {
            let repl = format!("{t2} + {t1} +");
            push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "linear_3d_index_term_order.variants" => {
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
    fn swaps_scaled_index_terms() {
        let src = cs("s32 func(u16 a, u16 b, u16 c) {\n    return tbl[a * 3 + b * 18 + c];\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("tbl[b * 18 + a * 3 + c]")));
    }
}
