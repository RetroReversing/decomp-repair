//! Rust-only repair: flip float comparison polarity/operands (`!(a < b)` <-> `!(a > b)`).
//!
//! On MIPS GCC, `c.lt.s $f0, $f2; bc1t` vs `c.lt.s $f2, $f0; bc1t` corresponds to flipping `<` <-> `>`
//! (or `<=` <-> `>=`) inside a negated float comparison `if (!(lhs < rhs))`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_compare_operand_flip",
    families: &["float_compare_operand_flip"],
    needs: &["source", "name"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_compare_operand_flip";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);
    if !body_str.contains("f32") && !body_str.contains("f64") && !body_str.contains("float") && !body_str.contains("double") {
        return vec![];
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `if (!(lhs <op> rhs))` where op is `<`, `>`, `<=`, or `>=`.
    let pat = re(r"if\s*\(\s*!\s*\(([^()!\n]+(?:\([^()\n]*\)[^()!\n]*)*?)\s*(<=|>=|<|>)\s*([^()!\n]+(?:\([^()\n]*\)[^()!\n]*)*?)\)\s*\)");
    for m in finditer(&pat, clean, part.opening, part.end) {
        let op = to_string(group(clean, &m, 2));
        // the other operand order of the compare, with the same meaning: `a < b` as `b > a`
        let flipped = match op.as_str() {
            "<" => ">",
            ">" => "<",
            "<=" => ">=",
            ">=" => "<=",
            _ => continue,
        };
        let (ls, le) = (m[2].unwrap(), m[3].unwrap());
        let (rs, re_end) = (m[6].unwrap(), m[7].unwrap());
        let left = to_string(&source[ls..le]);
        let right = to_string(&source[rs..re_end]);
        push(edit(source, &[(ls, re_end, cs(&format!("{} {flipped} {}", right.trim(), left.trim())))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_compare_operand_flip.variants" => {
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
    fn flips_negated_float_less_than_to_greater_than() {
        let src = cs(
            "s32 func(void *arg0, void *arg1) {\n\
                 s32 var_v0 = 1;\n\
                 if (!(M2C_FIELD(arg0, f32 *, 0x14) < M2C_FIELD(arg1, f32 *, 0x14))) {\n\
                     var_v0 = 0;\n\
                 }\n\
                 return var_v0;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("!(M2C_FIELD(arg1, f32 *, 0x14) > M2C_FIELD(arg0, f32 *, 0x14))")));
    }
}
