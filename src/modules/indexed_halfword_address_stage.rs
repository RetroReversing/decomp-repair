//! Keep the saved base first in an indexed halfword argument after a byte reload.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "indexed_halfword_address_stage";
const INDEX: &str = "scaled_index";
const ADDRESS: &str = "indexed_address";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn negative_offset(value: &[char]) -> Option<i128> {
    let magnitude = integer(value.strip_prefix(&['-'])?)?;
    let offset = magnitude.checked_neg()?;
    (offset < 0 && i16::try_from(offset).is_ok()).then_some(offset)
}

fn target_supports(asm: &[char], consumer: &str, byte_offset: i128, half_offset: i128) -> bool {
    let lines = instructions(asm)
        .into_iter()
        .map(|(op, args)| format!("{op} {}", args.iter().collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    let lines = cs(&lines);
    let shape = re_m(&format!(
        r"^sb \$\w+,\s*(?P<store>-{NUMBER})\((?P<base>\$s[0-7])\)
lbu \$v0,\s*(?P<byte>-{NUMBER})\((?P=base)\)
sll \$v0,\s*\$v0,\s*(?:1|0[xX]1)
addu \$v0,\s*(?P=base),\s*\$v0
lh \$a0,\s*(?P<half>-{NUMBER})\(\$v0\)
jal {consumer}$"
    ));
    shape.find_all(&lines).into_iter().filter(|hit| {
        let offset = |name| negative_offset(group(&lines, hit, shape.names[name]));
        offset("store") == Some(byte_offset)
            && offset("byte") == Some(byte_offset)
            && offset("half") == Some(half_offset)
    }).count() == 1
}

pub fn variants(source: &[char], function: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*M2C_FIELD\((?P<base>{i}),\s*u8\s*\*,\s*(?P<store>-{n})\)\s*=\s*{i};[ \t]*\n",
            r"(?P<stmt>(?P<indent>[ \t]*)(?P<consumer>{i})\(\s*\(s32\)\s*M2C_FIELD\s*\(\s*",
            r"\(\s*(?P=base)\s*\+\s*\(\s*M2C_FIELD\s*\(\s*(?P=base),\s*u8\s*\*,\s*(?P<byte>-{n})\)\s*\*\s*2\s*\)\s*\),",
            r"\s*s16\s*\*,\s*(?P<half>-{n})\)\s*\);)"
        ),
        i = IDENT,
        n = NUMBER,
    ));
    let hits = shape.find_all(body);
    let [hit] = hits.as_slice() else {
        return vec![];
    };
    let field = |name| group(body, hit, shape.names[name]);
    let string = |name| field(name).iter().collect::<String>();
    let base = string("base");
    let consumer = string("consumer");
    let (Some(byte_offset), Some(half_offset)) = (negative_offset(field("byte")), negative_offset(field("half"))) else {
        return vec![];
    };
    if negative_offset(field("store")) != Some(byte_offset)
        || !target_supports(asm, &consumer, byte_offset, half_offset)
    {
        return vec![];
    }
    let (start, _) = span(hit, 0);
    let prefix = body[..start].iter().rev().copied().find(|c| !c.is_whitespace());
    if prefix.is_some_and(|c| !";{}:".contains(c)) {
        return vec![];
    }
    let context = [part.clean.as_slice(), &blank(header)].concat();
    let unsafe_context = re_m(&format!(
        r"\b(?:{INDEX}|{ADDRESS})\b|##|\\\r?\n|^\s*#\s*include\b|^\s*#\s*define\s+(?:{base}|{consumer}|u8|s8|s16|s32)\b"
    ));
    let macro_field = re_m(
        r"^#define[ \t]+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)[ \t]+\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$",
    );
    let defines_field = re_m(r"^\s*#\s*define\s+M2C_FIELD\b");
    if unsafe_context.search(&context, 0).is_some()
        || macro_field.find_all(&context).len() != 1
        || defines_field.find_all(&context).len() != 1
    {
        return vec![];
    }
    let decl_shape = re_m(&format!(r"^(?P<indent>[ \t]*)u8\s*\*\s*{base}\s*;"));
    let decls = decl_shape.find_all(body);
    let [decl] = decls.as_slice() else {
        return vec![];
    };
    let (decl_start, decl_end) = span(decl, 0);
    let offset = part.opening + 1;
    // A hidden pointer write or shadow can invalidate the byte stride proof.
    let alias_or_shadow = re(&format!(
        r"(?&)\s*\b{base}\b|\b{IDENT}[ \t]*\*[ \t]*{base}\b"
    ));
    if decl_end > start
        || block_path(&part, offset + decl_start).len() != 1
        || alias_or_shadow.find_all(body).len() != 1
    {
        return vec![];
    }
    let (stmt_start, stmt_end) = span(hit, shape.names["stmt"]);
    // Leave the original statement's byte reload and halfword displacement intact.
    let indent: String = group(body, decl, decl_shape.names["indent"]).iter().collect();
    let decls = format!("\n{indent}u8 *{ADDRESS};\n{indent}s32 {INDEX};");
    let indent = string("indent");
    let replacement = format!(
        "{indent}{INDEX} = M2C_FIELD({base}, u8 *, {}) * 2;\n{indent}{ADDRESS} = {base} + {INDEX};\n{indent}{consumer}((s32) M2C_FIELD({ADDRESS}, s16 *, {}));",
        string("byte"), string("half"),
    );
    vec![(cs(FAMILY), edit(source, &[
        (offset + decl_end, offset + decl_end, cs(&decls)),
        (offset + stmt_start, offset + stmt_end, cs(&replacement)),
    ]))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header, asm] = args else {
        return None;
    };
    if name != "indexed_halfword_address_stage.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function), &text(header), &text(asm)), |(family, child)| {
        tuple(&[s(family), s(child)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void update(void) {
    u8 *base;
    base = get();
    M2C_FIELD(base, u8 *, -3) = next;
    consume((s32) M2C_FIELD((base + (M2C_FIELD(base, u8 *, -3) * 2)), s16 *, -0x42));
}";
    const ASM: &str = "sb $v0, -0x3($s1)
lbu $v0, -3($s1)
sll $v0, $v0, 1
addu $v0, $s1, $v0
lh $a0, -0x42($v0)
jal consume";

    fn run(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("update"), &[], &cs(asm))
    }

    #[test]
    fn stages_the_single_reload_and_the_base_first_address() {
        let expected = SOURCE.replace("    u8 *base;", "    u8 *base;\n    u8 *indexed_address;\n    s32 scaled_index;").replace(
            "    consume((s32) M2C_FIELD((base + (M2C_FIELD(base, u8 *, -3) * 2)), s16 *, -0x42));",
            "    scaled_index = M2C_FIELD(base, u8 *, -3) * 2;\n    indexed_address = base + scaled_index;\n    consume((s32) M2C_FIELD(indexed_address, s16 *, -0x42));",
        );
        assert_eq!(run(SOURCE, ASM), vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn rejects_wrong_operands_offsets_and_memory_widths() {
        for asm in [ASM.replace("$s1, $v0", "$v0, $s1"), ASM.replace("-0x42", "-0x44"), ASM.replace("lbu", "lb"), ASM.replace("lh $", "lhu $"), ASM.replace("consume", "other")] {
            assert!(run(SOURCE, &asm).is_empty());
        }
        for source in [SOURCE.replace("u8 *base", "u16 *base"), SOURCE.replace(" = next;", " = next;\n    if (other)"), format!("#define scaled_index reserved\n{SOURCE}")] {
            assert!(run(&source, ASM).is_empty());
        }
    }

    #[test]
    fn allows_a_prior_read_through_the_base() {
        let source = SOURCE.replace("base = get();", "base = get(); observe(*base);");
        assert_eq!(run(&source, ASM).len(), 1);
    }

    #[test]
    fn rejects_escaped_bases_and_ambiguous_observations() {
        assert!(run(&SOURCE.replace("base = get();", "base = get(); observe(&base);"), ASM).is_empty());
        assert!(run(&SOURCE.replace("base = get();", "base = get(); { s16 *base = other; }"), ASM).is_empty());
        assert!(run(SOURCE, &format!("{ASM}\n{ASM}")).is_empty());
    }
}
