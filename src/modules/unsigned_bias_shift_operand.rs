//! Rust-only repair: a right shift of a small non-negative value plus a bias, `(w + 1) >> 1`, cast to `u32` so GCC
//! writes the `srl` the target shows instead of `sra`.
//!
//! `(byte + 1) >> 1` is a signed shift in C (the byte promotes to `int`), so GCC 2.7.2 emits `sra` unless combine can
//! prove the sum non-negative, which it does in some contexts and not in others. A KMC GCC 2.7.2 texture loader (592
//! instructions, GBI `gDPLoadTextureTile_4b`-style macros) had its 4-bit image width `((width) + 1) >> 1` built with
//! `srl` where the same spelling gave `sra`; `((u32)((width) + 1) >> 1)` gave the target's `srl`: 225 -> 25, the rest
//! one shared local. The mirror of `signed_shift_operand` (an unsigned operand the target shifts with `sra`).
//!
//! Sites: every `( ... + N) >> M` with a constant bias `N` and a constant count `M`, anywhere in the file (the shift
//! is often in a macro above the function), whose `(` is not a call's or a cast's. One child per site (at most
//! `LIMIT`), then one with every site. Gated on the target having an `srl`.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, rstrip};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unsigned_bias_shift_operand",
    families: &["unsigned_bias_shift_operand"],
    needs: &["source", "name", "asm"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unsigned_bias_shift_operand";
const LIMIT: usize = 12;

type Text = Vec<char>;

/// The `(` that matches the `)` at `end`.
fn open_of(clean: &[char], end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in (0..=end).rev() {
        depth += (clean[index] == ')') as i64;
        depth -= (clean[index] == '(') as i64;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bsrl\b").search(asm, 0).is_none() {
        return vec![];
    }
    if view(source, name).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let shift = re(r"\)\s*>>\s*(?:0[xX][0-9a-fA-F]+|\d+)\b");
    let biased = re(r"\+\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\)$");
    let call_or_cast = re(r"(?:[A-Za-z_]\w*|\))$");
    let unsigned_cast = re(r"^\(\s*\(\s*(?:u32|u16|u8|unsigned[^)]*)\s*\)");
    let mut sites: Vec<usize> = vec![];
    for hit in finditer(&shift, &clean, 0, clean.len()) {
        let close = hit[0].unwrap();
        let Some(open) = open_of(&clean, close) else { continue };
        let operand = &clean[open..=close];
        if biased.search(operand, 0).is_none() || unsigned_cast.search(operand, 0).is_some() {
            continue;
        }
        let before = rstrip(&clean[..open]);
        if let Some(m) = call_or_cast.search(before, 0) {
            // A keyword before the paren (`return (x + 1) >> 1`) is not a call.
            if before[m[0].unwrap()..].iter().collect::<String>() != "return" {
                continue;
            }
        }
        let line_start = clean[..open].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if re(r"^\s*#\s*(?:include|if|elif|ifdef|ifndef|pragma)\b").search(&clean[line_start..open], 0).is_some() {
            continue;
        }
        if !sites.contains(&open) {
            sites.push(open);
        }
    }
    sites.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = vec![];
    for &at in &sites {
        out.push((cs(FAMILY), edit(source, &[(at, at, cs("(u32)"))])));
    }
    if sites.len() > 1 {
        let edits: Vec<_> = sites.iter().map(|&at| (at, at, cs("(u32)"))).collect();
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_bias_shift_operand.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, c)| s(&c)).collect()
    }

    const ASM: &str = "addiu $v0, $a0, 1\nsrl $v0, $v0, 1\n";

    #[test]
    fn casts_a_biased_shift_in_a_macro() {
        let src = "#define HALF(w) (((w) + 1) >> 1)\nvoid f(u8 *p, u32 *o) {\n    *o = HALF(p[0]) - 1;\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("#define HALF(w) ((u32)((w) + 1) >> 1)"), "{}", res[0]);
    }

    #[test]
    fn one_child_per_site_and_one_with_all() {
        let src = "void f(u8 *p, s32 *o) {\n    o[0] = (p[0] + 1) >> 1;\n    o[1] = ((p[1] * 2) + 7) >> 3;\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("o[0] = (u32)(p[0] + 1) >> 1;"), "{}", res[0]);
        assert!(res[1].contains("o[1] = (u32)((p[1] * 2) + 7) >> 3;"), "{}", res[1]);
        assert!(res[2].contains("(u32)(p[0] + 1)") && res[2].contains("(u32)((p[1] * 2) + 7)"), "{}", res[2]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str| assert!(children(src, ASM).is_empty(), "{src}");
        none("void f(u8 *p, s32 *o) {\n    o[0] = (p[0] - 1) >> 1;\n}\n");
        none("void f(u8 *p, s32 *o) {\n    o[0] = g(p[0] + 1) >> 1;\n}\n");
        none("void f(u8 *p, s32 *o) {\n    o[0] = ((u32)(p[0] + 1)) >> 1;\n}\n");
        none("void f(u8 *p, s32 *o) {\n    o[0] = (p[0] + 1) >> n;\n}\n");
        // No `srl` in the target: nothing to win.
        assert!(children("void f(u8 *p, s32 *o) {\n    o[0] = (p[0] + 1) >> 1;\n}\n", "sra $v0, $v0, 1\n").is_empty());
    }
}
