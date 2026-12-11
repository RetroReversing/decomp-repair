//! Hoist byte table bases used in call arguments, then add the unsigned
//! index before the base. MIPS GCC can rematerialize the base in the target's
//! scratch register and keep the two ADDU operands in the target's order.
use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{group, re, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "matrix_call_relocated_base",
    families: &["matrix_call_relocated_base"],
    needs: &["source", "name", "asm"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CallAddress {
    callee: String,
    argument: usize,
    symbol: String,
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn addresses(asm: &[char]) -> BTreeSet<CallAddress> {
    let insns = super::target_call_arity_repairs::instructions(asm);
    let high = re(&format!(r"^(\$t[0-9]),\s*%hi\(({IDENT})\)$"));
    let low = re(&format!(r"^(\$t[0-9]),\s*\1,\s*%lo\(({IDENT})\)$"));
    let add = re(r"^\$a([0-3]),\s*(\$\w+),\s*(\$t[0-9])$");
    let call = re(&format!(r"^{IDENT}$"));
    let mut result = BTreeSet::new();
    for (index, group3) in insns.windows(3).enumerate() {
        let [(op1, a), (op2, b), (op3, c)] = group3 else {
            unreachable!();
        };
        if (op1.as_str(), op2.as_str(), op3.as_str()) != ("lui", "addiu", "addu") {
            continue;
        }
        let (Some(hi), Some(lo), Some(sum)) =
            (high.match_at(a, 0), low.match_at(b, 0), add.match_at(c, 0))
        else {
            continue;
        };
        let scratch = group(a, &hi, 1);
        let symbol = group(a, &hi, 2);
        if scratch != group(b, &lo, 1)
            || symbol != group(b, &lo, 2)
            || scratch != group(c, &sum, 3)
            || scratch == group(c, &sum, 2)
        {
            continue;
        }
        let argument = (group(c, &sum, 1)[0] as u8 - b'0') as usize;
        let arg_register = cs(&format!("$a{argument}"));
        for (op, args) in insns.iter().skip(index + 3).take(5) {
            if op == "jal" && call.match_at(args, 0).is_some() {
                result.insert(CallAddress {
                    callee: text(args),
                    argument,
                    symbol: text(symbol),
                });
                break;
            }
            if op.starts_with('b')
                || op.starts_with('j')
                || args.split(|&ch| ch == ',').next() == Some(arg_register.as_slice())
            {
                break;
            }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut addresses_by_symbol: BTreeMap<String, Vec<(usize, usize, String)>> = BTreeMap::new();
    for CallAddress {
        callee,
        argument,
        symbol,
    } in addresses(asm)
    {
        let byte_sum = re(&format!(
            r"^\s*\(\s*(?:u8|s8|char)\s*\*\s*\)\s*&{symbol}\s*\+\s*({IDENT})\s*$"
        ));
        for (open_end, call_end) in calls(&part, &cs(&callee)) {
            let args = &clean[open_end..call_end];
            let Some(&(start, end)) = split_args(args).get(argument) else {
                continue;
            };
            if let Some(sum) = byte_sum.match_at(&args[start..end], 0) {
                let offset = text(group(&args[start..end], &sum, 1));
                let argument = &args[start..end];
                let leading = argument.iter().take_while(|c| c.is_whitespace()).count();
                let trailing = argument
                    .iter()
                    .rev()
                    .take_while(|c| c.is_whitespace())
                    .count();
                addresses_by_symbol
                    .entry(symbol.clone())
                    .or_default()
                    .push((
                        open_end + start + leading,
                        open_end + end - trailing,
                        offset,
                    ));
            }
        }
    }
    if addresses_by_symbol.is_empty() || addresses_by_symbol.len() > 6 {
        return vec![];
    }

    let mut declarations = String::new();
    let mut edits: Vec<Edit> = Vec::new();
    for (i, (symbol, sites)) in addresses_by_symbol.into_iter().enumerate() {
        let local = format!("callTableBase{i}");
        if re(&format!(r"\b{local}\b")).search(clean, 0).is_some() {
            return vec![];
        }
        declarations.push_str(&format!("\n    const u8 *{local} = (u8 *)&{symbol};"));
        for (start, end, index) in sites {
            edits.push((
                start,
                end,
                cs(&format!("(void *)((u32){index} + (u32){local})")),
            ));
        }
    }
    edits.push((part.opening + 1, part.opening + 1, cs(&declarations)));
    vec![(cs(REPAIR_META.module), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matrix_call_relocated_base.variants" => {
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

    const SOURCE: &str = "extern u8 axes;
extern u8 products;
void f(s32 offset, void *dest) {
    init((u8 *)&axes + offset, dest);
    multiply(dest, (u8 *)&products + offset, dest);
}";
    const ASM: &str = "lui $t0, %hi(axes)
addiu $t0, $t0, %lo(axes)
addu $a0, $s0, $t0
jal init
move $a1, $s5
lui $t0, %hi(products)
addiu $t0, $t0, %lo(products)
addu $a1, $s0, $t0
jal multiply
move $a2, $s5";

    #[test]
    fn rewrites_both_calls_with_unsigned_offset_first_addresses() {
        let variants = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        assert_eq!(variants.len(), 1);
        let child = text(&variants[0].1);
        assert!(child.contains("const u8 *callTableBase0 = (u8 *)&axes;"));
        assert!(child.contains("init((void *)((u32)offset + (u32)callTableBase0), dest);"));
        assert!(
            child.contains("multiply(dest, (void *)((u32)offset + (u32)callTableBase1), dest);")
        );
    }

    #[test]
    fn ignores_a_relocated_base_in_the_other_operand() {
        let asm = ASM.replace("$a0, $s0, $t0", "$a0, $t0, $s0");
        let children = variants(&cs(SOURCE), &cs("f"), &cs(&asm));
        assert_eq!(children.len(), 1);
        assert!(text(&children[0].1).contains("init((u8 *)&axes + offset, dest);"));
    }
}
