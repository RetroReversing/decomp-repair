//! Rust-only repair: rewrite 3 consecutive `f32` divisions by the same denominator
//! (`p->x /= d; p->y /= d; p->z /= d;`) into reciprocal multiply
//! (`f32 inv = 1.0f / d; p->x *= inv; p->y *= inv; p->z *= inv;`).
//!
//! Matches `func_8002432C` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "vec3_normalize_recip_scale",
    families: &["vec3_normalize_recip_scale"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "vec3_normalize_recip_scale";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__vnr_inv") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `p->x /= d; p->y /= d; p->z /= d;`
    let pat = re(&format!(
        r"({IDENT}->{IDENT})\s*/=\s*({IDENT})\s*;\s*({IDENT}->{IDENT})\s*/=\s*({IDENT})\s*;\s*({IDENT}->{IDENT})\s*/=\s*({IDENT})\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let a = to_string(group(clean, &m, 1));
        let d1 = to_string(group(clean, &m, 2));
        let b = to_string(group(clean, &m, 3));
        let d2 = to_string(group(clean, &m, 4));
        let c = to_string(group(clean, &m, 5));
        let d3 = to_string(group(clean, &m, 6));
        if d1 != d2 || d2 != d3 {
            continue;
        }
        let repl = cs(&format!(
            "{{ f32 __vnr_inv = 1.0f / {d1}; {a} *= __vnr_inv; {b} *= __vnr_inv; {c} *= __vnr_inv; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "vec3_normalize_recip_scale.variants" => {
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
    fn rewrites_vec3_div_to_recip_mul() {
        let src = cs(
            "void func(Vec3 *p, f32 len) {\n    p->x /= len;\n    p->y /= len;\n    p->z /= len;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("f32 __vnr_inv = 1.0f / len;")));
    }
}
