//! An index m2c already scaled to bytes (`(E) * 4`) and then added to the element address of an `M2C_UNK`
//! symbol (`((E) * 4) + (&sym + 0x59)`): C scales the sum a second time, since `&sym` is a four-byte pointer, so a
//! word table indexed `(row * 4 + i) * 4` compiled to `sll 4` where the target has `sll 2`. Dropping the explicit
//! scale (`(E) + (&sym + 0x59)`, `* 8` becomes `* 2`) reads the word the target reads.
//!
//! `unk_symbol_byte_offset` misses this spelling: it casts `+ &sym` to bytes, which would leave the `+ 0x59`
//! element offset and the parenthesised base unscaled differently. It matched an N64 leaf that sums four words of
//! a table row (150 -> 0, KMC GCC 2.7.2 -O2).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_offset_unk_base_descale",
    families: &["scaled_offset_unk_base_descale"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scaled_offset_unk_base_descale";

fn symbols(source: &[char]) -> Vec<String> {
    let decl = re(r"extern\s+M2C_UNK(?:32)?\s+([A-Za-z_]\w*)\s*;");
    let mut out: Vec<String> = vec![];
    for m in finditer(&decl, source, 0, source.len()) {
        let s: String = group(source, &m, 1).iter().collect();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn parse_num(t: &str) -> Option<i64> {
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// One child per site: `<operand> * N) + (&sym` (the scaled operand closes its own parenthesis just before the
/// addition), with the scale divided by four.
fn sites(source: &[char], sym: &str) -> Vec<Vec<char>> {
    let pat = re(&format!(
        r"\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\+\s*\(*\s*&\s*{sym}\b"
    ));
    let mut out = vec![];
    for m in finditer(&pat, source, 0, source.len()) {
        let n: String = group(source, &m, 1).iter().collect();
        let Some(v) = parse_num(&n) else { continue };
        if v < 4 || v % 4 != 0 {
            continue;
        }
        let (a, _) = span(&m, 0);
        let (_, nb) = span(&m, 1);
        let rep = if v == 4 { cs("") } else { cs(&format!(" * {}", v / 4)) };
        let mut text = source.to_vec();
        text.splice(a..nb, rep);
        out.push(text);
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("M2C_UNK") {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for sym in symbols(source) {
        for text in sites(source, &sym) {
            if text != source && !out.iter().any(|(_, t)| *t == text) {
                out.push((cs(FAMILY), text));
            }
            if out.len() >= 6 {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_offset_unk_base_descale.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn byte_scaled_index_on_unk_element_address_is_descaled() {
        let out = one("extern M2C_UNK tab;\ns32 f(u32 i, u16 r) {\n    return *((((r * 4) + i) * 4) + (&tab + 0x59));\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("return *((((r * 4) + i)) + (&tab + 0x59));"), "{}", out[0]);
    }

    #[test]
    fn larger_scale_is_divided() {
        let out = one("extern M2C_UNK tab;\ns32 f(s32 i) {\n    return *((i * 8) + &tab);\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("*((i * 2) + &tab)"), "{}", out[0]);
    }

    #[test]
    fn typed_symbols_and_odd_scales_are_left() {
        assert!(one("extern s32 tab;\ns32 f(s32 i) { return *((i * 4) + &tab); }\n").is_empty());
        assert!(one("extern M2C_UNK tab;\ns32 f(s32 i) { return *((i * 6) + &tab); }\n").is_empty());
    }
}
