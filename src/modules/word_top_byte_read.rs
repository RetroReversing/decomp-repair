//! A byte read written as the top byte of a word load through m2c's accessor
//! (`(u8) ((*((u32 *) inline_fn((char *) inline_fn((u8 *) (&G), i), 0))) >> 24)`), written as the byte it is on a
//! big-endian target: `((u8 *) (&G))[i]`.
//!
//! The word spelling reads three bytes the original never touched (and faults on an unaligned index); the compiler
//! makes `lw`/`srl` of it, where the target has `lui $at; addu $at,$at,i; lbu %lo(G)($at)`. A search spelled it to
//! approach the byte's register shape; every later step of a 771-instruction menu state machine needed the plain read
//! (375 -> 385 alone, then 115 and 0 with `loop_record_pointer_unfold` and `held_copy_do_while_for`).
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "word_top_byte_read",
    families: &["word_top_byte_read"],
    needs: &["source", "name"],
    order: 435,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "word_top_byte_read";

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains(">> 24") {
        return vec![];
    }
    let rx = re(r"\(u8\)\s*\(\(\*\(\(u32 \*\)\s*inline_fn\(\(char \*\)\s*inline_fn\(\(u8 \*\)\s*\(&(\w+)\),\s*([^()]+)\),\s*0\)\)\)\s*>>\s*24\)");
    let hits = finditer(&rx, source, 0, source.len());
    if hits.is_empty() {
        return vec![];
    }
    let mut out: Vec<char> = vec![];
    let mut at = 0;
    for h in &hits {
        let (s, e) = (h[0].unwrap(), h[1].unwrap());
        out.extend_from_slice(&source[at..s]);
        let g: String = group(source, h, 1).iter().collect();
        let i: String = group(source, h, 2).iter().collect();
        out.extend(cs(&format!("((u8 *) (&{g}))[{}]", i.trim())));
        at = e;
    }
    out.extend_from_slice(&source[at..]);
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_top_byte_read.variants" => {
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
    fn reads_the_byte() {
        let src = cs("s32 f(void)\n{\n  if ((u8) ((*((u32 *) inline_fn((char *) inline_fn((u8 *) (&D_8025A7B0), D_8025A7B4), 0))) >> 24))\n    return 1;\n  return 0;\n}\n");
        let v = variants(&src, &cs("f"));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("  if (((u8 *) (&D_8025A7B0))[D_8025A7B4])\n"));
    }
}
