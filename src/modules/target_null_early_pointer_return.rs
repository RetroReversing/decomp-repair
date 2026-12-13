//! Initialize a returned pointer only when the target proves the null bypass.
//! The other branch must establish the result before any use on either arm.
use super::call_arity_from_registers::instruction;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{close, group, re, re_m, span};
use super::target_guarded_record_byte_offset::standard_field_macro;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "target_null_early_pointer_return";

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

fn target_returns_null_on_bypass(asm: &[char], callee: &str) -> bool {
    let text: Text = s(asm).lines().filter_map(instruction).map(|line| {
        let line = line.split("/*").next().unwrap();
        match line.split_once(char::is_whitespace) {
            Some((op, operands)) => format!("{op} {}", operands.split_whitespace().collect::<String>()),
            None => line.to_string(),
        }
    }).collect::<Vec<_>>().join("\n").chars().collect();
    let prefix = re_m(&format!(concat!(
        r"\A(?:glabel \w+\n)?(?:addiu \$sp,\$sp,-[^\n]+\n)?(?:sw \$\w+,[^\n]+\(\$sp\)\n)*",
        r"addu (?P<out>\$s[0-7]),\$zero,\$zero\n",
        r"(?:sw \$\w+,[^\n]+\(\$sp\)\n)*",
        r"jal {callee}\n(?:nop ?|sw \$\w+,[^\n]+\(\$sp\))\n",
        r"addu (?P<probe>\$s[0-7]),\$v0,\$zero\n",
        r"beqz (?P=probe),(?P<exit>\.L\w+)\n",
        r"addu \$v0,(?P=out),\$zero$"
    ), callee = callee));
    prefix.find_all(&text).iter().any(|hit| {
        let exit = named(&prefix, &text, hit, "exit").unwrap();
        let escaped_exit = s(&escape(exit));
        let epilogue = re_m(&format!(r"^{escaped_exit}:\n(?:lw \$(?:ra|s[0-7]),[^\n]+\(\$sp\)\n)*jr \$ra\naddiu \$sp,\$sp,{NUMBER}$"));
        named(&prefix, &text, hit, "out") != named(&prefix, &text, hit, "probe")
            && epilogue.search(&text[hit[1].unwrap()..], 0).is_some()
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let null = re_m(r"^[ \t]*#\s*define\s+NULL\b([^\n]*)");
    let defs = null.find_all(&context);
    let [def] = defs.as_slice() else { return vec![] };
    let null_body: String = group(&context, def, 1).iter().filter(|c| !c.is_whitespace()).collect();
    if !["0", "((void*)0)"].contains(&null_body.as_str()) || !standard_field_macro(source, header)
        || re_m(r"^[ \t]*#\s*undef\s+NULL\b").search(&context, 0).is_some()
        || re(r"\b(?:goto|setjmp|longjmp|asm|__asm__|volatile|_Atomic)\b").search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let signature = re(&format!(r"\bs32\s*\*\s*{}\s*\(\s*void\s*\)\s*\{{", s(name)));
    if signature.search(&part.clean[..part.opening + 1], 0).is_none() {
        return vec![];
    }
    let shape = re_m(&format!(concat!(
        r"\A\s*s32\s*\*\s*(?P<result>{id})\s*;\s*",
        r"(?:s32\s*\*\s*(?P<dead>{id})\s*;\s*)?",
        r"void\s*\*\s*(?P<probe>{id})\s*;[ \t]*\n\s*?",
        r"(?P<entry>^[ \t]+)(?P=probe)\s*=\s*(?P<call>{id})\s*\(\s*\)\s*;\s*",
        r"(?(dead)(?:(?P<fence>do\s*\{{\s*))?(?P=dead)\s*=\s*NULL\s*;\s*(?(fence)\}}\s*while\s*\(\s*0\s*\)\s*;\s*))",
        r"if\s*\(\s*(?P=probe)\s*!=\s*NULL\s*\)\s*(?P<outer>\{{)\s*",
        r"s32\s*\*\s*(?P<cached>{id})\s*;\s*",
        r"(?P=cached)\s*=\s*M2C_FIELD\((?P=probe),\s*s32\s*\*\s*\*,\s*{num}\s*\)\s*;\s*",
        r"if\s*\(\s*(?P=cached)\s*!=\s*NULL\s*\)\s*\{{\s*(?P=result)\s*=\s*(?P=cached)\s*;\s*\}}\s*",
        r"else\s*\{{\s*(?P=result)\s*=\s*{id}\s*\((?P<args>[^;{{}}]*)\)\s*;"
    ), id = IDENT, num = NUMBER));
    let body = part.body();
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let g = |key| named(&shape, body, &hit, key).unwrap();
    let result = s(g("result"));
    let mut names = vec![result.clone(), s(g("probe")), s(g("cached"))];
    if let Some(dead) = named(&shape, body, &hit, "dead") {
        names.push(s(dead));
    }
    if names.iter().enumerate().any(|(i, n)| names[..i].contains(n))
        || re(&format!(r"\b{result}\b")).search(g("args"), 0).is_some()
        || re(&format!(r"(?&)\s*(?:\(\s*)*{result}\b")).search(body, 0).is_some()
    {
        return vec![];
    }
    let macros = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})\b"));
    if macros.find_all(&context).iter().any(|h| {
        let token = s(group(&context, h, 1));
        !["M2C_FIELD", "NULL"].contains(&token.as_str())
            && re(&format!(r"\b{token}\b")).search(body, 0).is_some()
    }) {
        return vec![];
    }

    let outer = span(&hit, shape.names["outer"]).0;
    let Some(end) = close(body, outer, '{', '}') else { return vec![] };
    let tail = re(&format!(r"\A\s*return\s+{result}\s*;\s*\}}?\s*\Z"));
    if tail.match_at(&body[end..], 0).is_none() || !target_returns_null_on_bypass(asm, &s(g("call"))) {
        return vec![];
    }
    let entry = part.opening + 1 + span(&hit, shape.names["entry"]).0;
    let init = format!("{}{result} = NULL;\n", s(g("entry")));
    vec![(cs(FAMILY), edit(source, &[(entry, entry, cs(&init))]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "target_null_early_pointer_return.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "#define NULL ((void *)0)
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
s32 *f(void) {
    s32 *out;
    s32 *dead;
    void *slot;

    slot = acquire();
    do { dead = NULL; } while (0);
    if (slot != NULL) {
        s32 *found;
        found = M2C_FIELD(slot, s32 **, 4);
        if (found != NULL) {
            out = found;
        } else {
            out = create(slot);
        }
        dead = out;
    }
    return out;
}
";

    const TARGET: &str = "addu $s1,$zero,$zero
sw $ra,16($sp)
jal acquire
nop
addu $s0,$v0,$zero
beqz $s0,.Lreturn
addu $v0,$s1,$zero
.Lreturn:
lw $ra,16($sp)
jr $ra
addiu $sp,$sp,24
";

    fn trials(source: &str, asm: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[], &cs(asm))
    }

    #[test]
    fn initializes_the_bypassed_result_and_leaves_dead_copies_untouched() {
        let found = trials(SOURCE, TARGET);
        assert_eq!(found.len(), 1);
        assert_eq!(s(&found[0].1), SOURCE.replace("    slot = acquire();", "    out = NULL;\n    slot = acquire();"));
    }

    #[test]
    fn requires_zero_and_the_bypass_epilogue_to_agree() {
        for asm in [
            String::new(),
            TARGET.replace("addu $s1,$zero,$zero", "addiu $s1,$zero,1"),
            TARGET.replace("addu $v0,$s1,$zero", "addu $v0,$s2,$zero"),
            TARGET.replace("nop", "addu $s1,$a0,$zero"),
            TARGET.replace(".Lreturn:\n", ".Lreturn:\naddu $v0,$a0,$zero\n"),
        ] {
            assert!(trials(SOURCE, &asm).is_empty());
        }
    }

    #[test]
    fn declines_if_the_nonnull_path_reads_the_result_before_assignment() {
        for source in [
            SOURCE.replace("out = create(slot);", "out = create(out);"),
            SOURCE.replace("out = create(slot);", "observe(slot);\n            out = create(slot);"),
            SOURCE.replace("    s32 *out;", "    s32 *out = existing;"),
        ] {
            assert!(trials(&source, TARGET).is_empty());
        }
    }
}
