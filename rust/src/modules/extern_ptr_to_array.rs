//! Rust-only repair: change `extern T *D_...;` to `extern T D_...[];` when target indexes the symbol directly.
//!
//! When target assembly uses `lui $at, %hi(D_...); addu $at, $at, $v0; l* $v0, %lo(D_...)($at)`
//! instead of dereferencing a pointer (`lw $v1, %lo(D_...)($v1)`), retyping `extern T *D_...;`
//! to `extern T D_...[];` eliminates the extra pointer load.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_ptr_to_array",
    families: &["extern_ptr_to_array"],
    needs: &["source", "name", "asm"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "extern_ptr_to_array";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let asm_str = to_string(asm);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let ext_ptr_re = re(&format!(
        r"\bextern\s+(?:const\s+)?(s8|u8|s16|u16|s32|u32|f32|f64|char|short|int|float|void|M2C_UNK)\s*\*\s*({IDENT})\s*;"
    ));
    for m in finditer(&ext_ptr_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let sym = to_string(group(clean, &m, 2));
        if ty == "void" {
            continue;
        }
        if !asm_str.is_empty() && !asm_str.contains(&format!("%hi({sym})")) {
            continue;
        }
        let repl = cs(&format!("extern {ty} {sym}[];"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_ptr_to_array.variants" => {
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
    fn rewrites_extern_pointer_to_array() {
        let src = cs("extern s16 *D_80085658;\ns32 func(s32 i) {\n    return D_80085658[i];\n}\n");
        let asm = cs("lui $at, %hi(D_80085658)\naddu $at, $at, $v0\nlh $v0, %lo(D_80085658)($at)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("extern s16 D_80085658[];")));
    }
}
