//! Rust-only repair: narrow big-endian word dereference assigned to a byte/halfword local.
//!
//! When C writes `u8 x = *(s32 *)(addr);` (or `s8`/`u16`/`s16`), big-endian MIPS GCC reads the low
//! byte/halfword at offset `+3` / `+2` (`lbu $v0, 3($v0)` instead of `lbu $v0, ($v0)`). Narrowing
//! `*(s32 *)` / `*(u32 *)` to match the narrow destination type removes the `+3`/`+2` offset.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "big_endian_narrow_read_type",
    families: &["big_endian_narrow_read_type"],
    needs: &["source", "name"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "big_endian_narrow_read_type";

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

    // Pattern 1: `<narrow_ty> var = *(s32|u32 *)(...);`
    let decl_init_re = re(&format!(
        r"\b(u8|s8|u16|s16)\s+{IDENT}\s*=\s*\*\s*\(\s*(s32|u32|int|unsigned int)\s*\*\s*\)"
    ));
    for m in finditer(&decl_init_re, clean, part.opening, part.end) {
        let narrow = to_string(group(clean, &m, 1));
        let (ts, te) = (m[4].unwrap(), m[5].unwrap());
        push(edit(source, &[(ts, te, cs(&narrow))]));
    }

    // Pattern 2: `*(u8|s8|u16|s16 *)dst = *(s32|u32 *)(...);`
    let store_re = re(r"\*\s*\(\s*(u8|s8|u16|s16)\s*\*\s*\)[^=;\n]+=\s*\*\s*\(\s*(s32|u32|int|unsigned int)\s*\*\s*\)");
    for m in finditer(&store_re, clean, part.opening, part.end) {
        let narrow = to_string(group(clean, &m, 1));
        let (ts, te) = (m[4].unwrap(), m[5].unwrap());
        push(edit(source, &[(ts, te, cs(&narrow))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "big_endian_narrow_read_type.variants" => {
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
    fn narrows_s32_read_into_u8_local() {
        let src = cs("u8 *func(u32 a, u32 b) {\n    { u8 __repair_narrow = *(s32 *)(D_80085590 + a); *(u8 *)p = __repair_narrow; }\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("*(u8 *)(D_80085590 + a)")));
    }
}
