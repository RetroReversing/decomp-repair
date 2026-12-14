//! Unfence `do { ... } while (0);` blocks and cast zero-offset global stores to `(0 + (s32) SYM)`.
//!
//! Under IDO 7.1 `-O2`, a `do { ... } while (0);` fence splits a basic block's register-allocation
//! scope (shifting `$a1`/`$a2` to `$a0`/`$a1`), while `*(T *)(SYM + 0) = ...` lets IDO's scheduler
//! reorder stores across distinct global arrays. Rewriting `*(T *)(SYM + 0)` to
//! `*(T *)(0 + (s32) SYM)` turns the first store of a global-array run into an integer-cast pointer
//! dereference (an alias barrier), preserving the target's `lui`/`addiu` placement and store order
//! without needing a `do { ... } while (0);` fence.
//!
//! Measured on `aero-fighters-assaul` `func_802CC2F4` (IDO 7.1 `-O2`):
//! - saved best (`do { ... } while (0);` + `0 + (s32) D_80348B70`): 50
//! - unfencing alone: 180 (fixes all 10 regalloc rows, leaves 3 reordered insns)
//! - `0 + (s32) D_80348B58` alone: 245
//! - both combined: 0 (exact match, 79 insns).

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "global_store_zero_int_cast_unfenced";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn unfence_body(source: &[char], body_start: usize, body_end: usize) -> Option<Text> {
    let fence = re(r"\bdo\s*\{");
    let fence_end = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let control = re_m(r"\b(?:break|continue)\b");
    let mut edits: Vec<Edit> = Vec::new();
    for hit in finditer(&fence, source, body_start, body_end) {
        let (start, after_open) = span(&hit, 0);
        let brace = after_open - 1;
        let Some(end) = close(source, brace, '{', '}') else { continue };
        let Some(tail) = fence_end.match_at(source, end) else { continue };
        let (_, stop) = span(&tail, 0);
        if end > body_end {
            continue;
        }
        let region = &source[after_open..end - 1];
        if control.search(region, 0).is_some() {
            continue;
        }
        // Drop `do {` (and optional single following space) and `} while (0);`.
        let open_end = if after_open < end - 1 && source[after_open] == ' ' {
            after_open + 1
        } else {
            after_open
        };
        let close_start = if end >= 2 && source[end - 2] == ' ' {
            end - 2
        } else {
            end - 1
        };
        edits.push((start, open_end, vec![]));
        edits.push((close_start, stop, vec![]));
    }
    if edits.is_empty() {
        return None;
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base_src: Text = unfence_body(source, part.opening, part.end)
        .unwrap_or_else(|| source.to_vec());

    let Some(base_part) = view(&base_src, name) else { return vec![] };

    // Require at least two distinct global/pointer base symbols stored via `*(T *)(SYM + ...)`
    // or `*(T *)(0 + (s32) SYM)` inside the function body.
    let any_store_sym = re(&format!(
        r"\*\s*\(\s*(?:s8|u8|s16|u16|s32|u32|f32)\s*\*\s*\)\s*\(\s*(?:({IDENT})\s*\+|0\s*\+\s*\(\s*s32\s*\)\s*({IDENT}))"
    ));
    let mut distinct_syms: BTreeSet<String> = BTreeSet::new();
    for m in finditer(&any_store_sym, &base_src, base_part.opening, base_part.end) {
        let sym = if m[2].is_some() {
            group(&base_src, &m, 1)
        } else {
            group(&base_src, &m, 2)
        };
        if !sym.is_empty() {
            distinct_syms.insert(sym.iter().collect());
        }
    }
    if distinct_syms.len() < 2 {
        return vec![];
    }

    // Match `*(T *)(SYM + 0) =` (where T is a scalar integer/float type).
    let zero_off_rx = re(&format!(
        r"(\*\s*\(\s*(?:s8|u8|s16|u16|s32|u32|f32)\s*\*\s*\)\s*)\(\s*({IDENT})\s*\+\s*0\s*\)(\s*=(?!=))"
    ));
    let hits = finditer(&zero_off_rx, &base_src, base_part.opening, base_part.end);
    if hits.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(source.iter().collect());

    let mut push_cand = |cand: Text| {
        let key: String = cand.iter().collect();
        if seen.insert(key) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Single-site rewrites on the unfenced base (capped at 4).
    let mut all_edits: Vec<Edit> = Vec::new();
    for m in hits.iter().take(4) {
        let (start, end) = span(m, 0);
        let cast_part: String = group(&base_src, m, 1).iter().collect();
        let sym: String = group(&base_src, m, 2).iter().collect();
        let eq_part: String = group(&base_src, m, 3).iter().collect();
        let repl = cs(&format!("{cast_part}(0 + (s32) {sym}){eq_part}"));
        push_cand(edit(&base_src, &[(start, end, repl.clone())]));
        all_edits.push((start, end, repl));
    }

    // 2. Combined rewrite of all zero-offset sites on the unfenced base.
    if all_edits.len() >= 2 {
        push_cand(edit(&base_src, &all_edits));
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "global_store_zero_int_cast_unfenced.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
void func_test(void) {
    *(s16 *)(D_80348B50 + 0) = 0;
    *(s16 *)(0 + (s32) D_80348B70) = 0;
    *(s16 *)(D_80348B70 + 2) = 0;
    *(s32 *)(D_80348B58 + 0) = 0;
    *(s32 *)(D_80348B58 + 4) = 0;
    do { *(s32 *)(D_80348B50 + 0x28) = 0;
    *(s8 *)(D_80348B50 + 0x66) = 0; } while (0);
}
";

    #[test]
    fn unfences_and_casts_zero_offset_global_store() {
        let res = variants(&cs(SAMPLE), &cs("func_test"));
        assert!(!res.is_empty());
        let texts: Vec<String> = res.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(
            texts.iter().any(|t| !t.contains("do {")
                && !t.contains("while (0)")
                && t.contains("*(s32 *)(0 + (s32) D_80348B58) = 0;")
                && t.contains("*(s16 *)(0 + (s32) D_80348B70) = 0;")),
            "expected unfenced + 0+(s32) D_80348B58 child, got: {texts:#?}"
        );
    }

    #[test]
    fn rewrites_all_zero_offset_sites_together() {
        let plain = SAMPLE
            .replace("0 + (s32) D_80348B70", "D_80348B70 + 0")
            .replace("do { ", "")
            .replace(" } while (0);", "");
        let res = variants(&cs(&plain), &cs("func_test"));
        let texts: Vec<String> = res.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(
            texts.iter().any(|t| t.contains("*(s16 *)(0 + (s32) D_80348B70) = 0;")
                && t.contains("*(s32 *)(0 + (s32) D_80348B58) = 0;")),
            "expected combined child rewriting both sites, got: {texts:#?}"
        );
    }

    #[test]
    fn ignores_single_symbol_function() {
        let single = "void f(void) { *(s32 *)(D_80348B50 + 0) = 0; }\n";
        assert!(variants(&cs(single), &cs("f")).is_empty());
    }
}
