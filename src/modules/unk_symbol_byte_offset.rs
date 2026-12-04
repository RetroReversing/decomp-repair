//! A computed byte offset that m2c adds to the address of an `M2C_UNK` symbol (`i + &sym`,
//! `i + ((M2C_UNK *)((s8 *)&sym + 0xE))`), written as byte pointer arithmetic: `i + (u8 *)&sym`,
//! `i + ((u8 *)&sym + 0xE)`.
//!
//! `M2C_UNK` is four bytes, so `i + &sym` scales `i` by four: a table of 32-byte records indexed `(n << 5) + &sym`
//! compiled to `sll 7` where the target has `sll 5`. The m2c cast `(M2C_UNK *)((s8 *)&sym + K)` that m2c writes for a
//! field of the same record scales the index too. `extern_unk_byte_array` retypes the declaration, which fixes the
//! first spelling but leaves the cast; this family casts every use of one symbol at the additions, the edit that took
//! 230 points off an N64 menu handler (5,820 instructions, an osPfsDeleteFile call on a save-file record).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unk_symbol_byte_offset",
    families: &["unk_symbol_byte_offset"],
    needs: &["source", "name"],
    order: 179,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unk_symbol_byte_offset";

fn symbols(source: &[char]) -> Vec<String> {
    let decl = re(r"extern\s+M2C_UNK\s+([A-Za-z_]\w*)\s*;");
    let mut out: Vec<String> = vec![];
    for m in finditer(&decl, source, 0, source.len()) {
        let s: String = group(source, &m, 1).iter().collect();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

fn rewrite(source: &[char], sym: &str) -> Option<Vec<char>> {
    let e = sym; // symbol names are identifiers: no escaping needed
    let cast = re(&format!(r"\(\s*M2C_UNK\s*\*\s*\)\s*\(\s*\(\s*s8\s*\*\s*\)\s*&\s*{e}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"));
    let added = re(&format!(r"\+\s*&\s*{e}\b"));
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in finditer(&cast, source, 0, source.len()) {
        let (a, b) = span(&m, 0);
        let k: String = group(source, &m, 1).iter().collect();
        edits.push((a, b, cs(&format!("((u8 *)&{sym} + {k})"))));
    }
    for m in finditer(&added, source, 0, source.len()) {
        let (a, b) = span(&m, 0);
        if matches!(source.get(b), Some('[') | Some('.')) {
            continue;
        }
        edits.push((a, b, cs(&format!("+ (u8 *)&{sym}"))));
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = source.to_vec();
    for (a, b, rep) in edits {
        text.splice(a..b, rep);
    }
    Some(text)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("M2C_UNK") {
        return vec![];
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for sym in symbols(source) {
        if let Some(text) = rewrite(source, &sym) {
            if text != source {
                out.push((cs(FAMILY), text));
            }
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unk_symbol_byte_offset.variants" => {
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
    fn additions_and_field_casts_become_byte_arithmetic() {
        let src = cs("extern M2C_UNK tab;\nvoid f(s32 i) {\n    p = (i << 5) + &tab;\n    g(i + ((M2C_UNK *)((s8 *)&tab + 0xE)));\n    h(&tab);\n}\n");
        let out = variants(&src, &cs("f"));
        assert_eq!(out.len(), 1);
        let t: String = out[0].1.iter().collect();
        assert!(t.contains("p = (i << 5) + (u8 *)&tab;"));
        assert!(t.contains("g(i + (((u8 *)&tab + 0xE)));"));
        assert!(t.contains("h(&tab);"));
    }

    #[test]
    fn other_symbols_are_left() {
        let src = cs("extern s32 tab;\nvoid f(s32 i) { p = i + &tab; }\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
