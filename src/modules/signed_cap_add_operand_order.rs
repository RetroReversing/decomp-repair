//! Keep the step as the first MIPS add operand in a signed capped update.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "signed_cap_add_operand_order";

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

fn target_supports(asm: &[char], shift: i128, field: i128, cap: i128) -> bool {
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
    let lines = cs(&lines);
    let witness = re_m(&format!(
        concat!(
            r"^sra[ \t]+(?P<scaled>\$\w+),\s*(?P=scaled),\s*(?P<shift>{n})\n",
            r"addiu[ \t]+(?P<step>\$\w+),\s*(?P=scaled),\s*(?:0x)?1\n",
            r"lw[ \t]+(?P<sum>\$\w+),\s*(?P<field>{n})\((?P<base>\$\w+)\)\n",
            r"addu[ \t]+(?P=sum),\s*(?P=step),\s*(?P=sum)\n",
            r"sw[ \t]+(?P=sum),\s*(?P=field)\((?P=base)\)\n",
            r"lw[ \t]+(?P<cap>\$\w+),\s*(?P<limit>{n})\((?P=base)\)\n",
            r"slt[ \t]+(?P<cmp>\$\w+),\s*(?P=cap),\s*(?P=sum)\n",
            r"bnel[ \t]+(?P=cmp),\s*\$zero,\s*\S+\n",
            r"sw[ \t]+(?P=cap),\s*(?P=field)\((?P=base)\)$"
        ),
        n = NUMBER,
    ));
    witness.find_all(&lines).into_iter().any(|hit| {
        let number = |key| integer(group(&lines, &hit, witness.names[key]));
        (number("shift"), number("field"), number("limit")) == (Some(shift), Some(field), Some(cap))
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let site = re(&format!(
        concat!(
            r"\bs32\s+(?P<step>{i})\s*;\s*",
            r"(?P<scaled>{i})\s*>>=\s*(?P<shift>{n})\s*;\s*",
            r"(?P=step)\s*=\s*(?P=scaled)\s*\+\s*1\s*;\s*",
            r"(?P<value>{i})\s*=\s*(?P<read>\*\(\(s32\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<base>{i})\)\s*\+\s*(?P<field>{n})\)\))\s*;\s*",
            r"(?P<change>(?P=value)\s*\+=\s*(?P=step)\s*;)\s*\}}\s*",
            r"(?P=read)\s*=\s*(?P=value)\s*;\s*",
            r"(?P<cap>{i})\s*=\s*\*\(\(s32\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P=base)\)\s*\+\s*(?P<limit>{n})\)\)\s*;\s*",
            r"if\s*\(\s*(?P=cap)\s*<\s*(?P=value)\s*\)\s*\{{\s*(?P=read)\s*=\s*(?P=cap)\s*;"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let body = part.body();
    let hits = site.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let get = |key| group(body, hit, site.names[key]);
    let Some((shift, field, limit)) = integer(get("shift"))
        .zip(integer(get("field")))
        .zip(integer(get("limit")))
        .map(|((s, f), l)| (s, f, l))
    else {
        return vec![];
    };
    let value: String = get("value").iter().collect();
    let step: String = get("step").iter().collect();
    let (start, end) = span(hit, site.names["change"]);
    let off = part.opening + 1;
    let decl = re_m(&format!(r"^[ \t]*s32[ \t]+{value}[ \t]*;"));
    if value == step
        || field == limit
        || !(1..32).contains(&shift)
        || decl.find_all(&body[..span(hit, 0).0]).len() != 1
        || body[start..end] != source[off + start..off + end]
        || !target_supports(asm, shift, field, limit)
    {
        return vec![];
    }
    // Subtracting the unsigned negation preserves each defined signed
    // sum on MIPS. The final cast restores the type used by the cap.
    let text = cs(&format!(
        "{value} = (s32)((u32){step} - (0U - (u32){value}));"
    ));
    vec![(cs(FAMILY), edit(source, &[(off + start, off + end, text)]))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "signed_cap_add_operand_order.variants" {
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
    const SOURCE: &str = "void advance(void *p, s32 delta) {
    s32 speed;
    s32 limit;
    {
        s32 step;
        delta >>= 12;
        step = delta + 1;
        speed = *((s32 *) (((char *) p) + 16));
        speed += step;
    }
    *((s32 *) (((char *) p) + 16)) = speed;
    limit = *((s32 *) (((char *) p) + 20));
    if (limit < speed) {
        *((s32 *) (((char *) p) + 16)) = limit;
    }
}";

    const ASM: &str = "sra $v0, $v0, 12
addiu $v1, $v0, 1
lw $v0, 0x10($s0)
addu $v0, $v1, $v0
sw $v0, 0x10($s0)
lw $v1, 0x14($s0)
slt $v0, $v1, $v0
bnel $v0, $zero, .Ldone
sw $v1, 0x10($s0)";

    #[test]
    fn puts_the_step_first_without_reordering_the_signed_cap() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("advance"), &cs(ASM)),
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace(
                    "speed += step;",
                    "speed = (s32)((u32)step - (0U - (u32)speed));"
                ))
            ),]
        );
    }

    #[test]
    fn requires_the_matching_signed_cap_and_step_first_target() {
        assert!(variants(
            &cs(SOURCE),
            &cs("advance"),
            &cs(&ASM.replace("addu $v0, $v1, $v0", "addu $v0, $v0, $v1"))
        )
        .is_empty());
        assert!(variants(
            &cs(SOURCE),
            &cs("advance"),
            &cs(&ASM.replace("0x14", "0x18"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace("limit < speed", "limit > speed")),
            &cs("advance"),
            &cs(ASM)
        )
        .is_empty());
    }
}
