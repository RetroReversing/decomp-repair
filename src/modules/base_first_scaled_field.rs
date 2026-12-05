//! Keep the pointer base first in the target's scaled word load.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "base_first_scaled_field";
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

fn target_supports(asm: &[char], producer: &str, consumer: &str, shift: u32, offset: i128) -> bool {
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
            r"^jal[ \t]+{producer}\n[^\n]+\n",
            r"sll[ \t]+\$v0,\s*\$v0,\s*(?P<shift>{n})\n",
            r"addu[ \t]+\$v0,\s*\$s[0-7],\s*\$v0\n",
            r"(?:[^\n:]+\n){{0,2}}lw[ \t]+\$a0,\s*(?P<offset>{n})\(\$v0\)\n",
            r"(?P<tail>jal[ \t]+{consumer}|j[ \t]+(?P<label>\.?{i}))$"
        ),
        producer = producer,
        consumer = consumer,
        n = NUMBER,
        i = IDENT,
    ));
    witness.find_all(&lines).into_iter().any(|hit| {
        let get = |key| group(&lines, &hit, witness.names[key]);
        if integer(get("shift")) != Some(i128::from(shift))
            || integer(get("offset")) != Some(offset)
        {
            return false;
        }
        let label_id = witness.names["label"];
        let Some(_) = hit[2 * label_id] else {
            return true;
        };
        let label: String = escape(get("label")).iter().collect();
        re_m(&format!(r"^{label}:\njal[ \t]+{consumer}$"))
            .search(&lines[span(&hit, 0).1..], 0)
            .is_some()
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let source_shape = re_m(&format!(
        concat!(
            r"^[ \t]*({i})\([^;{{}}\n]+\);[ \t]*\n[ \t]*",
            r"({i})\s*\(\s*M2C_FIELD\s*\(\s*(?P<address>({i})\s*\+\s*({i})\s*\*\s*({n}))",
            r"\s*,\s*s32\s*\*\s*,\s*({n})\s*\)\s*,"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let body = part.body();
    let hits = source_shape.find_all(body);
    let header = &part.clean[..part.opening];
    let macro_field = re_m(
        r"^#define[ \t]+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)[ \t]+\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$",
    );
    if macro_field.find_all(header).len() != 1 {
        return vec![];
    }
    let mut candidates = Vec::new();
    for hit in &hits {
        let get = |i| group(body, hit, i).iter().collect::<String>();
        let (producer, consumer, base, index) = (get(1), get(2), get(4), get(5));
        let Some(scale) = integer(group(body, hit, 6))
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| n.is_power_of_two() && *n > 1)
        else {
            continue;
        };
        let Some(offset) = integer(group(body, hit, 7)).filter(|n| (0..=32767).contains(n)) else {
            continue;
        };
        let prior = &body[..span(hit, 0).0];
        let base_decl = re_m(&format!(r"^[ \t]*void\s*\*\s*{base}\s*;"));
        let index_decl = re_m(&format!(r"^[ \t]*(?:u32|s32)\s+{index}\s*;"));
        let call_macro = re_m(&format!(
            r"^#define[ \t]+{producer}\(({IDENT}),\s*({IDENT})\)[ \t]+\(\s*{index}\s*=\s*{producer}\(\1,\s*\2\)\s*\)[ \t]*$"
        ));
        if base_decl.find_all(prior).len() != 1
            || index_decl.find_all(prior).len() != 1
            || call_macro.find_all(header).len() != 1
            || !target_supports(asm, &producer, &consumer, scale.trailing_zeros(), offset)
        {
            continue;
        }
        let (start, end) = span(hit, source_shape.names["address"]);
        let at = part.opening + 1;
        if body[start..end] == source[at + start..at + end] {
            // Under the O32 address model the two expressions have
            // the same pointer bits. Leave the carrier and field width alone.
            let text = cs(&format!(
                "(void *)((u32){base} - (0U-(u32){index} * {scale}U))"
            ));
            candidates.push((at + start, at + end, text));
        }
    }
    let [_] = candidates.as_slice() else {
        return vec![];
    };
    vec![(cs(FAMILY), edit(source, &candidates))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "base_first_scaled_field.variants" {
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
    const SOURCE: &str =
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
#define find_row(a,b) (pos = find_row(a,b))
void show(void) {
   void *base;
   u32 pos;
   base = data();
   find_row(a,b);
   consume(M2C_FIELD(base + pos * 64, s32 *, 0x50), out);
}";
    const ASM: &str = "jal find_row
move $a0, $v0
sll $v0, $v0, 6
addu $v0, $s0, $v0
lw $a0, 0x50($v0)
j .Ltail
nop
.Ltail:
jal consume";

    #[test]
    fn keeps_the_original_index_type_and_field_load() {
        assert_eq!(
            variants(&cs(SOURCE), &cs("show"), &cs(ASM)),
            vec![(
                cs(FAMILY),
                cs(&SOURCE.replace(
                    "base + pos * 64",
                    "(void *)((u32)base - (0U-(u32)pos * 64U))"
                ))
            ),]
        );
    }

    #[test]
    fn requires_the_same_lookup_call_field_and_consumer() {
        for target in [
            ASM.replace("consume", "other"),
            ASM.replace("0x50", "0x54"),
            ASM.replace("6\naddu", "5\naddu"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("show"), &cs(&target)).is_empty());
        }
        assert!(variants(
            &cs(&SOURCE.replace("pos = find_row", "other = find_row")),
            &cs("show"),
            &cs(ASM)
        )
        .is_empty());
    }
}
