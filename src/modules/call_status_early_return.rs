//! Express a defaulted call status as two immediate returns when the target
//! branches on the call result and materializes both return constants itself.

use super::arm_flow_kit::matching;
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "call_status_early_return";
const WORD: &str = r"(?:s32|int|signed\s+int)";
const LITERAL: &str = r"(?:-\s*)?(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn immediate(text: &str) -> Option<i16> {
    let (negative, digits) = text
        .strip_prefix('-')
        .map_or((false, text), |s| (true, s.trim()));
    let value: i32 = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        i32::from_str_radix(hex, 16).ok()?
    } else {
        digits.parse().ok()?
    };
    i16::try_from(if negative { -value } else { value }).ok()
}

fn copy_from(op: &str, args: &[char], from: &str) -> Option<Text> {
    let shape = match op {
        "addu" | "or" => format!(r"^(\$\w+),\s*{from},\s*\$zero$"),
        "move" => format!(r"^(\$\w+),\s*{from}$"),
        _ => return None,
    };
    let m = re(&shape).match_at(args, 0)?;
    Some(group(args, &m, 1).to_vec())
}

fn target_returns(asm: &[char], callee: &str, nonzero: i16) -> bool {
    let rows = instructions(asm);
    let [_, _, call, call_delay, copy, branch, delay, set, restore, exit, _] = rows.as_slice()
    else {
        return false;
    };
    if call.0 != "jal"
        || call.1 != cs(callee)
        || call_delay.0 != "nop"
        || restore.0 != "lw"
        || exit.0 != "jr"
        || exit.1 != cs("$ra")
    {
        return false;
    }
    let Some(status) = copy_from(&copy.0, &copy.1, r"\$v0") else {
        return false;
    };
    if status == cs("$v0") || status == cs("$zero") {
        return false;
    }
    let status = string(&super::escape(&status));
    let compare = match branch.0.as_str() {
        "beqz" => re(&format!(r"^{status},\s*(\.L[0-9a-fA-F]+)$")),
        "beq" => re(&format!(r"^{status},\s*\$zero,\s*(\.L[0-9a-fA-F]+)$")),
        _ => return false,
    };
    let Some(test) = compare.match_at(&branch.1, 0) else {
        return false;
    };
    let exit_label = string(&super::escape(group(&branch.1, &test, 1)));
    let at_restore = re_m(&format!(
        r"^[ \t]*{exit_label}:[ \t]*\n[ \t]*(?:/\*[^\n]*\*/\s*)?lw\s+\$ra,"
    ));
    if !at_restore.search(asm, 0).is_some()
        || copy_from(&delay.0, &delay.1, r"\$zero") != Some(cs("$v0"))
        || set.0 != "addiu"
    {
        return false;
    }
    let load_nonzero = re(&format!(r"^\$v0,\s*\$zero,\s*({LITERAL})$"));
    load_nonzero
        .match_at(&set.1, 0)
        .and_then(|m| immediate(&string(group(&set.1, &m, 1))))
        == Some(nonzero)
}

fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let close = matching(&part.clean, part.opening)?;
    let body = &part.clean[part.opening + 1..close];
    let function = string(&super::escape(name));
    let signature = re(&format!(r"\b({WORD})\s+{function}\s*\(\s*void\s*\)\s*\Z"));
    let prefix = &part.clean[..part.opening];
    let head = signature.search(prefix, 0)?;
    let pattern = re(&format!(
        r"(?x)
        ^\s*(?P<call_type>{WORD})\s+(?P<call_status>{IDENT})\s*;
        \s*(?P<return_type>{WORD})\s+(?P<return_status>{IDENT})\s*;\s*
        (?P=call_status)\s*=\s*(?P<callee>{IDENT})\s*\(\s*\)\s*;[ \t]*\n
        (?P<tail>(?P<indent>[ \t]*)
        (?:do\s*\{{\s*(?P=return_status)\s*=\s*0\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;
          |(?P=return_status)\s*=\s*0\s*;)
        \s*if\s*\(\s*(?P=call_status)\s*!=\s*0\s*\)\s*
        \{{\s*(?P=return_status)\s*=\s*(?P<nonzero>{LITERAL})\s*;\s*\}}
        \s*return\s+(?P=return_status)\s*;)\s*$"
    ));
    let m = pattern.match_at(body, 0)?;
    let get = |key| group(body, &m, pattern.names[key]);
    let (status, result, callee) = (
        string(get("call_status")),
        string(get("return_status")),
        string(get("callee")),
    );
    let nonzero = string(get("nonzero"));
    let imm = immediate(&nonzero)?;
    if status == result || imm == 0 || !target_returns(asm, &callee, imm) {
        return None;
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if [
        group(prefix, &head, 1),
        get("call_type"),
        get("return_type"),
    ]
    .contains(&&cs("s32")[..])
    {
        let aliases = re(r"\btypedef\b[^;]*\bs32\s*;").find_all(&context);
        let canonical = re(r"^typedef\s+(?:signed\s+)?int\s+s32\s*;$");
        if aliases.is_empty()
            || aliases
                .iter()
                .any(|m| !canonical.match_at(group(&context, m, 0), 0).is_some())
        {
            return None;
        }
    }
    let directives = re_m(r"^[ \t]*#[^\n]*");
    let type_macro = re_m(r"^[ \t]*#[ \t]*define[ \t]+s32\b");
    let macro_use = re(&format!(r"\b(?:{status}|{result}|{callee})\b|##|\\[ \t]*$"));
    if type_macro.search(&context, 0).is_some()
        || directives
            .find_all(&context)
            .iter()
            .any(|d| macro_use.search(group(&context, d, 0), 0).is_some())
    {
        return None;
    }
    let (start, end) = span(&m, pattern.names["tail"]);
    let offset = part.opening + 1;
    if re(r"/[*/]")
        .search(&source[offset + start..offset + end], 0)
        .is_some()
    {
        return None;
    }
    let indent = string(get("indent"));
    let replacement = format!(
        "{indent}if ({status} == 0) {{\n{indent}    return 0;\n{indent}}}\n{indent}return {nonzero};"
    );
    Some(edit(
        source,
        &[(offset + start, offset + end, cs(&replacement))],
    ))
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    rewrite(source, name, asm, header).map_or_else(Vec::new, |child| vec![(cs(FAMILY), child)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_status_early_return.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;\n#define SIZE(x) ((s32) sizeof(x))\n";
    const SOURCE: &str = r#"
extern s32 check();
s32 wrap(void) {
    s32 status;
    s32 result;

    status = check();
    do { result = 0; } while (0);
    if (status != 0) {
        result = -1;
    }
    return result;
}
"#;
    const ASM: &str = r#"
    addiu $sp, $sp, -0x18
    sw $ra, 0x10($sp)
    jal check
    nop
    move $v1, $v0
    beqz $v1, .L1000
    move $v0, $zero
    addiu $v0, $zero, -0x1
.L1000:
    lw $ra, 0x10($sp)
    jr $ra
    addiu $sp, $sp, 0x18
"#;

    fn run(source: &str, target: &str, header: &str) -> Option<String> {
        rewrite(&cs(source), &cs("wrap"), &cs(target), &cs(header)).map(|s| string(&s))
    }

    #[test]
    fn returns_the_same_two_constants_without_recopying_the_status() {
        let after = run(SOURCE, ASM, HEADER).unwrap();
        assert!(after.contains(
            "status = check();\n    if (status == 0) {\n        return 0;\n    }\n    return -1;"
        ));
        assert_eq!(
            after.matches("check();").count(),
            SOURCE.matches("check();").count()
        );
        let no_fence = SOURCE.replace("do { result = 0; } while (0);", "result = 0;");
        assert_eq!(run(&no_fence, ASM, HEADER), Some(after));
    }

    #[test]
    fn rejects_computed_results_and_observable_local_writes() {
        let computed = SOURCE.replace("result = -1", "result = status + 4");
        let side_effect = SOURCE.replace("result = -1;", "on_failure(); result = -1;");
        let reversed = SOURCE.replace("status != 0", "status == 0");
        for before in [&computed, &side_effect, &reversed] {
            assert!(run(before, ASM, HEADER).is_none());
        }
        assert!(run(
            &SOURCE.replace("s32 result;", "volatile s32 result;"),
            ASM,
            HEADER
        )
        .is_none());
        assert!(run(SOURCE, ASM, "typedef volatile signed int s32;").is_none());
        assert!(run(
            SOURCE,
            ASM,
            "typedef signed int s32;\n#define result saved_result\n"
        )
        .is_none());
    }

    #[test]
    fn requires_the_target_test_delay_slot_and_constant_to_agree() {
        for target in [
            ASM.replace("beqz $v1", "beqz $v0"),
            ASM.replace("beqz $v1, .L1000", "beqz $v1, .L1004"),
            ASM.replace("move $v0, $zero", "move $v1, $zero"),
            ASM.replace("addiu $v0, $zero, -0x1", "addiu $v0, $zero, -0x2"),
            ASM.replace("jal check", "jal another"),
        ] {
            assert!(run(SOURCE, &target, HEADER).is_none());
        }
    }
}
