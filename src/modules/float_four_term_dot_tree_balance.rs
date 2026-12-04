//! Rust-only repair: balance 4-term float sum-of-products into `((a * b) + (c * d)) + ((e * f) + (g * h))`.
//!
//! On MIPS GCC 2.7.2, quaternion dot products written as flat `a*b + c*d + e*f + g*h` evaluate
//! left-to-right, whereas `(a*b + c*d) + (e*f + g*h)` schedules two independent add.s chains.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_four_term_dot_tree_balance",
    families: &["float_four_term_dot_tree_balance"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_four_term_dot_tree_balance";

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

    let atom = format!(r"(?:M2C_FIELD\([^()\n]+\)|{IDENT}(?:(?:->|\.)\w+)?)");
    let prod = format!(r"(?:\({atom}\s*\*\s*{atom}\)|{atom}\s*\*\s*{atom})");
    let flat_re = re(&format!(r"({prod})\s*\+\s*({prod})\s*\+\s*({prod})\s*\+\s*({prod})"));
    for m in finditer(&flat_re, clean, part.opening, part.end) {
        let p1 = to_string(group(clean, &m, 1));
        let p2 = to_string(group(clean, &m, 2));
        let p3 = to_string(group(clean, &m, 3));
        let p4 = to_string(group(clean, &m, 4));
        let balanced = format!("({p1} + {p2}) + ({p3} + {p4})");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&balanced))]));
    }

    let bal_re = re(&format!(r"\(\s*({prod})\s*\+\s*({prod})\s*\)\s*\+\s*\(\s*({prod})\s*\+\s*({prod})\s*\)"));
    for m in finditer(&bal_re, clean, part.opening, part.end) {
        let p1 = to_string(group(clean, &m, 1));
        let p2 = to_string(group(clean, &m, 2));
        let p3 = to_string(group(clean, &m, 3));
        let p4 = to_string(group(clean, &m, 4));
        let flat = format!("{p1} + {p2} + {p3} + {p4}");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&flat))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_four_term_dot_tree_balance.variants" => {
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
    fn balances_flat_four_term_dot() {
        let src = cs("f32 func(Q *a, Q *b) {\n    return a->x * b->x + a->y * b->y + a->z * b->z + a->w * b->w;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(a->x * b->x + a->y * b->y) + (a->z * b->z + a->w * b->w)")));
    }
}
