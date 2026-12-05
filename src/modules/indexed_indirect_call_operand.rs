//! Keep a pure callback-table displacement inside the indexed symbolic load.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "indexed_indirect_call_operand";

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

fn ungroup(mut expression: &[char]) -> &[char] {
    expression = strip(expression);
    while expression.first() == Some(&'(')
        && close(expression, 0, '(', ')') == Some(expression.len())
    {
        expression = strip(&expression[1..expression.len() - 1]);
    }
    expression
}

fn target_supports(asm: &[char], symbol: &[char]) -> bool {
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
    let symbol: String = escape(symbol).iter().collect();
    re_m(&format!(
        concat!(
            "^andi[ \\t]+(?P<mask>\\$\\w+),[ \\t]*\\$\\w+,[ \\t]*(?:0x7[fF]|127)\\n",
            "andi[ \\t]+(?P<byte>\\$\\w+),[ \\t]*(?P=mask),[ \\t]*(?:0x[fF][fF]|255)\\n",
            "addu[ \\t]+(?P<copy>\\$\\w+),[ \\t]*(?P=byte),[ \\t]*\\$zero\\n",
            "sll[ \\t]+(?P<scaled>\\$\\w+),[ \\t]*(?P=copy),[ \\t]*(?:0x)?2\\n",
            "(?:[^\\n]+\\n){{0,2}}",
            "lui[ \\t]+\\$at,[ \\t]*%hi\\({symbol}\\)\\n",
            "addu[ \\t]+\\$at,[ \\t]*\\$at,[ \\t]*(?P=scaled)\\n",
            "lw[ \\t]+(?P<callback>\\$\\w+),[ \\t]*%lo\\({symbol}\\)\\(\\$at\\)\\n",
            "(?:[^\\n]+\\n){{0,2}}jalr[ \\t]+(?P=callback)$"
        ),
        symbol = symbol,
    ))
    .search(&cs(&lines), 0)
    .is_some()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let pointer_cast = re(&format!(
        r"\*\s*\(\s*{IDENT}\s*\*?\s*\(\s*\*\s*\*\s*\)\s*\([^(){{}};]*\)\s*\)\s*(\()\s*\(\s*u32\s*\)\s*({IDENT})\s*\+\s*"
    ));
    let scale = re(r"\*\s*4[uU]\s*$");
    let byte = re(&format!(
        r"^\(\s*u8\s*\)\s*\(\s*{IDENT}\s*&\s*(?:0[xX]7[fF]|127)\s*\)$"
    ));
    let call = re(r"\s*\)\s*\(");
    let candidates: Vec<_> = pointer_cast
        .find_all(body)
        .into_iter()
        .filter_map(|hit| {
            let start = span(&hit, 0).1;
            let end = close(body, span(&hit, 1).0, '(', ')')? - 1;
            call.match_at(&body[end + 1..], 0)?;
            let offset = ungroup(&body[start..end]);
            let times = scale.search(offset, 0)?;
            byte.match_at(ungroup(&offset[..span(&times, 0).0]), 0)?;
            let symbol = group(body, &hit, 2);
            target_supports(asm, symbol).then_some((start, end))
        })
        .collect();
    let [(start, end)] = candidates.as_slice() else {
        return vec![];
    };
    let base = part.opening + 1;
    let expression: String = ungroup(&source[base + start..base + end]).iter().collect();
    vec![(
        cs(FAMILY),
        edit(
            source,
            &[(
                base + start,
                base + end,
                cs(&format!("(({{ {expression}; }}))")),
            )],
        ),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "indexed_indirect_call_operand.variants" {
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

    const SOURCE: &str = "u8 *read_event(State *state, u8 *p, u8 byte) {
        return (*(u8 *(**)(State *,u8 *))((u32)event_table + ((u8)(byte & 0x7f) * 4U)))(state,p+1);
    }";
    const ASM: &str = "andi $v1, $v0, 0x7f
andi $v0, $v1, 0xff
addu $v1, $v0, $zero
sll $v0, $v1, 2
lw $a0, 0x10($fp)
addiu $v1, $a0, 1
lui $at, %hi(event_table)
addu $at, $at, $v0
lw $v0, %lo(event_table)($at)
move $a1, $v1
jalr $v0";

    #[test]
    fn wraps_only_the_pure_scaled_operand() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("read_event"), &cs(ASM)),
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace(
                    "((u8)(byte & 0x7f) * 4U)",
                    "(({ (u8)(byte & 0x7f) * 4U; }))"
                ))
            ),]
        );
    }

    #[test]
    fn requires_the_same_indexed_symbol_and_an_unchanged_byte_expression() {
        assert!(variants(
            &cs(&SOURCE.replace("((u8)(byte & 0x7f) * 4U)", "x")),
            &cs("read_event"),
            &cs(ASM)
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("read_event"),
            &cs(&ASM.replace("event_table", "other_table"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("byte &", "byte++ &")),
            &cs("read_event"),
            &cs(ASM)
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("read_event"),
            &cs(&ASM.replace("jalr $v0", "jalr $v1"))
        )
        .is_empty());
    }
}
