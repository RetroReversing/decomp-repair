//! Rust-only repair: widen an `s16` parameter and matching `s16` callee prototype
//! argument to `s32` to eliminate spurious `sll 16; sra 16`.
//!
//! Matches `func_8001F210` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "s16_param_widen_to_s32_for_call",
    families: &["s16_param_widen_to_s32_for_call"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "s16_param_widen_to_s32_for_call";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Whether the word at `at` stands between a declaration's brackets: a `typedef s16 M2C_UNK16;` or a struct field
/// widened with the parameter is another layout and another program.
fn in_prototype(clean: &[char], at: usize) -> bool {
    let from = clean[..at].iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |k| k + 1);
    let open = clean[from..at].iter().filter(|&&c| c == '(').count() > clean[from..at].iter().filter(|&&c| c == ')').count();
    open && !to_string(&clean[from..at]).split_whitespace().any(|w| w == "typedef" || w == "#define")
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

    // Find `s16 argN` in the function signature before `part.opening`.
    let sig_start = to_string(&clean[..part.opening])
        .rfind(&to_string(name))
        .unwrap_or(0);
    let param_pat = re(&format!(r"\bs16\s+({IDENT})"));
    for m in finditer(&param_pat, clean, sig_start, part.opening) {
        let s16_start = m[0].unwrap();
        let s16_end = s16_start + 3;
        let _param = to_string(group(clean, &m, 1));
        let mut edits = vec![(s16_start, s16_end, cs("s32"))];
        // Also widen any `s16` in extern callee prototypes before the function.
        let proto_pat = re(r"\bs16\b");
        for pm in finditer(&proto_pat, clean, 0, sig_start) {
            if !in_prototype(clean, pm[0].unwrap()) {
                continue;
            }
            edits.push((pm[0].unwrap(), pm[1].unwrap(), cs("s32")));
        }
        edits.sort_by_key(|e| e.0);
        push(edit(source, &edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "s16_param_widen_to_s32_for_call.variants" => {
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
    fn widens_s16_param_and_callee_proto_to_s32() {
        let src = cs(
            "void callee(void *, s16);\ns32 func(void *arg0, s16 arg1) {\n    callee(arg0, arg1);\n    return 1;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void callee(void *, s32);") && s.contains("s32 func(void *arg0, s32 arg1)")
        }));
    }

    #[test]
    fn a_typedef_and_a_field_stay_narrow() {
        let src = cs(
            "typedef s16 M2C_UNK16;\nstruct R { s16 half; };\nvoid callee(void *, s16);\ns32 func(void *arg0, s16 arg1) {\n    callee(arg0, arg1);\n    return 1;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().all(|(_, t)| {
            let s = to_string(t);
            s.contains("typedef s16 M2C_UNK16;") && s.contains("s16 half;") && s.contains("void callee(void *, s32);")
        }) && !res.is_empty());
    }
}
