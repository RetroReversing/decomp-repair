//! Rust-only repair: promote `extern char D_...[];` to `extern char *D_...[];`
//! when the function indexes it with a stride-4 pointer offset and dereferences it.
//!
//! When m2c emits `extern char D_80123B10[];` with `temp = D_80123B10 + (idx * 4); var = *temp;`,
//! GCC emits `lb` instead of `lw`. Rewriting to `extern char *D_80123B10[];` and
//! `var = D_80123B10[idx];` emits the exact `lw` table lookup.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_char_array_to_ptr_array",
    families: &["extern_char_array_to_ptr_array"],
    needs: &["source", "name", "asm"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "extern_char_array_to_ptr_array";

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

    let ext_re = re(&format!(
        r"\bextern\s+(?:const\s+)?(char|s8|u8)\s+({IDENT})\s*\[\s*\]\s*;"
    ));
    for m in finditer(&ext_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let sym = to_string(group(clean, &m, 2));
        if !asm_str.is_empty() && !asm_str.contains(&format!("%hi({sym})")) {
            continue;
        }
        // Pattern A: `tmp = SYM + (EXPR * 4); dst = *tmp;`
        let two_step = re(&format!(
            r"\b({IDENT})\s*=\s*{sym}\s*\+\s*\(([^;\n]+?)\s*\*\s*4\)\s*;\s*({IDENT})\s*=\s*\*\1\s*;"
        ));
        let mut matched_body = false;
        for bm in finditer(&two_step, clean, part.opening, part.end) {
            let idx = to_string(group(clean, &bm, 2));
            let dst = to_string(group(clean, &bm, 3));
            let ext_repl = cs(&format!("extern {ty} *{sym}[];"));
            let body_repl = cs(&format!("{dst} = {sym}[{idx}];"));
            push(edit(
                source,
                &[
                    (m[0].unwrap(), m[1].unwrap(), ext_repl),
                    (bm[0].unwrap(), bm[1].unwrap(), body_repl),
                ],
            ));
            matched_body = true;
        }
        // Pattern B: `*(SYM + (EXPR * 4))`
        let inline_re = re(&format!(
            r"\*\s*\(\s*{sym}\s*\+\s*\(([^;\n]+?)\s*\*\s*4\)\s*\)"
        ));
        for bm in finditer(&inline_re, clean, part.opening, part.end) {
            let idx = to_string(group(clean, &bm, 1));
            let ext_repl = cs(&format!("extern {ty} *{sym}[];"));
            let body_repl = cs(&format!("{sym}[{idx}]"));
            push(edit(
                source,
                &[
                    (m[0].unwrap(), m[1].unwrap(), ext_repl),
                    (bm[0].unwrap(), bm[1].unwrap(), body_repl),
                ],
            ));
            matched_body = true;
        }
        let _ = matched_body;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_char_array_to_ptr_array.variants" => {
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
    fn promotes_extern_char_array_to_ptr_array() {
        let src = cs(
            "extern char D_80123B10[];\ns32 func(s32 idx) {\n    char *temp;\n    char *v1;\n    temp = D_80123B10 + (idx * 4);\n    v1 = *temp;\n    return (s32)v1;\n}\n",
        );
        let asm = cs("lui $at, %hi(D_80123B10)\nlw $v1, %lo(D_80123B10)($at)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("extern char *D_80123B10[];") && s.contains("v1 = D_80123B10[idx];")
        }));
    }
}
