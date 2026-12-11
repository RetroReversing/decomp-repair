//! Narrow a word read from a byte-declared table when MIPS loads a halfword
//! from the same relocated base and two-byte index. A hoisted base leaves no
//! relocation on the load itself.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indexed_halfword_read",
    families: &["indexed_halfword_read"],
    needs: &["source", "name", "asm"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(value: &[char]) -> String {
    value.iter().collect()
}

fn halfword_tables(asm: &[char]) -> BTreeSet<String> {
    let instructions = super::target_call_arity_repairs::instructions(asm);
    let high = re(&format!(r"^(\$s[0-7]),\s*%hi\(({IDENT})\)$"));
    let low = re(&format!(r"^(\$s[0-7]),\s*\1,\s*%lo\(({IDENT})\)$"));
    let mut bases = Vec::new();
    // A base established in the prologue reaches every later use unless a
    // subsequent instruction mentions it as its first operand. Treat even
    // read-only mentions conservatively to avoid guessing through joins.
    for (index, pair) in instructions.windows(2).enumerate() {
        let [(a, high_args), (b, low_args)] = pair else {
            unreachable!();
        };
        if a.starts_with('b') || a.starts_with('j') {
            break;
        }
        if a != "lui" || b != "addiu" {
            continue;
        }
        let (Some(hi), Some(lo)) = (high.match_at(high_args, 0), low.match_at(low_args, 0)) else {
            continue;
        };
        let reg = group(high_args, &hi, 1);
        let symbol = group(high_args, &hi, 2);
        if reg == group(low_args, &lo, 1) && symbol == group(low_args, &lo, 2) {
            bases.push((index + 2, reg.to_vec(), text(symbol)));
        }
    }

    let shift = re(r"^(\$\w+),\s*\$\w+,\s*(?:1|0[xX]1)$");
    let add = re(r"^(\$\w+),\s*(\$\w+),\s*(\$\w+)$");
    let load = re(r"^\$\w+,\s*(?:0|0[xX]0)?\((\$\w+)\)$");
    let mut symbols = BTreeSet::new();
    for (index, window) in instructions.windows(3).enumerate() {
        let [(a, shift_args), (b, add_args), (c, load_args)] = window else {
            unreachable!();
        };
        if a != "sll" || b != "addu" || c != "lhu" {
            continue;
        }
        let (Some(sh), Some(sum), Some(ld)) = (
            shift.match_at(shift_args, 0),
            add.match_at(add_args, 0),
            load.match_at(load_args, 0),
        ) else {
            continue;
        };
        let shifted = group(shift_args, &sh, 1);
        let address = group(add_args, &sum, 1);
        let left = group(add_args, &sum, 2);
        let right = group(add_args, &sum, 3);
        if address != group(load_args, &ld, 1) || left == right {
            continue;
        }
        let base = if left == shifted {
            right
        } else if right == shifted {
            left
        } else {
            continue;
        };
        for (start, reg, symbol) in &bases {
            if reg != base || *start > index {
                continue;
            }
            let clobbered = instructions[*start..index].iter().any(|(_, args)| {
                args.split(|&c| c == ',')
                    .next()
                    .is_some_and(|first| first == base)
            });
            if !clobbered {
                symbols.insert(symbol.clone());
            }
        }
    }
    symbols
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut children = Vec::new();
    for symbol in halfword_tables(asm) {
        let declaration = re_m(&format!(
            r"^[ \t]*extern[ \t]+(?:char|u8|s8)[ \t]+{symbol}\s*\[\s*\]\s*;"
        ));
        if declaration.search(&clean[..part.opening], 0).is_none() {
            continue;
        }
        let read = re(&format!(
            r"\*\s*\(\s*(s32|u32)\s*\*\s*\)\s*\(\s*\(\s*{IDENT}\s*\*\s*2\s*\)\s*\+\s*{symbol}\s*\)\s*\)?\s*!=\s*0[uU]?\b"
        ));
        let edits = finditer(&read, clean, part.opening + 1, part.end)
            .into_iter()
            .map(|hit| {
                let (start, end) = span(&hit, 1);
                (start, end, cs("u16"))
            })
            .collect::<Vec<_>>();
        if edits.len() == 1 {
            children.push((cs(REPAIR_META.module), edit(source, &edits)));
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_halfword_read.variants" => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern char counts[];
s32 test(u16 index) {
    return (*(s32 *)((index * 2) + counts) != 0);
}";
    const ASM: &str = "lui $s4, %hi(counts)
addiu $s4, $s4, %lo(counts)
beqz $v1, .Lskip
sll $v0, $a1, 1
addu $v0, $v0, $s4
lhu $v0, 0x0($v0)";

    #[test]
    fn narrows_a_halfword_read_through_a_hoisted_base() {
        let children = variants(&cs(SOURCE), &cs("test"), &cs(ASM));
        assert_eq!(
            children,
            vec![(
                cs(REPAIR_META.module),
                cs(&SOURCE.replace("s32 *", "u16 *"))
            )]
        );
    }

    #[test]
    fn ignores_a_reassigned_base_and_a_different_index_scale() {
        let changed_base = ASM.replace("beqz", "move $s4, $a0\nbeqz");
        let changed_scale = ASM.replace("$a1, 1", "$a1, 2");
        for asm in [changed_base, changed_scale] {
            assert!(variants(&cs(SOURCE), &cs("test"), &cs(&asm)).is_empty());
        }
    }
}
