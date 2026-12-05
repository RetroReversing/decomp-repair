//! Narrow a subtract-and-compare fed by one volatile unsigned byte.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "volatile_byte_range_cast";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char]) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("/*")
                .and_then(|row| row.split_once("*/"))
                .map_or(line, |(_, instruction)| instruction.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");
    re_m(concat!(
        r"^lbu[ \t]+(?P<value>\$\w+),[ \t]*(?P<offset>-?(?:0x[0-9a-fA-F]+|[0-9]+))\((?P<base>\$\w+)\)\n",
        r"addiu[ \t]+(?P=value),[ \t]*(?P=value),[ \t]*-(?:0x)?1\n",
        r"sltiu[ \t]+(?P=value),[ \t]*(?P=value),[ \t]*(?:0x)?2\n",
        r"bnez[ \t]+(?P=value),[^\n]+\n[^\n]+\n",
        r"lbu[ \t]+\$\w+,[ \t]*(?P=offset)\((?P=base)\)$"
    )).search(&cs(&lines), 0).is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let prefix = re(r"\bif\s*\(\s*(?:\(\s*)*\(\s*(u32)\s*\)\s*\(");
    let suffix = re(r"\s*(?:\)\s*)*<\s*2[uU]?\s*(?:\)\s*)*\|\|");
    let read = re(r"\s*(?:\(\s*)*\*\s*(\()\s*\(\s*volatile\s+u8\s*\*\s*\)\s*");
    let ident = re(r"^[a-zA-Z_]\w*\s*$");
    let subtract = re(r"\s*(?:\)\s*)*-\s*1\s*$");
    let mut casts = Vec::new();
    for hit in prefix.find_all(body) {
        let open = span(&hit, 0).1 - 1;
        let Some(end) = close(body, open, '(', ')') else {
            continue;
        };
        if suffix.match_at(&body[end..], 0).is_none() {
            continue;
        }
        let operand = &body[open + 1..end - 1];
        let Some(load) = read.match_at(operand, 0) else {
            continue;
        };
        let pointer = span(&load, 1).0;
        let Some(pointer_end) = close(operand, pointer, '(', ')') else {
            continue;
        };
        let address_start = span(&load, 0).1;
        if address_start >= pointer_end - 1 {
            continue;
        }
        let address = &operand[address_start..pointer_end - 1];
        let grouped_address = close(address, 0, '(', ')')
            .is_some_and(|end| address[end..].iter().all(|c| c.is_whitespace()));
        if !grouped_address && ident.match_at(address, 0).is_none() {
            continue;
        }
        if subtract.match_at(&operand[pointer_end..], 0).is_none() {
            continue;
        }
        casts.push(span(&hit, 1));
    }
    let [(start, end)] = casts.as_slice() else {
        return vec![];
    };
    if !target_supports(asm) {
        return vec![];
    }
    // For each byte x, (u8)(x - 1) and (u32)(x - 1) are both below
    // two exactly when x is one or two. Preserve the volatile access.
    let offset = part.opening + 1;
    vec![(
        cs(FAMILY),
        edit(source, &[(offset + start, offset + end, cs("u8"))]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "volatile_byte_range_cast.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "int check(void *ptr) {
        if ((((u32) ((*((volatile u8 *) (((char *) ptr) + 0x70))) - 1)) < 2U)
             || (*((u8 *) (((char *) ptr) + 0x70)) == 6)) return 1;
        return 0;
    }";
    const ASM: &str = "lbu $v0, 0x70($v1)
addiu $v0, $v0, -0x1
sltiu $v0, $v0, 0x2
bnez $v0, .Lsuccess
nop
lbu $v1, 0x70($v1)";

    #[test]
    fn narrows_the_comparison_without_touching_either_read() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("check"), &cs(ASM)),
            vec![(cs(FAMILY), cs(&SOURCE.replace("(u32)", "(u8)")))]
        );
    }

    #[test]
    fn needs_the_unsigned_load_and_the_exact_range() {
        for source in [
            SOURCE.replace("volatile u8", "volatile s8"),
            SOURCE.replace("- 1", "- 2"),
            SOURCE.replace(" + 0x70)))", " + 0x70), ptr))"),
            SOURCE.replace("< 2U", "< 256U"),
        ] {
            assert!(variants(&cs(&source), &cs("check"), &cs(ASM)).is_empty());
        }
        let masked = ASM.replace("sltiu", "andi $v0, $v0, 0xff\nsltiu");
        assert!(variants(&cs(SOURCE), &cs("check"), &cs(&masked)).is_empty());
    }
}
