//! A float `if`/`else if` chain whose arms were all the same, inside a `do` loop: the compiler merged the arms and
//! deleted the compares, but kept the load they read and the constants hoisted out of the loop.
//!
//! ```text
//!     do {                               do {
//!         first(node, obj);                  first(node, obj);
//!         TAIL                                level = *(f32 *)((u8 *)node + 0x30);
//!     } while (node != 0);        ->         if (level > 0.75f) { TAIL } else if (level > 0.5f) { TAIL }
//!                                            else { TAIL }
//!                                        } while (node != 0);
//! ```
//!
//! An N64 function (KMC GCC 2.7.2 -O2 -g) went 1102 -> 0. The target shows it: constants built with `lui` and `mtc1`,
//! no float compare anywhere, and an `lwc1` whose register nothing reads. The base is the first argument of the loop's
//! first call, the constants and the offset are the target's, and the tail starts after each of the body's statements
//! in turn (bodies of simple statements only). At most four children.

use super::integer_repair_support::{edit, view};
use super::nonvoid_no_return::items;
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "deleted_compare_chain",
    families: &["deleted_compare_chain"],
    needs: &["source", "name", "asm"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "deleted_compare_chain";

/// `(the constants compared with, the offset of the load nothing reads)`.
fn evidence(asm: &[char]) -> Option<(Vec<f32>, String)> {
    let items = items(asm);
    if items.iter().any(|(op, _)| op.starts_with("c.")) {
        return None;
    }
    let constants: Vec<f32> = items
        .windows(2)
        .filter(|w| w[0].0 == "lui" && w[1].0 == "mtc1" && w[1].1.starts_with("$at,"))
        .filter_map(|w| {
            let value = w[0].1.strip_prefix("$at,")?.trim().trim_start_matches('(');
            let hex = value.split_whitespace().next()?.strip_prefix("0x")?;
            let bits = u32::from_str_radix(hex, 16).ok()?;
            Some(f32::from_bits(if value.contains(">>") { bits & 0xffff_0000 } else { bits << 16 }))
        })
        .collect();
    if constants.is_empty() || constants.len() > 3 {
        return None;
    }
    let offset = items.iter().filter(|(op, _)| op == "lwc1").find_map(|(_, args)| {
        let (register, address) = args.split_once(',')?;
        let (offset, base) = address.trim().split_once('(')?;
        let mentions = items
            .iter()
            .flat_map(|(_, a)| a.split(|c: char| c == ',' || c == '(' || c == ')'))
            .filter(|t| t.trim() == register.trim())
            .count();
        (mentions == 1 && base != "$sp)" && (offset.starts_with("0x") || offset.starts_with(|c: char| c.is_ascii_digit())))
            .then(|| offset.to_string())
    })?;
    Some((constants, offset))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let Some((constants, offset)) = evidence(asm) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let loops = finditer(&re(r"\bdo\s*\{([^{}]*)\}\s*while\b"), clean, part.opening, part.end);
    let mut out = vec![];
    for m in loops {
        let (from, to) = (m[2].unwrap(), m[3].unwrap());
        // one past each statement's `;`
        let ends: Vec<usize> = (from..to).filter(|&i| clean[i] == ';').map(|i| i + 1).collect();
        if ends.len() < 2 || ends.len() > 12 {
            continue;
        }
        let body: String = clean[from..to].iter().collect();
        let call = re(r"^\s*\w+\s*\(\s*([A-Za-z_]\w*)\s*[,)]");
        let Some(first) = call.match_at(&clean[from..ends[0]], 0) else { continue };
        let base: String = clean[from + first[2].unwrap()..from + first[3].unwrap()].iter().collect();
        if body.contains("arm_level") {
            continue;
        }
        let pad = body.trim_start_matches('\n');
        let indent: String = pad.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        for &cut in &ends[..ends.len() - 1] {
            let tail: String = source[cut..ends[ends.len() - 1]].iter().collect();
            let inner: String =
                tail.trim_start_matches('\n').lines().map(|l| format!("    {l}\n")).collect();
            let mut chain = format!("\n{indent}arm_level = *(f32 *)((u8 *){base} + {offset});\n{indent}");
            for k in &constants {
                chain.push_str(&format!("if (arm_level > {k:?}f) {{\n{inner}{indent}}} else "));
            }
            chain.push_str(&format!("{{\n{inner}{indent}}}"));
            let edits: Vec<Edit> = vec![
                (part.opening + 1, part.opening + 1, cs("\n    f32 arm_level;")),
                (cut, ends[ends.len() - 1], cs(&chain)),
            ];
            out.push((FAMILY.to_string(), edit(source, &edits)));
            if out.len() == 4 {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "deleted_compare_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &opt_text(a[2])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  lui $at, (0x3F400000 >> 16)\n  mtc1 $at, $fs1\n.L1:\n  lwc1 $fv0, 0x30($s0)\n  bnez $s0, .L1\n  jr $ra\n  nop\n";
    const SOURCE: &str = "void f(s32 n) {\n    do {\n        g(n);\n        n = h(n);\n    } while (n != 0);\n}\n";

    #[test]
    fn the_tail_is_written_in_every_arm() {
        let out = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert_eq!(
            text,
            "void f(s32 n) {\n    f32 arm_level;\n    do {\n        g(n);\n        arm_level = *(f32 *)((u8 *)n + 0x30);\n        if (arm_level > 0.75f) {\n            n = h(n);\n        } else {\n            n = h(n);\n        }\n    } while (n != 0);\n}\n"
        );
    }

    #[test]
    fn not_with_a_compare_in_the_target() {
        assert!(variants(&cs(SOURCE), &cs("f"), &cs(&ASM.replace("bnez", "c.lt.s $fs1, $fv0\n  bnez"))).is_empty());
    }
}
