//! Recover a byte-aligned aggregate assignment from an aligned/unaligned pair
//! of fixed-size block-copy loops with an early return. Both ranges must be
//! disjoint relative to the same base, and both target loops must agree.

use super::arm_flow_kit::matching;
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Row = (String, String);

const FAMILY: &str = "disjoint_block_move_return";
const WORD: &str = r"(?:s32|int|signed\s+int)";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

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

struct Layout {
    destination: usize,
    source: usize,
    end: usize,
    step: usize,
}

impl Layout {
    fn size(&self) -> Option<usize> {
        let size = self.end.checked_sub(self.source)?;
        (size > 0
            && self.step != 0
            && size % self.step == 0
            && (self.destination.checked_add(size)? <= self.source || self.end <= self.destination))
            .then_some(size)
    }
}

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn number(text: &str) -> Option<usize> {
    text.strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .map_or_else(
            || text.parse().ok(),
            |hex| usize::from_str_radix(hex, 16).ok(),
        )
        .filter(|&n| n <= i16::MAX as usize)
}

fn source_loop(
    body: &[char],
    at: usize,
    dst: &str,
    src: &str,
    end: &str,
    unaligned: bool,
) -> Option<(usize, usize)> {
    let open = re(r"\s*do\s*\{").match_at(body, at)?;
    let mut at = span(&open, 0).1;
    let kind = if unaligned { "M2C_UNK" } else { "s32" };
    let field = |cursor| format!(r"M2C_FIELD\(\s*{cursor}\s*,\s*{kind}\s*\*\s*,\s*({NUMBER})\s*\)");
    let rhs = if unaligned {
        format!(r"M2C_UNALIGNED32\(\s*{}\s*\)", field(src))
    } else {
        format!(r"(?:\(\s*s32\s*\)\s*)?{}", field(src))
    };
    let store = re(&format!(r"\s*{}\s*=\s*{rhs}\s*;", field(dst)));
    let mut words = 0;
    while let Some(hit) = store.match_at(body, at) {
        if words == 8
            || number(&string(group(body, &hit, 1))) != Some(words * 4)
            || number(&string(group(body, &hit, 2))) != Some(words * 4)
        {
            return None;
        }
        at = span(&hit, 0).1;
        words += 1;
    }
    let exit = re(&format!(
        r"\s*{src}\s*\+=\s*({NUMBER})\s*;\s*{dst}\s*\+=\s*({NUMBER})\s*;\s*\}}\s*while\s*\(\s*{src}\s*!=\s*{end}\s*\)\s*;"
    ));
    let found = exit.match_at(body, at)?;
    let stride = words * 4;
    if stride == 0
        || [1, 2]
            .iter()
            .any(|&i| number(&string(group(body, &found, i))) != Some(stride))
    {
        return None;
    }
    Some((stride, span(&found, 0).1))
}

fn operands(row: &Row) -> impl Iterator<Item = &str> {
    row.1.split(',').map(str::trim)
}

fn addiu(row: &Row, dest: &str, from: &str, distance: usize) -> bool {
    let args = operands(row).collect::<Vec<_>>();
    row.0 == "addiu"
        && matches!(args.as_slice(), [d, s, n] if *d == dest && *s == from && number(n) == Some(distance))
}

fn label_at(asm: &[char], label: &str, at: usize) -> bool {
    let mut index = 0;
    for line in asm.split(|&c| c == '\n') {
        if string(line).trim().strip_suffix(':') == Some(label) {
            return index == at;
        }
        index += instructions(line).len();
    }
    false
}

fn memory(row: &Row, op: &str, base: &str, displacement: usize) -> Option<String> {
    if row.0 != op {
        return None;
    }
    let args = operands(row).collect::<Vec<_>>();
    let [reg, operand] = args.as_slice() else {
        return None;
    };
    let (n, ptr) = operand.strip_suffix(')')?.split_once('(')?;
    (reg.starts_with('$')
        && ptr == base
        && number(if n.is_empty() { "0" } else { n }) == Some(displacement))
    .then(|| (*reg).to_string())
}

fn target_loop(
    rows: &[Row],
    asm: &[char],
    start: usize,
    stride: usize,
    [src, dst, end]: [&str; 3],
    unaligned: bool,
) -> Option<usize> {
    let mut at = start;
    let words = stride / 4;
    let mut regs = Vec::with_capacity(words);
    for word in 0..words {
        let n = word * 4;
        let reg = memory(rows.get(at)?, if unaligned { "lwl" } else { "lw" }, src, n)?;
        at += 1;
        if [src, dst, end, "$ra", "$zero", "$sp"].contains(&reg.as_str()) || regs.contains(&reg) {
            return None;
        }
        if unaligned {
            if memory(rows.get(at)?, "lwr", src, n + 3)? != reg {
                return None;
            }
            at += 1;
        }
        regs.push(reg);
    }
    for (word, reg) in regs.iter().enumerate() {
        let n = word * 4;
        if memory(rows.get(at)?, if unaligned { "swl" } else { "sw" }, dst, n)? != *reg {
            return None;
        }
        at += 1;
        if unaligned {
            if memory(rows.get(at)?, "swr", dst, n + 3)? != *reg {
                return None;
            }
            at += 1;
        }
    }
    let [step_src, branch, step_dst, ret, slot] = rows.get(at..at + 5)? else {
        return None;
    };
    let args = operands(branch).collect::<Vec<_>>();
    let [lhs, rhs, label] = args.as_slice() else {
        return None;
    };
    if !addiu(step_src, src, src, stride)
        || branch.0 != "bne"
        || !((*lhs == src && *rhs == end) || (*lhs == end && *rhs == src))
        || !label_at(asm, label, start)
        || !addiu(step_dst, dst, dst, stride)
        || ret.0 != "jr"
        || ret.1 != "$ra"
        || slot.0 != "nop"
    {
        return None;
    }
    Some(at + 5)
}

fn target_matches(asm: &[char], layout: &Layout) -> bool {
    let rows: Vec<_> = instructions(asm)
        .into_iter()
        .map(|(op, args)| (op, string(&args)))
        .collect();
    let Some([dst_init, src_init, or, mask, branch, end_init]) = rows.get(..6) else {
        return false;
    };
    let [Some(dst), Some(src), Some(end), Some(test)] =
        [dst_init, src_init, end_init, or].map(|r| operands(r).next())
    else {
        return false;
    };
    let args = operands(branch).collect::<Vec<_>>();
    let [reg, align_label] = args.as_slice() else {
        return false;
    };
    let mask_args = operands(mask).collect::<Vec<_>>();
    let [mask_dst, mask_src, bits] = mask_args.as_slice() else {
        return false;
    };
    if [dst, src, test, *reg].contains(&"$a0")
        || [dst, src, end, test, *reg]
            .iter()
            .any(|r| ["$zero", "$ra", "$sp"].contains(r))
        || dst == src
        || dst == end
        || src == end
        || [dst, src, end].contains(&test)
        || !addiu(dst_init, dst, "$a0", layout.destination)
        || !addiu(src_init, src, "$a0", layout.source)
        || !addiu(end_init, end, "$a0", layout.end)
        || or.0 != "or"
        || !(operands(or).eq([test, src, dst]) || operands(or).eq([test, dst, src]))
        || mask.0 != "andi"
        || *mask_dst != *reg
        || *mask_src != test
        || number(bits) != Some(3)
        || [src, dst].contains(reg)
        || branch.0 != "beqz"
    {
        return false;
    }
    let regs = [src, dst, end];
    let Some(aligned) = target_loop(&rows, asm, 6, layout.step, regs, true) else {
        return false;
    };
    label_at(asm, align_label, aligned)
        && target_loop(&rows, asm, aligned, layout.step, regs, false) == Some(rows.len())
}

fn standard_types(context: &[char]) -> bool {
    for (name, canonical) in [
        ("s8", r"^typedef\s+signed\s+char\s+s8\s*;$"),
        ("s32", r"^typedef\s+(?:signed\s+)?int\s+s32\s*;$"),
        ("M2C_UNK", r"^typedef\s+s32\s+M2C_UNK\s*;$"),
    ] {
        let aliases = re(&format!(r"\btypedef\b[^;]*\b{name}\s*;")).find_all(context);
        let canonical = re(canonical);
        if aliases.is_empty()
            || aliases
                .iter()
                .any(|m| !canonical.match_at(group(context, m, 0), 0).is_some())
        {
            return false;
        }
    }
    let field = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\n]*").find_all(context);
    !field.is_empty()
        && field.iter().all(|m| {
            group(context, m, 0)
                .iter()
                .copied()
                .filter(|c| !c.is_whitespace())
                .eq(
                    "#defineM2C_FIELD(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))"
                        .chars(),
                )
        })
}

fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let close = matching(&part.clean, part.opening)?;
    let body = &part.clean[part.opening + 1..close];
    let prefix = &part.clean[..part.opening];
    let function = string(&super::escape(name));
    let signature = re_m(&format!(
        r"^([ \t]*)void\s+{function}\s*\(\s*{WORD}\s+({IDENT})\s*\)\s*\Z"
    ));
    let head = signature.search(prefix, 0)?;
    let base = string(group(prefix, &head, 2));
    let init = format!(r"\s*({IDENT})\s*=\s*{base}\s*\+\s*({NUMBER})\s*;");
    let starts = re(&format!(
        r"^\s*{WORD}\s+({IDENT})\s*;\s*{WORD}\s+({IDENT})\s*;\s*{WORD}\s+({IDENT})\s*;{init}{init}{init}"
    ));
    let m = starts.match_at(body, 0)?;
    let get = |i| string(group(body, &m, i));
    let (dst, src, end) = (get(4), get(6), get(8));
    let declared = BTreeSet::from([get(1), get(2), get(3)]);
    if declared != BTreeSet::from([dst.clone(), src.clone(), end.clone()])
        || declared.len() != 3
        || declared.contains(&base)
    {
        return None;
    }
    let align = re(&format!(
        r"\s*if\s*\(\s*\(\s*(?:{src}\s*\|\s*{dst}|{dst}\s*\|\s*{src})\s*\)\s*&\s*3\s*\)\s*\{{"
    ));
    let guard = align.match_at(body, span(&m, 0).1)?;
    let (step, fallthrough) = source_loop(body, span(&guard, 0).1, &dst, &src, &end, true)?;
    let early_return = re(r"\s*return\s*;\s*\}").match_at(body, fallthrough)?;
    let (aligned_step, done) =
        source_loop(body, span(&early_return, 0).1, &dst, &src, &end, false)?;
    let layout = Layout {
        destination: number(&get(5))?,
        source: number(&get(7))?,
        end: number(&get(9))?,
        step,
    };
    let size = layout.size()?;
    if aligned_step != step
        || body[done..].iter().any(|ch| !ch.is_whitespace())
        || !target_matches(asm, &layout)
        || re(r"/[*/]")
            .search(&source[part.opening + 1..close], 0)
            .is_some()
    {
        return None;
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    if !standard_types(&context) {
        return None;
    }
    let conflicting_macros = re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:{base}|{dst}|{src}|{end}|s32|s8|M2C_UNK|M2C_UNALIGNED32)\b"
    ));
    if conflicting_macros.search(&context, 0).is_some() {
        return None;
    }
    let mut record = "BlockCopy".to_string();
    while re(&format!(r"\b{record}\b")).search(&context, 0).is_some() {
        record.push('_');
    }
    let decl_at = span(&head, 0).0;
    let indent = string(group(prefix, &head, 1));
    let block = format!("{indent}typedef struct {{\n{indent}    unsigned char data[0x{size:X}];\n{indent}}} {record};\n\n");
    let copy = format!(
        "\n{indent}    *({record} *)({base} + {}) = *({record} *)({base} + {});\n{indent}",
        get(5),
        get(7)
    );
    Some(edit(
        source,
        &[
            (decl_at, decl_at, cs(&block)),
            (part.opening + 1, close, cs(&copy)),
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
        "disjoint_block_move_return.variants" if a.len() == 4 => Some(list(
            &variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed int s32;\ntypedef signed char s8;\n";
    const SOURCE: &str = r#"
typedef s32 M2C_UNK;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void copy(s32 base) {
    s32 to;
    s32 from;
    s32 end;

    to = base + 0x16;
    from = base + 0x36;
    end = base + 0x56;
    if ((from | to) & 3) {
        do {
            M2C_FIELD(to, M2C_UNK *, 0) = M2C_UNALIGNED32(M2C_FIELD(from, M2C_UNK *, 0));
            M2C_FIELD(to, M2C_UNK *, 4) = M2C_UNALIGNED32(M2C_FIELD(from, M2C_UNK *, 4));
            from += 8;
            to += 8;
        } while (from != end);
        return;
    }
    do {
        M2C_FIELD(to, s32 *, 0) = (s32) M2C_FIELD(from, s32 *, 0);
        M2C_FIELD(to, s32 *, 4) = M2C_FIELD(from, s32 *, 4);
        from += 8;
        to += 8;
    } while (from != end);
}
"#;
    const ASM: &str = r#"
    addiu $a1, $a0, 0x16
    addiu $v1, $a0, 0x36
    or $v0, $v1, $a1
    andi $v0, $v0, 3
    beqz $v0, .Laligned
    addiu $a0, $a0, 0x56
.Lunaligned:
    lwl $a2, 0($v1)
    lwr $a2, 3($v1)
    lwl $a3, 4($v1)
    lwr $a3, 7($v1)
    swl $a2, 0($a1)
    swr $a2, 3($a1)
    swl $a3, 4($a1)
    swr $a3, 7($a1)
    addiu $v1, $v1, 8
    bne $v1, $a0, .Lunaligned
    addiu $a1, $a1, 8
    jr $ra
    nop
.Laligned:
    lw $a2, ($v1)
    lw $a3, 4($v1)
    sw $a2, ($a1)
    sw $a3, 4($a1)
    addiu $v1, $v1, 8
    bne $v1, $a0, .Laligned
    addiu $a1, $a1, 8
    jr $ra
    nop
"#;

    fn run(source: &str, target: &str, header: &str) -> Option<String> {
        rewrite(&cs(source), &cs("copy"), &cs(target), &cs(header)).map(|t| string(&t))
    }

    #[test]
    fn folds_both_loops_into_a_byte_aligned_record_with_the_exact_extent() {
        let child = run(SOURCE, ASM, HEADER).unwrap();
        assert!(child.contains("unsigned char data[0x20];"));
        assert!(child.contains("*(BlockCopy *)(base + 0x16) = *(BlockCopy *)(base + 0x36);"));
        assert!(!child.contains("M2C_UNALIGNED32"));
    }

    #[test]
    fn rejects_overlap_and_bytes_not_covered_by_complete_iterations() {
        for (before, after) in [("0x16", "0x17"), ("0x56", "0x55"), ("0x56", "0x36")] {
            let source = SOURCE.replace(before, after);
            let asm = ASM.replace(before, after);
            assert!(run(&source, &asm, HEADER).is_none());
        }
    }

    #[test]
    fn requires_both_aligned_and_unaligned_target_paths_to_be_verified() {
        for asm in [
            ASM.replace("lwr $a3, 7($v1)", "lwr $a3, 6($v1)"),
            ASM.replace("sw $a3, 4($a1)", "sw $a2, 4($a1)"),
            ASM.replace("bne $v1, $a0, .Lunaligned", "bne $v1, $a0, .Laligned"),
            ASM.replace("addiu $a1, $a0, 0x16", "addiu $a0, $a0, 0x16"),
            ASM.replace("andi $v0, $v0, 3", "andi $v0, $v0, 7"),
        ] {
            assert!(run(SOURCE, &asm, HEADER).is_none());
        }
    }

    #[test]
    fn preserves_noncopy_statements_and_custom_access_semantics_by_declining() {
        for source in [
            SOURCE.replace("        return;", "        notify();\n        return;"),
            SOURCE.replace("to += 8;", "to += 4;"),
            SOURCE.replace("((s8 *)(expr) + (offset))", "((s8 *)(expr) - (offset))"),
        ] {
            assert!(run(&source, ASM, HEADER).is_none());
        }
        let custom = "#define M2C_UNALIGNED32(x) device_read(x)\ntypedef signed int s32;\n";
        assert!(run(SOURCE, ASM, custom).is_none());
        let wide_byte_alias = HEADER.replace("signed char s8", "int s8");
        assert!(run(SOURCE, ASM, &wide_byte_alias).is_none());
    }
}
