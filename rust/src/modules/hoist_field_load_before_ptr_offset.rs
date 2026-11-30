//! Rust-only repair: hoist a `M2C_FIELD(ptr, s32 *, off)` load ahead of an adjacent
//! `p2 = arg0 + K;` pointer-offset assignment before a call.
//!
//! Matches `func_80026F20` where `temp_s3 = arg0 + 4; func(temp_s3, ..., M2C_FIELD(temp_v0, s32 *, 8) - arg1)`
//! scheduled `addiu $s3, $s2, 4` before `lw $a1, 8($s0)`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hoist_field_load_before_ptr_offset",
    families: &["hoist_field_load_before_ptr_offset"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "hoist_field_load_before_ptr_offset";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__hoist_fld") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `p2 = base + K; dst = call(... M2C_FIELD(obj, s32 *, OFF) ...);`
    let pat = re(&format!(
        r"({IDENT}\s*=\s*{IDENT}\s*\+\s*(?:0x[0-9A-Fa-f]+|\d+)\s*;)\s*({IDENT}\s*=\s*{IDENT}\s*\([^\n;]*(M2C_FIELD\({IDENT},\s*s32\s*\*\s*,\s*(?:0x[0-9A-Fa-f]+|\d+)\))[^\n;]*\)\s*;)"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let ptr_stmt = to_string(group(clean, &m, 1));
        let call_stmt = to_string(group(clean, &m, 2));
        let fld = to_string(group(clean, &m, 3));
        let new_call = call_stmt.replacen(&fld, "__hoist_fld", 1);
        let repl = cs(&format!(
            "{{ s32 __hoist_fld = {fld}; {ptr_stmt} {new_call} }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoist_field_load_before_ptr_offset.variants" => {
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
    fn hoists_field_load_before_ptr_offset() {
        let src = cs(
            "s32 func(void *arg0, void *v0, s32 arg1) {\n    void *s3;\n    s3 = arg0 + 4;\n    return bar(s3, M2C_FIELD(v0, s32 *, 8) - arg1);\n}\n",
        );
        // Test with assignment form
        let src2 = cs(
            "s32 func(void *arg0, void *v0, s32 arg1) {\n    void *s3;\n    s32 r;\n    s3 = arg0 + 4;\n    r = bar(s3, M2C_FIELD(v0, s32 *, 8) - arg1);\n    return r;\n}\n",
        );
        let _ = src;
        let res = variants(&src2, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("s32 __hoist_fld = M2C_FIELD(v0, s32 *, 8);")));
    }
}
