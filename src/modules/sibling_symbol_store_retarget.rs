//! Rust-only repair: a second store written to one global, where the target's store relocates to the next global
//! the game declared beside it.
//!
//! m2c prints `D_8024E750 = a; D_8024E750 = b;` (or the same through a `__base_` pointer it made) for two byte stores
//! to neighbouring globals, because the disassembler's second store addressed `D_8024E750 + 1` through the shared
//! `lui`. The target's assembly names the neighbour (`sb $t2, %lo(D_8024E751)($at)`), a symbol the source never
//! mentions. The family writes that store to the neighbour, declared the same way as the first (150 -> 100 on an N64
//! sprite setup function; the neighbour then costs the target's shared `lui $at` still, which only one `lui` per
//! symbol makes).
//!
//! Same program when the neighbour sits exactly one object of the first symbol's type after it (u8/s8 1 byte, s16/u16
//! 2, 4-byte types 4) and appears nowhere in the source. One child per later store to the first symbol. Families:
//! * `sibling_symbol_store_retarget`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_symbol_store_retarget",
    families: &["sibling_symbol_store_retarget"],
    needs: &["source", "name", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_symbol_store_retarget";

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every `D_XXXXXXXX` (eight hex digits) word in `t`, with its address, in first-seen order.
fn symbols(t: &[char]) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = vec![];
    let mut i = 0;
    while i + 10 <= t.len() {
        if t[i] == 'D' && t[i + 1] == '_' && (i == 0 || !is_word(t[i - 1])) && t.get(i + 10).is_none_or(|c| !is_word(*c)) {
            let hex: String = t[i + 2..i + 10].iter().collect();
            if let Ok(a) = u64::from_str_radix(&hex, 16) {
                if hex.chars().all(|c| c.is_ascii_hexdigit()) && !out.iter().any(|o| o.0 == format!("D_{hex}")) {
                    out.push((format!("D_{}", hex.to_ascii_uppercase()), a));
                }
            }
            i += 10;
        } else {
            i += 1;
        }
    }
    out
}

fn size_of(ty: &str) -> Option<u64> {
    match ty {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => Some(1),
        "u16" | "s16" | "short" | "unsigned short" | "signed short" => Some(2),
        "u32" | "s32" | "f32" | "int" | "unsigned int" | "float" | "volatile u32" | "volatile s32" => Some(4),
        _ => None,
    }
}

/// `extern TYPE NAME;` declarations of address-named globals: (type, name, address, offset just past the `;`).
fn declarations(t: &[char]) -> Vec<(String, String, u64, usize)> {
    let text: String = t.iter().collect();
    let mut out = vec![];
    let mut at = 0;
    while let Some(p) = text[at..].find("extern ") {
        let s = at + p;
        let Some(e) = text[s..].find(';') else { break };
        let decl = &text[s + 7..s + e];
        at = s + e + 1;
        if decl.contains(['(', ',', '=', '[', '*']) {
            continue;
        }
        let Some(cut) = decl.trim().rfind(|c: char| c.is_whitespace()) else { continue };
        let (ty, name) = (decl.trim()[..cut].trim(), decl.trim()[cut..].trim());
        if let Some((sym, addr)) = symbols(&name.chars().collect::<Vec<_>>()).first() {
            if sym == name {
                // `text` offsets are bytes; the sources are ASCII C, so they are `t` offsets too.
                out.push((ty.to_string(), name.to_string(), *addr, at));
            }
        }
    }
    out
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let t = &part.clean;
    let known = symbols(t);
    let decls = declarations(&source[..part.opening]);
    let mut out = vec![];
    for (neighbour, addr) in symbols(asm) {
        if known.iter().any(|k| k.0 == neighbour) {
            continue;
        }
        for (ty, first, first_addr, decl_end) in &decls {
            if size_of(ty) != Some(addr.wrapping_sub(*first_addr)) {
                continue;
            }
            // The statement-level stores to the first symbol, through itself or through a `__base_` pointer m2c made.
            let spellings: Vec<Text> = [format!("(*__base_{first})"), format!("*__base_{first}"), first.clone()]
                .iter()
                .map(|s| s.chars().collect())
                .collect();
            let mut sites: Vec<(usize, usize)> = vec![];
            let mut line_start = part.opening + 1;
            while line_start < part.end {
                let line_end = t[line_start..part.end].iter().position(|&c| c == '\n').map_or(part.end, |p| line_start + p);
                let mut a = line_start;
                while a < line_end && t[a].is_whitespace() {
                    a += 1;
                }
                for sp in &spellings {
                    if t[a..line_end].starts_with(sp) {
                        let mut k = a + sp.len();
                        while k < line_end && t[k] == ' ' {
                            k += 1;
                        }
                        if t.get(k) == Some(&'=') && t.get(k + 1) != Some(&'=') {
                            sites.push((a, a + sp.len()));
                            break;
                        }
                    }
                }
                line_start = line_end + 1;
            }
            if sites.len() < 2 {
                continue;
            }
            for &(a, b) in &sites[1..] {
                let edits: Vec<Edit> = vec![
                    (a, b, cs(&neighbour)),
                    (*decl_end, *decl_end, cs(&format!("\nextern {ty} {neighbour};"))),
                ];
                out.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_symbol_store_retarget.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lui $at, %hi(D_8024E750)\nsb $t0, %lo(D_8024E750)($at)\nlbu $t2, 9($t1)\nsb $t2, %lo(D_8024E751)($at)\n";
    const SRC: &str = "extern u8 D_8024E750;\nextern s32 other;\n\nvoid f(u8 *a) {\n    u8 *__base_D_8024E750;\n\n    __base_D_8024E750 = &D_8024E750;\n    (*__base_D_8024E750) = a[8];\n    (*__base_D_8024E750) = a[9];\n}\n";

    fn run(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_second_store_goes_to_the_neighbour() {
        let out = run(SRC, ASM);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern u8 D_8024E750;\nextern u8 D_8024E751;\nextern s32 other;"), "{}", out[0]);
        assert!(out[0].contains("(*__base_D_8024E750) = a[8];\n    D_8024E751 = a[9];"), "{}", out[0]);
    }

    #[test]
    fn a_neighbour_the_source_names_or_at_another_distance_is_left_alone() {
        assert!(run(&SRC.replace("= a[9]", "= D_8024E751"), ASM).is_empty());
        assert!(run(SRC, &ASM.replace("E751", "E752")).is_empty());
    }
}
