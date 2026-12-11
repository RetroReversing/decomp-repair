//! Give an already signed link guard its own local allocation quantity when
//! the target shifts the raw word in place and keeps a separate body copy.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, rstrip, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "signed_shift_guard_scope";
const VALUE: &str = "signed_guard_value";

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

fn target_supports(asm: &[char], sentinel: i128) -> bool {
    let listing = instructions(asm)
        .into_iter()
        .map(|(op, args)| format!("{} {}", op, args.iter().collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n");
    let listing = cs(&listing);
    let shape = re_m(&format!(
        r"^sll (?P<raw>\$\w+),\s*\$\w+,\s*(?:16|0[xX]10)
(?:move (?P<move>\$\w+),\s*(?P=raw)|addu (?P<addu>\$\w+),\s*(?P=raw),\s*\$zero)
sra (?P=raw),\s*(?P=raw),\s*(?:16|0[xX]10)
addiu (?P<test>\$\w+),\s*\$zero,\s*(?P<sentinel>-{NUMBER})
beq (?P=raw),\s*(?P=test),[^\n]+$"
    ));
    shape
        .find_all(&listing)
        .iter()
        .filter(|hit| {
            let field = |n| group(&listing, hit, shape.names[n]);
            let raw = field("raw");
            let test = field("test");
            let copy = if hit[2 * shape.names["move"]].is_some() {
                field("move")
            } else {
                field("addu")
            };
            let zero = cs("$zero");
            raw != copy
                && raw != test
                && copy != test
                && ![raw, copy, test].contains(&zero.as_slice())
                && integer(&field("sentinel")[1..]) == Some(-sentinel)
        })
        .count()
        == 1
}

pub fn variants(source: &[char], function: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let body = part.body();
    let pattern = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<raw>{IDENT})\s*=\s*\(s32\)\(\(u32\)(?P<word>{IDENT})\s*<<\s*(?:16|0[xX]10)\);[ \t]*\n[ \t]*do\s*\{{\s*(?P<copy>{IDENT})\s*=\s*(?P=raw);\s*\}}\s*while\s*\(0\);[ \t]*\n(?P<guard>[ \t]*if\s*\(\s*\(\s*(?P=raw)\s*>>\s*(?:16|0[xX]10)\s*\)\s*!=\s*(?P<sentinel>-[1-9][0-9]*)\s*\)\s*\{{)"
    ));
    let matches = pattern.find_all(body);
    let [hit] = matches.as_slice() else {
        return vec![];
    };
    let field = |name| group(body, hit, pattern.names[name]);
    let string = |name| field(name).iter().collect::<String>();
    let (raw, copy, word) = (field("raw"), field("copy"), field("word"));
    let Some(sentinel) = integer(field("sentinel")) else {
        return vec![];
    };
    let (start, end) = span(hit, 0);
    let offset = part.opening + 1;
    if raw == copy
        || raw == word
        || copy == word
        || i16::try_from(sentinel).is_err()
        || rstrip(&body[..start])
            .last()
            .is_some_and(|c| !";{}".contains(*c))
        || !target_supports(asm, sentinel)
    {
        return vec![];
    }
    let Some(guard_end) = close(body, end - 1, '{', '}') else {
        return vec![];
    };
    let body_shift = re(&format!(r"\b{}\s*>>\s*(?:16|0[xX]10)\b", string("copy")));
    if body_shift.search(&body[end..guard_end], 0).is_none() {
        return vec![];
    }
    let context = [part.clean.as_slice(), &blank(header)].concat();
    let obscured = re_m(&format!(
        r"\b{VALUE}\b|##|\\\r?\n|^\s*#\s*include\b|^\s*#\s*define\s+(?:s32|u32|if|do|while|{}|{}|{})\b",
        string("raw"), string("copy"), string("word")
    ));
    if obscured.search(&context, 0).is_some() {
        return vec![];
    }
    let locals = locals_for(&part);
    let [raw_decl, copy_decl, word_decl] = [raw, copy, word].map(|name| {
        locals
            .iter()
            .find(|decl| decl.end <= offset + start && decl.name(&part) == name)
    });
    let (Some(raw_decl), Some(copy_decl), Some(word_decl)) = (raw_decl, copy_decl, word_decl) else {
        return vec![];
    };
    let path = block_path(&part, start + offset);
    if raw_decl.type_(&part) != cs("s32")
        || copy_decl.type_(&part) != cs("s32")
        || word_decl.type_(&part) != cs("u16")
        || [raw_decl, copy_decl, word_decl]
            .iter()
            .any(|decl| !path.starts_with(&block_path(&part, decl.start)))
    {
        return vec![];
    }
    let indent = string("indent");
    let raw = string("raw");
    let sentinel = string("sentinel");
    let (guard_start, guard_end) = span(hit, pattern.names["guard"]);
    let declaration = format!("\n{indent}s32 {VALUE};");
    let guard = format!(
        "{indent}do {{ do {{ {VALUE} = {raw} >> 16; }} while (0); }} while (0);\n{indent}if ({VALUE} != {sentinel}) {{"
    );
    vec![(
        cs(FAMILY),
        edit(
            source,
            &[
                (raw_decl.end, raw_decl.end, cs(&declaration)),
                (offset + guard_start, offset + guard_end, cs(&guard)),
            ],
        ),
    )]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header, asm] = args else {
        return None;
    };
    if name != "signed_shift_guard_scope.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header), &text(asm)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {
    u16 word;
    s32 raw;
    s32 frozen;
    word = load();
    raw = (s32)((u32)word << 16);
    do { frozen = raw; } while (0);
    if ((raw >> 16) != -3) {
        visit(frozen >> 16);
    }
}";
    const ASM: &str = "sll $v0, $s1, 0x10
addu $a0, $v0, $zero
sra $v0, $v0, 16
addiu $v1, $zero, -0x3
beq $v0, $v1, .Lexit";

    fn run(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[], &cs(asm))
    }

    #[test]
    fn scopes_only_the_signed_guard_and_keeps_the_body_copy() {
        let expected = SOURCE.replace("    s32 raw;", "    s32 raw;\n    s32 signed_guard_value;")
            .replace(
                "    if ((raw >> 16) != -3) {",
                "    do { do { signed_guard_value = raw >> 16; } while (0); } while (0);\n    if (signed_guard_value != -3) {",
            );
        assert_eq!(run(SOURCE, ASM), vec![(cs(FAMILY), cs(&expected))]);
        assert_eq!(run(SOURCE, &ASM.replace("addu $a0, $v0, $zero", "move $a0, $v0")).len(), 1);
    }

    #[test]
    fn requires_the_in_place_shift_and_the_same_sentinel() {
        for asm in [
            ASM.replace("sra $v0, $v0", "sra $v1, $v0"),
            ASM.replace("-0x3", "-0x2"),
            ASM.replace("addu $a0, $v0", "addu $v1, $v0"),
        ] {
            assert!(run(SOURCE, &asm).is_empty());
        }
    }

    #[test]
    fn accepts_the_signed_halfword_boundary_as_hexadecimal() {
        let boundary = SOURCE.replace("-3", "-32768");
        assert_eq!(run(&boundary, &ASM.replace("-0x3", "-0x8000")).len(), 1);
        let outside = SOURCE.replace("-3", "-32769");
        assert!(run(&outside, &ASM.replace("-0x3", "-0x8001")).is_empty());
    }

    #[test]
    fn skips_unsigned_escaped_shadowed_or_macro_operands() {
        for source in [
            SOURCE.replace("s32 raw", "u32 raw"),
            SOURCE.replace("word = load();", "word = load(); observe(&raw);"),
            SOURCE.replace("    raw = (s32)", "    { s32 raw = 0; }\n    raw = (s32)"),
            SOURCE.replace("visit(frozen >> 16);", "visit(word);"),
            format!("#define raw field\n{SOURCE}"),
        ] {
            assert!(run(&source, ASM).is_empty());
        }
    }
}
