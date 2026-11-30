//! Rust-only repair: hoist shared `f32` coordinate loads (`x1, x0, z0`) and
//! intermediate differences (`dx1, dz2, dx2, dz1`) in 2D cross-product expressions
//! `(a->x - b->x) * (c->z - b->z) - (c->x - b->x) * (a->z - b->z)`.
//!
//! Matches `func_80024130` and `func_8002450C` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_sub_local_hoist",
    families: &["float_sub_local_hoist"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_sub_local_hoist";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__fsh_x1") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `return (p1->fx - p0->fx) * (p2->fz - p0->fz) - (p2->fx - p0->fx) * (p1->fz - p0->fz);`
    let pat = re(&format!(
        r"return\s*\(\s*({IDENT}->(?:{IDENT}))\s*-\s*({IDENT}->(?:{IDENT}))\s*\)\s*\*\s*\(\s*({IDENT}->(?:{IDENT}))\s*-\s*({IDENT}->(?:{IDENT}))\s*\)\s*-\s*\(\s*({IDENT}->(?:{IDENT}))\s*-\s*{IDENT}->(?:{IDENT})\s*\)\s*\*\s*\(\s*({IDENT}->(?:{IDENT}))\s*-\s*{IDENT}->(?:{IDENT})\s*\)\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let x1 = to_string(group(clean, &m, 1));
        let x0 = to_string(group(clean, &m, 2));
        let z2 = to_string(group(clean, &m, 3));
        let z0 = to_string(group(clean, &m, 4));
        let x2 = to_string(group(clean, &m, 5));
        let z1 = to_string(group(clean, &m, 6));
        let repl = cs(&format!(
            "{{ f32 __fsh_x1 = {x1}; f32 __fsh_x0 = {x0}; f32 __fsh_z0 = {z0}; f32 __fsh_dx1 = __fsh_x1 - __fsh_x0; f32 __fsh_dz2 = {z2} - __fsh_z0; f32 __fsh_dx2 = {x2} - __fsh_x0; f32 __fsh_dz1 = {z1} - __fsh_z0; return __fsh_dx1 * __fsh_dz2 - __fsh_dx2 * __fsh_dz1; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sub_local_hoist.variants" => {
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
    fn hoists_2d_cross_product_locals() {
        let src = cs(
            "f32 func(Vec3 *a, Vec3 *b, Vec3 *c) {\n    return (b->x - a->x) * (c->z - a->z) - (c->x - a->x) * (b->z - a->z);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("f32 __fsh_x1 = b->x; f32 __fsh_x0 = a->x;")));
    }
}
