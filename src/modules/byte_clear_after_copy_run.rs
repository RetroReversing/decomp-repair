//! Sink an early byte clear past the copy run whose loads precede it in the target.
//!
//! A word copy is one source statement, even when the target places the clear
//! between its load and its store. Move the clear after the whole copy so the
//! compiler can schedule the store on the far side again. The assembly must
//! show the loads, stores and literal with the same offsets and register flow.
use super::hand_found_support::{instructions, memory};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re};
use super::run_weight_scope::block_statements;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Insn = (Text, Vec<Text>);
const FAMILY: &str = "byte_clear_after_copy_run";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    base: Text,
    kind: Text,
    offset: i128,
}

fn statement(text: &[char]) -> Option<(Field, &[char])> {
    use super::csource::strip;
    let mut text = strip(text);
    while let ['{', inside @ .., '}'] = text {
        text = strip(inside);
    }
    let shape = re(&format!(
        r"^M2C_FIELD\(\s*({IDENT})\s*,\s*([su](?:8|32))\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*([^;{{}}]+);\Z"
    ));
    let hit = shape.match_at(text, 0)?;
    let field = Field {
        base: group(text, &hit, 1).to_vec(),
        kind: group(text, &hit, 2).to_vec(),
        offset: integer(group(text, &hit, 3))?,
    };
    Some((field, strip(group(text, &hit, 4))))
}

fn read(text: &[char]) -> Option<Field> {
    let shape = re(&format!(
        r"^(?:\(\s*s32\s*\)\s*)?M2C_FIELD\(\s*({IDENT})\s*,\s*(u8|s32)\s*\*\s*,\s*({NUMBER})\s*\)\Z"
    ));
    let hit = shape.match_at(text, 0)?;
    Some(Field {
        base: group(text, &hit, 1).to_vec(),
        kind: group(text, &hit, 2).to_vec(),
        offset: integer(group(text, &hit, 3))?,
    })
}

fn mem(insn: &Insn, op: &str, offset: i128) -> Option<(Text, Text)> {
    let [value, address] = insn.1.as_slice() else {
        return None;
    };
    let (found, base) = memory(address).ok()??;
    (insn.0 == cs(op) && offset == found).then(|| (value.clone(), base))
}

fn literal(insn: &Insn, value: i128) -> Option<&[char]> {
    match insn.1.as_slice() {
        [dst, imm] if insn.0 == cs("li") && integer(imm) == Some(value) => Some(dst),
        [dst, zero, imm]
            if insn.0 == cs("addiu") && *zero == cs("$zero") && integer(imm) == Some(value) =>
        {
            Some(dst)
        }
        _ => None,
    }
}

fn follows_offsets(
    run: &[Insn],
    stores: [&Field; 4],
    byte_in: &Field,
    word_in: &Field,
    value: i128,
) -> Option<()> {
    let [load_byte, build, store_imm, store_byte, load_word, clear, store_word] = run else {
        return None;
    };
    let [zero_out, byte_out, imm_out, word_out] = stores;
    let (byte, src) = mem(load_byte, "lbu", byte_in.offset)?;
    let imm = literal(build, value)?;
    let (imm_written, dst) = mem(store_imm, "sw", imm_out.offset)?;
    let (byte_written, byte_dst) = mem(store_byte, "sw", byte_out.offset)?;
    let (word, word_src) = mem(load_word, "lw", word_in.offset)?;
    let (zero, zero_dst) = mem(clear, "sb", zero_out.offset)?;
    let (word_written, word_dst) = mem(store_word, "sw", word_out.offset)?;
    (src == word_src
        && src != dst
        && dst == byte_dst
        && dst == zero_dst
        && dst == word_dst
        && imm == imm_written
        && imm != byte
        && byte == byte_written
        && zero == cs("$zero")
        && zero != word
        && word == word_written
        && byte != dst
        && word != dst
        && imm != dst
        && imm != src
        && byte != src)
        .then_some(())
}

fn usual_field_macro(source: &[char]) -> bool {
    let source: String = source.iter().collect();
    let directives: Vec<_> = source
        .lines()
        .filter(|line| line.trim_start().starts_with('#') && line.contains("M2C_FIELD"))
        .collect();
    let [definition] = directives.as_slice() else {
        return false;
    };
    definition.split_whitespace().collect::<String>()
        == "#defineM2C_FIELD(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    patch(source, name, asm)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect()
}

fn patch(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    if !usual_field_macro(&part.clean) {
        return None;
    }
    let close = part.clean[part.opening..part.end]
        .iter()
        .rposition(|&c| c == '}')?
        + part.opening;
    let stmts = block_statements(&part.clean, part.opening + 1, close);
    let [(first, first_end, _), (second, second_end, _), (third, third_end, _), (fourth, end, _)] =
        stmts.get(stmts.len().checked_sub(4)?..)?
    else {
        return None;
    };
    // Require a complete run at the function tail, even if the statement
    // scanner stops early on a declaration or another unsupported form.
    if !part.clean[*end..close].iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let (clear, zero) = statement(&part.clean[*first..*first_end])?;
    let (byte_out, byte) = statement(&part.clean[*second..*second_end])?;
    let (imm_out, immediate) = statement(&part.clean[*third..*third_end])?;
    let (word_out, word) = statement(&part.clean[*fourth..*end])?;
    let byte_in = read(byte)?;
    let word_in = read(word)?;
    let immediate = integer(immediate)?;
    let stores = [&clear, &byte_out, &imm_out, &word_out];
    if integer(zero) != Some(0)
        || !matches!(clear.kind.as_slice(), ['s' | 'u', '8'])
        || byte_in.kind != cs("u8")
        || word_in.kind != cs("s32")
        || byte_in.base != word_in.base
        || byte_in.base == clear.base
        || stores[1..].iter().enumerate().any(|(i, field)| {
            field.base != clear.base
                || !matches!(field.kind.as_slice(), ['s' | 'u', '3', '2'])
                || field.offset <= clear.offset && clear.offset.abs_diff(field.offset) < 4
                || stores[1..i + 1]
                    .iter()
                    .any(|other| field.offset.abs_diff(other.offset) < 4)
        })
    {
        return None;
    }
    if !instructions(asm)
        .windows(7)
        .any(|run| follows_offsets(run, stores, &byte_in, &word_in, immediate).is_some())
    {
        return None;
    }

    let previous = &source[*first_end..*second];
    if !previous.iter().all(|c| c.is_whitespace()) {
        return None;
    }
    let mut moved = source[*second..*end].to_vec();
    moved.extend_from_slice(previous);
    moved.extend_from_slice(&source[*first..*first_end]);
    Some(edit(source, &[(*first, *end, moved)]))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm] = args else {
        return None;
    };
    (name == "byte_clear_after_copy_run.variants").then(|| {
        list(
            &variants(&text(source), &text(function), &text(asm)),
            |(family, source)| tuple(&[s(family), s(source)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void finish(void *dst, void *src) {
    M2C_FIELD(dst, s8 *, 30) = 0;
    { { M2C_FIELD(dst, s32 *, 32) = (s32) M2C_FIELD(src, u8 *, 5); } }
    M2C_FIELD(dst, s32 *, 36) = 7;
    { M2C_FIELD(dst, s32 *, 40) = M2C_FIELD(src, s32 *, 12); }
}
"#;

    const ASM: &str = r#"
    lbu $v1, 5($s1)
    addiu $v0, $zero, 7
    sw $v0, 36($s0)
    sw $v1, 32($s0)
    lw $v0, 12($s1)
    sb $zero, 30($s0)
    sw $v0, 40($s0)
"#;

    #[test]
    fn sinks_clear_preserving_both_scoped_copies() {
        let children = variants(&cs(SOURCE), &cs("finish"), &cs(ASM));
        let [(_, child)] = children.as_slice() else {
            panic!("expected one repair")
        };
        let child: String = child.iter().collect();
        assert!(
            child.contains(concat!(
                "    { { M2C_FIELD(dst, s32 *, 32) = (s32) M2C_FIELD(src, u8 *, 5); } }\n",
                "    M2C_FIELD(dst, s32 *, 36) = 7;\n",
                "    { M2C_FIELD(dst, s32 *, 40) = M2C_FIELD(src, s32 *, 12); }\n",
                "    M2C_FIELD(dst, s8 *, 30) = 0;\n",
            )),
            "{child}"
        );
        assert_eq!(child.matches("= 0;").count(), 1);
    }

    #[test]
    fn declines_without_matching_load_store_flow() {
        for asm in [
            String::new(),
            ASM.replace("lw $v0, 12($s1)", "lw $v0, 16($s1)"),
            ASM.replace("sw $v0, 40($s0)", "sw $v1, 40($s0)"),
            ASM.replace("sw $v1, 32($s0)", "sw $v1, 32($s2)"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("finish"), &cs(&asm)).is_empty());
        }
    }

    #[test]
    fn declines_overlapping_destinations() {
        let source = SOURCE.replace("30) = 0", "33) = 0");
        let asm = ASM.replace("30($s0)", "33($s0)");
        assert!(variants(&cs(&source), &cs("finish"), &cs(&asm)).is_empty());
    }
}
