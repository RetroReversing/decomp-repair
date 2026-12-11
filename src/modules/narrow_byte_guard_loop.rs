//! Give a byte sentinel its own machine mode at both tests of a bounded loop.
//!
//! A 50-instruction N64 text scan used an explicit zero-extension mask at its
//! entry and backedge. KMC GCC 2.7.2 omitted both masks with a word local in a
//! comma-while. Using a byte local and spelling each test separately matched
//! under both KMC and SN GCC 2.7.2. The width exit still precedes the next read.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "narrow_byte_guard_loop";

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

fn as_string(text: &[char]) -> String {
    text.iter().collect()
}

fn target_has_two_byte_guards(asm: &[char]) -> bool {
    let listing: String = instructions(asm)
        .into_iter()
        .map(|(op, args)| format!("{op} {}\n", as_string(&args)))
        .collect();
    re(r"lbu (?P<raw>\$\w+),[^\n]+\n(?:lui [^\n]+\nlw [^\n]+\n)?andi (?P<byte>\$\w+),\s*(?P=raw),\s*(?:0[xX][fF][fF]|255)\nxori \$\w+,\s*(?P=byte),[^\n]+\nsltu [^\n]+\nsltu [^\n]+\nand [^\n]+\n")
        .find_all(&cs(&listing))
        .len() == 2
}

fn candidate(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let body = part.body();
    if re(r"\b(?:volatile|continue|goto|asm|__asm__|setjmp|longjmp)\b|:")
        .search(body, 0)
        .is_some()
    {
        return None;
    }

    let loop_head = re(&format!(
        r"\b(?:unsigned\s+long|u32)\s+(?P<byte>{IDENT})\s*;\s*while\s*\(\s*(?P=byte)\s*=\s*\*\s*(?P<cursor>{IDENT})\s*,\s*(?P<test>[^{{}}]+?)\s*\)\s*\{{"
    ));
    let head = loop_head.search(body, 0)?;
    let (decl, start_body) = span(&head, 0);
    let end_body = close(body, start_body - 1, '{', '}')? - 1;
    if body[..decl].iter().any(|c| matches!(c, '{' | '}')) {
        return None;
    }

    let byte = as_string(group(body, &head, 1));
    let cursor = as_string(group(body, &head, 2));
    let signature = re(&format!(
        r"\b{}\s*\(\s*u8\s*\*\s*{cursor}\s*,\s*(?:s32|int)\s+({IDENT})\s*,\s*(?:s32|int)\s+({IDENT})\s*\)\s*\Z",
        as_string(name)
    ));
    let header = &part.clean[..part.opening];
    let signature = signature.search(header, 0)?;
    let left = as_string(group(header, &signature, 1));
    let right = as_string(group(header, &signature, 2));
    // No shadowing can occur before the top-level loop. A referenced byte
    // local outside the recognized region would make narrowing observable.
    let byte_use = re(&format!(r"\b{byte}\b"));
    if byte_use.search(&body[..decl], 0).is_some()
        || byte_use.search(&body[end_body + 1..], 0).is_some()
    {
        return None;
    }

    let offset = part.opening + 1;
    let (test_start, test_end) = span(&head, 3);
    let test = &source[offset + test_start..offset + test_end];
    let sentinel = r"(?:0[xX][0-9a-fA-F]{1,2}|[0-9]{1,3}|'(?:[^'\\\n]|\\[abfnrtv0\\'])')";
    let guard = re(&format!(
        r"^\(\s*{byte}\s*!=\s*{sentinel}\s*\)\s*&\s*\(\s*{byte}\s*!=\s*0\s*\)\Z"
    ));
    if guard.search(test, 0).is_none() {
        return None;
    }

    let inner = &body[start_body..end_body];
    let final_exit = re(&format!(
        r"\bif\s*\(\s*{left}\s*>=\s*{right}\s*\)\s*\{{\s*break\s*;\s*\}}\s*\Z"
    ));
    let exit = span(&final_exit.search(inner, 0)?, 0).0;
    let prefix = &inner[..exit];
    if !prefix
        .iter()
        .rev()
        .find(|c| !c.is_whitespace())
        .is_some_and(|c| matches!(c, ';' | '}'))
        || prefix.iter().filter(|&&c| c == '{').count()
            != prefix.iter().filter(|&&c| c == '}').count()
        || re(r"\b(?:break|while|for|switch|do)\b")
            .search(prefix, 0)
            .is_some()
    {
        return None;
    }
    let capture = re(&format!(
        r"^\s*(?:s32|int)\s+{IDENT}\s*=\s*\(\s*u8\s*\)\s*{byte}\s*;"
    ));
    capture.search(prefix, 0)?;
    // The new backedge read is inside the loop's scope. Allow only the
    // observed cursor reads and increments there, excluding a shadow local.
    let cursor_use = re(&format!(r"\b{cursor}\b"));
    let cursor_operations = re(&format!(
        r"(?:\(\s*\*\s*{cursor}\s*\)\s*(?=[*>])|\b{cursor}\s*\+\+)"
    ));
    if byte_use.find_all(prefix).len() != 1
        || cursor_use.find_all(prefix).len() != cursor_operations.find_all(prefix).len()
        || !target_has_two_byte_guards(asm)
    {
        return None;
    }

    let test = as_string(test);
    let kept = as_string(&source[offset + start_body..offset + start_body + exit]);
    if kept.contains('\\') {
        // A continued literal could observe newly inserted indentation.
        return None;
    }
    let kept = kept.trim_end().replace('\n', "\n        ");
    let pad: String = source[..offset + decl]
        .iter()
        .rev()
        .take_while(|&&c| c == ' ' || c == '\t')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let replacement = format!(
        "u8 {byte};\n{pad}{byte} = *{cursor};\n{pad}if ({test}) {{\n{pad}    for (;;) {{{kept}\n{pad}        if (!({left} >= {right})) {{\n{pad}            {byte} = *{cursor};\n{pad}            if ({test}) {{\n{pad}                continue;\n{pad}            }}\n{pad}        }}\n{pad}        break;\n{pad}    }}\n{pad}}}"
    );
    Some(edit(
        source,
        &[(offset + decl, offset + end_body + 1, cs(&replacement))],
    ))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    candidate(source, name, asm)
        .map(|text| (cs(FAMILY), text))
        .into_iter()
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_byte_guard_loop.variants" => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2])),
            |(f, t)| tuple(&[s(f), s(t)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"s32 scan(u8 *cursor, s32 count, s32 limit) {
    s32 total = 0;
    unsigned long byte;
    while (byte = *cursor, (byte != '\n') & (byte != 0)) {
        s32 code = (u8) byte;
        if ((*cursor) > 8) {
            total += code;
        }
        cursor++;
        count++;
        if (count >= limit) {
            break;
        }
    }
    return total;
}"#;
    const ENTRY: &str = r"lbu $a3, 0x0($a0)
lui $t1, %hi(global)
lw $t1, %lo(global)($t1)
andi $v1, $a3, 0xFF
xori $v0, $v1, 0xA
sltu $v0, $zero, $v0
sltu $v1, $zero, $v1
and $v0, $v0, $v1
";
    const BACKEDGE: &str = r"lbu $a3, ($a0)
andi $v1, $a3, 255
xori $v0, $v1, 10
sltu $v0, $zero, $v0
sltu $v1, $zero, $v1
and $v0, $v0, $v1
";

    fn variants_for(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("scan"), &cs(asm))
    }

    #[test]
    fn narrows_and_splits_both_guards_in_one_child() {
        let children = variants_for(SOURCE, &format!("{ENTRY}{BACKEDGE}"));
        assert_eq!(children.len(), 1);
        let child = as_string(&children[0].1);
        assert!(child.contains("u8 byte;"));
        assert!(child.contains("s32 code = (u8) byte;"));
        assert_eq!(child.matches("byte = *cursor;").count(), 2);
        assert_eq!(child.matches("(byte != '\\n') & (byte != 0)").count(), 2);
        assert!(child
            .split_once("if (!(count >= limit))")
            .unwrap()
            .1
            .contains("byte = *cursor;"));
    }

    #[test]
    fn requires_both_target_masks_from_the_loaded_register() {
        assert!(variants_for(SOURCE, ENTRY).is_empty());
        let wrong = BACKEDGE.replace("andi $v1, $a3,", "andi $v1, $a2,");
        assert!(variants_for(SOURCE, &format!("{ENTRY}{wrong}")).is_empty());
    }

    #[test]
    fn preserves_read_width_sites_and_loop_control() {
        let asm = format!("{ENTRY}{BACKEDGE}");
        for changed in [
            SOURCE.replace("u8 *cursor", "s8 *cursor"),
            SOURCE.replace("cursor++;", "save(&byte); cursor++;"),
            SOURCE.replace("cursor++;", "u8 *cursor = other; cursor++;"),
            SOURCE.replace("(u8) byte;", "byte;"),
            SOURCE.replace("cursor++;", "if (total == 1) { continue; } cursor++;"),
            SOURCE.replace("if (count >= limit)", "if (total) if (count >= limit)"),
            SOURCE.replace("return total;", "return byte;"),
            SOURCE.replace("(byte != 0)", "(byte != 1)"),
        ] {
            assert!(variants_for(&changed, &asm).is_empty(), "{changed}");
        }
    }
}
