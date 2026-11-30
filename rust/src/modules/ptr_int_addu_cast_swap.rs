//! Rust-only repair: cast pointer operand to `s32`/`u32` in `int + ptr` expressions.
//!
//! On GCC 2.7.2, `M2C_FIELD(arg0, s32 *, 8) + arg0` (where `arg0` is `void *`) puts the pointer
//! first in `addu $v1, $a0, $v1`, whereas casting `arg0` to `(s32)arg0` (or `(u32)arg0`) emits
//! `addu $v1, $v1, $a0` (exact match on A Bug's Life `func_80024CAC`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ptr_int_addu_cast_swap",
    families: &["ptr_int_addu_cast_swap"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ptr_int_addu_cast_swap";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let hdr_start = part.opening.saturating_sub(256);

    let mut ptr_names = std::collections::HashSet::new();
    let ptr_decl_re = re(&format!(r"\b(?:void|s8|u8|char)\s*\*\s*({IDENT})\b"));
    for m in finditer(&ptr_decl_re, clean, hdr_start, part.end) {
        ptr_names.insert(to_string(group(clean, &m, 1)));
    }
    if ptr_names.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `+ <ptr>` where `<ptr>` is a void*/s8*/u8*/char* identifier
    let add_ptr_re = re(&format!(r"\+\s*({IDENT})\b"));
    for m in finditer(&add_ptr_re, clean, part.opening, part.end) {
        let p = to_string(group(clean, &m, 1));
        if !ptr_names.contains(&p) {
            continue;
        }
        let s_pos = m[2].unwrap();
        let e_pos = m[3].unwrap();
        push(edit(source, &[(s_pos, e_pos, cs(&format!("(s32){p}")))]));
        push(edit(source, &[(s_pos, e_pos, cs(&format!("(u32){p}")))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ptr_int_addu_cast_swap.variants" => {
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
    fn casts_ptr_operand_to_s32() {
        let src = cs("void func(void *arg0) {\n    void *x = (void *)(M2C_FIELD(arg0, s32 *, 8) + arg0);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("+ (s32)arg0)")));
    }
}
