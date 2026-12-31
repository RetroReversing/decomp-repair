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
    needs: &["source", "name", "asm"],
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

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    // where the target sign-extends a halfword anywhere, the narrow type may be the game's
    let listing: String = asm.iter().collect();
    if listing.is_empty() || re(r"\bsll\s+\$\w+,\s*\$\w+,\s*(?:16|0x10)\b").search(&cs(&listing), 0).is_some() {
        return vec![];
    }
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
        // Also widen the `s16` parameters of callee prototypes: not a global, a member, a result or a pointee.
        let prototype = re(r"(?m)^[ \t]*(?:[A-Za-z_]\w*[ \t*]+)+[A-Za-z_]\w*[ \t]*\(([^(){};]*)\)[ \t]*;");
        let narrow = re(r"\bs16\b(?!\s*(?:[A-Za-z_]\w*\s*)?[*\[])");
        for p in finditer(&prototype, clean, 0, sig_start) {
            for pm in finditer(&narrow, clean, p[2].unwrap(), p[3].unwrap()) {
                edits.push((pm[0].unwrap(), pm[1].unwrap(), cs("s32")));
            }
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
            let v = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] });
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
        let res = variants(&src, &cs("func"), &cs("jal callee\n"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void callee(void *, s32);") && s.contains("s32 func(void *arg0, s32 arg1)")
        }));
    }
    #[test]
    fn globals_results_and_pointees_stay_narrow_and_a_sign_extension_stops_it() {
        let src = cs("typedef s16 M2C_UNK16;\nextern s16 D_1;\ns16 g(s16 *, s16);\ns32 func(s16 a) {\n    return g(&D_1, a);\n}\n");
        let out = variants(&src, &cs("func"), &cs("jal g\n"));
        let t = to_string(&out[0].1);
        assert!(t.contains("typedef s16 M2C_UNK16;\nextern s16 D_1;\ns16 g(s16 *, s32);\ns32 func(s32 a)"), "{t}");
        assert!(variants(&src, &cs("func"), &cs("sll $t6, $a0, 16\n")).is_empty());
        assert!(variants(&src, &cs("func"), &[]).is_empty());
    }

}
