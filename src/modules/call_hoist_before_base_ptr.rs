//! Rust-only repair: hoist a call (and its arg temp) above an independent `__base_D_...` setup.
//!
//! When m2c emits:
//!   __base_D_800927C8 = D_800927C8;
//!   temp_s0 = (arg0 * 4) + __base_D_800927C8;
//!   temp = ...;
//!   temp_fs0 = func_80017D7C(arg3 - temp);
//! hoisting the call (and its preceding temp assignment) above the base-pointer setup restores
//! the original `jal` position (exact 0-score match on A Bug's Life `func_80017E08`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_hoist_before_base_ptr",
    families: &["call_hoist_before_base_ptr"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_hoist_before_base_ptr";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"([ \t]*__base_{IDENT}\s*=\s*[^;\n]+;\n[ \t]*{IDENT}\s*=\s*[^;\n]+;\n)([ \t]*{IDENT}\s*=\s*[^;\n]+;\n[ \t]*{IDENT}\s*=\s*{IDENT}\s*\([^;\n]+\)\s*;\n)"
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let base_block = to_string(group(clean, &m, 1));
        let call_block = to_string(group(clean, &m, 2));
        if call_block.contains("__base_") {
            continue;
        }
        let repl = format!("{call_block}{base_block}");
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_hoist_before_base_ptr.variants" => {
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
    fn hoists_call_above_base_ptr_setup() {
        let src = cs(
            "void func(s32 arg0, s32 arg3) {\n    __base_D_1 = D_1;\n    temp_s0 = (arg0 * 4) + __base_D_1;\n    temp = arg0 + 1;\n    temp_fs0 = foo(arg3 - temp);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("temp_fs0 = foo(arg3 - temp);\n    __base_D_1 = D_1;")));
    }
}
