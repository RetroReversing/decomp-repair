//! Rust-only repair: `LV = D_800XXXXX;` written `LV = (s32)&D_800XXXXX;`, where the game stored the global's address.
//!
//! This reads a different value, so it is offered only on the target's own evidence: the asm builds the symbol's address
//! (`addiu %lo(S)` / `addiu $gp, %gp_rel(S)`) and never reads the word there, neither through `%lo(S)(reg)` nor through
//! a register holding the address. Without that evidence the draft's read is what the game does: rewritten anyway, a
//! `lw` of an N64 global became a constant address once `expression_repairs` wrote `(s32)&D_x` as a number. It was part
//! of global_array_repairs, which sees no asm. MIPS only: the evidence is read in its relocation syntax. The reverse
//! spelling is address_store_value_read.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "global_value_address";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

/// True when the target takes `symbol`'s address and nowhere loads from it.
fn takes_address_only(asm: &str, symbol: &str) -> bool {
    // registers that hold the address, followed in the listing's order until something else is written to them
    let mut held: Vec<&str> = vec![];
    let mut taken = false;
    let low = [format!("%lo({symbol})"), format!("%gp_rel({symbol})")];
    for line in asm.lines() {
        // drop splat's `/* offset address word */` prefix
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let Some((op, rest)) = code.split_once(char::is_whitespace) else { continue };
        let args: Vec<&str> = rest.split(',').map(str::trim).collect();
        let load = op.starts_with('l') && !matches!(op, "lui" | "li" | "la");
        if load {
            let at = args.last().copied().unwrap_or("");
            if low.iter().any(|l| at.starts_with(l.as_str())) {
                return false;
            }
            if held.iter().any(|r| at == format!("0({r})") || at == format!("0x0({r})") || at == format!("({r})")) {
                return false;
            }
        }
        if op.starts_with('s') && matches!(op, "sb" | "sh" | "sw" | "swl" | "swr" | "sd" | "swc1" | "sdc1") {
            continue;
        }
        let Some(&dest) = args.first() else { continue };
        let copies = match op {
            "move" => args.len() == 2 && held.contains(&args[1]),
            "addu" | "or" | "daddu" => args.len() == 3 && matches!(args[2], "$zero" | "$0") && held.contains(&args[1]),
            _ => false,
        };
        let makes = matches!(op, "addiu" | "daddiu") && args.len() == 3 && low.iter().any(|l| l == args[2]);
        held.retain(|r| *r != dest);
        if makes || copies {
            held.push(dest);
            taken |= makes;
        }
    }
    taken
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(&'static str, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let asm: String = asm.iter().collect();
    let clean = blank(source);
    let head = &clean[..sp.0];
    let body = &clean[sp.0..sp.1];
    let mut result = vec![];
    for decl in finditer(&re_m(r"^[ \t]*extern\s+(?:M2C_UNK|s32|u32)\s+(D_[0-9A-Fa-f]{6,8})\s*;"), head, 0, head.len()) {
        let symbol = group(head, &decl, 1).to_vec();
        let text: String = symbol.iter().collect();
        if !takes_address_only(&asm, &text) {
            continue;
        }
        let escaped: String = escape(&symbol).iter().collect();
        let hits = finditer(&re(&format!(r"(?<![=!<>+\-*/%&|^])=\s*({escaped})\s*;")), body, 0, body.len());
        for hit in hits.iter().take(2) {
            let (a, b) = span(hit, 1);
            result.push((FAMILY, edit(source, &[(sp.0 + a, sp.0 + b, cs(&format!("(s32)&{text}")))])));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_value_address.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_8008A6FC;\nvoid f(s32 *z) {\n    *z = D_8008A6FC;\n}\n";

    fn children(asm: &str) -> Vec<String> {
        variants(&cs(SOURCE), &cs("f"), &cs(asm)).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn the_target_builds_the_address() {
        let asm = "/* 0 80001000 3C028009 */  lui $v0, %hi(D_8008A6FC)\n addiu $v0, $v0, %lo(D_8008A6FC)\n sw $v0, 0($a0)\n";
        assert_eq!(children(asm), [SOURCE.replace("= D_8008A6FC;", "= (s32)&D_8008A6FC;")]);
        assert_eq!(children("addiu $v0, $gp, %gp_rel(D_8008A6FC)\nsw $v0, 0($a0)\n").len(), 1);
    }

    #[test]
    fn a_variable_the_target_loads_is_left_alone() {
        assert!(children("lui $v0, %hi(D_8008A6FC)\nlw $v0, %lo(D_8008A6FC)($v0)\nsw $v0, 0($a0)\n").is_empty());
        assert!(children("lw $v0, %gp_rel(D_8008A6FC)($gp)\n").is_empty());
        // the address is built and the word read through it, or through a copy of it
        assert!(children("addiu $v0, $v0, %lo(D_8008A6FC)\nlw $t0, 0($v0)\n").is_empty());
        assert!(children("addiu $v0, $v0, %lo(D_8008A6FC)\nmove $s0, $v0\nlw $t0, 0x0($s0)\n").is_empty());
    }

    #[test]
    fn no_evidence_no_rewrite() {
        assert!(children("").is_empty());
        assert!(children("addiu $v0, $v0, %lo(D_8008A700)\n").is_empty());
        assert!(children("addiu $v0, $v0, %lo(D_8008A6FC + 4)\n").is_empty());
    }
}
