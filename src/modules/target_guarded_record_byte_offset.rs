//! Match a guarded interior pointer store to a target's unscaled byte addition.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "target_guarded_record_byte_offset";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn s(text: &[char]) -> String {
    text.iter().collect()
}

pub(super) fn standard_field_macro(source: &[char], header: &[char]) -> bool {
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let definitions = re_m(r"^[ \t]*#\s*define\s+M2C_FIELD([^\n]*)").find_all(&context);
    let [definition] = definitions.as_slice() else { return false };
    group(&context, definition, 1).iter().filter(|c| !c.is_whitespace()).collect::<String>()
        == "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
        && re_m(r"^[ \t]*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_none()
}

pub(super) fn plain_alias(context: &[char], name: &str, expected: &str) -> bool {
    let decl = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{name}\s*;"));
    let matches = decl.find_all(context);
    let [hit] = matches.as_slice() else { return false };
    re(&format!(r"^(?:{expected})\Z")).match_at(group(context, hit, 1), 0).is_some()
}

pub(super) fn assembly_lines(asm: &[char]) -> Text {
    instructions(asm).iter().map(|(op, operands)| {
        let text = s(operands);
        let args = text.split("/*").next().unwrap().split_whitespace().collect::<String>();
        format!("{op} {args}")
    }).collect::<Vec<_>>().join("\n").chars().collect()
}

fn offset_number(t: &[char]) -> Option<i128> {
    if let Some(magnitude) = t.strip_prefix(&['-']) {
        return integer(magnitude)?.checked_neg();
    }
    integer(t)
}

fn target_supports(asm: &[char], expected: [i128; 6]) -> bool {
    let ops = assembly_lines(asm);
    let witness = re_m(&format!(concat!(
        r"^addu \$v1,\$zero,\$zero\naddu \$a1,\$a0,\$zero\n",
        r"addiu \$a2,\$zero,(?P<initial>-{num})\nbeqz \$v1,[^\n]+\n",
        r"addu \$v0,\$a0,\$a2\nsw \$v0,(?P<word>{num})\(\$a1\)\n",
        r"sb \$v1,(?P<byte>{num})\(\$a1\)\naddiu \$a1,\$a1,(?P<row>{num})\n",
        r"addiu \$v1,\$v1,(?:0x1|1)\nslti \$v0,\$v1,(?P<count>{num})\n",
        r"bnez \$v0,[^\n]+\naddiu \$a2,\$a2,(?P<step>{num})\n"
    ), num = NUMBER));
    witness.find_all(&ops).iter().any(|hit| {
        ["initial", "word", "byte", "row", "count", "step"].iter().zip(expected).all(|(key, value)| {
            named(&witness, &ops, hit, key).and_then(offset_number) == Some(value)
        })
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !standard_field_macro(source, header) {
        return vec![];
    }
    let sig = re(&format!(r"\bM2C_UNK\s*\*\s*\*\s*{}\s*\(\s*M2C_UNK\s*\*\s*\*\s*({IDENT})\s*\)\s*\{{", s(name)));
    let Some(signature) = sig.search(&part.clean[..part.opening + 1], 0) else { return vec![] };
    let root = s(group(&part.clean, &signature, 1));
    let shape = re(&format!(concat!(
        r"\A\s*M2C_UNK\s*\*\s*\*\s*(?P<row>{id})\s*;\s*",
        r"s32\s+(?P<offset>{id})\s*;\s*s32\s+(?P<count>{id})\s*;\s*",
        r"\*\s*{root}\s*=\s*&{id}\s*;\s*(?P=count)\s*=\s*0\s*;\s*(?P=row)\s*=\s*{root}\s*;\s*",
        r"(?P=offset)\s*=\s*(?P<initial>-{num})\s*;\s*(?P<label>{id}):\s*\{{\s*",
        r"if\s*\(\s*(?P=count)\s*!=\s*0\s*\)\s*\{{\s*",
        r"M2C_FIELD\((?P=row),\s*void\s*\*\s*\*,\s*(?P<word>{num})\)\s*=\s*\(void\s*\*\)\s*\(\s*",
        r"(?P<base>{root})\s*\+\s*(?P=offset)\s*\)\s*;\s*\}}\s*",
        r"M2C_FIELD\((?P=row),\s*s8\s*\*,\s*(?P<byte>{num})\)\s*=\s*(?P=count)\s*;\s*",
        r"(?P=row)\s*\+=\s*(?P<rowstep>{num})\s*;\s*(?P<fence>\{{)?\s*(?P=count)\s*\+=\s*1\s*;\s*(?(fence)\}})\s*",
        r"(?P=offset)\s*\+=\s*(?P<step>{num})\s*;\s*\}}\s*",
        r"if\s*\(\s*(?P=count)\s*<\s*(?P<limit>{num})\s*\)\s*\{{\s*goto\s+(?P=label)\s*;\s*\}}\s*",
        r"return\s+{root}\s*;\s*\}}?\s*\Z"
    ), id = IDENT, num = NUMBER, root = root));
    let body = part.body();
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let get = |key| named(&shape, body, &hit, key).unwrap();
    let Some(expected) = (|| {
        let n = |key| offset_number(get(key));
        Some([n("initial")?, n("word")?, n("byte")?, n("rowstep")?.checked_mul(4)?, n("limit")?, n("step")?])
    })() else { return vec![] };
    let names = [cs(&root), get("row").to_vec(), get("offset").to_vec(), get("count").to_vec()];
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let macro_def = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})\b"));
    if names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
        || macro_def.find_all(&context).iter().any(|m| {
            let word = group(&context, m, 1);
            names.iter().any(|n| n == word) || matches!(s(word).as_str(), "s8" | "s32")
        })
        || !plain_alias(&context, "s8", r"(?:signed\s+)?char")
        || !plain_alias(&context, "s32", r"(?:signed\s+)?int")
        || !target_supports(asm, expected)
    {
        return vec![];
    }
    let (a, _) = span(&hit, shape.names["base"]);
    let at = part.opening + 1 + a;
    vec![(cs(FAMILY), edit(source, &[(at, at, cs("(s8 *)"))]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "target_guarded_record_byte_offset.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "typedef signed char s8;
typedef signed int s32;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
M2C_UNK **f(M2C_UNK **a) {
    M2C_UNK **row;
    s32 offset;
    s32 i;
    *a = &first;
    i = 0;
    row = a;
    offset = -16;
again: {
    if (i != 0) {
        M2C_FIELD(row, void **, 4) = (void *)(a + offset);
    }
    M2C_FIELD(row, s8 *, 18) = i;
    row += 5;
    i += 1;
    offset += 20;
}
    if (i < 10) { goto again; }
    return a;
}
";
    const TARGET: &str = "addu $v1,$zero,$zero
addu $a1,$a0,$zero
addiu $a2,$zero,-0x10
beqz $v1,.Lskip
addu $v0,$a0,$a2
sw $v0,4($a1)
sb $v1,18($a1)
addiu $a1,$a1,20
addiu $v1,$v1,1
slti $v0,$v1,10
bnez $v0,.Lloop
addiu $a2,$a2,20
jr $ra
nop
";

    #[test]
    fn rewrites_only_the_proven_unscaled_sum() {
        let found = variants(&cs(SOURCE), &cs("f"), &[], &cs(TARGET));
        assert_eq!(found.len(), 1);
        assert_eq!(s(&found[0].1), SOURCE.replace("(a + offset)", "((s8 *)a + offset)"));
    }

    #[test]
    fn rejects_wrong_stride_base_destination_or_missing_target() {
        for target in [
            String::new(),
            TARGET.replace("addu $v0,$a0,$a2", "addu $v0,$a0,$t3"),
            TARGET.replace("sw $v0,4", "sw $v0,8"),
            TARGET.replace("addiu $a2,$a2,20", "addiu $a2,$a2,80"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("f"), &[], &cs(&target)).is_empty());
        }
    }
}
