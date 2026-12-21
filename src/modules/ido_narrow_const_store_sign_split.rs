//! Rust-only repair: flip the signedness of one narrow constant store (`s8 <-> u8`, `s16 <-> u16`)
//! when two or more narrow stores of the same small positive constant share the same signedness.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` and `ido-7.1-ncc -O2 -mips2` without compiler
//! source): IDO `uopt` CSEs a small positive integer constant (such as `1`) across narrow stores
//! that share the same signedness (e.g., `*(s8 *)(p + 0x74) = 1;` and `*(s16 *)(p + 0xA6) = 1;`)
//! into a single `addiu $v0, $zero, 1`. Changing one store's pointer cast to the opposite
//! signedness (`*(u8 *)(p + 0x74) = 1;` or `*(u16 *)(p + 0xA6) = 1;`) is value-preserving for
//! constants in `1..=127` (8-bit) / `1..=32767` (16-bit), splits the constant CSE into two
//! separate `addiu` instructions, and allows an adjacent `{ 0x9C; 0xA6; }` compound block to swap
//! its `sh` emission order. Measured 530 -> 40 on `func_8031F520` (`aero-fighters-assaul`) under
//! `ido-7.1-ncc -O2 -mips2` (and 40 -> 0 after moving the `0xC6` float-mul store above `0xD4`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, group, py_int, re, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "ido_narrow_const_store_sign_split";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 117,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NARROW_TYPE: &str = r"(?:s8|u8|s16|u16)";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

fn parse_pos_const(raw: &[char]) -> Option<i128> {
    let trimmed: Vec<char> = raw
        .iter()
        .copied()
        .take_while(|c| !matches!(c, 'u' | 'U' | 'l' | 'L'))
        .collect();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() > 2 && trimmed[0] == '0' && matches!(trimmed[1], 'x' | 'X') {
        py_int(&trimmed[2..], 16)
    } else if trimmed.iter().all(|c| c.is_ascii_digit()) {
        py_int(&trimmed, 10)
    } else {
        None
    }
}

fn flip_type(ty: &str) -> Option<(&'static str, bool, i128)> {
    match ty {
        "s8" => Some(("u8", true, 0x7F)),
        "u8" => Some(("s8", false, 0x7F)),
        "s16" => Some(("u16", true, 0x7FFF)),
        "u16" => Some(("s16", false, 0x7FFF)),
        _ => None,
    }
}

struct NarrowStore {
    type_start: usize,
    type_end: usize,
    flipped: &'static str,
    is_signed: bool,
    value: i128,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];

    let value_pat = format!(r"(?<![=!<>+\-*/&|^])=\s*({NUMBER})\s*;");
    let cast_re = re(&format!(r"\*\s*\(\s*\(?\s*({NARROW_TYPE})\s*\*\s*\)"));
    let tail_re = re(&format!(r"{value_pat}$"));
    let m2c_head_re = re(r"\bM2C_FIELD\s*\(");
    let m2c_typed_re = re(&format!(r",\s*({NARROW_TYPE})\s*\*\s*,\s*-?(?:{NUMBER})\s*\)$"));
    let m2c_after_re = re(&format!(r"\s*{value_pat}"));

    let mut sites: Vec<NarrowStore> = Vec::new();

    // Form 1: `*(s8 *)(expr) = K;` / `*((s8 *)(expr)) = K;`
    for m in finditer(&cast_re, body, 0, body.len()) {
        let e = m[1].unwrap();
        let Some(semi) = body[e..].iter().position(|&c| c == ';').map(|p| p + e) else {
            continue;
        };
        let piece = &body[e..=semi];
        // Avoid matching across statements or multiple assignments.
        if piece.contains(&'\n') {
            continue;
        }
        let Some(after) = tail_re.search(piece, 0) else {
            continue;
        };
        let ty: String = group(body, &m, 1).iter().collect();
        let Some((flipped, is_signed, max_val)) = flip_type(&ty) else {
            continue;
        };
        let Some(val) = parse_pos_const(group(piece, &after, 1)) else {
            continue;
        };
        if val < 1 || val > max_val {
            continue;
        }
        let (ts, te) = span(&m, 1);
        sites.push(NarrowStore {
            type_start: body_start + ts,
            type_end: body_start + te,
            flipped,
            is_signed,
            value: val,
        });
    }

    // Form 2: `M2C_FIELD(expr, s8 *, off) = K;`
    for m in finditer(&m2c_head_re, body, 0, body.len()) {
        let Some(stop) = close_paren(body, m[1].unwrap() - 1) else {
            continue;
        };
        let inner = &body[m[1].unwrap()..stop];
        let Some(typed) = m2c_typed_re.search(inner, 0) else {
            continue;
        };
        let Some(after) = m2c_after_re.match_at(&body[stop..], 0) else {
            continue;
        };
        let ty: String = group(inner, &typed, 1).iter().collect();
        let Some((flipped, is_signed, max_val)) = flip_type(&ty) else {
            continue;
        };
        let Some(val) = parse_pos_const(group(&body[stop..], &after, 1)) else {
            continue;
        };
        if val < 1 || val > max_val {
            continue;
        }
        let (ts, te) = span(&typed, 1);
        sites.push(NarrowStore {
            type_start: body_start + m[1].unwrap() + ts,
            type_end: body_start + m[1].unwrap() + te,
            flipped,
            is_signed,
            value: val,
        });
    }

    // Group by (constant value, signedness); only emit when >= 2 stores share the same key.
    let mut groups: BTreeMap<(i128, bool), Vec<usize>> = BTreeMap::new();
    for (idx, site) in sites.iter().enumerate() {
        groups
            .entry((site.value, site.is_signed))
            .or_default()
            .push(idx);
    }

    let mut out = Vec::new();
    for indices in groups.values() {
        if indices.len() < 2 {
            continue;
        }
        for &idx in indices {
            let site = &sites[idx];
            let cand = edit(source, &[(site.type_start, site.type_end, cs(site.flipped))]);
            if cand != source {
                out.push((cs(FAMILY), cand));
                if out.len() == LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_narrow_const_store_sign_split.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_shared_signed_constant_one_stores() {
        let before = "\
void func_8031F520(void *arg0) {
    *((s16 *) (((char *) arg0) + 0xE8)) = 0;
    *((s8 *) (((char *) arg0) + 0x74)) = 1;
    { *((s16 *) (((char *) arg0) + 0x9C)) = 0xFFF; *((s16 *) (((char *) arg0) + 0xA6)) = 1; }
}
";
        let expected_u8 = "\
void func_8031F520(void *arg0) {
    *((s16 *) (((char *) arg0) + 0xE8)) = 0;
    *((u8 *) (((char *) arg0) + 0x74)) = 1;
    { *((s16 *) (((char *) arg0) + 0x9C)) = 0xFFF; *((s16 *) (((char *) arg0) + 0xA6)) = 1; }
}
";
        let expected_u16 = "\
void func_8031F520(void *arg0) {
    *((s16 *) (((char *) arg0) + 0xE8)) = 0;
    *((s8 *) (((char *) arg0) + 0x74)) = 1;
    { *((s16 *) (((char *) arg0) + 0x9C)) = 0xFFF; *((u16 *) (((char *) arg0) + 0xA6)) = 1; }
}
";
        let out = variants(&cs(before), &cs("func_8031F520"));
        assert_eq!(out.len(), 2);
        assert!(out.contains(&(cs(FAMILY), cs(expected_u8))));
        assert!(out.contains(&(cs(FAMILY), cs(expected_u16))));
    }

    #[test]
    fn skips_single_store_and_zero_and_out_of_range() {
        let before = "\
void f(u8 *arg0) {
    *(s8 *)(arg0 + 0x10) = 0;
    *(s16 *)(arg0 + 0x12) = 0;
    *(s8 *)(arg0 + 0x14) = 1;
    *(u16 *)(arg0 + 0x16) = 1;
    *(s8 *)(arg0 + 0x18) = 0x80;
    *(s8 *)(arg0 + 0x19) = 0x80;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert!(out.is_empty());
    }

    #[test]
    fn handles_m2c_field_stores() {
        let before = "\
void f(u8 *arg0) {
    M2C_FIELD(arg0, s8 *, 0x74) = 1;
    M2C_FIELD(arg0, s16 *, 0xA6) = 1;
}
";
        let expected = "\
void f(u8 *arg0) {
    M2C_FIELD(arg0, u8 *, 0x74) = 1;
    M2C_FIELD(arg0, s16 *, 0xA6) = 1;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert_eq!(out.len(), 2);
        assert!(out.contains(&(cs(FAMILY), cs(expected))));
    }
}
