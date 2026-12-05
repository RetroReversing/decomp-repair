//! Recover the zero store before a nested call and retain its base through the later byte store.
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "fenced_byte_store_call";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(
    asm: &[char],
    symbol: &str,
    inner: &str,
    outer: &str,
    following: &str,
    offset: i128,
    argument_offset: i128,
    inner_argument: i128,
    outer_argument: i128,
    byte: i128,
) -> bool {
    let signed = format!(r"-?{NUMBER}");
    let sequence = re_m(&format!(
        r"^sb \$zero,\s*({signed})\((\$s[0-7])\)\njal {inner}\naddiu \$a0,\s*\$zero,\s*({NUMBER})\n(?:addu \$a0,\s*\$v0,\s*\$zero|move \$a0,\s*\$v0)\naddiu \$a1,\s*\2,\s*({signed})\njal {outer}\naddiu \$a2,\s*\$zero,\s*({NUMBER})\naddiu (\$\w+),\s*\$zero,\s*({NUMBER})\njal {following}\nsb \6,\s*({signed})\(\2\)$"
    ));
    let lines = instructions(asm)
        .into_iter()
        .map(|(op, args)| format!("{op} {}", args.iter().collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    let target = cs(&lines);
    let hits = sequence.find_all(&target);
    let [hit] = hits.as_slice() else { return false };
    let number = |index| match group(&target, hit, index) {
        ['-', magnitude @ ..] => integer(magnitude).map(|n| -n),
        unsigned => integer(unsigned),
    };
    if number(1) != Some(offset)
        || number(3) != Some(inner_argument)
        || number(4) != Some(argument_offset)
        || number(5) != Some(outer_argument)
        || number(7) != Some(byte)
        || number(8) != Some(offset)
    {
        return false;
    }
    let register: String = group(&target, hit, 2).iter().collect();
    let prefix = &target[..span(hit, 0).0];
    let setup = re_m(&format!(
        r"^lui \{register},\s*%hi\({symbol}\)\naddiu \{register},\s*\{register},\s*%lo\({symbol}\)$"
    ));
    let Some(address) = setup.search(prefix, 0) else {
        return false;
    };
    // Later calls preserve the saved register. Reject a new explicit definition between address setup and use.
    re_m(&format!(
        r"^(?!s[bhdw]\b|b|j)[a-z][\w.]* \{register}(?:,|$)"
    ))
    .search(&prefix[span(&address, 0).1..], 0)
    .is_none()
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let text = &part.clean;
    // The measured source uses two byte stores to the same offset. Bring the
    // volatile zero store before the nested call, as in the target, and use
    // one late address for the stores and the outer call's pointer argument.
    let shape = re_m(&format!(
        concat!(
            r"^([ \t]+)({i})\(({i})\(({n})\),\s*({i})\s*-\s*({n}),\s*({n})\);[ \t]*\n",
            r"\1\*\(volatile\s+s8\s*\*\)\(\5\s*-\s*({n})\)\s*=\s*0;[ \t]*\n",
            r"\1(?:M2C_FIELD)\(\5,\s*s8\s*\*,\s*-({n})\)\s*=\s*({n});[ \t]*\n",
            r"\1(?:return)\s+({i})\(\)\s*&\s*({n});[ \t]*\n",
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let matches = shape.find_all(part.body());
    let [hit] = matches.as_slice() else {
        return vec![];
    };
    let body = part.body();
    let body_start = part.opening + 1;
    let (start, end) = span(hit, 0);
    let start = body_start + start;
    if block_path(&part, start).len() != 1 || !matches!(strip(&body[end..]), [] | ['}']) {
        return vec![];
    }
    let string = |index| group(body, hit, index).iter().collect::<String>();
    let num = |index| integer(group(body, hit, index));
    let (
        Some(inner_argument),
        Some(argument_offset),
        Some(outer_argument),
        Some(offset),
        Some(byte),
    ) = (num(4), num(6), num(7), num(8), num(10))
    else {
        return vec![];
    };
    if num(9) != Some(offset) || !(1..=127).contains(&byte) {
        return vec![];
    }
    let (indent, outer, inner, symbol, following) =
        (string(1), string(2), string(3), string(5), string(11));
    let mut visible = blank(header);
    visible.push('\n');
    visible.extend_from_slice(&text[..part.opening]);
    if re(&format!(r"\bextern\s+u8\s+{symbol}\s*\[\s*\]\s*;"))
        .search(&visible, 0)
        .is_none()
        || !target_supports(
            asm,
            &symbol,
            &inner,
            &outer,
            &following,
            -offset,
            -argument_offset,
            inner_argument,
            outer_argument,
            byte,
        )
    {
        return vec![];
    }
    visible.extend_from_slice(body);
    let base = (0..)
        .map(|n| {
            if n == 0 {
                "repair_base".into()
            } else {
                format!("repair_base_{n}")
            }
        })
        .find(|name| re(&format!(r"\b{name}\b")).search(&visible, 0).is_none())
        .unwrap();
    // Declare the local before statements, for the original compiler's C dialect.
    let declarations = re(&format!(
        r"\n(?:[ \t]*(?:[su](?:8|16|32)|int)\s+{IDENT};[ \t]*\n)*"
    ));
    let Some(head) = declarations.match_at(body, 0) else {
        return vec![];
    };
    let declaration_at = body_start + span(&head, 0).1;
    let inner_value = string(4);
    let pointer_displacement = string(6);
    let outer_value = string(7);
    let store_displacement = string(8);
    let store_value = string(10);
    let return_mask = string(12);
    let replacement = format!(
        "{indent}do {{ {base} = {symbol}; }} while (0);\n{indent}*(volatile s8 *)({base} - {store_displacement}) = 0;\n{indent}{outer}({inner}({inner_value}), {base} - {pointer_displacement}, {outer_value});\n{indent}M2C_FIELD({base}, s8 *, -{store_displacement}) = {store_value};\n{indent}return {following}() & {return_mask};\n"
    );
    let result = edit(
        source,
        &[
            (
                declaration_at,
                declaration_at,
                cs(&format!("{indent}u8 *{base};\n")),
            ),
            (start, body_start + end, cs(&replacement)),
        ],
    );
    vec![(cs(FAMILY), result)]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm, header] = args else {
        return None;
    };
    if name != "fenced_byte_store_call.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern u8 marker[];
int choose(void) {
    s16 state;

    state = query(marker - 20);
    stage(lookup(4), marker - 20, 1);
    *(volatile s8 *)(marker - 2) = 0;
    M2C_FIELD(marker, s8 *, -2) = 1;
    return finish() & 0xff;
}";
    const ASM: &str = "lui $s1, %hi(marker)
addiu $s1, $s1, %lo(marker)
jal query
nop
sb $zero, -0x2($s1)
jal lookup
addiu $a0, $zero, 4
addu $a0, $v0, $zero
addiu $a1, $s1, -20
jal stage
addiu $a2, $zero, 1
addiu $v0, $zero, 1
jal finish
sb $v0, -2($s1)";

    #[test]
    fn restores_store_timing_and_one_base_for_all_three_uses() {
        let found = variants(&cs(SOURCE), &cs("choose"), &cs(ASM), &[]);
        assert_eq!(found.len(), 1);
        let result: String = found[0].1.iter().collect();
        assert_eq!(
            result,
            "extern u8 marker[];
int choose(void) {
    s16 state;
    u8 *repair_base;

    state = query(marker - 20);
    do { repair_base = marker; } while (0);
    *(volatile s8 *)(repair_base - 2) = 0;
    stage(lookup(4), repair_base - 20, 1);
    M2C_FIELD(repair_base, s8 *, -2) = 1;
    return finish() & 0xff;
}"
        );
    }

    #[test]
    fn requires_the_target_to_use_the_same_base_and_store_slot() {
        for bad in [
            ASM.replace("addiu $a1, $s1", "addiu $a1, $s2"),
            ASM.replace("sb $v0, -2", "sb $v0, -3"),
            ASM.replace("jal finish\nsb", "jal finish\nnop\nsb"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("choose"), &cs(&bad), &[]).is_empty());
        }
    }
}
