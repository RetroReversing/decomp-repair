//! A float parameter or local multiplied by an indexed or member read, the scalar read as `(&v)[0]`, written as the
//! right factor in one child and the left in the other.
//!
//! Why (measured on IDO 7.1 -O2, not traced in uopt): for a commutative float multiply of an indirect load (a table
//! element, a field through a pointer) and a scalar (a parameter or a local), IDO puts the indirect load first
//! whatever the source order. `(&v)[0]` is the same value and the same code, but it is an indirect read to the
//! front end, so with both factors indirect the source order decides; in both cases below the scalar written second
//! became `mul.s`'s first operand. Neither the view alone nor the swap alone moves the score: this family offers
//! both at once. It is `float_mul_global_array_factor` for a scalar that is not a global.
//!
//! Cases (IDO 7.1 `-O2 -mips2 -G 0`, an N64 flight game built as C++):
//! - a 34-instruction setter: `o->f = D[g(o)].a * arg1 * (f32)1.0` with `arg1` a float parameter spilled across the
//!   call. `D[g(o)].a * (&arg1)[0] * (f32)1.0`: 10 -> 0 (`(&arg1)[0] * D[...]` stays 10).
//! - a 30-instruction power-of-two scale: `return fv1 * (&D)[arg1]` with `fv1` a float local. `return (&D)[arg1] *
//!   (&fv1)[0]`: 5 -> 0.
use super::csource::{blank, find};
use super::float_mul_global_array_factor::{binary_star, complete_product, occurrences, postfix_end, postfix_start, skip_ws, skip_ws_back};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_mul_scalar_indirect_factor",
    families: &["float_mul_scalar_indirect_factor"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_mul_scalar_indirect_factor";
/// Products tried at most, so a float-heavy function does not flood the beam (two children each).
const MAX_PRODUCTS: usize = 12;

/// True when the operand `t[s..e]` is an indirect read: an index, a member through a pointer, or a pointer dereference.
fn indirect(t: &[char], s: usize, e: usize) -> bool {
    let inner: String = t[s..e].iter().collect();
    inner.contains('[') || inner.contains("->") || inner.starts_with('*')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };
    // Float scalars: the function's parameters and its locals declared `f32 x`, never a pointer.
    let decl = re(r"\b(?:f32|float)\s+([A-Za-z_][A-Za-z0-9_]*)\s*[,;=)\[]");
    let mut scalars: Vec<Vec<char>> = Vec::new();
    for m in finditer(&decl, &masked, fs, fe) {
        let n = group(source, &m, 1).to_vec();
        let after = m[1].unwrap() - 1;
        if masked[after] == '[' || scalars.contains(&n) {
            continue;
        }
        scalars.push(n);
    }
    // (scalar start, scalar end, other start, other end, scalar on the left)
    let mut products = Vec::new();
    for sym in &scalars {
        let uses = occurrences(&masked, sym, body, fe);
        if uses.iter().any(|&u| {
            let b = skip_ws_back(&masked, u);
            b > 0 && masked[b - 1] == '&'
        }) {
            continue;
        }
        for &u in &uses {
            let ue = u + sym.len();
            let after = skip_ws(&masked, ue);
            let before = skip_ws_back(&masked, u);
            if before > 0 && matches!(masked[before - 1], '.' | '>') {
                continue;
            }
            if after < masked.len() && matches!(masked[after], '[' | '(' | '.') {
                continue;
            }
            if after < fe && masked[after] == '*' && masked.get(after + 1) != Some(&'=') {
                let os = skip_ws(&masked, after + 1);
                if let Some(oe) = postfix_end(&masked, os) {
                    if indirect(&masked, os, oe) && complete_product(&masked, u, oe) {
                        products.push((u, ue, os, oe, true));
                    }
                }
            } else if before > 0 && masked[before - 1] == '*' && binary_star(&masked, before - 1) {
                let oe = skip_ws_back(&masked, before - 1);
                if let Some(os) = postfix_start(&masked, oe) {
                    if indirect(&masked, os, oe) && complete_product(&masked, os, ue) {
                        products.push((u, ue, os, oe, false));
                    }
                }
            }
        }
    }
    products.sort_by_key(|p| p.0);
    products.truncate(MAX_PRODUCTS);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for &(us, ue, os, oe, left) in &products {
        let (s, e) = if left { (us, oe) } else { (os, ue) };
        let scalar: String = source[us..ue].iter().collect();
        let view: Vec<char> = format!("(&{scalar})[0]").chars().collect();
        let other: Vec<char> = source[os..oe].to_vec();
        for scalar_right in [true, false] {
            let mut rep = Vec::new();
            if scalar_right {
                rep.extend(other.iter());
                rep.extend(" * ".chars());
                rep.extend(view.iter());
            } else {
                rep.extend(view.iter());
                rep.extend(" * ".chars());
                rep.extend(other.iter());
            }
            let mut next = source.to_vec();
            next.splice(s..e, rep);
            if next != source && !out.iter().any(|(_, t)| *t == next) {
                out.push((cs(FAMILY), next));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_mul_scalar_indirect_factor.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_float_parameter_times_a_table_element_read_through_its_address() {
        let src = "typedef struct { f32 a; f32 b; f32 c; } Rec;\nextern Rec D[];\ns32 g(void *);\n\
typedef struct { s32 x; f32 v; } Obj;\nvoid f(Obj *arg0, f32 arg1) {\n    arg0->v = arg1 * D[g(arg0)].a * (f32)1.0;\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("arg0->v = D[g(arg0)].a * (&arg1)[0] * (f32)1.0;"), "{}", out[0]);
        assert!(out[1].contains("arg0->v = (&arg1)[0] * D[g(arg0)].a * (f32)1.0;"), "{}", out[1]);
    }

    #[test]
    fn a_float_local_on_the_left_of_an_indexed_global() {
        let src = "extern f32 D;\nf32 f(s32 arg0, s32 arg1) {\n    f32 fv1;\n\n    fv1 = 1.0f;\n    \
if (arg1 >= 12) {\n        fv1 *= 2.0f;\n    }\n    return fv1 * (&D)[arg1];\n}\n";
        let out = texts(src);
        assert!(out.iter().any(|t| t.contains("return (&D)[arg1] * (&fv1)[0];")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("return (&fv1)[0] * (&D)[arg1];")), "{out:?}");
    }

    #[test]
    fn does_not_swap_through_a_division_or_other_multiplicative_operator() {
        for expression in [
            "x / w * scales[0]",
            "x / scales[0] * w",
            "x * scales[0] * w",
            "x % scales[0] * w",
            "(f64) w * scales[0]",
            "-scales[0] * w",
            "w * scales[0]++",
        ] {
            let src = format!("extern f32 scales[];\nf32 f(s32 x, f32 w) {{ return ({expression}); }}");
            assert!(texts(&src).is_empty(), "{expression}: {:?}", texts(&src));
        }
        let src = "extern f32 scales[];\nf32 f(s32 x, f32 w) { return x / (w * scales[0]); }";
        assert_eq!(texts(src).len(), 2);
    }

    #[test]
    fn leaves_scalar_products_pointers_and_address_taken_scalars_alone() {
        let src = "void h(f32 *);\nvoid f(f32 *p, f32 x, f32 y) {\n    *p = x * y;\n    *p = p[1] * 2.0f;\n}\n";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
        let src = "void h(f32 *);\nvoid f(f32 *p, f32 x) {\n    h(&x);\n    *p = x * p[1];\n}\n";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }
}
