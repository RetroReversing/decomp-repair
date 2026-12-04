//! Rust-only repair: rewrite `-1` to `0xFF` (or `s8` to `u8`) when target loads `0xff` before `sb`.
//!
//! When target assembly has `addiu $a0, $zero, 0xff` where candidate emits `addiu $a0, $zero, -1`,
//! replacing `-1` with `0xFF` (or `0xFFU`) matches the unsigned byte immediate.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_byte_const_to_u8",
    families: &["signed_byte_const_to_u8"],
    needs: &["source", "name", "asm"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_byte_const_to_u8";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm_str = to_string(asm);
    if !asm_str.is_empty() && !asm_str.contains(", 0xff") {
        return vec![];
    }
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let neg1_re = re(r"(?<![0-9A-Za-z_])-1(?![0-9A-Za-z_])");
    let mut count = 0usize;
    for m in finditer(&neg1_re, clean, part.opening, part.end) {
        if count >= 6 {
            break;
        }
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs("0xFF"))]));
        count += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_byte_const_to_u8.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_neg_one_to_0xff() {
        let src = cs("void func(u8 *p) {\n    *p = -1;\n}\n");
        let asm = cs("addiu $a0, $zero, 0xff\nsb $a0, ($s0)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("*p = 0xFF;")));
    }
}
