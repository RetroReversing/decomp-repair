//! Rust-only repair: an `f64` local that is only ever read as `(f32) local` declared `f32`.
//!
//! m2c keeps a double expression in an `f64` local and narrows it at each use: `f64 d; d = call() - (f64) x; if (y < (f32) d)`.
//! The game assigned the double expression to an `f32` local, so the narrowing happens once, at the assignment (`cvt.s.d`
//! before the compare, one register for the value). Case: an N64 effect-update function (IDO 7.1 -O2): 20 -> 0.
//!
//! Every mention of the local besides its declaration, its assignments and `(f32) local` casts keeps the repair away.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::aero_text::text;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "f64_local_narrowed_f32",
    families: &["f64_local_narrowed_f32"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "f64_local_narrowed_f32";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for d in finditer(&re(r"\b(?:f64|double)\s+([A-Za-z_]\w*)\s*;"), clean, part.opening, part.end) {
        let var = text(clean, d[2].unwrap(), d[3].unwrap());
        let mut edits = vec![(d[0].unwrap(), d[0].unwrap() + text(clean, d[0].unwrap(), d[2].unwrap()).len(), cs("f32 "))];
        let casts = finditer(&re(&format!(r"\(\s*f32\s*\)\s*{var}\b")), clean, part.opening, part.end);
        let mentions = finditer(&re(&format!(r"\b{var}\b")), clean, part.opening, part.end);
        let assigned = finditer(&re(&format!(r"\b{var}\s*=[^=]")), clean, part.opening, part.end);
        if casts.is_empty() || mentions.len() != 1 + casts.len() + assigned.len() {
            continue;
        }
        for c in &casts {
            edits.push((c[0].unwrap(), c[1].unwrap(), cs(&var)));
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "f64_local_narrowed_f32.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrowed_double_local_becomes_f32() {
        let src = cs("void f(f32 *p) {\n    f64 d;\n    d = g() - (f64) p[1];\n    if (p[0] < (f32) d) {\n        h();\n    }\n}\n");
        let v = variants(&src, &cs("f"));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("f32 d;") && t.contains("p[0] < d)") && t.contains("d = g() - (f64) p[1];"), "{t}");
    }

    #[test]
    fn a_full_precision_read_keeps_the_double() {
        let src = cs("void f(f32 *p) {\n    f64 d;\n    d = g();\n    h(d);\n    if (p[0] < (f32) d) {\n        h();\n    }\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
