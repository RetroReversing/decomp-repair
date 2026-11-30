//! Rust-only repair: rewrite `M2C_FIELD((base + (idx * scale)), T *, off)` to
//! `((T *)(base + off))[idx]`.
//!
//! Under IDO 7.1 `-O2`, computing `base + idx * 4` on a byte pointer emits
//! `addu dst, scaled_idx, base`, whereas indexing `((T *)(base + off))[idx]`
//! emits `addu dst, base, scaled_idx` (exact 0-score match on `func_802FC87C` in
//! Aero Fighters Assault).
use std::collections::HashSet;

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_field_scaled_add_to_array_index",
    families: &["m2c_field_scaled_add_to_array_index"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_field_scaled_add_to_array_index";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate().skip(open_idx) {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(s[start..].trim());
    parts
}

fn parse_scaled_add(expr: &str) -> Option<(&str, &str)> {
    let inner = expr.trim().strip_prefix('(')?.strip_suffix(')')?.trim();
    let plus = inner.find('+')?;
    let base = inner[..plus].trim();
    if base.is_empty() || !base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let rhs = inner[plus + 1..].trim().strip_prefix('(')?.strip_suffix(')')?.trim();
    let star = rhs.rfind('*')?;
    let scale = rhs[star + 1..].trim();
    if !matches!(scale, "2" | "4" | "8") {
        return None;
    }
    let idx_expr = rhs[..star].trim();
    if idx_expr.is_empty() {
        return None;
    }
    Some((base, idx_expr))
}

fn rewrite_all(src: &str) -> Option<String> {
    let mut out = String::with_capacity(src.len());
    let mut pos = 0usize;
    let mut changed = false;

    while let Some(rel) = src[pos..].find("M2C_FIELD(") {
        let start = pos + rel;
        let open = start + "M2C_FIELD".len();
        let Some(close) = find_matching_paren(src, open) else {
            break;
        };
        let inner = &src[open + 1..close];
        let parts = split_top_level_commas(inner);
        if parts.len() == 3 {
            if let Some((base, idx_expr)) = parse_scaled_add(parts[0]) {
                let ty = parts[1];
                let off = parts[2];
                out.push_str(&src[pos..start]);
                out.push_str(&format!("(({ty})({base} + {off}))[{idx_expr}]"));
                pos = close + 1;
                changed = true;
                continue;
            }
        }
        out.push_str(&src[pos..open + 1]);
        pos = open + 1;
    }

    if !changed {
        return None;
    }
    out.push_str(&src[pos..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(_) = view(source, name) else {
        return vec![];
    };
    let src = to_string(source);
    if !src.contains("M2C_FIELD(") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = HashSet::new();
    if let Some(cand_s) = rewrite_all(&src) {
        let cand = cs(&cand_s);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_scaled_add_to_array_index.variants" => {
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
    fn rewrites_m2c_field_scaled_add_to_array_index() {
        let src = cs(
            "s32 func(u8 *arg0, s32 arg1) {\n    return M2C_FIELD((arg0 + (M2C_FIELD(arg0, u8 *, 0xA4) * 4)), s32 *, 0x130);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1)
            .contains("((s32 *)(arg0 + 0x130))[M2C_FIELD(arg0, u8 *, 0xA4)]"));
    }
}
