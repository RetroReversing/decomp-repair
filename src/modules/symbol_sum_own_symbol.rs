//! Rust-only repair: `D_80001000 + 4` of a byte array, where the target loads the address whole, as the symbol
//! `D_80001004` of its own.
//!
//! IDO -O1 never folds a constant into a relocation (a cast, a subscript and a struct member all stay three
//! instructions), so only a symbol at that address gives the target's `lui; addiu %lo` pair (800 -> 0 on an N64 menu
//! function). A rule cannot say it: the new name is computed from the old one.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "symbol_sum_own_symbol";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sum = re(r"(?<![\w.>&])D_([0-9A-F]{8})\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\b(?=\s*[,)])");
    // only a whole argument or a parenthesised value: an operator before it binds tighter than the sum
    let mut edits: Vec<Edit> = vec![];
    let mut made: Vec<String> = vec![];
    for hit in finditer(&sum, clean, part.opening, part.end) {
        let start = hit[0].unwrap();
        let before = clean[..start].iter().rev().find(|c| !c.is_whitespace());
        if !matches!(before, Some('(' | ',' | '=')) {
            continue;
        }
        let digits = text(group(clean, &hit, 1));
        let offset = text(group(clean, &hit, 2));
        let offset = match offset.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => offset.parse().ok(),
        };
        let (Some(base), Some(offset)) = (u64::from_str_radix(&digits, 16).ok(), offset) else { continue };
        // bytes only: a wider element scales the constant
        let bytes = re_m(&format!(r"^[ \t]*extern\s+(?:volatile\s+)?(?:u8|s8|char)\s+D_{digits}\s*\[[^\]]*\]\s*;"));
        if bytes.search(slice(clean, 0, part.opening), 0).is_none() {
            continue;
        }
        let symbol = format!("D_{:08X}", base + offset);
        // the target names that address as one relocation, under its own name or as the old symbol plus the offset
        let loaded = re(&format!(r"%lo\((?:{symbol}|[A-Za-z_]\w*\s*\+\s*0x{offset:X})\)"));
        if loaded.search(asm, 0).is_none() {
            continue;
        }
        edits.push((start, hit[1].unwrap(), cs(&symbol)));
        if !made.contains(&symbol) && re(&format!(r"\b{symbol}\b")).search(clean, 0).is_none() {
            made.push(symbol);
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let top = source[..part.opening].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let top = source[..top.saturating_sub(1)].iter().rposition(|&c| matches!(c, ';' | '}')).map_or(0, |p| p + 1);
    let externs: String = made.iter().map(|s| format!("\nextern u8 {s}[];")).collect();
    edits.push((top, top, cs(&externs)));
    edits.sort();
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_sum_own_symbol.variants" => {
            Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]), &super::fmt::text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_symbol_plus_a_constant_takes_the_symbol_at_that_address() {
        let src = "extern u8 D_80094700[];\nvoid f(void) {\n    g(D_80094700 + 4);\n}\n";
        let asm = "lui $a0, %hi(gStates+0x4)\naddiu $a0, $a0, %lo(gStates+0x4)\n";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        let got: String = out[0].1.iter().collect();
        assert_eq!(got, "extern u8 D_80094700[];\nextern u8 D_80094704[];\nvoid f(void) {\n    g(D_80094704);\n}\n");
        assert!(variants(&cs(src), &cs("f"), &cs("lui $a0, %hi(D_80094700)\n")).is_empty());
    }
}
