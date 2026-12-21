//! Rust-only repair: integer-to-float table loads (`lwc1` + `cvt.s.w`) and halfword table reads (`lh`).
//!
//! When target assembly loads an `s32` table entry directly into an FP register (`lwc1` + `cvt.s.w`),
//! m2c often types the dereference as `*(f32 *)(table + idx)` and drops the conversion. Rewriting
//! `*(f32 *)(...)` to `(f32)*(s32 *)(...)` (and `char *temp = ...; *temp` to `*(s16 *)` when target
//! uses `lh`) restores `cvt.s.w` and `lh`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lwc1_cvt_int_table_load",
    families: &[
        "lwc1_cvt_int_table_load",
        "char_table_halfword_read",
        "char_table_word_read",
    ],
    needs: &["source", "name", "asm"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAM_CVT: &str = "lwc1_cvt_int_table_load";
const FAM_LH: &str = "char_table_halfword_read";
const FAM_LW: &str = "char_table_word_read";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Whether the `*var` at `found` is the one in the declaration `char *var;` itself. Every candidate of the two char
/// table families rewrote it (`char *(s16 *)var;`), so none of 16,135 measured trials compiled.
fn declares(found: &[Option<usize>], declaration: &[Option<usize>]) -> bool {
    let at = found[0].unwrap();
    declaration[0].unwrap() <= at && at < declaration[1].unwrap()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let asm_str = to_string(asm);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |fam: &str, cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(fam), cand));
        }
    };

    // 1. If target asm has `cvt.s.w` (or asm is empty in direct unit calls), rewrite `*(f32 *)(expr)` -> `(f32)*(s32 *)(expr)`.
    if asm_str.is_empty() || asm_str.contains("cvt.s.w") {
        let f32_deref_re = re(r"\*\s*\(\s*f32\s*\*\s*\)");
        let mut all_edits = vec![];
        for m in finditer(&f32_deref_re, clean, part.opening, part.end) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            // Skip LHS of an assignment (`*(f32 *)(...) = ...`).
            let rest = to_string(&clean[me..(me + 80).min(part.end)]);
            if let Some(eq) = rest.find('=') {
                let before_eq = &rest[..eq];
                if !before_eq.contains(';') && !before_eq.contains(')') {
                    continue;
                }
            }
            let repl = cs("(f32)*(s32 *)");
            push(FAM_CVT, edit(source, &[(ms, me, repl.clone())]));
            all_edits.push((ms, me, repl));
        }
        if all_edits.len() > 1 {
            push(FAM_CVT, edit(source, &all_edits));
        }
    }

    // 2. If target asm has `lh ` (signed halfword load), rewrite `char *temp = base + ...; ... *temp` -> `*(s16 *)temp`.
    if asm_str.is_empty() || asm_str.contains("lh ") || asm_str.contains("lh\t") {
        let char_ptr_re = re(&format!(r"\bchar\s*\*\s*({IDENT})\s*;"));
        for dm in finditer(&char_ptr_re, clean, part.opening, part.end) {
            let var = to_string(group(clean, &dm, 1));
            let use_re = re(&format!(r"\*\s*\b{}\b", var));
            let mut edits = vec![];
            for um in finditer(&use_re, clean, part.opening, part.end) {
                if declares(&um, &dm) {
                    continue;
                }
                edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("*(s16 *){var}"))));
            }
            if !edits.is_empty() {
                push(FAM_LH, edit(source, &edits));
            }
        }
    }

    // 3. If target asm has `lw ` (word load), rewrite `char *temp = base + ...; ... *temp` -> `*(char **)temp` / `*(s32 *)temp`.
    if asm_str.is_empty() || asm_str.contains("lw ") || asm_str.contains("lw\t") {
        let char_ptr_re = re(&format!(r"\bchar\s*\*\s*({IDENT})\s*;"));
        for dm in finditer(&char_ptr_re, clean, part.opening, part.end) {
            let var = to_string(group(clean, &dm, 1));
            let use_re = re(&format!(r"\*\s*\b{}\b", var));
            let mut ptr_edits = vec![];
            let mut word_edits = vec![];
            for um in finditer(&use_re, clean, part.opening, part.end) {
                if declares(&um, &dm) {
                    continue;
                }
                ptr_edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("*(char **){var}"))));
                word_edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("*(s32 *){var}"))));
            }
            if !ptr_edits.is_empty() {
                push(FAM_LW, edit(source, &ptr_edits));
                push(FAM_LW, edit(source, &word_edits));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lwc1_cvt_int_table_load.variants" => {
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
    fn rewrites_f32_table_deref_to_cvt_s_w() {
        let src = cs("f32 func(s32 idx, f32 *out) {\n    *out = *(f32 *)(D_8005B8EC + idx);\n    return *(f32 *)(D_8005B8F0 + idx);\n}\n");
        let asm = cs("lwc1 $f0, %lo(D_8005B8F0)($at)\ncvt.s.w $f0, $f0\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(f, t)| {
            let s = to_string(t);
            to_string(f) == FAM_CVT
                && s.contains("(f32)*(s32 *)(D_8005B8EC + idx)")
                && s.contains("(f32)*(s32 *)(D_8005B8F0 + idx)")
        }));
    }

    #[test]
    fn rewrites_char_ptr_deref_to_s16_for_lh() {
        let src = cs("void func(s16 arg0) {\n    char *temp;\n    s32 x;\n    temp = D_8011B8C8 + (arg0 * 2);\n    x = *temp * 0x14;\n}\n");
        let asm = cs("lh $v0, %lo(D_8011B8C8)($at)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_LH && to_string(t).contains("*(s16 *)temp")));
    }

    #[test]
    fn leaves_the_declaration_alone() {
        let src = cs("void func(s16 arg0) {\n    char *temp;\n    s32 x;\n    temp = D_8011B8C8 + (arg0 * 2);\n    x = *temp * 0x14;\n}\n");
        let res = variants(&src, &cs("func"), &cs("lh $v0, 0($a0)\nlw $v1, 4($a0)\n"));
        assert_eq!(res.len(), 3);
        for (family, text) in &res {
            let text = to_string(text);
            assert!(text.contains("    char *temp;\n"), "{}: {text}", to_string(family));
            assert!(text.contains("x = *(") && text.contains("temp * 0x14;"), "{text}");
        }
    }
}
