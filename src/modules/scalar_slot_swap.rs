//! Rust-only repair: swap two non-adjacent same-width scalar local declarations in place so that
//! all intervening declarations (spilled locals, arrays) keep their exact stack frame offsets.
//!
//! ```text
//! s32 f(void *arg0, f32 arg2) {            s32 f(void *arg0, f32 arg2) {
//!   s32 spDC;                                s32 spDC;
//!   char sp98[0x44];                         char sp98[0x44];
//!   f64 sp58[8];                             f64 sp58[8];
//!   f32 temp_fa0;                            f32 temp_fa0;
//!   f32 sp44;                         ->     s32 temp_v0;
//!   f32 temp_fa1;                            f32 temp_fa1;
//!   f32 temp_fv1;                            f32 temp_fv1;
//!   s32 temp_v0_2;                           s32 temp_v0_2;
//!   s32 temp_v0;                             f32 sp44;
//!   ...                                      ...
//! }                                        }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, 180-instruction update function `func_802893CC`, score 2 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, top-level
//! scalar locals reserve 4-byte (or 8-byte) stack home slots top-down in declaration order even when
//! kept in registers. When one spilled scalar (`f32 sp44` at `0x50($sp)`) sits above other spilled
//! scalars (`temp_fa1` at `0x4C`, `temp_fv1` at `0x48`) whose offsets already match the target,
//! moving `sp44` down by insertion shifts every intervening spill up by 4 bytes (score 2 -> 6).
//! Swapping `sp44` in place with a later same-width unspilled scalar (`s32 temp_v0` or `temp_v0_2`)
//! keeps every intervening spilled local at its exact offset while landing `sp44` at `0x44($sp)`.
//! Existing families miss this: `declaration_front` shifts intervening locals,
//! `priority_tie_declaration_order` only swaps same-type locals with similar use counts, and
//! `ido_sp_declaration_order` preserves the relative order of non-`spXX` locals.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "scalar_slot_swap";
const LIMIT: usize = 32;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
struct ScalarDecl {
    idx: usize,
    slot_size: usize,
    is_float: bool,
    type_key: String,
    is_sp: bool,
}

fn parse_sp_name(name: &str) -> bool {
    let Some(hex) = name.strip_prefix("sp") else {
        return false;
    };
    !hex.is_empty() && hex.len() <= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Classify a plain single-variable non-array scalar declaration's stack slot width.
fn classify_scalar_type(ty: &str) -> Option<(usize, bool, String)> {
    let trimmed = ty.trim();
    if trimmed.contains('*') {
        return Some((4, false, "ptr".to_string()));
    }
    let norm: Vec<&str> = trimmed
        .split_whitespace()
        .filter(|w| !matches!(*w, "const" | "volatile" | "register" | "signed"))
        .collect();
    match norm.as_slice() {
        ["s8"] | ["u8"] | ["char"] | ["unsigned", "char"] | ["s16"] | ["u16"] | ["short"]
        | ["unsigned", "short"] | ["short", "int"] | ["unsigned", "short", "int"] | ["s32"]
        | ["u32"] | ["int"] | ["long"] | ["unsigned"] | ["unsigned", "int"]
        | ["unsigned", "long"] | ["long", "int"] | ["unsigned", "long", "int"] => {
            Some((4, false, norm.join(" ")))
        }
        ["f32"] | ["float"] => Some((4, true, "f32".to_string())),
        ["s64"] | ["u64"] | ["long", "long"] | ["unsigned", "long", "long"]
        | ["long", "long", "int"] | ["unsigned", "long", "long", "int"] => {
            Some((8, false, norm.join(" ")))
        }
        ["f64"] | ["double"] => Some((8, true, "f64".to_string())),
        _ => None,
    }
}

fn parse_scalar_decl(idx: usize, line: &str) -> Option<ScalarDecl> {
    let trimmed = line.trim();
    let body = trimmed.strip_suffix(';')?;
    if body.contains('=')
        || body.contains(',')
        || body.contains('[')
        || body.contains('(')
        || body.contains('{')
        || body.contains('}')
        || body.starts_with("static ")
        || body.starts_with("extern ")
        || body.starts_with("typedef ")
    {
        return None;
    }

    let body = body.trim_end();
    let name_start = body
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let var_name = &body[name_start..];
    if var_name.is_empty()
        || !var_name
            .as_bytes()
            .first()
            .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
    {
        return None;
    }

    let ty = body[..name_start].trim();
    if ty.is_empty() {
        return None;
    }

    let (slot_size, is_float, type_key) = classify_scalar_type(ty)?;
    Some(ScalarDecl {
        idx,
        slot_size,
        is_float,
        type_key,
        is_sp: parse_sp_name(var_name),
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[start..end].iter().collect();
    let Some((lines, decl_start, decl_end)) = declaration_block(&body) else {
        return vec![];
    };
    if decl_end <= decl_start + 2 {
        return vec![];
    }

    let mut scalars: Vec<ScalarDecl> = Vec::new();
    for (offset, line) in lines[decl_start..decl_end].iter().enumerate() {
        if let Some(d) = parse_scalar_decl(decl_start + offset, line) {
            scalars.push(d);
        }
    }
    if scalars.len() < 2 {
        return vec![];
    }

    // Collect non-adjacent same-width scalar pairs (j - i >= 2) so intervening declarations stay fixed.
    // Prioritize:
    //   tier 0: cross-type (especially float <-> int/ptr) with at least one `spXX`-named local
    //   tier 1: cross-type without `spXX` names
    //   tier 2: same-type non-adjacent pairs with at least one `spXX`-named local
    //   tier 3: same-type non-adjacent pairs without `spXX` names
    let mut pairs: Vec<(u8, usize, usize)> = Vec::new();
    for a_pos in 0..scalars.len() {
        for b_pos in (a_pos + 1)..scalars.len() {
            let a = &scalars[a_pos];
            let b = &scalars[b_pos];
            if a.slot_size != b.slot_size || b.idx < a.idx + 2 {
                continue;
            }
            let cross_type = a.type_key != b.type_key;
            let float_int = a.is_float != b.is_float;
            let has_sp = a.is_sp || b.is_sp;
            let tier = match (float_int, cross_type, has_sp) {
                (true, _, true) => 0,
                (false, true, true) => 1,
                (true, _, false) => 2,
                (false, true, false) => 3,
                (false, false, true) => 4,
                (false, false, false) => 5,
            };
            pairs.push((tier, a.idx, b.idx));
        }
    }

    if pairs.is_empty() {
        return vec![];
    }

    pairs.sort_by_key(|&(tier, i, j)| (tier, i, j));

    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let orig_block: String = lines[decl_start..decl_end].concat();

    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(orig_block);

    let fam = cs(FAMILY);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    for &(_, i, j) in &pairs {
        if out.len() >= LIMIT {
            break;
        }
        let mut ls = lines.clone();
        ls.swap(i, j);
        let block: String = ls[decl_start..decl_end].concat();
        if !seen.insert(block) {
            continue;
        }
        let text: String = ls.concat();
        let mut full = String::with_capacity(prefix.len() + text.len() + suffix.len());
        full.push_str(&prefix);
        full.push_str(&text);
        full.push_str(&suffix);
        out.push((fam.clone(), cs(&full)));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_slot_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, fname: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(f.iter().collect::<String>(), FAMILY);
                t.iter().collect()
            })
            .collect()
    }

    #[test]
    fn swaps_sp44_with_later_scalar_preserving_intervening_spills() {
        let src = "\
s32 update_obj(void *arg0, s32 arg1, f32 arg2) {
  s32 spDC;
  char sp98[0x44];
  f64 sp58[8];
  f32 temp_fa0;
  f32 sp44;
  f32 temp_fa1;
  f32 temp_fv1;
  s32 temp_v0_2;
  s32 temp_v0;
  void *temp_s1_3;
  spDC = 1;
  return spDC;
}
";
        let out = all(src, "update_obj");
        assert!(!out.is_empty());
        let expected_block = "\
  s32 spDC;
  char sp98[0x44];
  f64 sp58[8];
  f32 temp_fa0;
  s32 temp_v0;
  f32 temp_fa1;
  f32 temp_fv1;
  s32 temp_v0_2;
  f32 sp44;
  void *temp_s1_3;
";
        assert!(
            out.iter().any(|cand| cand.contains(expected_block)),
            "expected sp44 <-> temp_v0 swap preserving temp_fa1/temp_fv1:\n{:?}",
            out.first()
        );
    }

    #[test]
    fn swaps_named_cross_type_non_adjacent_scalars() {
        let src = "\
void calc(f32 x) {
  f32 scale;
  f32 t1;
  f32 t2;
  s32 state;
  state = 1;
  scale = x;
  t1 = x;
  t2 = x;
}
";
        let out = all(src, "calc");
        assert!(!out.is_empty());
        assert!(
            out[0].contains("  s32 state;\n  f32 t1;\n  f32 t2;\n  f32 scale;\n"),
            "expected first proposal to swap scale and state:\n{}",
            out[0]
        );
    }

    #[test]
    fn skips_when_no_non_adjacent_same_width_scalar_pair() {
        let src = "\
void small(void) {
  s32 a;
  f32 b;
  a = 0;
  b = 1.0f;
}
";
        assert!(all(src, "small").is_empty());
    }
}
