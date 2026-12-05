//! Keep the shifted intermediate and its normalized copy in separate source roles for two branches.
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{address_taken, edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "normalized_shift_copy_at_branch";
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

fn target_supports(asm: &[char], shift: i128, first_bias: i128, second_bias: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            if line.starts_with("/*") {
                line.split_once("*/").map_or(line, |(_, body)| body.trim())
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    // The delay slot copies the shifted word. The first arm adds its bias to
    // the shift destination, while the other arm adds to the copied register.
    let shape = re_m(&format!(
        concat!(
            r"^sll[ \t]+(?P<raw>\$\w+),\s*(?P<copy>\$\w+),\s*(?P<shift>{n})\n",
            r"(?:[^\n]+\n){{0,10}}beqz[ \t]+\$\w+,\s*(?P<arm>\.?{id})\n",
            r"addu[ \t]+(?P=copy),\s*(?P=raw),\s*\$zero\n",
            r"addiu[ \t]+(?P<sum>\$\w+),\s*(?P=raw),\s*(?P<first>{n})\n",
            r"j[ \t]+\.?{id}\n",
            r"addu[ \t]+(?P=copy),\s*\$\w+,\s*(?P=sum)\n(?P=arm):\n",
            r"(?:[^\n:]+\n){{0,10}}bnez[ \t]+\$\w+,\s*\.?{id}\n",
            r"addiu[ \t]+(?P=sum),\s*(?P=copy),\s*(?P<second>{n})$",
        ),
        id = IDENT,
        n = NUMBER,
    ));
    shape.find_all(&lines).iter().any(|hit| {
        let field = |name: &str| group(&lines, hit, shape.names[name]);
        field("raw") != field("copy")
            && integer(field("shift")) == Some(shift)
            && integer(field("first")) == Some(first_bias)
            && integer(field("second")) == Some(second_bias)
    })
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*(?P<raw>{id})\s*=\s*(?P<value>{id})\s*<<\s*(?P<shift>{n});[ \t]*\n",
            r"[ \t]*(?P<byte>{id})\s*=\s*(?P<load>\*\(u8\s*\*\)\(\s*{id}\s*\+\s*(?P<index>{id})\s*\));[ \t]*\n",
            r"[ \t]*(?P=value)\s*=\s*(?P<copy>(?P=raw));[ \t]*\n",
            r"[ \t]*if\s*\(\(u32\)\((?P=byte)\s*-\s*{n}\)\s*<\s*{n}\)\s*\{{\s*",
            r"\{{\s*s32\s+(?P<add>{id})\s*=\s*(?P=raw)\s*\+\s*(?P<first>{n});\s*",
            r"(?P=value)\s*=\s*(?P=byte)\s*\+\s*(?P=add);\s*\}}\s*goto\s+(?P<label>{id});\s*\}}[ \t]*\n",
            r"(?P<duplicate>[ \t]*(?P=value)\s*=\s*(?P=raw);[ \t]*)\n",
            r"[ \t]*if\s*\(\(u32\)\((?P=load)\s*-\s*{n}\)\s*>=\s*{n}\)\s*return\s+0;\s*",
            r"(?P<tmp>{id})\s*=\s*(?P=value)\s*\+\s*(?P<second>{n});\s*",
            r"(?P=value)\s*=\s*(?P=load)\s*\+\s*(?P=tmp);\s*",
            r"(?P=label)\s*:\s*\+\+\s*(?P=index)\s*;",
        ),
        id = IDENT,
        n = NUMBER,
    ));
    let regions = shape.find_all(body);
    let [hit] = regions.as_slice() else {
        return vec![];
    };
    let field = |key: &str| group(body, hit, shape.names[key]);
    let range = |key: &str| span(hit, shape.names[key]);
    let (Some(shift), Some(first), Some(second)) = (
        integer(field("shift")),
        integer(field("first")),
        integer(field("second")),
    ) else {
        return vec![];
    };
    if !(1..=31).contains(&shift) {
        return vec![];
    }
    let string = |key: &str| field(key).iter().collect::<String>();
    let (raw, value, label) = (string("raw"), string("value"), string("label"));
    if raw == value || address_taken(body, field("value")) || address_taken(body, field("raw")) {
        return vec![];
    }
    let declaration = re_m(&format!(r"^[ \t]*s32\s+{value}\s*,\s*{raw}\s*;"));
    let prefix = &body[..span(hit, 0).0];
    let declarations = declaration.find_all(prefix);
    let [decl] = declarations.as_slice() else {
        return vec![];
    };
    let at = part.opening + 1;
    let shadow = re(&format!(
        r"\b{IDENT}[ \t]+\**[ \t]*(?:{value}|{raw})\s*(?=[;=,\[])"
    ));
    if shadow.search(&prefix[span(decl, 0).1..], 0).is_some()
        || !block_path(&part, at + span(hit, 0).0)
            .starts_with(&block_path(&part, at + span(decl, 0).0))
        || re(&format!(r"\b{label}\b")).find_all(body).len() != 2
        || !target_supports(asm, shift, first, second)
    {
        return vec![];
    }
    // The unsigned right shift followed by a left shift preserves a value
    // whose low shift bits are already zero. The successful first arm jumps over the
    // later redundant copy; on the other path there is no write between them.
    let a = part.opening + 1;
    let (copy_start, copy_end) = range("copy");
    let (duplicate_start, duplicate_end) = range("duplicate");
    let shift = string("shift");
    let changes = [
        (
            a + copy_start,
            a + copy_end,
            cs(&format!("((u32){raw} >> {shift}) << {shift}")),
        ),
        (a + duplicate_start, a + duplicate_end, vec![]),
    ];
    vec![(cs(FAMILY), edit(source, &changes))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    if name != "normalized_shift_copy_at_branch.variants" {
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

    const SOURCE: &str = "s32 read_pair(s32 bytes) {
 s32 val, shifted;
 s8 i;
 val = 0;
 i = 0;
 do {
 u8 c;
 s32 tmp;
 shifted = val << 4;
 c = *(u8 *)(bytes + i);
 val = shifted;
 if ((u32)(c - 20) < 10U) {
     {s32 off = shifted + 3; val = c + off;}
     goto next;
 }
 val = shifted;
 if ((u32)(*(u8 *)(bytes + i) - 48) >= 6U) return 0;
 tmp = val + 5;
 val = *(u8 *)(bytes + i) + tmp;
 next:
 ++i;
 } while ((u8)i < 2);
 return (u8)val;
}";
    const ASM: &str = "sll $a3, $v1, 4
.Lhead:
lbu $a1, 0($v0)
beqz $v0, .Lsecond
addu $v1, $a3, $zero
addiu $v0, $a3, 3
j .Lstep
addu $v1, $a1, $v0
.Lsecond:
lbu $v0, 0($v0)
bnez $v0, .Lgood
addiu $v0, $v1, 5";

    #[test]
    fn normalizes_the_first_copy_and_removes_the_redundant_one() {
        let result = variants(&cs(SOURCE), &cs("read_pair"), &cs(ASM));
        assert_eq!(result.len(), 1);
        let expected = SOURCE
            .replacen("val = shifted;", "val = ((u32)shifted >> 4) << 4;", 1)
            .replace(" val = shifted;\n", "\n");
        assert_eq!(result[0].1, cs(&expected));
    }

    #[test]
    fn requires_distinct_target_operands_and_no_entry_inside_the_region() {
        assert!(variants(
            &cs(SOURCE),
            &cs("read_pair"),
            &cs(&ASM.replace("addiu $v0, $v1, 5", "addiu $v0, $a3, 5"))
        )
        .is_empty());
        assert!(variants(
            &cs(&SOURCE.replace(" val = 0;", " goto next;\n val = 0;")),
            &cs("read_pair"),
            &cs(ASM)
        )
        .is_empty());
    }
}
