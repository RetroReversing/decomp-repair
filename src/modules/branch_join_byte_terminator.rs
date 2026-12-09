//! Restore a byte write and its terminator at the join of a conditional padding loop.
//!
//! The target's skip branch lands directly on the byte write; the next two
//! instructions recompute the same indexed address and clear the adjacent byte.
//! That makes the terminator unconditional across the padding decision. Spelling
//! the byte write in both source arms can preserve the skip-branch delay slot.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "branch_join_byte_terminator";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char], callee: &str, byte: i128, zero: i128) -> bool {
    let assembly: String = asm.iter().collect();
    let lines = assembly
        .lines()
        .map(|line| {
            let line = line.trim();
            match line
                .strip_prefix("/*")
                .and_then(|line| line.split_once("*/"))
            {
                Some((_, instruction)) => instruction.trim(),
                None => line,
            }
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let shape = re_m(&format!(
        concat!(
            r"^jal[ \t]+{callee}\n",
            r"(?:addu[ \t]+\$a0,\s*(?P<buffer>\$\w+),\s*\$zero|move[ \t]+\$a0,\s*(?P<movebuf>\$\w+))\n",
            r"slt[ \t]+(?P<cmp>\$\w+),\s*\$v0,\s*(?P<index>\$\w+)\n",
            r"beqz[ \t]+(?P=cmp),\s*(?P<join>\.?{id})\n",
            r"addu[ \t]+(?P<dest>\$\w+),\s*(?P<base>\$\w+),\s*(?P=index)\n",
            r"jal[ \t]+{callee}\n",
            r"(?:addu[ \t]+\$a0,\s*(?:(?P=buffer)|(?P=movebuf)),\s*\$zero|move[ \t]+\$a0,\s*(?:(?P=buffer)|(?P=movebuf)))\n",
            r"(?:[^\n]+\n){{0,16}}",
            r"\.?{id}:\n",
            r"addu[ \t]+(?P=dest),\s*(?P=base),\s*(?P=index)\n",
            r"(?P=join):\n",
            r"sb[ \t]+(?!\$zero[, \t])\$\w+,\s*(?P<byte>{n})\((?P=dest)\)\n",
            r"addu[ \t]+(?P<end>\$\w+),\s*(?P=index),\s*(?P=base)\n",
            r"sb[ \t]+\$zero,\s*(?P<zero>{n})\((?P=end)\)(?:\n|$)",
        ),
        callee = callee,
        id = IDENT,
        n = NUMBER,
    ));
    let lines = cs(&lines);
    let hits = shape.find_all(&lines);
    let [hit] = hits.as_slice() else {
        return false;
    };
    let value = |key: &str| integer(group(&lines, hit, shape.names[key]));
    value("byte") == Some(byte) && value("zero") == Some(zero)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^(?P<outer>[ \t]*)if\s*\(\s*(?P<callee>{id})\(\s*(?P<buffer>{id})\s*\)\s*<\s*(?P<index>{id})\s*\)\s*\{{\s*",
            r"(?P<cursor>{id})\s*=\s*(?P=callee)\(\s*(?P=buffer)\s*\);\s*",
            r"if\s*\(\s*(?P=cursor)\s*<\s*(?P=index)\s*\)\s*\{{[^{{}};]*;\s*do\s*\{{[^{{}}]*\}}\s*",
            r"while\s*\(\s*(?P=cursor)\s*<\s*(?P=index)\s*\)\s*;\s*\}}[ \t]*\n",
            r"(?P<clear_line>[ \t]*(?P<clear>\(\*\(s8\s*\*\)\(\(s8\s*\*\)\(\s*(?P=index)\s*\+\s*(?P<base>{id})\s*\)\s*\+\s*(?P<zero>{n})\s*\)\)\s*=\s*0;)[ \t]*\n)",
            r"[ \t]*\}}[ \t]*\n",
            r"(?P=outer)(?P<write>\(\*\(s8\s*\*\)\(\(s8\s*\*\)\(\s*(?P=base)\s*\+\s*(?P=index)\s*\)\s*\+\s*(?P<byte>{n})\s*\)\)\s*=\s*{id};)",
        ),
        id = IDENT,
        n = NUMBER,
    ));
    let hits = shape.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let field = |key: &str| group(body, hit, shape.names[key]);
    let (Some(byte), Some(zero)) = (integer(field("byte")), integer(field("zero"))) else {
        return vec![];
    };
    if byte.checked_add(1) != Some(zero) {
        return vec![];
    }
    let callee: String = field("callee").iter().collect();
    if !target_supports(asm, &callee, byte, zero) {
        return vec![];
    }

    let start = part.opening + 1;
    let captured = |key: &str| {
        let (lo, hi) = span(hit, shape.names[key]);
        source[start + lo..start + hi].iter().collect::<String>()
    };
    let outer = captured("outer");
    let inner = captured("clear_line");
    let inner = &inner[..inner.len() - inner.trim_start().len()];
    let write = captured("write");
    let clear = captured("clear");
    let replacement = format!(
        "{inner}{write}\n{outer}}}\n{outer}else\n{outer}{{\n{inner}{write}\n{outer}}}\n{outer}{clear}"
    );
    let (lo, _) = span(hit, shape.names["clear_line"]);
    let (_, hi) = span(hit, shape.names["write"]);
    vec![(
        cs(FAMILY),
        edit(source, &[(start + lo, start + hi, cs(&replacement))]),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    (name == "branch_join_byte_terminator.variants").then(|| {
        list(
            &variants(&text(source), &text(function), &text(asm)),
            |(family, source)| tuple(&[s(family), s(source)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"void put(void *base, s8 value, int index, void *buffer) {
    int cursor;
    int pad;
    if (length(buffer) < index) {
        cursor = length(buffer);
        if (cursor < index) {
            pad = 32;
            do {
                (*(s8 *)((s8 *)(base + cursor) + 4)) = pad;
                cursor += 1;
            } while (cursor < index);
        }
        (*(s8 *)((s8 *)(index + base) + 5)) = 0;
    }
    (*(s8 *)((s8 *)(base + index) + 4)) = value;
}
"#;

    const ASM: &str = r#"
    jal length
    addu $a0, $s4, $zero
    slt $v0, $v0, $s2
    beqz $v0, .Ljoin
    addu $v0, $s1, $s2
    jal length
    addu $a0, $s4, $zero
    addu $v1, $v0, $zero
    slt $v0, $v1, $s2
    beqz $v0, .Lwrite
    li $a0, 0x20
.Lpad:
    addu $v0, $s1, $v1
    sb $a0, 0x4($v0)
    addiu $v1, $v1, 1
    bne $v1, $s2, .Lpad
    nop
.Lwrite:
    addu $v0, $s1, $s2
.Ljoin:
    sb $s3, 0x4($v0)
    addu $v0, $s2, $s1
    sb $zero, 0x5($v0)
"#;

    #[test]
    fn restores_both_join_stores() {
        let children = variants(&cs(SOURCE), &cs("put"), &cs(ASM));
        let [(family, child)] = children.as_slice() else {
            panic!("expected one repair");
        };
        assert_eq!(*family, cs(FAMILY));
        let child: String = child.iter().collect();
        assert!(
            child.contains(concat!(
                "        (*(s8 *)((s8 *)(base + index) + 4)) = value;\n",
                "    }\n    else\n    {\n",
                "        (*(s8 *)((s8 *)(base + index) + 4)) = value;\n",
                "    }\n",
                "    (*(s8 *)((s8 *)(index + base) + 5)) = 0;"
            )),
            "{child}"
        );
        assert_eq!(child.matches("= 0;").count(), 1);
    }

    #[test]
    fn declines_if_assembly_cannot_prove_the_join_store() {
        for asm in [
            String::new(),
            ASM.replace("beqz $v0, .Ljoin", "beqz $v0, .Ldone"),
            ASM.replace("0x5($v0)", "0x6($v0)"),
            ASM.replace("addu $v0, $s2, $s1", "addu $v0, $s3, $s1"),
            ASM.replace("sb $zero, 0x5($v0)", "jr $ra\n    sb $zero, 0x5($v0)"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("put"), &cs(&asm)).is_empty());
        }
    }
}
