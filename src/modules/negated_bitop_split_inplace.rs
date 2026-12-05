//! Rust-only repair: split `dst = -(src & expr);` into `src = src & expr; dst = -src;`.
//!
//! On SN GCC 2.7.2, `var_v0 = -(var_v1 & expr);` allocates the `and` result into `$v0`
//! (`and $v0, $v1, $v0; negu $v0, $v0`), whereas updating `var_v1` in-place first emits
//! `and $v1, $v1, $v0; negu $v0, $v1` (exact 0-score match on A Bug's Life `func_8001A62C`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "negated_bitop_split_inplace",
    families: &["negated_bitop_split_inplace"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "negated_bitop_split_inplace";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*-\s*\(\s*({IDENT})\s*([&|^])\s*([^;\n]+)\)\s*;"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&pat, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let dst = to_string(group(clean, &m, 2));
        let src = to_string(group(clean, &m, 3));
        let op = to_string(group(clean, &m, 4));
        let rhs = to_string(group(clean, &m, 5)).trim().to_string();
        if dst == src {
            continue;
        }
        let repl = format!("{indent}{src} = {src} {op} {rhs};\n{indent}{dst} = -{src};");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "negated_bitop_split_inplace.variants" => {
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
    fn splits_negated_bitop_inplace() {
        let src = cs(
            "s32 func(s32 var_v1) {\n    s32 var_v0;\n    var_v0 = -(var_v1 & ((s32) ~var_v1 >> 0x1F));\n    return var_v0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("var_v1 = var_v1 & ((s32) ~var_v1 >> 0x1F);") && s.contains("var_v0 = -var_v1;")
        }));
    }
}
