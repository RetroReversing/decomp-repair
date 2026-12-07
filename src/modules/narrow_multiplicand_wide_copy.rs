//! Rust-only repair: a narrow local multiplied into a word, `x = vol * tab[i];`, written with the narrow operand copied
//! into a block-scoped word first, `{ s32 vol_w = vol; x = vol_w * tab[i]; }`.
//!
//! Observed (SN64 GCC 2.7.2 `-G0 -mips3 -O1`, an N64 positional sound starter of 370 instructions, `vol` an `s16`
//! clamped to 0x7F just before): the target sign-extends the narrow value straight into the multiply's operand register,
//! `sll $a0,$s5,16; sra $a0,$a0,16`. Written as one expression the extension's `sll` gets a scratch pseudo of its own
//! (`sll $v0,$s5,16; sra $a0,$v0,16`): the `sign_extend` is split into two insns with a fresh intermediate. A word
//! local set from the narrow value is a user variable the extension is computed into, so both shifts land in its
//! register. Every other step of the function was in place (10 -> 0); a matched sibling in the same game writes
//! `{ s32 clampedVolume = var_s0; var_a0_2 = clampedVolume * ...; }`.
//!
//! Sites, in the function: `D = A * E;` or `D = E * A;` where `A` is a local or parameter declared `s8`/`s16` (or
//! `signed char`/`short`) and `E` is anything else. One child per site (at most `LIMIT`), then one with every site.
//! Gated on the target having `mult` and `sra`.
use super::csource::blank;
use super::integer_repair_support::{edit, view_with_defines};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_multiplicand_wide_copy",
    families: &["narrow_multiplicand_wide_copy"],
    needs: &["source", "name", "asm"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_multiplicand_wide_copy";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Whether `name` is declared with a signed narrow type in `text` (a local or a parameter).
fn narrow(text: &[char], name: &str) -> bool {
    let decl = re(&format!(r"\b(?:s8|s16|short|signed\s+char|signed\s+short)\s+(?:[A-Za-z_]\w*\s*,\s*)*{name}\s*[,;)=]"));
    decl.search(text, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bmult\b").search(asm, 0).is_none() || re(r"\bsra\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let clean = blank(source);
    // the declarations: the function's whole text from its start (parameters and locals)
    let head_start = clean[..part.opening].iter().rposition(|&c| c == '}' || c == ';').map_or(0, |p| p + 1);
    let decls = &clean[head_start..part.end];
    let ident = r"[A-Za-z_]\w*";
    let site = re(&format!(
        r"(?<![\w.>\]])({ident})\s*=(?!=)\s*(?:({ident})\s*\*\s*([^;{{}}=]+?)|([^;{{}}=]+?)\s*\*\s*({ident}))\s*;"
    ));
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&site, &clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let dest = st(group(&clean, &hit, 1));
        let (narrow_name, other, first) = if hit[4].is_some() {
            (st(group(&clean, &hit, 2)), st(group(&clean, &hit, 3)), true)
        } else {
            (st(group(&clean, &hit, 5)), st(group(&clean, &hit, 4)), false)
        };
        if narrow_name == dest || !narrow(decls, &narrow_name) || narrow(decls, &dest) {
            continue;
        }
        let other = other.trim();
        // `a * b * c` and other chains: only the plain two-operand product
        if other.is_empty() || other.contains(&narrow_name) {
            continue;
        }
        let wide = format!("{narrow_name}_w");
        let product = if first { format!("{wide} * {other}") } else { format!("{other} * {wide}") };
        sites.push((start, end, cs(&format!("{{ s32 {wide} = {narrow_name}; {dest} = {product}; }}"))));
    }
    sites.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = sites.iter().map(|s| (cs(FAMILY), edit(source, std::slice::from_ref(s)))).collect();
    if sites.len() > 1 {
        out.push((cs(FAMILY), edit(source, &sites)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_multiplicand_wide_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, c)| st(&c)).collect()
    }

    const ASM: &str = "sll $a0, $s5, 0x10\nsra $a0, $a0, 0x10\nmult $a0, $v0\n";

    #[test]
    fn copies_the_narrow_operand_into_a_word() {
        let src = "void f(s16 a, s16 arg2) {\n    s16 vol;\n    s32 x;\n    s32 y;\n    vol = arg2;\n    if (vol >= 0x80) {\n        vol = 0x7F;\n    }\n    x = vol * *(s16 *)(T + (a * 6));\n    y = T2[a] * vol;\n    g(x, y);\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("{ s32 vol_w = vol; x = vol_w * *(s16 *)(T + (a * 6)); }"), "{}", res[0]);
        assert!(res[1].contains("{ s32 vol_w = vol; y = T2[a] * vol_w; }"), "{}", res[1]);
        assert!(res[2].contains("x = vol_w *") && res[2].contains("* vol_w; }"), "{}", res[2]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str| assert!(children(src, ASM).is_empty(), "{src}");
        // a word operand, an unsigned narrow one, a narrow destination
        none("void f(s32 a) {\n    s32 x;\n    x = a * 3;\n    g(x);\n}\n");
        none("void f(u16 a) {\n    s32 x;\n    x = a * 3;\n    g(x);\n}\n");
        none("void f(s16 a) {\n    s16 x;\n    x = a * 3;\n    g(x);\n}\n");
        assert!(children("void f(s16 a) {\n    s32 x;\n    x = a * 3;\n    g(x);\n}\n", "mult $a0, $v0\n").is_empty());
    }
}
