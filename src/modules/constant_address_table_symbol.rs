//! Rust-only repair: a GBA table read through a fixed address and a scaled index (`*(s32 *)(0x083C5248 + (i * 4))`),
//! written as the array the game declared there (`extern s32 D_083C5248[]; D_083C5248[i]`).
//!
//! m2c writes the literal-pool word of `ldr r1, =0x083C5248; lsls r0, r0, #2; adds r0, r0, r1; ldr r0, [r0]` as an
//! integer. agbcc expands `CONST + i * 4` with the shift first: the constant is folded into the sum late, so the pool
//! load comes after the `lsls` and the registers trade places. A symbol is an address operand of its own: `D[i]` loads
//! the base first, as the target does. A 5-instruction lookup of a GBA game (`old_agbcc -mthumb-interwork -O2`) stayed
//! at 60 through four spellings of the integer address (a pointer local, `((s32 *)ADDR)[i]`, an unsigned index) and
//! was exact as the declared array. `ram_address_symbol_inline` names scalar work-RAM words; this names indexed tables
//! anywhere in the GBA's work RAM or ROM (`0x02`, `0x03`, `0x08`, `0x09` pages).
//!
//! The index's scale must be the element's size (`* 4` or `<< 2` for a word, `* 2` / `<< 1` for a halfword, none or
//! `* 1` for a byte), or it is a record stride and left alone. One child, with every such table named and declared
//! (`D_%08X`) before the function unless the source declares it already.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_address_table_symbol",
    families: &["constant_address_table_symbol"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_address_table_symbol";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*(?:\s*\*)*";
const ADDRESS: &str = r"0[xX]0?[2389][0-9A-Fa-f]{6}";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The element size of a scalar or pointer type, or `None` for a record or anything unknown.
fn size(kind: &str) -> Option<i128> {
    if kind.ends_with('*') {
        return Some(4);
    }
    let words: Vec<&str> = kind.split_whitespace().collect();
    match *words.last()? {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "long" | "f32" | "float" => Some(4),
        _ => None,
    }
}

fn number(t: &str) -> Option<i128> {
    let t = t.trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => py_int(&cs(hex), 16),
        None => py_int(&cs(t), 10),
    }
}

/// The byte scale of `* K`, `<< K` or nothing.
fn scale(mul: Option<&str>, shift: Option<&str>) -> Option<i128> {
    match (mul, shift) {
        (Some(k), _) => number(k),
        (_, Some(k)) => number(k).filter(|&k| k < 32).map(|k| 1 << k),
        _ => Some(1),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = super::csource::find(source, name) else { return vec![] };
    let clean = &part.clean;
    let index = format!(r"\(?\s*(?P<idx>{IDENT})\s*(?:\*\s*(?P<mul>[0-9]+|0[xX][0-9A-Fa-f]+)|<<\s*(?P<shift>[0-9]+))?\s*\)?");
    let forms = [
        re(&format!(r"\*\s*\(\s*(?P<t>{TYPE})\s*\*\s*\)\s*\(\s*(?P<addr>{ADDRESS})\s*\+\s*{index}\s*\)")),
        re(&format!(r"\*\s*\(\s*(?P<t>{TYPE})\s*\*\s*\)\s*\(\s*{index}\s*\+\s*(?P<addr>{ADDRESS})\s*\)")),
    ];
    let mut edits: Vec<Edit> = vec![];
    let mut tables: Vec<(String, String)> = vec![];
    for form in &forms {
        for hit in finditer(form, clean, part.opening, part.end) {
            let got = |k: &str| -> Option<String> {
                let g = form.names[k];
                hit[2 * g].map(|_| s(group(clean, &hit, g)))
            };
            let kind = got("t").unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
            let Some(element) = size(&kind) else { continue };
            if scale(got("mul").as_deref(), got("shift").as_deref()) != Some(element) {
                continue;
            }
            let Some(address) = number(&got("addr").unwrap()) else { continue };
            let symbol = format!("D_{address:08X}");
            match tables.iter().find(|(n, _)| *n == symbol) {
                Some((_, k)) if *k != kind => return vec![],
                Some(_) => {}
                None => tables.push((symbol.clone(), kind)),
            }
            let (a, b) = span(&hit, 0);
            let (i, j) = span(&hit, form.names["idx"]);
            edits.push((a, b, cs(&format!("{symbol}[{}]", s(&source[i..j])))));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let mut declarations = String::new();
    for (symbol, kind) in &tables {
        if finditer(&re(&format!(r"\b{symbol}\b")), clean, 0, clean.len()).is_empty() {
            let gap = if kind.ends_with('*') { "" } else { " " };
            declarations.push_str(&format!("extern {kind}{gap}{symbol}[];\n"));
        }
    }
    if !declarations.is_empty() {
        edits.push((line, line, cs(&declarations)));
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_address_table_symbol.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn names_a_rom_word_table_read_by_a_scaled_index() {
        let src = "s32 f(s32 arg0) {\n    return *(s32 *)(0x083C5248 + (arg0 * 4));\n}\n";
        assert_eq!(run(src), vec!["extern s32 D_083C5248[];\ns32 f(s32 arg0) {\n    return D_083C5248[arg0];\n}\n"]);
    }

    #[test]
    fn shifts_halfwords_pointers_and_a_declared_table() {
        let src = "void f(s32 i) {\n    g(*(u16 *)((i << 1) + 0x0300A000), *(void **)(0x08001000 + (i * 4)));\n}\n";
        assert_eq!(
            run(src),
            vec!["extern void *D_08001000[];\nextern u16 D_0300A000[];\nvoid f(s32 i) {\n    g(D_0300A000[i], D_08001000[i]);\n}\n"]
        );
        let declared = "extern s32 D_083C5248[];\ns32 f(s32 arg0) {\n    return *(s32 *)(0x083C5248 + (arg0 * 4));\n}\n";
        assert_eq!(run(declared), vec!["extern s32 D_083C5248[];\ns32 f(s32 arg0) {\n    return D_083C5248[arg0];\n}\n"]);
    }

    #[test]
    fn leaves_record_strides_io_registers_and_mixed_types() {
        assert!(run("s32 f(s32 i) {\n    return *(s32 *)(0x083C5248 + (i * 12));\n}\n").is_empty());
        assert!(run("s32 f(s32 i) {\n    return *(u16 *)(0x04000000 + (i * 2));\n}\n").is_empty());
        assert!(run("s32 f(s32 i) {\n    return *(s32 *)(0x083C5248 + (i * 4)) + *(u16 *)(0x083C5248 + (i * 2));\n}\n").is_empty());
        assert!(run("s32 f(s32 i) {\n    return *(Rec *)(0x083C5248 + (i * 4));\n}\n").is_empty());
    }
}
