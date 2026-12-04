//! Rust-only repair: swap two adjacent constant `f32` field stores
//! (`p->a = K; p->b = K;` -> `p->b = K; p->a = K;`).
//!
//! Matches `func_8000AC94` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pair_const_float_field_swap",
    families: &["pair_const_float_field_swap"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pair_const_float_field_swap";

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

    // Match `p->a = 0.1f; p->b = 0.1f;`
    let pat = re(&format!(
        r"(({IDENT})->{IDENT}\s*=\s*(-?\d+\.\d+f)\s*;)\s*(({IDENT})->{IDENT}\s*=\s*(-?\d+\.\d+f)\s*;)"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let s1 = to_string(group(clean, &m, 1));
        let p1 = to_string(group(clean, &m, 2));
        let k1 = to_string(group(clean, &m, 3));
        let s2 = to_string(group(clean, &m, 4));
        let p2 = to_string(group(clean, &m, 5));
        let k2 = to_string(group(clean, &m, 6));
        if p1 != p2 || k1 != k2 {
            continue;
        }
        let repl = cs(&format!("{s2}\n    {s1}"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pair_const_float_field_swap.variants" => {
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
    fn swaps_adjacent_const_float_field_stores() {
        let src = cs(
            "void func(Obj *obj) {\n    obj->sx = 0.1f;\n    obj->sy = 0.1f;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.find("obj->sy = 0.1f;").unwrap() < s.find("obj->sx = 0.1f;").unwrap()
        }));
    }
}
