//! Rust-only repair: collapse `if (v < 0) { v += (1<<k)-1; } ... (v >>= k)` to `(v / (1<<k))`.
//!
//! When m2c expands signed power-of-2 division with a shift-assign `(var_v1 >>= 0xC)` inside a
//! store expression, GCC schedules the `bltzl` before the store's base-pointer load. Collapsing
//! it back to `(var_v1 / 0x1000)` restores the original schedule (exact 0-score match on A Bug's
//! Life `func_8000C584`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "signed_pow2_div_shift_assign_collapse",
    families: &["signed_pow2_div_shift_assign_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "signed_pow2_div_shift_assign_collapse";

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

    let if_re = re(&format!(
        r"[ \t]*if\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*\1\s*\+=\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*;\s*\}}\n"
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&if_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let Some(mask) = parse_int(&to_string(group(clean, &m, 2))) else {
            continue;
        };
        let pow2 = mask.wrapping_add(1);
        if pow2 == 0 || (pow2 & mask) != 0 {
            continue;
        }
        let k = pow2.trailing_zeros();

        let sh_re = re(&format!(
            r"\(\s*{var}\s*>>=\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)"
        ));
        let matches = finditer(&sh_re, clean, m[1].unwrap(), part.end);
        let Some(sm) = matches.first() else {
            continue;
        };
        if parse_int(&to_string(group(clean, sm, 1))) != Some(k) {
            continue;
        }
        let cand = edit(
            source,
            &[
                (m[0].unwrap(), m[1].unwrap(), cs("")),
                (sm[0].unwrap(), sm[1].unwrap(), cs(&format!("({var} / 0x{pow2:X})"))),
            ],
        );
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_pow2_div_shift_assign_collapse.variants" => {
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
    fn collapses_shift_assign_pow2_div() {
        let src = cs(
            "void func(s16 *p, s32 v) {\n    if (v < 0) {\n        v += 0xFFF;\n    }\n    *p = (s16) (v >>= 0xC);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("*p = (s16) (v / 0x1000);")));
    }
}
