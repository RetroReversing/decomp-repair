//! Rust-only repair: adjust an m2c stack-buffer size (`char spXX[N]` by `-8`/`-16`/`+8`) or
//! expand a 4-byte `M2C_UNK spXX;` scalar whose address is taken (`&spXX`) into a 60/64-byte
//! matrix array (`s32 spXX[15]` / `s32 spXX[16]`).
//!
//! Matched 8 Deep-Permuter-exhausted functions in Aero Fighters Assault (IDO 7.1) to score 0.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_local_size_adjust",
    families: &["stack_local_size_adjust"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_local_size_adjust";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<i64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);

    let mut out = vec![];
    let mut seen = HashSet::new();

    // 1. Adjust `char spXX[N];` by -8 or -16
    let arr_re = re(r"\b(char|u8|s8)\s+(sp[0-9A-Fa-f]+)\[(0x[0-9A-Fa-f]+|[0-9]+)\]\s*;");
    for m in finditer(&arr_re, clean, part.opening, part.end) {
        let ty = to_string(group(clean, &m, 1));
        let sp = to_string(group(clean, &m, 2));
        let Some(old_n) = parse_int(&to_string(group(clean, &m, 3))) else {
            continue;
        };
        for delta in [-8i64, -16i64, 8i64] {
            let new_n = old_n + delta;
            if new_n <= 0 {
                continue;
            }
            let repl = format!("{ty} {sp}[0x{new_n:X}];");
            let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }

    // 2. Expand `M2C_UNK spXX;` whose address `&spXX` is taken into `s32 spXX[15]` or `s32 spXX[16]`
    let sc_re = re(r"\b(?:M2C_UNK|s32|u32|f32)\s+(sp[0-9A-Fa-f]+)\s*;");
    let src_str = to_string(source);
    for m in finditer(&sc_re, clean, part.opening, part.end) {
        let sp = to_string(group(clean, &m, 1));
        if !body_str.contains(&format!("&{sp}")) {
            continue;
        }
        for count in [15usize, 16usize, 17usize] {
            let decl = format!("s32 {sp}[{count}];");
            let c1 = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&decl))]);
            let c2 = cs(&to_string(&c1).replace(&format!("&{sp}"), &sp));
            if c2 != source && seen.insert(c2.clone()) {
                out.push((cs(FAMILY), c2));
            }
        }
    }

    let _ = src_str;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_local_size_adjust.variants" => {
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
    fn shrinks_char_stack_array_and_expands_matrix_scalar() {
        let src1 = cs("void f(void) {\n    char sp54[0x4C];\n    g(sp54);\n}\n");
        let r1 = variants(&src1, &cs("f"));
        assert!(r1.iter().any(|(_, t)| to_string(t).contains("char sp54[0x44];")));

        let src2 = cs("void f(void) {\n    M2C_UNK sp38;\n    g(&sp38);\n}\n");
        let r2 = variants(&src2, &cs("f"));
        assert!(r2.iter().any(|(_, t)| to_string(t).contains("s32 sp38[15];") && to_string(t).contains("g(sp38)")));
    }
}
