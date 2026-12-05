//! Separate a byte index from its scaled offset when a guarded call still takes the original byte.
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, strip};
use super::integer_repair_support::{
    address_taken, edit, integer, locals_for, view, View, IDENT, NUMBER,
};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::target_call_arity_repairs::instructions;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "scoped_byte_stride_argument";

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

struct Target {
    callee: String,
    symbol: String,
    stride: i128,
}

fn operands(args: &[char]) -> Vec<String> {
    args.split(|&c| c == ',')
        .map(|p| strip(p).iter().collect())
        .collect()
}

fn coefficient(op: &str, args: &[String], values: &BTreeMap<String, i128>) -> Option<i128> {
    let [_, lhs, rhs] = args else { return None };
    let left = *values.get(lhs)?;
    match op {
        "sll" => {
            let shift = u32::try_from(integer(&cs(rhs))?).ok()?;
            (shift < 16).then(|| left * (1 << shift))
        }
        "addu" => Some(left + values.get(rhs)?),
        "subu" => Some(left - values.get(rhs)?),
        _ => None,
    }
}

fn target_window(ops: &[(String, Text)], call: usize) -> Option<Target> {
    let load = re(r"^\$a0,\s*(?:0|0x0)\((\$\w+)\)$");
    let relocation = re(&format!(r"^%lo\(({IDENT})\)$"));
    // The nearest write of a0 must be the byte load. Accept only a short straight
    // shift/add product, followed by guards which leave a0 alone through the delay slot.
    if ops.get(call + 1)?.0 != "nop" {
        return None;
    }
    let start = (2.max(call.saturating_sub(24))..call)
        .rev()
        .find(|&i| ops[i].0 == "lbu" && load.match_at(&ops[i].1, 0).is_some())?;
    let matched = load.match_at(&ops[start].1, 0)?;
    let base: String = group(&ops[start].1, &matched, 1).iter().collect();
    let address = operands(&ops[start - 1].1);
    let [dest, src, low] = address.as_slice() else {
        return None;
    };
    if ops[start - 1].0 != "addiu" || dest != &base || src != &base || ops[start - 2].0 != "lui" {
        return None;
    }
    let low = cs(low);
    let symbol: String = group(&low, &relocation.match_at(&low, 0)?, 1)
        .iter()
        .collect();
    if operands(&ops[start - 2].1) != [base, format!("%hi({symbol})")] {
        return None;
    }

    let mut values = BTreeMap::from([("$a0".to_owned(), 1)]);
    let mut product_end = start + 1;
    let mut stride = 0;
    for (op, arg) in &ops[start + 1..call] {
        let args = operands(arg);
        let Some(value) = coefficient(op, &args, &values) else {
            break;
        };
        let dest = &args[0];
        if !["$a1", "$v0", "$v1", "$t0", "$t1", "$t2", "$t3"].contains(&dest.as_str())
            || !(1..=0xffff).contains(&value)
        {
            return None;
        }
        values.insert(dest.clone(), value);
        product_end += 1;
        stride = value;
    }
    if stride < 2 {
        return None;
    }
    let offset_register = &operands(&ops[product_end - 1].1)[0];
    let mut offset_uses = 0;
    for (op, arg) in &ops[product_end..call] {
        let args = operands(arg);
        if matches!(op.as_str(), "beq" | "bne" | "beqz" | "bnez" | "nop") {
            continue;
        }
        if !matches!(
            op.as_str(),
            "lui" | "lbu" | "addiu" | "addu" | "andi" | "sltiu"
        ) || args[0] == "$a0"
            || &args[0] == offset_register
        {
            return None;
        }
        if op == "addu" && args[1..].contains(offset_register) {
            offset_uses += 1;
        }
    }
    let callee: String = ops[call].1.iter().collect();
    if offset_uses < 2
        || re(&format!(r"^{IDENT}$"))
            .match_at(&ops[call].1, 0)
            .is_none()
    {
        return None;
    }
    Some(Target {
        callee,
        symbol,
        stride,
    })
}

fn fresh(context: &[char], stem: &str) -> Text {
    for suffix in 0.. {
        let name = if suffix == 0 {
            stem.to_owned()
        } else {
            format!("{stem}_{suffix}")
        };
        if re(&format!(r"\b{name}\b")).search(context, 0).is_none() {
            return cs(&name);
        }
    }
    unreachable!()
}

fn proposal(source: &[char], part: &View, header: &[char], target: Target) -> Option<Text> {
    let clean = &part.clean;
    let Target {
        callee,
        symbol,
        stride,
    } = target;
    let call_name = re(&format!(r"\b{callee}\b"));
    if call_name.find_all(clean).len() != 2 || call_name.search(header, 0).is_some() {
        return None;
    }

    let proto = re(&format!(r"\b(?:s32|int)\s+{callee}\s*\(\s*(void)\s*\)\s*;"));
    let prototype = proto.search(&clean[..part.opening], 0)?;
    let (proto_start, proto_end) = span(&prototype, 1);
    let call = re(&format!(r"\b{callee}\s*\((\s*)\)")).search(clean, part.opening)?;
    let (argument_start, argument_end) = span(&call, 1);

    let arm = re(&format!(
        r"\belse\s*\{{[ \t]*\n([ \t]+)({IDENT})\s*=[ \t]*(\(*\s*\*[^;\n]+)\s*\*\s*({NUMBER});"
    ));
    for matched in finditer(&arm, clean, part.opening, span(&call, 0).0) {
        let (start, statement_end) = span(&matched, 0);
        let opening = start + clean[start..statement_end].iter().position(|&c| c == '{')?;
        let end = close(clean, opening, '{', '}')?;
        let call_start = span(&call, 0).0;
        if end > part.end || !(statement_end..end).contains(&call_start) {
            continue;
        }
        let offset = group(clean, &matched, 2);
        let scope = block_path(part, opening + 1);
        let declarations = locals_for(part);
        let mut matching = declarations.iter().filter(|d| d.name(part) == offset);
        let Some(decl) = matching.next() else {
            continue;
        };
        if matching.next().is_some()
            || decl.end >= start
            || decl.type_(part) != cs("s32")
            || !scope.starts_with(&block_path(part, decl.start))
        {
            continue;
        }
        if integer(group(clean, &matched, 4)) != Some(stride) || address_taken(part.body(), offset)
        {
            continue;
        }
        let offset_name: String = offset.iter().collect();
        let word = re(&format!(r"\b{offset_name}\b"));
        // The old local may have another lifetime in a sibling arm. Keep that
        // lifetime, and only retarget the two address reads in this arm.
        if word.search(clean, end).is_some()
            || re(r"\bgoto\b|\bcase\b|\b[A-Za-z_]\w*\s*:(?!:)")
                .search(&clean[opening..end], 0)
                .is_some()
        {
            continue;
        }
        let expression = strip(group(clean, &matched, 3));
        if !re(r"^\(*\s*\*\s*\(*\s*\(\s*u8\s*\*\s*\)")
            .match_at(expression, 0)
            .is_some()
            || re(r"[,;?:=]|\+\+|--").search(expression, 0).is_some()
            || re(&format!(r"\b{symbol}\b")).find_all(expression).len() != 1
            || word.search(expression, 0).is_some()
        {
            continue;
        }
        let guard = re(r"\bif\s*\(").search(&clean[..call_start], statement_end)?;
        let guard_opening = span(&guard, 0).1 - 1;
        let guard_end = close(clean, guard_opening, '(', ')')?;
        if guard_end >= call_start {
            continue;
        }
        let reads = finditer(&word, clean, statement_end, end);
        let additions = re(r"\+\s*$");
        if reads.len() != 2
            || !reads.iter().all(|read| {
                let pos = span(read, 0).0;
                (guard_opening..guard_end).contains(&pos)
                    && additions.search(&clean[guard_opening..pos], 0).is_some()
            })
        {
            continue;
        }

        let mut context = clean.clone();
        context.extend_from_slice(header);
        let index = fresh(&context, "repair_index");
        let scaled = fresh(&context, "repair_offset");
        let indent: String = group(clean, &matched, 1).iter().collect();
        let index_name: String = index.iter().collect();
        let scaled_name: String = scaled.iter().collect();
        let value: String = expression.iter().collect();
        let scale: String = group(clean, &matched, 4).iter().collect();
        let replacement = format!(
            "s32 {index_name} = {value};\n{indent}s32 {scaled_name} = {index_name} * {scale};"
        );
        let assignment_start = span(&matched, 2).0;
        let mut changes = vec![
            (proto_start, proto_end, cs("s32")),
            (assignment_start, statement_end, cs(&replacement)),
            (argument_start, argument_end, index),
        ];
        for read in reads {
            let (begin, end) = span(&read, 0);
            changes.push((begin, end, scaled.clone()));
        }
        changes.sort_by_key(|edit| edit.0);
        return Some(edit(source, &changes));
    }
    None
}

fn opaque_header(source: &[char], header: &[char]) -> bool {
    let directive = re_m(r"^[ \t]*#");
    let definition = re(&format!(r"[ \t]*define[ \t]+({IDENT})\b"));
    directive.find_all(header).iter().any(|hit| {
        let (_, after_hash) = span(hit, 0);
        let tail = &header[after_hash..];
        let Some(define) = definition.match_at(tail, 0) else {
            return true;
        };
        let name: String = group(tail, &define, 1).iter().collect();
        re(&format!(r"\b{name}\b")).search(source, 0).is_some()
    })
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    if !re(r"\blbu\s+\$a0\b").search(asm, 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let header = blank(header);
    if re(r"\b(?:asm|__asm__|volatile)\b|#")
        .search(&part.clean, 0)
        .is_some()
        || opaque_header(&part.clean, &header)
    {
        return vec![];
    }
    let ops = instructions(asm);
    ops.iter()
        .enumerate()
        .filter(|(index, (op, args))| {
            op == "jal"
                && ops.iter().enumerate().all(|(other, (op, other_args))| {
                    index == &other || op != "jal" || args != other_args
                })
        })
        .filter_map(|(index, _)| target_window(&ops, index))
        .filter_map(|target| proposal(source, &part, &header, target))
        .take(4)
        .map(|source| (cs(FAMILY), source))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg, asm, header] = args else {
        return None;
    };
    if name != "scoped_byte_stride_argument.variants" {
        return None;
    }
    let candidates = variants(&text(source), &text(name_arg), &text(asm), &text(header));
    Some(list(&candidates, |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 choose(void);
extern u8 selector;
extern u8 table_a[], table_b[];
s32 process(int fallback) {
    s32 shared;
    if (fallback) {
        shared = 2;
        return shared;
    }
    else {
        shared = (*((u8 *) (((char *) (&selector)) + 0))) * 12;
        if (*(table_a + shared) && *(table_b + shared)) {
            if (choose() >= 8) {
                return 1;
            }
        }
    }
    return 0;
}";
    const ASM: &str = "lui $s0, %hi(selector)
addiu $s0, $s0, %lo(selector)
lbu $a0, 0($s0)
sll $v0, $a0, 1
addu $v0, $v0, $a0
sll $a1, $v0, 2
lui $at, %hi(table_a)
addu $at, $at, $a1
lbu $v0, %lo(table_a)($at)
beqz $v0, .Lreturn
nop
lui $at, %hi(table_b)
addu $at, $at, $a1
lbu $v0, %lo(table_b)($at)
beqz $v0, .Lreturn
nop
jal choose
nop";

    fn repair(source: &str, asm: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("process"), &cs(asm), &cs(header))
    }

    #[test]
    fn keeps_the_byte_argument_and_confines_the_stride_to_its_branch() {
        let result = repair(SOURCE, ASM, "#define UNRELATED 1\n");
        assert_eq!(result.len(), 1);
        let after: String = result[0].1.iter().collect();
        assert_eq!(
            after,
            SOURCE
                .replace("choose(void)", "choose(s32)")
                .replace(
                    "shared = (*((u8 *) (((char *) (&selector)) + 0))) * 12;",
                    "s32 repair_index = (*((u8 *) (((char *) (&selector)) + 0)));\n        s32 repair_offset = repair_index * 12;",
                )
                .replace(" + shared", " + repair_offset")
                .replace("choose()", "choose(repair_index)")
        );
    }

    #[test]
    fn declines_a_different_stride_or_clobbered_byte() {
        assert!(repair(SOURCE, &ASM.replace("$v0, 2", "$v0, 3"), "").is_empty());
        assert!(repair(
            SOURCE,
            &ASM.replace("jal choose", "addiu $a0, $zero, 4\njal choose"),
            ""
        )
        .is_empty());
        assert!(repair(
            SOURCE,
            &ASM.replace("jal choose\nnop", "jal choose\naddiu $a0, $zero, 4"),
            ""
        )
        .is_empty());
    }

    #[test]
    fn declines_an_outgoing_read_or_conflicting_prototype() {
        assert!(repair(&SOURCE.replace("return 0;", "return shared;"), ASM, "").is_empty());
        assert!(repair(SOURCE, ASM, "s32 choose(void);").is_empty());
        assert!(repair(SOURCE, ASM, "#define selector different").is_empty());
    }
}
