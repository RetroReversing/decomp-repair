//! A guarded volatile read followed by two calls, whose target places argument constants on both paths.
//! In a 59-instruction N64 function, staging the arguments in both paths scored 25 → 0 with SN GCC 2.7.2 -O1.
//! Staging the same locals after the join scored 25.
use super::arm_block_support::{brace_pairs, indentation, statements};
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "volatile_branch_call_arguments";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|0|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 187,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn instructions(asm: &[char]) -> Vec<char> {
    let asm = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let asm: String = asm.iter().collect();
    cs(&asm
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn branch_proves_args(
    asm: &[char],
    flag: &str,
    data: &str,
    pair: &str,
    one: &str,
    args: [Option<i128>; 3],
) -> bool {
    // The likely branch's delay slot sets the same first argument as the fallthrough does after its read.
    let shape = re(&format!(
        r"(?m)^lui \$a1, *%hi\({flag}\)\nlw \$a1, *%lo\({flag}\)\(\$a1\)\nbeql \$a1, *\$zero, *(?P<join>[\w.]+)\naddiu \$a0, *\$zero, *(?P<before>{NUM})\nlui \$a0, *%hi\({data}\)\nlw \$a0, *%lo\({data}\)\(\$a0\)\naddiu \$a0, *\$zero, *(?P<after>{NUM})\n(?P=join):\njal {pair}\naddiu \$a1, *\$zero, *(?P<second>{NUM})\njal {one}\naddiu \$a0, *\$zero, *(?P<next>{NUM})$"
    ));
    let Some(hit) = shape.search(asm, 0) else {
        return false;
    };
    let num = |name| integer(group(asm, &hit, shape.names[name]));
    num("before") == num("after") && args == [num("after"), num("second"), num("next")]
}

fn attempt(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let pattern = re(&format!(
        r"(?m)^(?P<indent>[ \t]+)(?P<guard>if\s*\(\s*(?P<flag>{IDENT})\s*!=\s*0\s*\)\s*\{{\s*\(\s*void\s*\)\s*(?P<data>{IDENT})\s*;\s*\}})\s*(?P<pair_call>(?P<pair>{IDENT})\s*\(\s*(?P<first>{NUM})\s*,\s*(?P<second>{NUM})\s*\)\s*;)\s*(?P<one_call>(?P<one>{IDENT})\s*\(\s*(?P<next>{NUM})\s*\)\s*;)"
    ));
    let matches = finditer(&pattern, clean, part.opening + 1, part.end - 1);
    if matches.is_empty() {
        return None;
    }
    let context: Vec<char> = blank(header)
        .into_iter()
        .chain(['\n'])
        .chain(clean.iter().copied())
        .collect();
    // Macro-generated references are outside the lexical proof used for the new names.
    if re(r"(?m)^\s*#\s*define[^\n]*##")
        .search(&context, 0)
        .is_some()
    {
        return None;
    }
    let blocks = brace_pairs(clean, part.opening as isize, part.end as isize)??;
    let asm = instructions(asm);
    for hit in matches {
        let field = |name| group(clean, &hit, pattern.names[name]);
        let text = |name| field(name).iter().collect::<String>();
        let (flag, data, pair, one) = (text("flag"), text("data"), text("pair"), text("one"));
        let args = [field("first"), field("second"), field("next")].map(integer);
        if flag == data
            || pair == one
            || !args
                .iter()
                .all(|arg| arg.is_some_and(|number| (1..=32767).contains(&number)))
            || !branch_proves_args(&asm, &flag, &data, &pair, &one, args)
        {
            continue;
        }
        let flag_decl = re(&format!(
            r"\bextern\s+volatile\s+(?:u32|unsigned\s+int)\s+{flag}\s*;"
        ));
        let data_decl = re(&format!(r"\bextern\s+volatile\s+s32\s+{data}\s*;"));
        let pair_decl = re(&format!(
            r"\b(?:s32|void)\s+{pair}\s*\(\s*s32\s*,\s*s32\s*\)\s*;"
        ));
        let one_decl = re(&format!(r"\b(?:s32|void)\s+{one}\s*\(\s*s32\s*\)\s*;"));
        let identifiers = format!(r"(?:{flag}|{data}|{pair}|{one})");
        let defines = re(&format!(r"(?m)^[ \t]*#[ \t]*define[^\n]*\b{identifiers}\b"));
        if [&flag_decl, &data_decl, &pair_decl, &one_decl]
            .iter()
            .any(|decl| decl.search(&context, 0).is_none())
            || defines.search(&context, 0).is_some()
            || [&flag, &data].iter().any(|global| {
                // A declaration plus the measured use rules out a shadowing binding here.
                re(&format!(r"\b{global}\b")).find_all(&context).len() != 2
            })
        {
            continue;
        }
        let statement_spans =
            ["guard", "pair_call", "one_call"].map(|key| span(&hit, pattern.names[key]));
        let (start, end) = (statement_spans[0].0, statement_spans[2].1);
        let Some(&(open, close)) = blocks
            .iter()
            .filter(|&&(open, close)| open < start && close >= end)
            .max_by_key(|&&(open, _)| open)
        else {
            continue;
        };
        let block = statements(clean, (open + 1) as isize, close as isize)?;
        if !block.windows(3).any(|run| run == statement_spans) {
            continue;
        }
        let fresh = |base: &str| {
            std::iter::once(base.to_owned())
                .chain((0..).map(|number| format!("{base}{number}")))
                .find(|name| re(&format!(r"\b{name}\b")).search(&context, 0).is_none())
                .unwrap()
        };
        let (payload, mode) = (fresh("payload"), fresh("mode"));
        let (first, second, next) = (text("first"), text("second"), text("next"));
        let indent = text("indent");
        let declaration_space = clean[part.opening + 1..]
            .iter()
            .position(|ch| !ch.is_whitespace())?;
        let declaration_indent: String =
            indentation(clean, (part.opening + 1 + declaration_space) as isize)?
                .iter()
                .collect();
        let head = part.opening + 1;
        let declaration = cs(&format!(
            "\n{declaration_indent}u32 {payload};\n{declaration_indent}u32 {mode};\n"
        ));
        let child = cs(&format!(
            "{mode} = {flag};\n{indent}if ({mode}) {{\n{indent}    {payload} = {data};\n{indent}    {payload} = {first};\n{indent}    {mode} = {second};\n{indent}}} else {{\n{indent}    {payload} = {first};\n{indent}    {mode} = {second};\n{indent}}}\n{indent}{pair}({payload}, {mode});\n{indent}{payload} = {next};\n{indent}{one}({payload});"
        ));
        return Some(edit(
            source,
            &[(head, head, declaration), (start, end, child)],
        ));
    }
    None
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    attempt(source, name, header, asm)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg, header, asm] = args else {
        return None;
    };
    (name == "volatile_branch_call_arguments.variants").then(|| {
        list(
            &variants(&text(source), &text(name_arg), &text(header), &text(asm)),
            |(family, child)| tuple(&[s(family), s(child)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern volatile u32 enabled;
extern volatile s32 input;
s32 emit(s32, s32);
void done(s32);
void run(void) {
    if (enabled != 0) {
        (void) input;
    }
    emit(8, 4);
    done(12);
}";
    const ASM: &str = "lui $a1, %hi(enabled)
lw $a1, %lo(enabled)($a1)
beql $a1, $zero, .Ldone
addiu $a0, $zero, 0x8
lui $a0, %hi(input)
lw $a0, %lo(input)($a0)
addiu $a0, $zero, 8
.Ldone:
jal emit
addiu $a1, $zero, 4
jal done
addiu $a0, $zero, 12";

    #[test]
    fn preserves_the_single_guarded_volatile_read() {
        let output = variants(&cs(SRC), &cs("run"), &[], &cs(ASM));
        assert_eq!(output.len(), 1);
        let child: String = output[0].1.iter().collect();
        assert!(child.contains("mode = enabled;\n    if (mode) {\n        payload = input;"));
        assert_eq!(child.matches("payload = input").count(), 1);
        assert_eq!(child.matches("payload = 8;").count(), 2);
        assert!(child.contains("emit(payload, mode);\n    payload = 12;\n    done(payload);"));
    }

    #[test]
    fn declines_unguarded_or_unproven_argument_paths() {
        let unbraced = SRC.replace("    if (enabled", "    if (external)\n    if (enabled");
        let ordinary = SRC.replace("volatile s32", "s32");
        let shadowed = SRC.replace("void run(void)", "void run(s32 enabled)");
        let unexpected_call = SRC.replace("emit(8, 4)", "emit(8, 5)");
        for source in [unbraced, ordinary, shadowed, unexpected_call] {
            assert!(variants(&cs(&source), &cs("run"), &[], &cs(ASM)).is_empty());
        }
        assert!(variants(&cs(SRC), &cs("run"), &[], &cs(&ASM.replace("beql", "beq"))).is_empty());
    }
}
