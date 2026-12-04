//! Rust-only repair: rewrite m2c's `p += 1; callee(*p, ...);` inside a counted
//! loop to `callee(*p, ...); p += 1;` (fixing the post-increment shift and
//! preserving the alias reload).
//!
//! Matches `func_8000B428` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ptr_preinc_before_call_to_index",
    families: &["ptr_preinc_before_call_to_index"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ptr_preinc_before_call_to_index";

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

    // Match `p += 1; callee(*p, ...);`
    let pat = re(&format!(
        r"({IDENT})\s*\+=\s*1\s*;\s*({IDENT}\s*\(\s*\*({IDENT})\b[^\n;]*\)\s*;)"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let p1 = to_string(group(clean, &m, 1));
        let call = to_string(group(clean, &m, 2));
        let p2 = to_string(group(clean, &m, 3));
        if p1 != p2 {
            continue;
        }
        let repl = cs(&format!("{call}\n            {p1} += 1;"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ptr_preinc_before_call_to_index.variants" => {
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
    fn moves_ptr_increment_after_deref_call() {
        let src = cs(
            "void func(s32 **p, s32 a) {\n    p += 1;\n    bar(*p, a);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.find("bar(*p, a);").unwrap() < s.find("p += 1;").unwrap()
        }));
    }
}
