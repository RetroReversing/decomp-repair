//! Rust-only repair: retype a `void func_X(...)` prototype to `void *func_X(...)`
//! and capture its return value when m2c dropped the return value into a stale `= arg0;`.
//!
//! Matches `func_8001EE90` where `func_80026690` (malloc) was prototyped `void` and
//! followed by `D_800BEB40 = arg0;`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_callee_return_capture",
    families: &["void_callee_return_capture"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_callee_return_capture";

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

    let proto_re = re(&format!(
        r"\b(?:extern\s+)?void\s+(func_[0-9A-Fa-f]{{8}})\s*\(([^)]*)\)\s*;"
    ));
    for pm in finditer(&proto_re, clean, 0, part.opening) {
        let callee = to_string(group(clean, &pm, 1));
        let params = to_string(group(clean, &pm, 2));
        let call_then_assign = re(&format!(
            r"\b({callee}\s*\([^;\n]*\))\s*;\s*({IDENT})\s*=\s*arg0\s*;"
        ));
        let mut edits = vec![(
            pm[0].unwrap(),
            pm[1].unwrap(),
            cs(&format!("void *{callee}({params});")),
        )];
        let mut found = false;
        for cm in finditer(&call_then_assign, clean, part.opening, part.end) {
            let call = to_string(group(clean, &cm, 1));
            let dst = to_string(group(clean, &cm, 2));
            edits.push((cm[0].unwrap(), cm[1].unwrap(), cs(&format!("{dst} = {call};"))));
            found = true;
        }
        if found {
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_callee_return_capture.variants" => {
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
    fn retypes_void_callee_and_captures_return() {
        let src = cs(
            "void func_80026690(s32);\nextern void *D_800BEB40;\nvoid func(s32 arg0) {\n    func_80026690(arg0 * 8);\n    D_800BEB40 = arg0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void *func_80026690(s32);") && s.contains("D_800BEB40 = func_80026690(arg0 * 8);")
        }));
    }
}
