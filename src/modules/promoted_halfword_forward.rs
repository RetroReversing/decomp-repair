//! Give two forwarded halfwords a narrow mode inside an old-style definition.
//! A prototype with the original wide argument types keeps the call contract:
//! unsigned short parameters in that definition arrive as promoted signed int.

use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "promoted_halfword_forward";
const MASK: &str = r"(?:0[xX][fF]{4}|65535)";
const SIGNED_WORD: &str = r"(?:s32|int|signed[ \t]+int)";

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

fn valid_word_type(ty: &str, context: &[char]) -> bool {
    match ty {
        "int" | "signed int" | "unsigned int" => true,
        "s32" => re(r"\btypedef\s+(?:signed\s+)?int\s+s32\s*;")
            .search(context, 0)
            .is_some(),
        "u32" => re(r"\btypedef\s+unsigned\s+int\s+u32\s*;")
            .search(context, 0)
            .is_some(),
        "M2C_UNK" => {
            valid_word_type("s32", context)
                && re(r"\btypedef\s+s32\s+M2C_UNK\s*;")
                    .search(context, 0)
                    .is_some()
        }
        _ => false,
    }
}

fn masks_saved_arguments(asm: &[char], callee: &str) -> bool {
    let rows = instructions(asm);
    let reg = r"(\$s[0-7])";
    let branch = |op: &str| op.starts_with('b') || matches!(op, "j" | "jr" | "jalr");
    let store = |op: &str| {
        matches!(
            op,
            "sb" | "sh" | "sw" | "sd" | "swl" | "swr" | "sdl" | "sdr"
        )
    };
    let writes = |op: &str, args: &[char], dest: &[char]| {
        let first = args.split(|&ch| ch == ',').next().unwrap_or(&[]);
        !branch(op) && !store(op) && first == dest
    };
    let Some(first_call) = rows.iter().position(|(op, _)| op == "jal") else {
        return false;
    };
    let Some(call) = rows
        .iter()
        .position(|(op, args)| op == "jal" && *args == cs(callee))
    else {
        return false;
    };
    if call <= first_call || rows[..call].iter().any(|(op, _)| branch(op)) {
        return false;
    }
    let Some(previous_call) = rows[..call].iter().rposition(|(op, _)| op == "jal") else {
        return false;
    };
    for arg in [0, 1] {
        let capture = re(&format!(r"^{reg},\s*\$a{arg}(?:,\s*\$zero)?$"));
        let Some((saved_at, saved)) =
            rows[..first_call]
                .iter()
                .enumerate()
                .find_map(|(i, (op, args))| {
                    if !matches!(op.as_str(), "addu" | "or" | "move") {
                        return None;
                    }
                    capture.match_at(args, 0).map(|m| (i, group(args, &m, 1)))
                })
        else {
            return false;
        };
        if rows[..saved_at]
            .iter()
            .any(|(op, args)| writes(op, args, &cs(&format!("$a{arg}"))))
        {
            return false;
        }
        let mask = re(&format!(
            r"^\$a{arg},\s*{},\s*{MASK}$",
            string(&super::escape(saved))
        ));
        let Some(masked_at) = (previous_call + 2..call)
            .rev()
            .find(|&i| rows[i].0 == "andi" && mask.match_at(&rows[i].1, 0).is_some())
        else {
            return false;
        };
        if rows[saved_at + 1..masked_at]
            .iter()
            .any(|(op, args)| writes(op, args, saved))
            || rows[masked_at + 1..=(call + 1).min(rows.len() - 1)]
                .iter()
                .any(|(op, args)| writes(op, args, &cs(&format!("$a{arg}"))))
        {
            return false;
        }
    }
    true
}

fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body = part.body();
    let function = string(&super::escape(name));
    let spelling = re_m(&format!(
        r"^([ \t]*)(void)[ \t]+{function}[ \t]*\(([^()\n;{{}}]+)\)\s*\Z"
    ));
    let prefix = &clean[..part.opening];
    let head = spelling.search(prefix, 0)?;
    let args = group(prefix, &head, 3);
    let indent = string(group(prefix, &head, 1));
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(clean);
    if re(&format!(r"\b{function}\b")).find_all(&context).len() != 1
        || !re(r"\btypedef\s+unsigned\s+short(?:\s+int)?\s+u16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return None;
    }
    let parameter = re(&format!(
        r"^\s*((?:{SIGNED_WORD}|unsigned[ \t]+int|u32|M2C_UNK))\s+({IDENT})\s*$"
    ));
    let mut parameters = vec![];
    for field in args.split(|&ch| ch == ',') {
        let m = parameter.match_at(field, 0)?;
        let ty = string(group(field, &m, 1))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !valid_word_type(&ty, &context) {
            return None;
        }
        let arg = string(group(field, &m, 2));
        parameters.push((ty, arg));
    }
    let [(a_type, a), (b_type, b), ..] = parameters.as_slice() else {
        return None;
    };
    if ![a_type, b_type]
        .iter()
        .all(|s| matches!(s.as_str(), "s32" | "int" | "signed int"))
    {
        return None;
    }
    let directives = re_m(r"^[ \t]*#[^\n]*");
    let type_macros = re_m(r"^[ \t]*#[ \t]*define[ \t]+(?:u16|s32|u32|M2C_UNK)\b");
    let forbidden = re(&format!(r"\b(?:{a}|{b})\b|##|\\[ \t]*$"));
    if type_macros.search(&context, 0).is_some()
        || directives
            .find_all(&context)
            .iter()
            .any(|m| forbidden.search(group(&context, m, 0), 0).is_some())
        || [a, b]
            .iter()
            .any(|arg| re(&format!(r"\b{arg}\b")).find_all(body).len() != 1)
    {
        return None;
    }
    let masked = |arg| format!(r"(?:{arg}\s*&\s*{MASK}|\(\s*{arg}\s*&\s*{MASK}\s*\))");
    let call_pattern = re_m(&format!(
        r"^[ \t]*({IDENT})\s*\(\s*({})\s*,\s*({})\s*[,)]",
        masked(a),
        masked(b)
    ));
    let call = call_pattern.search(body, 0)?;
    let callee = string(group(body, &call, 1));
    let prototype = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?{IDENT}[ \t]+{callee}\s*\(\s*{SIGNED_WORD}(?:\s+{IDENT})?\s*,\s*{SIGNED_WORD}(?:\s+{IDENT})?\s*[,)]"
    ));
    if !prototype.search(&context, 0).is_some() || !masks_saved_arguments(asm, &callee) {
        return None;
    }
    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{callee}\b"));
    if macro_name.search(&context, 0).is_some() {
        return None;
    }
    let prototype = parameters
        .iter()
        .map(|(ty, _)| ty.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let names = parameters
        .iter()
        .map(|(_, n)| n.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let private_declarations: String = parameters
        .iter()
        .enumerate()
        .map(|(i, (ty, name))| {
            let private_type = if i < 2 { "u16" } else { ty };
            format!("{indent}    {private_type} {name};\n")
        })
        .collect();
    let definition = format!(
        "{indent}void {function}({prototype});\n{indent}void {function}({names})\n{private_declarations}{indent}"
    );
    let body_at = part.opening + 1;
    let (a0, a1) = span(&call, 2);
    let (b0, b1) = span(&call, 3);
    Some(edit(
        source,
        &[
            (span(&head, 0).0, part.opening, cs(&definition)),
            (body_at + a0, body_at + a1, cs(a)),
            (body_at + b0, body_at + b1, cs(b)),
        ],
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
        "promoted_halfword_forward.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        "typedef unsigned short u16;\ntypedef signed int s32;\n#define SIZE(x) ((s32) sizeof(x))\n";
    const SOURCE: &str = r#"
void start(void);
void consume(s32, s32, s32);

void forward(s32 col, s32 row, s32 mode) {
    start();
    consume(col & 0xFFFF, (row & 65535), mode);
}
"#;
    const ASM: &str = r#"
    move $s0, $a0
    move $s1, $a1
    move $s2, $a2
    jal start
    nop
    andi $a0, $s0, 0xffff
    andi $a1, $s1, 65535
    jal consume
    move $a2, $s2
"#;

    fn repair(source: &str, asm: &str, header: &str) -> Option<String> {
        rewrite(&cs(source), &cs("forward"), &cs(asm), &cs(header)).map(|text| string(&text))
    }

    #[test]
    fn retains_the_promoted_prototype_and_removes_only_the_forwarded_masks() {
        let child = repair(SOURCE, ASM, HEADER).unwrap();
        assert!(child.contains(
            "void forward(s32, s32, s32);\nvoid forward(col, row, mode)\n    u16 col;\n    u16 row;\n    s32 mode;\n{"
        ));
        assert!(child.contains("consume(col, row, mode);"));
    }

    #[test]
    fn wider_uses_incompatible_types_and_macros_are_rejected() {
        for bad in [
            SOURCE.replace("    start();", "    start(col);"),
            SOURCE.replace("s32 col, s32 row", "u32 col, s32 row"),
            SOURCE.replace("s32 mode)", "short mode)"),
            SOURCE.replace("row & 65535", "row & 65535U"),
            SOURCE.replace(
                "void consume(s32, s32, s32);",
                "#define consume(col, row, mode) replace(col, row, mode)",
            ),
        ] {
            assert!(repair(&bad, ASM, HEADER).is_none(), "{bad}");
        }
        assert!(repair(SOURCE, ASM, "typedef unsigned int u16;").is_none());
    }

    #[test]
    fn requires_both_incoming_registers_reaching_the_same_call() {
        for bad in [
            ASM.replace("andi $a1, $s1", "andi $a1, $s0"),
            ASM.replace("move $s1, $a1", "move $s1, $a0"),
            ASM.replace("jal consume", "jal other"),
            ASM.replace(
                "andi $a1, $s1, 65535",
                "andi $a1, $s1, 65535\n    jal start\n    nop",
            ),
            ASM.replace("move $a2, $s2", "move $a0, $s2"),
        ] {
            assert!(repair(SOURCE, &bad, HEADER).is_none(), "{bad}");
        }
    }
}
