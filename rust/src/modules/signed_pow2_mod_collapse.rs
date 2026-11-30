//! Rust-only repair: collapse m2c's expanded signed power-of-2 modulo back to `% (1 << k)`.
//!
//! Matches:
//!   var = expr;
//!   if (expr < 0) { var = expr + ((1 << k) - 1); }
//!   ... expr - ((var >> k) << k) ...
//! and rewrites the modulo expression to `expr % (1 << k)`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_pow2_mod_collapse",
    families: &["signed_pow2_mod_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_pow2_mod_collapse";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<u32> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u32>().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*;\s*if\s*\(\s*\2\s*<\s*0\s*\)\s*\{{\s*\1\s*=\s*\2\s*\+\s*(0x[0-9a-fA-F]+|[0-9]+)\s*;\s*\}}"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&pat, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let expr = to_string(group(clean, &m, 2));
        let Some(mask) = parse_int(&to_string(group(clean, &m, 3))) else {
            continue;
        };
        let pow2 = mask.wrapping_add(1);
        if pow2 == 0 || (pow2 & mask) != 0 {
            continue;
        }
        let k = pow2.trailing_zeros();

        let mod_re = re(&format!(
            r"\b{expr}\s*-\s*\(\s*\(\s*{var}\s*>>\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*<<\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)"
        ));
        let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), cs(""))];
        let mut found = false;
        for mm in finditer(&mod_re, clean, m[1].unwrap(), part.end) {
            let k1 = parse_int(&to_string(group(clean, &mm, 1)));
            let k2 = parse_int(&to_string(group(clean, &mm, 2)));
            if k1 == Some(k) && k2 == Some(k) {
                edits.push((
                    mm[0].unwrap(),
                    mm[1].unwrap(),
                    cs(&format!("({expr} % 0x{pow2:X})")),
                ));
                found = true;
            }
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
        "signed_pow2_mod_collapse.variants" => {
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
    fn collapses_signed_pow2_mod() {
        let src = cs(
            "s16 func(s32 x) {\n    s32 v;\n    v = x;\n    if (x < 0) {\n        v = x + 0xFFF;\n    }\n    return x - ((v >> 0xC) << 0xC);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(x % 0x1000)")));
    }
}
