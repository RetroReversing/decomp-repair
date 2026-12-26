//! `typed_record_loops` on a draft whose float constants are still read from the literal pool: the literals and the types in one
//! child.
//!
//! m2c reads an overlay's pool by address (`scale = *(f32 *) 0x20E4F0;`) or by an automatic name, holds each constant in a local
//! above the loop and folds nothing. `typed_record_loops` writes float arithmetic where it is used only when those locals hold
//! literals, for a load is not known to stay the same. `float_literal_global` writes the literals from the ROM's words, but alone
//! that is a step back: in a 160-instruction vertex loop (SN GCC 2.8.1 -G0 -mips3 -O2) the draft scored 3999, with one literal
//! 3959, with all ten 4694 (the last of thirty children), and typed from there 2565. A search that keeps the best stopped at
//! 2969 and never typed it.
//!
//! Children: `typed_record_loops`' own, made from the draft with every constant of the pool written in.
use super::cs;
use super::pattern_repairs::re;
use super::{float_literal_global, typed_record_loops, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "typed_loops_with_literals",
    families: &["typed_loops_with_literals"],
    needs: &["source", "name", "header", "asm", "words"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "typed_loops_with_literals";
const LIMIT: usize = 6;

/// How many reads of the pool's words `source` still has, by name or by address.
fn left(source: &[char], words: &[(Text, i128)]) -> usize {
    let mut n = 0;
    for (symbol, _) in words {
        let name: String = symbol.iter().collect();
        n += re(&format!(r"\b{}\b", super::escape(symbol).iter().collect::<String>())).find_all(source).len();
        if let Some(at) = name.strip_prefix("D_").and_then(|h| u32::from_str_radix(h, 16).ok()) {
            n += re(&format!(r"\)\s*0[xX]0*(?:{at:X}|{at:x})\b")).find_all(source).len();
        }
    }
    n
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(Text, Text)> {
    let had = left(source, words);
    if had == 0 {
        return vec![];
    }
    let filled = float_literal_global::variants(source, name, header, asm, words).into_iter().map(|x| x.1).min_by_key(|t| left(t, words));
    let Some(filled) = filled.filter(|t| left(t, words) < had) else { return vec![] };
    typed_record_loops::variants(&filled, name, header, asm).into_iter().take(LIMIT).map(|x| (cs(FAMILY), x.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_loops_with_literals.variants" => {
            let words: Vec<(Text, i128)> = if a[4] == "none" {
                vec![]
            } else {
                items(a[4]).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect()
            };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &words);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "f32 wave(f32);\nvoid f(void *arg0, f32 arg1) {\n    f32 half;\n    f32 scale;\n    void *src;\n    void *dst;\n    s32 n;\n    s32 i;\n\n    src = *(void **) ((s8 *) arg0 + 8);\n    dst = *(void **) ((s8 *) arg0 + 0xC);\n    n = *(s32 *) ((s8 *) arg0 + 0x10);\n    half = *(f32 *) 0x20E3D4;\n    i = 0;\n    if (n > 0) {\n        scale = *(f32 *) 0x20E3D8;\n        do {\n            *(f32 *) ((s8 *) dst + 4) = wave(*(f32 *) src * scale) * half + arg1 * half;\n            *(s32 *) dst = *(s32 *) ((s8 *) src + 4);\n            i += 1;\n            src = (s8 *) src + 8;\n            dst = (s8 *) dst + 8;\n        } while (i < n);\n    }\n}\n";
    const ASM: &str = "glabel f\n    /* 1E5B768 8026BB88 3C010021 */  lui        $at, 0x21\n    /* 1E5B76C 8026BB8C C420E3D4 */  lwc1       $fv0, -0x1C2C($at)\n    /* 1E5B770 8026BB90 3C010021 */  lui        $at, 0x21\n    /* 1E5B774 8026BB94 C422E3D8 */  lwc1       $fv1, -0x1C28($at)\n";

    fn run(source: &str, words: &[(&str, u32)]) -> Vec<String> {
        let words: Vec<(Text, i128)> = words.iter().map(|(n, w)| (cs(n), *w as i128)).collect();
        variants(&cs(source), &cs("f"), &[], &cs(ASM), &words).into_iter().map(|(_, t)| t.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn a_draft_that_reads_its_pool_is_typed_with_the_literals() {
        let words = [("D_0020E3D4", 0.5f32.to_bits()), ("D_0020E3D8", 0.75f32.to_bits())];
        let out = run(LOOP, &words);
        assert!(out.iter().any(|t| t.contains("dst->unk4 = wave(src->unk0 * 0.75f) * 0.5f + arg1 * 0.5f;")), "{out:#?}");
        assert!(out.len() <= LIMIT && out.iter().all(|t| !t.contains("0x20E3D")), "{out:#?}");
        // no words, no loop, nothing read from the pool: `typed_record_loops` alone does those
        assert!(run(LOOP, &[]).is_empty());
        assert!(run(&LOOP.replace("*(f32 *) 0x20E3D4", "0.5f").replace("*(f32 *) 0x20E3D8", "0.75f"), &words).is_empty());
        assert!(run("f32 f(f32 a) {\n    return a * *(f32 *) 0x20E3D4;\n}\n", &words).is_empty());
    }
}
