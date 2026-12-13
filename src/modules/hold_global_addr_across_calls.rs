//! Rust-only repair: hoist `s32 *__g = &D_...;` when a function passes both `D_...`
//! and `&D_...` across calls.
//!
//! Matches `func_80008AFC` where GCC holds `&D_8005881C` in `$s0` across `func_8000D6D4(*p, ...)`
//! and `func_80007680(p, ...)`.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hold_global_addr_across_calls",
    families: &["hold_global_addr_across_calls"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "hold_global_addr_across_calls";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__g_") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let addr_re = re(&format!(r"(?&)(D_[0-9A-Fa-f]{{8}})\b"));
    let mut syms = std::collections::HashSet::new();
    for m in finditer(&addr_re, clean, part.opening, part.end) {
        syms.insert(to_string(group(clean, &m, 1)));
    }

    for sym in syms {
        // Check that `sym` is also used by value (not just `&sym`)
        let raw_body = to_string(&source[part.opening + 1..part.end]);
        let without_addr = raw_body.replace(&format!("&{sym}"), "__ADDR__");
        if !without_addr.contains(&sym) {
            continue;
        }
        let ptr_name = format!("__g_{sym}");
        let rewritten = without_addr
            .replace(&sym, &format!("(*{ptr_name})"))
            .replace("__ADDR__", &ptr_name);
        let mut cand = String::new();
        cand.push_str(&to_string(&source[..part.opening + 1]));
        cand.push_str(&format!("\n    s32 *{ptr_name} = &{sym};"));
        cand.push_str(&rewritten);
        cand.push_str(&to_string(&source[part.end..]));
        push(cs(&cand));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hold_global_addr_across_calls.variants" => {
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
    fn hoists_global_address_pointer_local() {
        let src = cs(
            "extern s32 D_8005881C;\nvoid func(s32 a0) {\n    foo(D_8005881C, a0);\n    bar(&D_8005881C, a0);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("s32 *__g_D_8005881C = &D_8005881C;")
                && s.contains("foo((*__g_D_8005881C), a0);")
                && s.contains("bar(__g_D_8005881C, a0);")
        }));
    }
}
