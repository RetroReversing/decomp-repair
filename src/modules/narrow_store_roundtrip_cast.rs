//! Rust-only repair: wrap a narrow (8-bit or 16-bit) identifier store in a signed/unsigned
//! round-trip cast pair (`(u16)(s16)x` / `(s16)(u16)x`, or `(u8)(s8)x` / `(s8)(u8)x`).
//!
//! Example:
//!   `*(s16 *)((s8 *)arg0 + 0xE2) = arg1;`
//!   -> `*(s16 *)((s8 *)arg0 + 0xE2) = (u16)(s16)arg1;`
//!
//!   `arg0->unkE2 = arg1;` (where `arg1` is `u16`)
//!   -> `arg0->unkE2 = (u16)(s16)arg1;`
//!
//! Hypothesis (observed on IDO 7.1 `-O2`, not confirmed in compiler source):
//! Casting a narrow parameter/local through `(u16)(s16)` (or `(u8)(s8)`) on a narrow `sh`/`sb`
//! store emits sign-extend + zero-extend nodes that consume two slots from IDO `ugen`'s
//! round-robin temporary register ring (`$t6`, `$t7`) before the narrow store eliminates both
//! redundant extensions, shifting subsequent constant/temp allocations by +2 (`$t6` -> `$t8`)
//! while preserving exact low-8/16-bit semantics.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_store_roundtrip_cast",
    families: &["narrow_store_roundtrip_cast"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_store_roundtrip_cast";
const MAX_VARIANTS: usize = 16;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Returns `(unsigned_ty, signed_ty)` for a narrow scalar type name.
fn narrow_pair_for_type(ty: &str) -> Option<(&'static str, &'static str)> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(("u8", "s8")),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(("u16", "s16")),
        _ => None,
    }
}

/// Collects narrow parameter/local scalar declarations inside the function signature and body.
fn narrow_scalars(clean: &[char], fn_start: usize, fn_end: usize) -> Vec<(String, (&'static str, &'static str))> {
    let pat = re(
        r"\b(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s+([A-Za-z_]\w*)\s*(?:[,);=])",
    );
    let mut out: Vec<(String, (&'static str, &'static str))> = vec![];
    for m in finditer(&pat, clean, fn_start, fn_end) {
        let ty = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let name = to_string(&clean[m[4].unwrap()..m[5].unwrap()]);
        if let Some(pair) = narrow_pair_for_type(&ty) {
            if let Some(entry) = out.iter_mut().find(|(k, _)| *k == name) {
                entry.1 = pair;
            } else {
                out.push((name, pair));
            }
        }
    }
    out
}

fn narrow_arrays(clean: &[char]) -> Vec<(String, (&'static str, &'static str))> {
    let pat = re(
        r"(?:^|[;{}\n])\s*(?:extern\s+)?(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s+([A-Za-z_]\w*)\s*\[",
    );
    let mut out: Vec<(String, (&'static str, &'static str))> = vec![];
    for m in finditer(&pat, clean, 0, clean.len()) {
        let ty = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let name = to_string(&clean[m[4].unwrap()..m[5].unwrap()]);
        if let Some(pair) = narrow_pair_for_type(&ty) {
            if let Some(entry) = out.iter_mut().find(|(k, _)| *k == name) {
                entry.1 = pair;
            } else {
                out.push((name, pair));
            }
        }
    }
    out
}

fn lhs_narrow_pair(
    lhs: &str,
    arrays: &[(String, (&'static str, &'static str))],
) -> Option<(&'static str, &'static str)> {
    let l = lhs.trim();
    let lc = cs(l);
    let deref = re(
        r"^\(?\s*\*\s*\(\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*\)",
    );
    if let Some(m) = deref.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_pair_for_type(&ty);
    }
    let m2c = re(
        r"^\s*M2C_FIELD\s*\([^,]+,\s*(s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\*\s*,",
    );
    if let Some(m) = m2c.match_at(&lc, 0) {
        let ty = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        return narrow_pair_for_type(&ty);
    }
    let idx = re(r"^\(?\s*([A-Za-z_]\w*)\s*\[");
    if let Some(m) = idx.match_at(&lc, 0) {
        let name = to_string(&lc[m[2].unwrap()..m[3].unwrap()]);
        if let Some((_, pair)) = arrays.iter().find(|(k, _)| *k == name) {
            return Some(*pair);
        }
    }
    None
}

fn is_memory_lhs(lhs: &str) -> bool {
    let l = lhs.trim();
    l.contains("->") || l.contains('.') || l.contains('[') || l.starts_with('*') || l.starts_with("(*") || l.starts_with("M2C_FIELD")
}

/// Parses a plain identifier or single narrow-cast identifier on the RHS:
/// `arg1`, `(s16)arg1`, `(u16) arg1`, `(s8)(arg1)`.
/// Skips already double-cast expressions like `(u16)(s16)arg1`.
fn parse_rhs_ident(rhs: &str) -> Option<String> {
    let trimmed = rhs.trim();
    let tc = cs(trimmed);
    let plain = re(r"^\(?\s*([A-Za-z_]\w*)\s*\)?$");
    if let Some(m) = plain.match_at(&tc, 0) {
        let ident = to_string(&tc[m[2].unwrap()..m[3].unwrap()]);
        if ident != "NULL" {
            return Some(ident);
        }
        return None;
    }
    let single_cast = re(
        r"^\(\s*(?:s8|u8|s16|u16|signed\s+char|unsigned\s+char|signed\s+short|unsigned\s+short|char|short)\s*\)\s*\(?\s*([A-Za-z_]\w*)\s*\)?$",
    );
    if let Some(m) = single_cast.match_at(&tc, 0) {
        let ident = to_string(&tc[m[2].unwrap()..m[3].unwrap()]);
        if ident != "NULL" {
            return Some(ident);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let sig_start = clean[..part.opening]
        .iter()
        .rposition(|&c| c == '(')
        .unwrap_or(0);
    let scalars = narrow_scalars(clean, sig_start, part.end);
    let arrays = narrow_arrays(clean);
    let stmt_pat = re(r"(?<![=!<>+\-*/&|^%])([^;{}=\n][^;{}=]*?)\s=\s([^;{}=][^;{}]*?);");

    let mut out = vec![];
    let mut seen = HashSet::new();

    for m in finditer(&stmt_pat, clean, part.opening, part.end) {
        if out.len() >= MAX_VARIANTS {
            break;
        }
        let lhs = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        if !is_memory_lhs(&lhs) {
            continue;
        }
        let rhs_lo = m[4].unwrap();
        let rhs_hi = m[5].unwrap();
        let rhs = to_string(&source[rhs_lo..rhs_hi]);

        let Some(ident) = parse_rhs_ident(&rhs) else {
            continue;
        };

        let pair = lhs_narrow_pair(&lhs, &arrays)
            .or_else(|| scalars.iter().find(|(k, _)| *k == ident).map(|(_, p)| *p));
        let Some((u_ty, s_ty)) = pair else {
            continue;
        };

        for replacement in [
            format!("({u_ty})({s_ty}){ident}"),
            format!("({s_ty})({u_ty}){ident}"),
        ] {
            if out.len() >= MAX_VARIANTS {
                break;
            }
            if replacement == rhs.trim() {
                continue;
            }
            let cand = edit(source, &[(rhs_lo, rhs_hi, cs(&replacement))]);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_store_roundtrip_cast.variants" => {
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
    fn rewrites_raw_halfword_store_of_u16_param() {
        let src = cs(
            "void func_802D6DC4(void *arg0, u16 arg1) {\n    *(s16 *)((s8 *)arg0 + 0xE2) = arg1;\n}\n",
        );
        let res = variants(&src, &cs("func_802D6DC4"));
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].0, cs(FAMILY));
        assert!(to_string(&res[0].1).contains("*(s16 *)((s8 *)arg0 + 0xE2) = (u16)(s16)arg1;"));
        assert!(to_string(&res[1].1).contains("*(s16 *)((s8 *)arg0 + 0xE2) = (s16)(u16)arg1;"));
    }

    #[test]
    fn rewrites_struct_field_store_of_u16_param() {
        let src = cs(
            "void func_802D6DC4(UnkStruct *arg0, u16 arg1) {\n    arg0->unkE2 = arg1;\n}\n",
        );
        let res = variants(&src, &cs("func_802D6DC4"));
        assert_eq!(res.len(), 2);
        assert!(to_string(&res[0].1).contains("arg0->unkE2 = (u16)(s16)arg1;"));
        assert!(to_string(&res[1].1).contains("arg0->unkE2 = (s16)(u16)arg1;"));
    }

    #[test]
    fn rewrites_byte_store_of_u8_param() {
        let src = cs(
            "void f(void *p, u8 x) {\n    *(s8 *)((s8 *)p + 4) = x;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        assert!(to_string(&res[0].1).contains("*(s8 *)((s8 *)p + 4) = (u8)(s8)x;"));
    }

    #[test]
    fn skips_word_store_of_s32_param() {
        let src = cs(
            "void f(void *p, s32 x) {\n    *(s32 *)((s8 *)p + 4) = x;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }

    #[test]
    fn skips_already_double_cast() {
        let src = cs(
            "void f(UnkStruct *arg0, u16 arg1) {\n    arg0->unkE2 = (u16)(s16)arg1;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
