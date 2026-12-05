//! Rust-only repair: rewrite big-endian m2c `((u8) M2C_FIELD(p, const u8 *, OFF) >> 7) != 0`
//! into `M2C_FIELD(p, u16 *, OFF) >= 0x8000`.
//!
//! On big-endian MIPS GCC 2.7.2, testing `u16_field >= 0x8000` compiles to `lbu + srl 7 + bnel`,
//! which m2c decompiles as a `u8` high-byte shift by 7.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "u16_high_byte_shift7_to_ge_8000",
    families: &["u16_high_byte_shift7_to_ge_8000"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "u16_high_byte_shift7_to_ge_8000";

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

    let pat = re(&format!(
        r"\(\s*\(u8\)\s*M2C_FIELD\(\s*({IDENT})\s*,\s*(?:const\s+)?u8\s*\*\s*,\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)\s*>>\s*7\s*\)\s*!=\s*0"
    ));
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in finditer(&pat, clean, part.opening, part.end) {
        let base = to_string(group(clean, &m, 1));
        let off = to_string(group(clean, &m, 2));
        let repl = format!("(M2C_FIELD({base}, u16 *, {off}) >= 0x8000)");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&repl)));
    }
    if edits.len() > 1 {
        push(edit(source, &edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u16_high_byte_shift7_to_ge_8000.variants" => {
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
    fn rewrites_u8_shift7_to_u16_ge_8000() {
        let src = cs("void func(void *arg0) {\n    if (((u8) M2C_FIELD(arg0, const u8 *, 0x1C) >> 7) != 0) {\n        M2C_FIELD(arg0, u16 *, 0x1C) = 0;\n    }\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(M2C_FIELD(arg0, u16 *, 0x1C) >= 0x8000)")));
    }
}
