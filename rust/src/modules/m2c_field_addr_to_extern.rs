//! Replace `M2C_FIELD(&func_XXXXXXXX, T *, OFF)` with a direct `extern T D_<addr>;`
//! symbol when `T` is a scalar type (`s8`, `u8`, `s16`, `u16`, `s32`, `u32`, `f32`, `f64`).
//!
//! In N64 overlays, m2c often represents accesses to overlay BSS/data globals as
//! `M2C_FIELD(&func_80127AEC, u16 *, 0x302)` instead of `D_80127DEE`. Compiling
//! through `M2C_FIELD(&func_..., ...)` forces GCC to materialize `&func_...` in a
//! register and index it with a constant offset, whereas the original code loaded
//! `D_80127DEE` directly with `lui`/`lhu`/`sh` (seen in `func_80110784`, `func_80111BE8`,
//! `func_80111C54`, `func_80112830`, `func_80113224`).

use std::collections::BTreeMap;

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_field_addr_to_extern",
    families: &["m2c_field_addr_to_extern"],
    needs: &["source", "name"],
    order: 178,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn parse_offset(s: &str) -> Option<u32> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let field_rx = re(
        r"M2C_FIELD\(\s*&func_([0-9A-Fa-f]{8})\s*,\s*(s8|u8|s16|u16|s32|u32|f32|f64)\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)",
    );
    let matches = finditer(&field_rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    let mut patched: Vec<char> = Vec::with_capacity(source.len() + 64);
    let mut cursor = 0;
    let mut changed = false;

    for m in &matches {
        let base_hex: String = group(source, m, 1).iter().collect();
        let ty: String = group(source, m, 2).iter().collect();
        let off_str: String = group(source, m, 3).iter().collect();
        let Some(base) = u32::from_str_radix(&base_hex, 16).ok() else {
            continue;
        };
        let Some(off) = parse_offset(&off_str) else {
            continue;
        };
        let Some(addr) = base.checked_add(off) else {
            continue;
        };
        let sym = format!("D_{:08X}", addr);
        decls.entry(sym.clone()).or_insert_with(|| ty.clone());

        let start = m[0].unwrap();
        let end = m[1].unwrap();
        patched.extend_from_slice(&source[cursor..start]);
        patched.extend_from_slice(&cs(&sym));
        cursor = end;
        changed = true;
    }

    if !changed {
        return vec![];
    }
    patched.extend_from_slice(&source[cursor..]);

    let patched_str: String = patched.iter().collect();
    let mut header_lines = String::new();
    for (sym, ty) in &decls {
        let already = format!(" {};", sym);
        if !patched_str.contains(&already) {
            header_lines.push_str(&format!("extern {} {};\n", ty, sym));
        }
    }

    let final_src = if header_lines.is_empty() {
        patched
    } else if let Some(pos) = patched_str.find("\nextern ") {
        let mut out = String::with_capacity(patched_str.len() + header_lines.len());
        out.push_str(&patched_str[..pos + 1]);
        out.push_str(&header_lines);
        out.push_str(&patched_str[pos + 1..]);
        cs(&out)
    } else {
        let mut out = String::with_capacity(patched_str.len() + header_lines.len());
        out.push_str(&header_lines);
        out.push_str(&patched_str);
        cs(&out)
    };

    if final_src == source {
        return vec![];
    }
    vec![(cs("m2c_field_addr_to_extern"), final_src)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_addr_to_extern.variants" => {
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
    fn rewrites_m2c_field_func_addr_to_extern() {
        let src = cs(
            "extern M2C_UNK func_80127AEC;\nvoid f(void) { M2C_FIELD(&func_80127AEC, u16 *, 0x302) = 0; }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("extern u16 D_80127DEE;"));
        assert!(txt.contains("D_80127DEE = 0;"));
    }

    #[test]
    fn skips_non_func_base() {
        let src = cs("void f(void *p) { M2C_FIELD(p, u16 *, 0x10) = 0; }\n");
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
