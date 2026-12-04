//! Rust-only repair: reassociate `(base + offset) + C` -> `base + (offset + C)`.
//!
//! When target emits `addiu $v0, $v0, 0x18; addu $a1, $a1, $v0` instead of
//! `addu $a1, $a1, $v0; addiu $a1, $a1, 0x18`, moving the constant offset onto the
//! scaled index before adding the base pointer matches the instruction order.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "add_base_after_offset_const",
    families: &["add_base_after_offset_const"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "add_base_after_offset_const";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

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

    // Pattern 1: `temp = base + (offset_expr); ... (temp + C)` -> `base + ((offset_expr) + C)`
    let def_re = re(&format!(r"([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\+\s*(\([^;\n]+\))\s*;"));
    for dm in finditer(&def_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &dm, 2));
        let base = to_string(group(clean, &dm, 3));
        let off = to_string(group(clean, &dm, 4));
        let use_re = re(&format!(r"\(\s*{var}\s*\+\s*({NUM})\s*\)"));
        let uses: Vec<_> = finditer(&use_re, clean, dm[1].unwrap(), part.end);
        if uses.len() == 1 {
            let um = &uses[0];
            let c = to_string(group(clean, um, 1));
            let edits = vec![
                (dm[0].unwrap(), dm[1].unwrap(), vec![]),
                (um[0].unwrap(), um[1].unwrap(), cs(&format!("((s8 *){base} + ({off} + {c}))"))),
            ];
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "add_base_after_offset_const.variants" => {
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
    fn reassociates_base_plus_offset_plus_const() {
        let src = cs("void func(void *arg0) {\n    void *temp;\n    temp = D_80117818 + (D_8011781C * 0x18);\n    M2C_FIELD(arg0, void **, 0xC) = (void *)(temp + 0x18);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("((s8 *)D_80117818 + ((D_8011781C * 0x18) + 0x18))")));
    }
}
