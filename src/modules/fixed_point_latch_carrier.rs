//! Split a word used by a fixed-point guard and latch, then reuse the dead guard local for a call argument.
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_repair_support::{address_taken, edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "fixed_point_latch_carrier";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm", "header"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_supports(asm: &[char], offset: i128, shift: i128, step: i128, callee: &str) -> bool {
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
    let guard = re_m(&format!(
        concat!(
            r"^lw[ \t]+\$v0,\s*({n})\((\$s[0-7])\)\n",
            r"(?:addu[ \t]+\$a0,\s*\$v0,\s*\$zero|move[ \t]+\$a0,\s*\$v0)\n",
            r"sra[ \t]+\$v0,\s*\$v0,\s*({n})\n",
            r"slt[ \t]+\$v0,\s*\$v0,\s*\$v1\n",
            r"beqz[ \t]+\$v0,\s*\.?{id}\n",
            r"sra[ \t]+\$v1,\s*\$a0,\s*({n})\n",
            r"addiu[ \t]+\$v0,\s*(\$s[0-7]),\s*-({n})$",
        ),
        n = NUMBER,
        id = IDENT,
    ));
    for hit in guard.find_all(&lines) {
        let number = |i| integer(group(&lines, &hit, i));
        if (number(1), number(3), number(4), number(6))
            != (Some(offset), Some(shift), Some(shift), Some(step))
        {
            continue;
        }
        let base: String = group(&lines, &hit, 2).iter().collect();
        let angle: String = group(&lines, &hit, 5).iter().collect();
        let call = re_m(&format!(
            r"^sll[ \t]+\$a0,\s*\{angle},\s*16\n(?:[^\n]+\n){{0,2}}sra[ \t]+\$a0,\s*\$a0,\s*16\naddiu[ \t]+\$a1,\s*\{base},\s*({NUMBER})\n(?:[^\n]+\n){{0,2}}jal[ \t]+{callee}$",
        ));
        let after = &lines[span(&hit, 0).1..];
        if let Some(hit) = call.search(after, 0) {
            if integer(group(after, &hit, 1)) == Some(offset) {
                return true;
            }
        }
    }
    false
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*(?P<bound>{id})\s*=\s*(?P<angle>{id})\s*-\s*(?P<half>{n});[ \t]*\n",
            r"(?P<indent>[ \t]+)(?P<load>(?P<raw>{id})\s*=\s*(?P<read>\*\(\(s32\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<object>{id})\s*\)\s*\+\s*(?P<disp>{n})\)\));)[ \t]*\n",
            r"[ \t]*if\s*\(\(\s*(?P=raw)\s*>>\s*(?P<shift>{n})\s*\)\s*<\s*(?P=bound)\s*\)\s*\{{\s*",
            r"do\s*\{{\s*(?P=angle)\s*=\s*(?P=angle)\s*-\s*(?P<step>{n});\s*\}}\s*",
            r"while\s*\(\((?P<latch>(?P=raw))\s*>>\s*(?P=shift)\s*\)\s*<\s*\(\(\(short\)\s*(?P=angle)\s*\)\s*-\s*(?P=half)\)\);\s*(?P<guard_end>\}})\s*",
            r"while\s*\(\((?P=angle)\s*\+\s*(?P=half)\)\s*<\s*\(\((?P=read)\)\s*>>\s*(?P=shift)\)\)\s*\{{\s*",
            r"(?P=angle)\s*=\s*(?P=angle)\s*\+\s*(?P=step);\s*\}}[ \t]*\n",
            r"(?P<call_indent>[ \t]+)(?P<arg>{id})\s*=\s*(?P<arg_value>(?P=angle));\s*",
            r"(?P<ptr>{id})\s*=\s*(?P=object)\s*\+\s*(?P=disp);\s*",
            r"(?P<callee>{id})\(\s*(?P=arg),\s*(?P=ptr),\s*\(\(s16\)\s*{id}\)\s*\);"
        ),
        id = IDENT,
        n = NUMBER,
    ));
    let candidates = shape.find_all(body);
    let [hit] = candidates.as_slice() else {
        return vec![];
    };
    let field = |key: &str| group(body, hit, shape.names[key]);
    let range = |key: &str| span(hit, shape.names[key]);
    let string = |key| field(key).iter().collect::<String>();
    let number = |key| integer(field(key));
    let (Some(offset), Some(shift), Some(step)) = (number("disp"), number("shift"), number("step"))
    else {
        return vec![];
    };
    if !(1..31).contains(&shift) || number("half").and_then(|x| x.checked_mul(2)) != Some(step) {
        return vec![];
    }
    let (raw, angle, arg) = (string("raw"), string("angle"), string("arg"));
    if raw == angle || raw == arg || angle == arg || address_taken(body, field("raw")) {
        return vec![];
    }
    let raw_word = re(&format!(r"\b{raw}\b"));
    let (start, end) = span(hit, 0);
    let a = part.opening + 1;
    let scope = block_path(&part, a + start);
    let declared = |kind: &str, local: &str| {
        let pattern = re_m(&format!(r"^[ \t]*{kind}\s+{local}\s*;"));
        let declarations = pattern.find_all(&body[..start]);
        let [decl] = declarations.as_slice() else {
            return false;
        };
        scope.starts_with(&block_path(&part, a + span(decl, 0).0))
    };
    // The extra assignment can only affect the dead, unqualified local.
    if raw_word.find_all(&body[..start]).len() != 1
        || raw_word.find_all(&body[start..end]).len() != 3
        || raw_word.search(&body[end..], 0).is_some()
        || !declared("s32", &raw)
        || !declared("s16", &angle)
        || !declared("s16", &arg)
        || !target_supports(asm, offset, shift, step, &string("callee"))
    {
        return vec![];
    }
    let mut context = blank(header);
    context.extend_from_slice(&part.clean);
    let latch = (0..)
        .map(|n| format!("repair_latch_{n}"))
        .find(|name| re(&format!(r"\b{name}\b")).search(&context, 0).is_none())
        .unwrap();
    let (load_start, load_end) = range("load");
    let (latch_start, latch_end) = range("latch");
    let guard_end = range("guard_end").1;
    let arg_start = range("call_indent").1;
    let (value_start, value_end) = range("arg_value");
    let (indent, call_indent) = (string("indent"), string("call_indent"));
    let edits = [
        (
            a + load_start,
            a + load_start,
            cs(&format!("{{ s32 {latch};\n{indent}")),
        ),
        (
            a + load_end,
            a + load_end,
            cs(&format!(" {latch} = {raw};")),
        ),
        (a + latch_start, a + latch_end, cs(&latch)),
        (a + guard_end, a + guard_end, cs(&format!("\n{indent}}}"))),
        (
            a + arg_start,
            a + arg_start,
            cs(&format!("{raw} = {angle};\n{call_indent}")),
        ),
        (a + value_start, a + value_end, cs(&raw)),
    ];
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, asm, header] = args else {
        return None;
    };
    if name != "fixed_point_latch_carrier.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(asm), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void update(void *obj, s16 input, int scale) {
    int bound;
    s32 word;
    s16 angle;
    s16 pass;
    void *ptr;
    angle = input;
    bound = angle - 0x800;
    word = *((s32 *) (((char *) obj) + 0x18));
    if ((word >> 8) < bound) {
        do {
            angle = angle - 0x1000;
        } while ((word >> 8) < (((short) angle) - 0x800));
    }
    while ((angle + 0x800) < ((*((s32 *) (((char *) obj) + 0x18))) >> 8)) {
        angle = angle + 0x1000;
    }
    pass = angle;
    ptr = obj + 0x18;
    send(pass, ptr, ((s16) scale));
}";
    const ASM: &str = "lw $v0, 0x18($s2)
move $a0, $v0
sra $v0, $v0, 8
slt $v0, $v0, $v1
beqz $v0, .Lnext
sra $v1, $a0, 8
addiu $v0, $s1, -0x1000
.Lnext:
sll $a0, $s1, 16
sll $a2, $s4, 16
sra $a0, $a0, 16
addiu $a1, $s2, 0x18
sra $a2, $a2, 16
jal send";

    #[test]
    fn splits_the_latch_and_reuses_the_dead_guard_local() {
        let result = variants(&cs(SOURCE), &cs("update"), &cs(ASM), &[]);
        assert_eq!(result.len(), 1);
        let source: String = result[0].1.iter().collect();
        assert!(source.contains("{ s32 repair_latch_0;\n    word ="));
        assert!(source.contains("repair_latch_0 = word;\n    if ((word >> 8)"));
        assert!(source.contains("while ((repair_latch_0 >> 8)"));
        assert!(source.contains("word = angle;\n    pass = word;"));
    }

    #[test]
    fn rejects_changed_target_evidence_and_shared_source_local() {
        let changed = ASM.replace("sra $v1, $a0, 8", "sra $v1, $v0, 8");
        assert!(variants(&cs(SOURCE), &cs("update"), &cs(&changed), &[]).is_empty());
        let changed = SOURCE.replace("    angle = input;", "    leak(&word);\n    angle = input;");
        assert!(variants(&cs(&changed), &cs("update"), &cs(ASM), &[]).is_empty());
    }
}
