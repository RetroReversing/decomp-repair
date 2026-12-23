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
    needs: &["source", "name", "asm"],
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

/// Whether the target stores a float register at `offset` of a register: `swc1 $f0, 0x8($a0)`.
fn float_store_at(asm: &[char], offset: i64) -> bool {
    let rx = re(r"\bswc1\s+\$f\w+\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\(");
    finditer(&rx, asm, 0, asm.len())
        .iter()
        .any(|m| number(&group(asm, m, 1).iter().collect::<String>()) == Some(offset))
}

fn number(text: &str) -> Option<i64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// `*(u32 *)((u8 *) p + 8) = 0xBFE0E560;` where the target stores offset 8 with `swc1`: the value is a float constant
/// (the lui/ori/mtc1 pair), so the store is `*(f32 *)(..) = -1.757f;`.
fn integer_cast_stores(source: &[char], asm: &[char]) -> Vec<(usize, usize, Vec<char>)> {
    let rx = re(
        r"\*\(\s*([su]32)\s*\*\)\s*\(\s*\(\s*[su]8\s*\*\s*\)\s*\w+\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)\s*=\s*(0x[0-9A-Fa-f]{8})\s*;",
    );
    let mut edits = vec![];
    for m in &finditer(&rx, source, 0, source.len()) {
        let offset = number(&group(source, m, 2).iter().collect::<String>());
        let value: String = group(source, m, 3).iter().collect();
        let Some(literal) = u32::from_str_radix(&value[2..], 16).ok().and_then(format_f32_literal) else { continue };
        if offset.map_or(false, |o| float_store_at(asm, o)) {
            edits.push((m[2].unwrap(), m[3].unwrap(), cs("f32")));
            edits.push((m[6].unwrap(), m[7].unwrap(), cs(&literal)));
        }
    }
    edits
}

pub fn variants(source: &[char], _name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"(?:M2C_FIELD\([^;]+,\s*f32\s*\*\s*,[^)]+\)|\(\*\(\s*f32\s*\*\)\([^;]+\)\))\s*=\s*(0x[0-9A-Fa-f]{8})\s*;",
    );
    let mut edits = integer_cast_stores(source, asm);
    for m in &finditer(&rx, source, 0, source.len()) {
        let hex_str: String = group(source, m, 1).iter().collect();
        if let Ok(bits) = u32::from_str_radix(hex_str.trim_start_matches("0x").trim_start_matches("0X"), 16) {
            if let Some(lit) = format_f32_literal(bits) {
                edits.push((m[2].unwrap(), m[3].unwrap(), cs(&lit)));
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort();
    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for (start, end, text) in edits {
        patched.extend_from_slice(&source[cursor..start]);
        patched.extend_from_slice(&text);
        cursor = end;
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
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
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
        let res = variants(&src, &cs("f"), &cs(""));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(p, f32 *, 0x11C) = -70.0f;"));
    }

    #[test]
    fn retypes_an_integer_cast_store_the_target_makes_from_a_float_register() {
        let src = cs("void f(void *p) {\n    *(u32 *)((u8 *)p + 8) = 0xBFE0E560;\n}\n");
        let asm = cs("/* 0 */  swc1       $f0, 0x8($a0)\n");
        let res = variants(&src, &cs("f"), &asm);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("*(f32 *)((u8 *)p + 8) = -1.757f;"), "{txt}");
        assert!(variants(&src, &cs("f"), &cs("/* 0 */  sw         $v0, 0x8($a0)\n")).is_empty());
    }
}
