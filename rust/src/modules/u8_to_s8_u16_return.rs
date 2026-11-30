//! Rust-only repair: return `(s8)` of a `u8` load from a `u16`-returning function
//! when target assembly has `lbu` + `sll 24` + `sra 24` + `andi 0xFFFF`.
//!
//! Matches `func_80031558` and `func_80031584` where a `u8` field is sign-extended
//! to `s8` and then zero-extended to `u16` on return.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "u8_to_s8_u16_return",
    families: &["u8_to_s8_u16_return"],
    needs: &["source", "name", "asm"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "u8_to_s8_u16_return";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm_str = to_string(asm);
    if !asm_str.is_empty()
        && !(asm_str.contains("lbu") && asm_str.contains("sra") && asm_str.contains("0xFFFF"))
    {
        return vec![];
    }
    let clean = &part.clean;
    let fn_name = to_string(name);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let sig_re = re(&format!(r"\b(s32|u32|s16|int)\s+{fn_name}\s*\("));
    let Some(sig_m) = finditer(&sig_re, clean, 0, part.opening).into_iter().next() else {
        return vec![];
    };
    let ret_re = re(&format!(
        r"\breturn\s+(?:\((?:s32|u32|u16|s16)\)\s*)?(M2C_FIELD\([^;]+\)|\*?\s*\(\s*u8\s*\*\s*\)[^;]+|{IDENT})\s*;"
    ));
    for rm in finditer(&ret_re, clean, part.opening, part.end) {
        let expr = to_string(group(clean, &rm, 1)).trim().to_string();
        let sig_repl = cs(&format!("u16 {fn_name}("));
        let ret_repl = cs(&format!("return (s8)({expr});"));
        push(edit(
            source,
            &[
                (sig_m[0].unwrap(), sig_m[1].unwrap(), sig_repl),
                (rm[0].unwrap(), rm[1].unwrap(), ret_repl),
            ],
        ));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u8_to_s8_u16_return.variants" => {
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
    fn rewrites_return_type_to_u16_with_s8_cast() {
        let src = cs("s32 func(s32 a0) {\n    return M2C_FIELD(foo(a0), u8 *, 0x16);\n}\n");
        let asm = cs("lbu $v0, 0x16($v0)\nsll $v0, $v0, 24\nsra $v0, $v0, 24\nandi $v0, $v0, 0xFFFF\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("u16 func(") && s.contains("return (s8)(M2C_FIELD(foo(a0), u8 *, 0x16));")
        }));
    }
}
