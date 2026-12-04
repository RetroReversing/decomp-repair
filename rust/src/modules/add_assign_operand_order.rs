//! Rust-only repair: rewrite `lhs += rhs;` to `lhs = rhs + lhs;` to flip `addu` operand order.
//!
//! Matches `func_80029774` where `n->off += (s32)base;` emitted `addu $v0, $v0, $s1`
//! instead of `addu $v0, $s1, $v0`, and `n->off = (s32)base + n->off;` matched exactly.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "add_assign_operand_order",
    families: &["add_assign_operand_order"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "add_assign_operand_order";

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

    let add_assign_re = re(&format!(
        r"\b({IDENT}->{IDENT}|M2C_FIELD\([^)]+\))\s*\+=\s*([^;\n]+?)\s*;"
    ));
    for m in finditer(&add_assign_re, clean, part.opening, part.end) {
        let lhs = to_string(group(clean, &m, 1)).trim().to_string();
        let rhs = to_string(group(clean, &m, 2)).trim().to_string();
        if rhs == "1" || rhs.starts_with("0x") || rhs.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let repl = cs(&format!("{lhs} = {rhs} + {lhs};"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "add_assign_operand_order.variants" => {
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
    fn rewrites_field_add_assign_with_reversed_operands() {
        let src = cs("void func(Node *n, s32 base) {\n    n->off += base;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("n->off = base + n->off;")));
    }
}
