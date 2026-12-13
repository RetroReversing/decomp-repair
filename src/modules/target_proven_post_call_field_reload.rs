//! Give an observed post-call record reload a distinct local before its guard.
//!
//! A second load in the assembly is required because moving a C read out
//! of the guard adds a read on the false edge. The target must perform the
//! word load from the saved record base after the helper and before branching.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "target_proven_post_call_field_reload";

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

fn standard_field_macro(context: &[char]) -> bool {
    let defs = re_m(r"^[ \t]*#\s*define\s+M2C_FIELD([^\n]*)").find_all(context);
    let [def] = defs.as_slice() else { return false };
    let body: String = group(context, def, 1).iter().filter(|c| !c.is_whitespace()).collect();
    body == "(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
        && re_m(r"^[ \t]*#\s*undef\s+M2C_FIELD\b").search(context, 0).is_none()
}

fn target_supports(asm: &[char], callee: &str, offset: [i128; 4]) -> bool {
    let ops = instructions(asm);
    let assembly: Text = ops.iter().map(|(op, args)| {
        format!("{op} {}", args.iter().filter(|c| !c.is_whitespace()).collect::<String>())
    }).collect::<Vec<_>>().join("\n").chars().collect();
    let pat = re_m(&format!(concat!(
        r"^jal {callee}\n[^\n]+\n",
        r"lhu (?P<half>\$\w+),(?P<guard>{num})\((?P<base>\$s[0-7])\)\n",
        r"lw (?P<word>\$\w+),(?P<read>{num})\((?P=base)\)\n",
        r"bne (?P<input>\$s[0-7]),(?P=half),[^\n]+\n",
        r"sll (?P<scaled>\$\w+),(?P=input),(?P<shift>{num})\n",
        r"addu (?P<result>\$\w+),(?P=word),(?P=scaled)\n",
        r"sw (?P=result),(?P<output>{num})\((?P=base)\)$"
    ), callee = callee, num = NUMBER));
    for hit in pat.find_all(&assembly) {
        let g = |key| named(&pat, &assembly, &hit, key).unwrap();
        if ["guard", "read", "shift", "output"].iter().zip(offset)
            .any(|(key, expected)| integer(g(key)) != Some(expected))
        {
            continue;
        }
        let before = s(&assembly[..hit[0].unwrap()]);
        let base = s(g("base"));
        let input = s(g("input"));
        let stable = |reg: &str, arg: &str| {
            let incoming = format!("addu {reg},{arg},$zero");
            let mut lines = before.lines().rev();
            lines.find(|line| {
                line.split_once(' ').is_some_and(|(_, operands)| operands.split(',').next() == Some(reg))
            }) == Some(incoming.as_str())
        };
        if stable(&base, "$a0") && stable(&input, "$a3") {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend(&part.clean);
    let type_aliases = [("s8", r"(?:signed\s+)?char"), ("u16", r"unsigned\s+short(?:\s+int)?"), ("s32", r"(?:signed\s+)?int")];
    let types_are_plain = type_aliases.iter().all(|(name, expected)| {
        let decl = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{name}\s*;"));
        let matches = decl.find_all(&context);
        let [matched] = matches.as_slice() else { return false };
        re(&format!(r"^(?:{expected})\Z")).match_at(group(&context, matched, 1), 0).is_some()
    });
    if !standard_field_macro(&context) || !types_are_plain
        || re(r"\b(?:volatile|goto|asm|__asm__|_Atomic)\b").search(part.body(), 0).is_some()
    {
        return vec![];
    }

    let sig = re(&format!(r"\b{}\s*\(\s*void\s*\*\s*({IDENT})\s*,[^,()]+,[^,()]+,\s*s32\s+({IDENT})\s*[,)]", s(name)));
    let Some(params) = sig.search(&part.clean[..part.opening], 0) else { return vec![] };
    let root = s(group(&part.clean, &params, 1));
    let input = s(group(&part.clean, &params, 2));
    let macros = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+(?:{root}|{input}|s8|s32|u16)\b"));
    if macros.search(&context, 0).is_some()
        || re(&format!(r"(?&)\s*(?:\(\s*)*(?:{root}|{input})\b|\b(?:{root}|{input})\b(?:\s*\))*\s*(?:=(?!=)|\+=|-=|\+\+|--)")).search(part.body(), 0).is_some()
    {
        return vec![];
    }

    let shape = re_m(&format!(concat!(
        r"^[ \t]*(?P<old>{id})\s*=\s*M2C_FIELD\({root},\s*s32\s*\*,\s*(?P<read>{num})\);\s*",
        r"if\s*\(\s*(?P=old)\s*!=\s*0\s*\)\s*\{{\s*",
        r"(?P<call>{id})\((?P<args>[^;{{}}]*)\);\n(?P<indent>[ \t]*)",
        r"(?P<guard>if\s*\(\s*{input}\s*==\s*M2C_FIELD\({root},\s*u16\s*\*,\s*(?P<check>{num})\)\s*\)\s*\{{)",
        r"(?P<store>[ \t\n]*(?P<fence>(?:do\s*\{{\s*)*)",
        r"M2C_FIELD\({root},\s*s32\s*\*,\s*(?P<write>{num})\)\s*=\s*\(s32\)\s*\(\s*",
        r"\(\s*{input}\s*<<\s*(?P<shift>{num})\s*\)\s*\+\s*M2C_FIELD\({root},\s*s32\s*\*,\s*(?P=read)\)\s*\);",
        r"(?P<tail>(?:\s*\}}\s*while\s*\(0\)\s*;)*)\s*)(?P<end>\}})"
    ), id = IDENT, num = NUMBER, root = root, input = input));
    let mut found = vec![];
    for hit in finditer(&shape, &part.clean, part.opening, part.end) {
        let g = |k| named(&shape, &part.clean, &hit, k).unwrap();
        let number = |k| integer(g(k));
        let (Some(check), Some(read), Some(shift), Some(write)) = (number("check"), number("read"), number("shift"), number("write")) else { continue };
        let callee = s(g("call"));
        let callee_macro = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+{callee}\b"));
        if read == write || callee_macro.search(&context, 0).is_some() || !target_supports(asm, &callee, [check, read, shift, write])
            || g("fence").iter().filter(|&&c| c == '{').count() != g("tail").iter().filter(|&&c| c == '}').count()
            || re(&format!(r"\b{root}\b")).search(g("args"), 0).is_some()
        {
            continue;
        }
        let old = s(g("old"));
        let decl = re_m(&format!(r"^(?P<indent>[ \t]*)s32\s+{old}\s*;[ \t]*\n"));
        let Some(declaration) = decl.search(&part.clean[part.opening + 1..hit[0].unwrap()], 0) else { continue };
        let insertion = part.opening + 1 + declaration[1].unwrap();
        let indent = group(&part.clean[part.opening + 1..], &declaration, 1);
        let mut local = "base_after".to_string();
        while re(&format!(r"\b{local}\b")).search(&context, 0).is_some() {
            local.push('_');
        }
        let depth = s(g("indent"));
        let guard_start = span(&hit, shape.names["guard"]).0;
        let (store_start, store_end) = span(&hit, shape.names["store"]);
        let replacement = format!(
            "\n{depth}    M2C_FIELD({root}, s32 *, {}) = {local} + ({input} << {});\n{depth}",
            s(g("write")), s(g("shift"))
        );
        found.push((cs(FAMILY), edit(source, &[
            (insertion, insertion, cs(&format!("{}s32 {local};\n", s(indent)))),
            (guard_start, guard_start, cs(&format!("{local} = M2C_FIELD({root}, s32 *, {});\n{depth}", s(g("read"))))),
            (store_start, store_end, cs(&replacement)),
        ])));
    }
    found
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "target_proven_post_call_field_reload.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]), &text(args[3]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef signed char s8;
typedef unsigned short u16;
typedef signed int s32;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(void *record, s32 ignored1, s32 ignored2, s32 index) {
    s32 base;
    base = M2C_FIELD(record, s32 *, 12);
    if (base != 0) {
        helper(base);
        if (index == M2C_FIELD(record, u16 *, 2)) {
            do { M2C_FIELD(record, s32 *, 8) = (s32) ((index << 4) + M2C_FIELD(record, s32 *, 12)); } while (0);
        }
    }
}
";

    const TARGET: &str = "addu $s2, $a0, $zero
addu $s3, $a3, $zero
jal helper
nop
lhu $t0, 2($s2)
lw $t1, 12($s2)
bne $s3, $t0, .Lreturn
sll $t2, $s3, 4
addu $t3, $t1, $t2
sw $t3, 8($s2)
";

    #[test]
    fn uses_a_fresh_local_only_for_the_post_call_read() {
        let found = variants(&cs(SOURCE), &cs("f"), &[], &cs(TARGET));
        assert_eq!(found.len(), 1);
        let child = s(&found[0].1);
        assert!(child.contains("s32 base;\n    s32 base_after;"));
        assert!(child.contains("helper(base);\n        base_after = M2C_FIELD(record, s32 *, 12);"));
        assert!(child.contains("M2C_FIELD(record, s32 *, 8) = base_after + (index << 4);"));
    }

    #[test]
    fn declines_without_the_unconditional_reload_of_the_same_field() {
        let conditional = TARGET.replace("lw $t1, 12($s2)\n", "")
            .replace("addu $t3", "lw $t1, 12($s2)\naddu $t3");
        for asm in [String::new(), conditional, TARGET.replace("12($s2)", "16($s2)"),
            TARGET.replace("addu $s2, $a0", "addu $s2, $a1")] {
            assert!(variants(&cs(SOURCE), &cs("f"), &[], &cs(&asm)).is_empty());
        }
    }

    #[test]
    fn declines_a_custom_field_macro_or_a_call_that_takes_the_base() {
        for source in [
            SOURCE.replace("+(offset)", "-(offset)").replace(" + (offset)", " - (offset)"),
            SOURCE.replace("helper(base)", "helper(record, base)"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &[], &cs(TARGET)).is_empty());
        }
    }
}
