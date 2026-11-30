//! Rust-only repair: when a `void` function allocates/receives a pointer `p = alloc(...)`,
//! initializes fields through `p`, and has no `return`, offer `void *` return type +
//! `return p;` at the end.
//!
//! Matches `func_8002C9E0` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_alloc_return_restore",
    families: &["void_alloc_return_restore"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_alloc_return_restore";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("return ") {
        return vec![];
    }
    let header = to_string(&clean[..part.opening]);
    let fn_name = to_string(name);
    let sig_pat = re(&format!(r"\bvoid\s+{fn_name}\s*\("));
    let Some(sig_m) = finditer(&sig_pat, clean, 0, part.opening).into_iter().next() else {
        return vec![];
    };
    let sig_start = sig_m[0].unwrap();
    let void_end = sig_start + 4;

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Find `ptr = func_...(...);`
    let alloc_pat = re(&format!(r"({IDENT})\s*=\s*{IDENT}\s*\([^\n;]*\)\s*;"));
    if let Some(m) = finditer(&alloc_pat, clean, part.opening, part.end).into_iter().next() {
        let ptr = to_string(group(clean, &m, 1));
        let close_pos = part.end - 1;
        let cand = edit(
            source,
            &[
                (sig_start, void_end, cs("void *")),
                (close_pos, close_pos, cs(&format!("    return {ptr};\n"))),
            ],
        );
        push(cand);
    }

    let _ = header;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_alloc_return_restore.variants" => {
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
    fn restores_void_ptr_return_on_alloc_init() {
        let src = cs(
            "void func(s32 arg0) {\n    void *temp_v0;\n    temp_v0 = alloc(0x48);\n    *(s32 *)temp_v0 = arg0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void * func") && s.contains("return temp_v0;")
        }));
    }
}
