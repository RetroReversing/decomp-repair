//! Rust-only repair: convert an m2c guarded pointer+counter `do { ... } while` loop over
//! a local stack array into an indexed `for (i = 0; i < bound; i++)` loop while preserving
//! the unused pointer local declaration.
//!
//! Under IDO 7.1 `-O2`, a user-declared pointer local (`var_v0_2`) spilled across a call in
//! the loop body spills to its own frame home slot (e.g. `0x3c($sp)`), whereas an indexed
//! `for` loop lets IDO generate an anonymous induction pointer spilled to the compiler temp
//! slot (`0x30($sp)`) without shifting earlier stack locals.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_ptr_do_to_indexed_for",
    families: &["guarded_ptr_do_to_indexed_for"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_ptr_do_to_indexed_for";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    // Collect local array names declared in the function.
    let arr_re = re_m(&format!(
        r"^[ \t]*(?:(?:const|volatile|unsigned|signed)\s+)*{IDENT}\s+({IDENT})\s*\[\s*(?:0x[0-9A-Fa-f]+|[0-9]+)\s*\]\s*;"
    ));
    let mut arrays = HashSet::new();
    for m in finditer(&arr_re, clean, part.opening, part.end) {
        arrays.insert(to_string(group(clean, &m, 1)));
    }
    if arrays.is_empty() {
        return vec![];
    }

    // Match:
    //   cnt = 0;
    //   if (<optional cast> bound > 0) {
    //     ptr = arr; // or &arr[0]
    //     do {
    //       <body>
    //     } while (cnt != bound); // or cnt < bound
    //   }
    let loop_re = re_m(&format!(
        r"(?s)^([ \t]*)({IDENT})\s*=\s*0\s*;\s*if\s*\(\s*\(*\s*(?:\(\s*(?:s32|int)\s*\)\s*)?({IDENT})\s*\)*\s*>\s*0\s*\)\s*\{{\s*({IDENT})\s*=\s*(?:&\s*)?({IDENT})(?:\s*\[\s*0\s*\])?\s*;\s*do\s*\{{([^{{}}]*)\}}\s*while\s*\(\s*\2\s*(?:!=|<)\s*\(*\s*(?:\(\s*(?:s32|int)\s*\)\s*)?\3\s*\)*\s*\)\s*;\s*\}}"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&loop_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let cnt = to_string(group(clean, &m, 2));
        let bound = to_string(group(clean, &m, 3));
        let ptr = to_string(group(clean, &m, 4));
        let arr = to_string(group(clean, &m, 5));
        if !arrays.contains(&arr) || cnt == ptr {
            continue;
        }

        let body_start = m[12].unwrap();
        let body_end = m[13].unwrap();
        let body_raw = to_string(&source[body_start..body_end]);

        let cnt_inc_re = re_m(&format!(
            r"^[ \t]*(?:{cnt}\s*\+=\s*1|{cnt}\s*\+\+|\+\+\s*{cnt})\s*;\r?\n?"
        ));
        let ptr_inc_re = re_m(&format!(
            r"^[ \t]*(?:{ptr}\s*\+=\s*1|{ptr}\s*\+\+|\+\+\s*{ptr})\s*;\r?\n?"
        ));

        let body_chars = cs(&body_raw);
        let cnt_incs = finditer(&cnt_inc_re, &body_chars, 0, body_chars.len());
        let ptr_incs = finditer(&ptr_inc_re, &body_chars, 0, body_chars.len());
        if cnt_incs.len() != 1 || ptr_incs.len() != 1 {
            continue;
        }

        // Remove the two increment statements from body.
        let mut body_edits: Vec<(usize, usize, Vec<char>)> = vec![
            (cnt_incs[0][0].unwrap(), cnt_incs[0][1].unwrap(), vec![]),
            (ptr_incs[0][0].unwrap(), ptr_incs[0][1].unwrap(), vec![]),
        ];

        // Replace `*ptr` or `ptr[0]` with `arr[cnt]`.
        let deref_re = re(&format!(r"\*\s*\b{ptr}\b|\b{ptr}\s*\[\s*0\s*\]"));
        let mut deref_spans = vec![];
        for dm in finditer(&deref_re, &body_chars, 0, body_chars.len()) {
            let s0 = dm[0].unwrap();
            let s1 = dm[1].unwrap();
            if body_edits.iter().any(|(a, b, _)| s0 < *b && *a < s1) {
                continue;
            }
            deref_spans.push((s0, s1));
            body_edits.push((s0, s1, cs(&format!("{arr}[{cnt}]"))));
        }
        if deref_spans.is_empty() {
            continue;
        }

        // Reject if `ptr` is still referenced anywhere else in the body.
        let ptr_any_re = re(&format!(r"\b{ptr}\b"));
        let mut stray_ptr = false;
        for pm in finditer(&ptr_any_re, &body_chars, 0, body_chars.len()) {
            let s0 = pm[0].unwrap();
            let s1 = pm[1].unwrap();
            if !body_edits.iter().any(|(a, b, _)| s0 >= *a && s1 <= *b) {
                stray_ptr = true;
                break;
            }
        }
        if stray_ptr {
            continue;
        }

        body_edits.sort_by_key(|(a, _, _)| *a);
        let new_body = to_string(&edit(&body_chars, &body_edits));
        let trimmed = new_body.trim_matches(|c| c == '\r' || c == '\n');
        let replacement = format!(
            "{indent}for ({cnt} = 0; {cnt} < {bound}; {cnt}++)\n{indent}{{\n{trimmed}\n{indent}}}"
        );
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&replacement))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_ptr_do_to_indexed_for.variants" => {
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
    fn rewrites_guarded_ptr_do_loop_to_indexed_for() {
        let src = cs(
            "void func(u8 arg1) {\n\
               s32 held;\n\
               s32 sp44[4];\n\
               s32 *var_v0_2;\n\
               held = 0;\n\
               if (((s32) arg1) > 0)\n\
               {\n\
                 var_v0_2 = sp44;\n\
                 do\n\
                 {\n\
                   use(*var_v0_2);\n\
                   held += 1;\n\
                   var_v0_2 += 1;\n\
                 }\n\
                 while (held != arg1);\n\
               }\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(!res.is_empty(), "expected indexed for variant");
        let got = to_string(&res[0].1);
        assert!(got.contains("for (held = 0; held < arg1; held++)"), "got:\n{got}");
        assert!(got.contains("use(sp44[held]);"), "got:\n{got}");
        assert!(got.contains("s32 *var_v0_2;"), "must preserve pointer decl:\n{got}");
    }
}
