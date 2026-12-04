//! Rust-only repair: drop a bogus trailing `MULT_HI(...)` argument from a function call.
//!
//! Right after a division by a constant (e.g. `/ 10` using `mult` + `mfhi $a2`), m2c often
//! hallucinates the leftover `$a2`/`$a3` register as an extra trailing `MULT_HI(...)` argument.
//! Dropping it (and the trailing parameter from the callee's prototype) restores the exact call
//! (exact 0-score match on A Bug's Life `func_8001DE20`, 30 instructions).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_drop_trailing_mult_hi_arg",
    families: &["call_drop_trailing_mult_hi_arg"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_drop_trailing_mult_hi_arg";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let call_re = re(&format!(
        r"\b({IDENT})\s*\(([^;\n]+),\s*MULT_HI\([^)]*\)\s*\)"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();

    for m in finditer(&call_re, clean, part.opening, part.end) {
        let callee = to_string(group(clean, &m, 1));
        let prefix_args = to_string(group(clean, &m, 2));
        let mut edits = vec![(
            m[0].unwrap(),
            m[1].unwrap(),
            cs(&format!("{callee}({prefix_args})")),
        )];
        // Also trim the last parameter from the callee's prototype if present
        let proto_re = re(&format!(r"\b{callee}\s*\(([^;\n]+),\s*[^,);\n]+\)\s*;"));
        for pm in finditer(&proto_re, clean, 0, part.opening) {
            let p_prefix = to_string(group(clean, &pm, 1));
            edits.push((
                pm[0].unwrap(),
                pm[1].unwrap(),
                cs(&format!("{callee}({p_prefix});")),
            ));
        }
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_drop_trailing_mult_hi_arg.variants" => {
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
    fn drops_trailing_mult_hi_arg() {
        let src = cs(
            "void foo(s8 *, void *, s32);\nvoid func(s8 *a, void *b, s32 x) {\n    foo(a, b, MULT_HI(x, 0x66666667));\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("void foo(s8 *, void *);") && s.contains("foo(a, b);")
        }));
    }
}
