//! Rust-only repair: a table named by its LAST element and read backwards, declared at its first.
//!
//! m2c writes a table copied last element first as `(&D_800BF46C)[0]`, `(&D_800BF46C)[-1]`, ... GCC 2.7.2 then loads
//! `[0]` off the symbol and hoists another address for the rest. The source indexed an array that starts lower
//! (`extern u16 D_800BF450[]; D_800BF450[14]`), and cse makes the first address used a register and reaches the
//! others by negative offsets, which is what the target shows (an N64 palette walker: 4535 -> 2875). The new name is
//! the address arithmetic no rule can do. Family `end_symbol_table_start_array`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "end_symbol_table_start_array",
    families: &["end_symbol_table_start_array"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let externs = re_m(r"^[ \t]*extern[ \t]+(s8|u8|s16|u16|s32|u32|f32)[ \t]+(D_([0-9A-F]{8}))[ \t]*;");
    let mut all: Vec<(usize, usize, Text)> = vec![];
    for e in finditer(&externs, clean, 0, part.opening) {
        let (kind, symbol, hex) = (st(group(clean, &e, 1)), st(group(clean, &e, 2)), st(group(clean, &e, 3)));
        let size: u64 = match kind.as_str() {
            "s8" | "u8" => 1,
            "s16" | "u16" => 2,
            _ => 4,
        };
        let Ok(address) = u64::from_str_radix(&hex, 16) else { continue };
        let indexed = re(&format!(r"\(\s*&\s*{symbol}\s*\)\s*\[\s*(-?)\s*(0x[0-9a-fA-F]+|\d+)\s*\]"));
        let field = re(&format!(r"M2C_FIELD\s*\(\s*(?&)\s*{symbol}\s*,\s*{kind}\s*\*\s*,\s*-\s*(0x[0-9a-fA-F]+|\d+)\s*\)"));
        let mut reads: Vec<(usize, usize, u64)> = vec![];
        for m in finditer(&indexed, clean, from, to) {
            let Some(k) = number(&st(group(clean, &m, 2))) else { return vec![] };
            if group(clean, &m, 1).is_empty() && k != 0 {
                reads.clear();
                break;
            }
            reads.push((m[0].unwrap(), m[1].unwrap(), k));
        }
        for m in finditer(&field, clean, from, to) {
            let Some(bytes) = number(&st(group(clean, &m, 1))) else { return vec![] };
            if bytes % size != 0 {
                reads.clear();
                break;
            }
            reads.push((m[0].unwrap(), m[1].unwrap(), bytes / size));
        }
        let top = reads.iter().map(|r| r.2).max().unwrap_or(0);
        let mentions = finditer(&re(&format!(r"(?<![\w.>]){symbol}(?![\w])")), clean, from, to).len();
        // a plain mention reads the last element itself
        let plain: Vec<_> = finditer(&re(&format!(r"(?<![\w.>]){symbol}(?![\w])")), clean, from, to)
            .into_iter()
            .filter(|p| !reads.iter().any(|r| r.0 <= p[0].unwrap() && p[0].unwrap() < r.1))
            .collect();
        if top == 0 || top > 4096 || top * size > address || mentions == 0 || !plain.is_empty() {
            continue;
        }
        let start = format!("D_{:08X}", address - top * size);
        if re(&format!(r"\b{start}\b")).search(clean, 0).is_some() {
            continue;
        }
        all.push((e[0].unwrap(), e[1].unwrap(), cs(&format!("extern {kind} {start}[];"))));
        all.extend(reads.iter().map(|&(a, b, k)| (a, b, cs(&format!("{start}[{}]", top - k)))));
    }
    if all.is_empty() {
        return vec![];
    }
    all.sort();
    if !all.windows(2).all(|w| w[0].1 <= w[1].0) || slice(clean, 0, clean.len()).is_empty() {
        return vec![];
    }
    vec![(cs("end_symbol_table_start_array"), edit(source, &all))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "end_symbol_table_start_array.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn reads_at_negative_offsets_index_the_table_from_its_start() {
        let src = "extern u16 D_800BF46C;\nvoid f(u16 *pal) {\n    pal[2] = (&D_800BF46C)[0];\n    pal[1] = (&D_800BF46C)[-1];\n    pal[0] = M2C_FIELD(&D_800BF46C, u16 *, -0x1C);\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("extern u16 D_800BF450[];") && t.contains("pal[2] = D_800BF450[14];") && t.contains("pal[1] = D_800BF450[13];") && t.contains("pal[0] = D_800BF450[0];")), "{got:?}");
        assert!(run(&src.replace("pal[0] = M2C", "g(&D_800BF46C);\n    pal[0] = M2C")).is_empty(), "another use keeps the symbol");
    }
}
