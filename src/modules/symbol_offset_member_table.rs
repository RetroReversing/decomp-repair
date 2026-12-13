//! Rust-only repair: an array symbol that is really a member array of the structure the target loads.
//!
//! A decompiler names the address a table access reaches (`extern s32 D_03003E3C[]; D_03003E3C[i]`), but the target
//! loads an earlier symbol and adds the rest (`ldr r1, =0x03003E30; lsls r2, r0, #2; adds r1, #0x0C;
//! adds r2, r2, r1`). That is an ARRAY_REF of a structure member:
//!
//! ```text
//! struct __at_D_03003E30_C { u8 pad[0xC]; s32 table[1]; };
//! extern struct __at_D_03003E30_C D_03003E30;
//! x = D_03003E30.table[i];
//! ```
//!
//! A 19-instruction leaf of a GBA game (agbcc's old compiler, `-mthumb-interwork -O2`) went 220 to 0 with that alone.
//! `base_offset_member_index` covers the same member form where the source already spells the base and the offset.
use super::integer_repair_support::edit;
use super::pattern_repairs::{group, re, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "symbol_offset_member_table";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

/// Each (address a register is loaded with, constant then added to it) of the target.
fn offsets(asm: &str) -> Vec<(u64, u64)> {
    let mut held: Vec<(String, u64)> = vec![];
    let mut out = vec![];
    for line in asm.lines() {
        let line = line.trim();
        let Some((op, rest)) = line.split_once(char::is_whitespace) else {
            if line.ends_with(':') {
                held.clear();
            }
            continue;
        };
        let register = rest.split(',').next().unwrap_or("").trim().to_string();
        if op == "adds" {
            let parts: Vec<&str> = rest.split(',').map(str::trim).collect();
            if parts.len() == 2 {
                if let (Some(at), Some(value)) = (held.iter().find(|h| h.0 == parts[0]), parts[1].strip_prefix('#')) {
                    let value = value.strip_prefix("0x").map_or_else(|| value.parse().ok(), |h| u64::from_str_radix(h, 16).ok());
                    if let Some(value) = value.filter(|v| *v > 0) {
                        if !out.contains(&(at.1, value)) {
                            out.push((at.1, value));
                        }
                    }
                }
            }
        }
        // A store or compare only reads its first operand; anything else replaces what the register held.
        if !(op.starts_with("str") || op == "cmp" || op == "push") {
            held.retain(|h| h.0 != register);
        }
        if op == "bl" {
            held.clear();
        }
        if op == "ldr" {
            if let Some((_, literal)) = rest.split_once("=0x") {
                if let Ok(address) = u64::from_str_radix(literal.trim(), 16) {
                    held.push((register, address));
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let asm: String = asm.iter().collect();
    let mut out = vec![];
    for (address, offset) in offsets(&asm) {
        if out.len() == LIMIT {
            break;
        }
        let base = format!("D_{address:08X}");
        let member = format!("D_{:08X}", address + offset);
        let declared = re(&format!(r"(?m)^[ \t]*extern\s+((?:(?:unsigned|signed|struct)\s+)?[A-Za-z_]\w*(?:\s*\*)?)\s*{member}\s*\[\s*\]\s*;"));
        let Some(found) = declared.find_all(source).into_iter().next() else {
            continue;
        };
        if !re(&format!(r"\b{base}\b")).find_all(source).is_empty() {
            continue;
        }
        let kind: String = group(source, &found, 1).iter().collect();
        let (start, end) = span(&found, 0);
        let tag = format!("__at_{base}_{offset:X}");
        let mut edits = vec![(
            start,
            end,
            cs(&format!("struct {tag} {{ u8 pad[0x{offset:X}]; {kind} table[1]; }};\nextern struct {tag} {base};")),
        )];
        let mut other = false;
        for used in re(&format!(r"\b{member}\b")).find_all(source) {
            let (a, b) = span(&used, 0);
            if a >= start && b <= end {
                continue;
            }
            // Only indexed reads and writes are the member; an address or a bare name is something else.
            if source[b..].iter().find(|c| !c.is_whitespace()) != Some(&'[') {
                other = true;
                break;
            }
            edits.push((a, b, cs(&format!("{base}.table"))));
        }
        if !other && edits.len() > 1 {
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let ([source, asm] | [source, _, asm]) = args else {
        return None;
    };
    if name != "symbol_offset_member_table.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(asm)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "\tldr r3, _08000A80 @ =0x03000A30\n\tldr r1, _08000A84 @ =0x03003E30\n\tlsls r2, r0, #0x02\n\tadds r1, #0x0C\n\tadds r2, r2, r1\n";

    #[test]
    fn names_the_member_of_the_loaded_symbol() {
        let source = "extern s32 D_03003E3C[];\ns32 f(u8 a) { return D_03003E3C[a]; }";
        let out = variants(&cs(source), &cs(ASM));
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("u8 pad[0xC]; s32 table[1];") && text.contains("return D_03003E30.table[a];"), "{text}");
    }

    #[test]
    fn named_registry_dispatch_preserves_the_direct_wire_call() {
        use super::super::fmt::wire;
        let source = "extern s32 D_03003E3C[];\ns32 f(u8 a) { return D_03003E3C[a]; }";
        let source = wire(source);
        let asm = wire(ASM);
        let name = wire("f");
        let entry = "symbol_offset_member_table.variants";
        let direct = dispatch(entry, &[&source, &asm]);
        assert!(direct.as_deref().is_some_and(|s| s.starts_with("[(")));
        assert_eq!(direct, dispatch(entry, &[&source, &name, &asm]));
    }

    #[test]
    fn declines_without_the_offset_or_for_a_bare_use() {
        assert!(variants(&cs("extern s32 D_03003E3C[];\nvoid g(s32 *); void f(void) { g(D_03003E3C); }"), &cs(ASM)).is_empty());
        assert!(variants(&cs("extern s32 D_03003E40[];\ns32 f(u8 a) { return D_03003E40[a]; }"), &cs(ASM)).is_empty());
        let moved = "\tldr r1, _L @ =0x03003E30\n\tmovs r1, #0\n\tadds r1, #0x0C\n";
        assert!(variants(&cs("extern s32 D_03003E3C[];\ns32 f(u8 a) { return D_03003E3C[a]; }"), &cs(moved)).is_empty());
    }
}
