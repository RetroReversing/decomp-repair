//! `global_offset_symbol` for a base that was renamed (`gAmount`, not `D_8006AEE4`): its address is read off the
//! target's listing, which names what it loads by address. Either the listing has `%lo(D_x + 0xK)` for the offset the
//! source reads, or the source reads several offsets of the name and only one address has all of them in the listing.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_offset_renamed",
    families: &["global_offset_renamed"],
    needs: &["source", "name", "header", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;
const REACH: i128 = 0x1000;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

/// One read of a name plus an offset.
struct Site {
    start: usize,
    end: usize,
    base: String,
    kind: String,
    offset: i128,
}

fn number(t: &str) -> Option<i128> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i128::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn group(r: &Regex, m: &[Option<usize>], t: &[char], n: &str) -> Option<String> {
    let g = r.names[n];
    Some(t[m[2 * g]?..m[2 * g + 1]?].iter().collect())
}

/// The read at `start` is a byte or halfword cast to its signed type: `(s8) M2C_FIELD(&g, u8 *, k)`.
pub fn volatile_read(clean: &[char], start: usize, kind: &[char]) -> bool {
    let kind: String = kind.iter().collect();
    let cast = match kind.as_str() {
        "u8" => "(s8)",
        "u16" => "(s16)",
        _ => return false,
    };
    let before: String = clean[start.saturating_sub(12)..start].iter().filter(|c| !c.is_whitespace()).collect();
    before.ends_with(cast)
}

/// Every address the listing names (`D_x`, `func_x`, with or without `+ 0xK`), and those written with an offset.
fn listed(asm: &[char]) -> (BTreeSet<i128>, BTreeSet<(i128, i128)>) {
    let r = re(r"%(?:hi|lo)\(\s*(?:D|func)_(?P<a>[0-9A-Fa-f]{8})(?:\s*\+\s*(?P<k>0[xX][0-9A-Fa-f]+|\d+))?\s*\)");
    let (mut all, mut offsets) = (BTreeSet::new(), BTreeSet::new());
    for m in finditer(&r, asm, 0, asm.len()) {
        let Some(a) = group(&r, &m, asm, "a").and_then(|a| i128::from_str_radix(&a, 16).ok()) else { continue };
        let k = group(&r, &m, asm, "k").and_then(|k| number(&k));
        all.insert(a + k.unwrap_or(0));
        if let Some(k) = k {
            offsets.insert((a, k));
        }
    }
    (all, offsets)
}

/// Whether `name` is declared as an array of bytes, so `name + k` counts in bytes.
fn byte_array(text: &[char], name: &str) -> bool {
    let r = re_m(&format!(r"(?m)^[ \t]*(?:extern[ \t]+)?(?:(?:const|volatile|signed|unsigned)[ \t]+)*(?:u8|s8|char)[ \t]+{name}[ \t]*\["));
    !finditer(&r, text, 0, text.len()).is_empty()
}

fn sites(source: &[char], clean: &[char], header: &[char], from: usize, to: usize) -> Vec<Site> {
    let ty = r"(?P<type>(?:(?:unsigned|signed)\s+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|int|char|short|long|float|double)\b|[A-Za-z_]\w*(?=\s*\*\s*\*))(?P<stars>(?:\s*\*)*)";
    let base = format!(r"(?P<base>(?!D_[0-9A-Fa-f]{{8}}\b){IDENT})");
    let k = format!(r"(?P<k>{NUMBER})");
    let field = re(&format!(r"M2C_FIELD\(\s*&\s*{base}\s*,\s*{ty}\s*\*\s*,\s*{k}\s*\)"));
    let cast = re(&format!(r"\(\s*\*\s*\(\s*{ty}\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&?\s*{base}\s*\+\s*{k}\s*\)\s*\)"));
    let bare = re(&format!(r"\*\s*\(\s*{ty}\s*\*\s*\)\s*\(\s*{base}\s*\+\s*{k}\s*\)"));
    let mut found: Vec<Site> = vec![];
    // The body, and the macros above it that name a field.
    let macros = re_m(r"(?m)^[ \t]*#[ \t]*define\b[^\n]*");
    let mut spans: Vec<(usize, usize)> = finditer(&macros, clean, 0, from).iter().filter_map(|m| Some((m[0]?, m[1]?))).collect();
    spans.push((from, to));
    for (a, b) in spans {
        for (r, needs_array) in [(&field, false), (&cast, false), (&bare, true)] {
            for m in finditer(r, clean, a, b) {
                let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
                let (Some(base), Some(t), Some(stars), Some(offset)) = (
                    group(r, &m, clean, "base"),
                    group(r, &m, clean, "type"),
                    group(r, &m, clean, "stars"),
                    group(r, &m, clean, "k").and_then(|k| number(&k)),
                ) else {
                    continue;
                };
                if offset > REACH || (needs_array && !byte_array(source, &base) && !byte_array(header, &base)) {
                    continue;
                }
                if found.iter().any(|s| start < s.end && s.start < end) {
                    continue;
                }
                let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let t = match t.as_str() {
                    "int" | "long" => "s32",
                    "char" | "signed char" => "s8",
                    "short" => "s16",
                    "unsigned char" => "u8",
                    "unsigned short" => "u16",
                    "unsigned int" => "u32",
                    "float" => "f32",
                    "double" => "f64",
                    other => other,
                };
                let stars = stars.matches('*').count();
                let kind = if stars == 0 { format!("{t} ") } else { format!("{t} {}", "*".repeat(stars)) };
                found.push(Site { start, end, base, kind, offset });
            }
        }
    }
    found.sort_by_key(|s| s.start);
    found
}

/// Where `name`'s reads can be: addresses for offset zero, the best first.
fn bases(offsets: &BTreeSet<i128>, all: &BTreeSet<i128>, written: &BTreeSet<(i128, i128)>) -> Vec<i128> {
    let mut found: Vec<i128> = written.iter().filter(|(_, k)| offsets.contains(k)).map(|&(a, _)| a).collect();
    found.dedup();
    if found.is_empty() && offsets.len() > 1 {
        let first = *offsets.iter().next().unwrap();
        let fits: Vec<i128> = all.iter().map(|&x| x - first).filter(|&base| offsets.iter().all(|&k| all.contains(&(base + k)))).collect();
        if fits.len() == 1 {
            found = fits;
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let (all, written) = listed(asm);
    if all.is_empty() {
        return vec![];
    }
    let found = sites(source, clean, header, opening, end);
    let esc: String = super::escape(name).iter().collect();
    let heads = re(&format!(r"\b{esc}\s*\(")).find_all(&clean[..opening]);
    let Some(head) = heads.last().and_then(|h| h[0]) else { return vec![] };
    let line = clean[..head].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    // A macro above the function is expanded where it is used, so the declaration goes before the first of them.
    let point = found.iter().map(|s| s.start).filter(|&s| s < line).min().map_or(line, |s| clean[..s].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1));
    let code: String = clean.iter().collect();
    let mut result: Vec<Text> = vec![];
    let mut names: Vec<&str> = vec![];
    for s in &found {
        if !names.contains(&s.base.as_str()) {
            names.push(&s.base);
        }
    }
    for base in names {
        let offsets: BTreeSet<i128> = found.iter().filter(|s| s.base == base).map(|s| s.offset).collect();
        for address in bases(&offsets, &all, &written) {
            let mut groups: Vec<(i128, &str, Vec<&Site>)> = vec![];
            for s in found.iter().filter(|s| s.base == base && s.offset != 0) {
                let at = address + s.offset;
                if !all.contains(&at) || !(0..=0xFFFF_FFFF).contains(&at) {
                    continue;
                }
                match groups.iter_mut().find(|g| g.0 == at && g.1 == s.kind) {
                    Some(g) => g.2.push(s),
                    None => groups.push((at, &s.kind, vec![s])),
                }
            }
            for (at, kind, uses) in groups {
                let symbol = format!("D_{at:08X}");
                if code.contains(&symbol) {
                    continue;
                }
                let mut choices: Vec<Vec<&Site>> = vec![uses.clone()];
                if uses.len() > 1 {
                    choices.extend(uses.iter().map(|&u| vec![u]));
                }
                let short: Text = kind.trim_end().chars().collect();
                for choice in choices {
                    let mut kinds = vec![""];
                    if choice.iter().all(|s| volatile_read(clean, s.start, &short)) {
                        kinds.push("volatile ");
                    }
                    for volatile in kinds {
                        let mut edits: Vec<(usize, usize, Text)> = vec![(point, point, format!("extern {volatile}{kind}{symbol};\n").chars().collect())];
                        edits.extend(choice.iter().map(|s| (s.start, s.end, symbol.chars().collect())));
                        edits.sort_by_key(|e| (e.0, e.1));
                        let text = edit(source, &edits);
                        if result.len() < LIMIT && !result.contains(&text) {
                            result.push(text);
                        }
                    }
                }
            }
        }
    }
    result.into_iter().map(|t| ("global_offset_renamed".to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_offset_renamed.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    fn children(source: &str, asm: &str) -> Vec<String> {
        let c = |s: &str| s.chars().collect::<Vec<char>>();
        super::variants(&c(source), &c("f"), &[], &c(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_renamed_base_takes_its_address_from_the_listing() {
        let source = "void f(void) {\n    g((s8) M2C_FIELD(&gThing, u8 *, 0x20));\n}\n";
        let asm = "lui $v1, %hi(D_80001000 + 0x20)\nlbu $v1, %lo(D_80001000 + 0x20)($v1)\n";
        let out = children(source, asm);
        assert_eq!(out[0], "extern u8 D_80001020;\nvoid f(void) {\n    g((s8) D_80001020);\n}\n");
        assert!(out[1].starts_with("extern volatile u8 D_80001020;\n"), "{}", out[1]);
        assert!(children(source, "").is_empty());
    }

    #[test]
    fn several_offsets_fix_the_address_and_a_macro_is_rewritten() {
        let source = "#define cursor (*(Cmd **)(gBlock + 4))\nextern u8 gBlock[];\nvoid f(void) {\n    cursor = 0;\n}\n";
        let asm = "sw $v0, %lo(D_80002000 + 0x4)($v0)\n";
        assert_eq!(children(source, asm)[0], "extern Cmd *D_80002004;\n#define cursor (D_80002004)\nextern u8 gBlock[];\nvoid f(void) {\n    cursor = 0;\n}\n");
        let bytes = "void f(void) {\n    if (M2C_FIELD(&gAmount, f32 *, 0) > 0) {\n        g(M2C_FIELD(&gAmount, u8 *, 4));\n    }\n}\n";
        let asm = "lwc1 $f0, %lo(func_80003000)($at)\nlbu $v0, %lo(D_80003004)($v0)\n";
        assert_eq!(children(bytes, asm), ["extern u8 D_80003004;\nvoid f(void) {\n    if (M2C_FIELD(&gAmount, f32 *, 0) > 0) {\n        g(D_80003004);\n    }\n}\n"]);
    }
}
