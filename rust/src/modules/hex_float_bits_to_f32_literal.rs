//! Convert 8-digit IEEE-754 hex float bit patterns assigned to `f32 *`
//! `M2C_FIELD` / expanded pointer stores back into `f32` literals.
//!
//! When GCC loads a float constant via `lui $at, 0xc28c; mtc1 $at, $f0`
//! (`-70.0f`), m2c sometimes emits `M2C_FIELD(p, f32 *, 0x11C) = 0xC28C0000;`
//! (seen in `func_8000949C`). Assigning an 8-digit integer hex literal to an
//! `f32 *` converts the integer to float instead of preserving the IEEE-754
//! bits. Rewriting it to `-70.0f` restores the exact `lui` + `mtc1` sequence.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hex_float_bits_to_f32_literal",
    families: &["hex_float_bits_to_f32_literal"],
    needs: &["source", "name"],
    order: 174,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn format_f32_literal(bits: u32) -> Option<String> {
    let val = f32::from_bits(bits);
    if !val.is_finite() {
        return None;
    }
    // Only rewrite IEEE-754 floats whose exponent is in a normal, plausible
    // range (not tiny subnormals or huge garbage integers).
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    if !(-20..=20).contains(&exp) {
        return None;
    }
    let s = format!("{}", val);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        Some(format!("{}f", s))
    } else {
        Some(format!("{}.0f", s))
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"(?:M2C_FIELD\([^;]+,\s*f32\s*\*\s*,[^)]+\)|\(\*\(\s*f32\s*\*\)\([^;]+\)\))\s*=\s*(0x[0-9A-Fa-f]{8})\s*;",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    let mut changed = false;
    for m in &matches {
        let hex_s = m[2].unwrap();
        let hex_e = m[3].unwrap();
        let hex_str: String = group(source, m, 1).iter().collect();
        if let Ok(bits) = u32::from_str_radix(hex_str.trim_start_matches("0x").trim_start_matches("0X"), 16) {
            if let Some(lit) = format_f32_literal(bits) {
                patched.extend_from_slice(&source[cursor..hex_s]);
                patched.extend_from_slice(&cs(&lit));
                cursor = hex_e;
                changed = true;
            }
        }
    }
    if !changed {
        return vec![];
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched == source {
        return vec![];
    }
    vec![(cs("hex_float_bits_to_f32_literal"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hex_float_bits_to_f32_literal.variants" => {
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
    fn rewrites_m2c_field_hex_float_bits_to_f32_literal() {
        let src = cs("void f(void *p) {\n    M2C_FIELD(p, f32 *, 0x11C) = 0xC28C0000;\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(p, f32 *, 0x11C) = -70.0f;"));
    }
}
