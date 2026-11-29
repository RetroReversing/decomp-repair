//! Rust-only repair: swap operands of `f32` multiplications (`a * b` -> `b * a`).
//!
//! On MIPS GCC, `mul.s $f0, $f0, $f2` vs `mul.s $f2, $f2, $f0` is often resolved by commuting
//! the two operands of a float multiplication.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_mul_operand_swap",
    families: &["float_mul_operand_swap"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_mul_operand_swap";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);
    if !body_str.contains("f32") && !body_str.contains("float") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `atom_a * atom_b` where atoms are identifiers, float literals, or `M2C_FIELD(...)`.
    let atom = format!(r"(?:M2C_FIELD\([^()\n]+\)|{IDENT}|[0-9]+\.[0-9]+f?)");
    let mul_re = re(&format!(r"({atom})\s*\*\s*({atom})"));
    let mut count = 0usize;
    for m in finditer(&mul_re, clean, part.opening, part.end) {
        if count >= 8 {
            break;
        }
        let lhs = to_string(group(clean, &m, 1));
        let rhs = to_string(group(clean, &m, 2));
        if lhs == rhs || lhs.ends_with(" *") || rhs.starts_with('*') {
            continue;
        }
        // Only swap when at least one side looks float-typed (f32 field, float literal, or temp_f*).
        if !(lhs.contains("f32") || rhs.contains("f32") || lhs.contains('.') || rhs.contains('.') || lhs.contains("_f") || rhs.contains("_f")) {
            continue;
        }
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("{rhs} * {lhs}")))]));
        count += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_mul_operand_swap.variants" => {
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
    fn swaps_float_mul_operands() {
        let src = cs("f32 func(void *a) {\n    return M2C_FIELD(a, f32 *, 0x10) * 2.0f;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("2.0f * M2C_FIELD(a, f32 *, 0x10)")));
    }
}
