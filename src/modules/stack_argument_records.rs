//! Group adjacent decompiler stack locals passed as separate matrix or vector
//! blocks. Target stack-address arguments mark the start of each block.
use super::entry_parameter_copy_repairs::after_declarations;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_argument_records",
    families: &["stack_argument_records"],
    needs: &["source", "name", "asm"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Debug)]
struct Member {
    name: String,
    offset: usize,
    width: usize,
    array: bool,
    start: usize,
    end: usize,
}

const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|[0-9]+)";

fn text(words: &[char]) -> String {
    words.iter().collect()
}

fn number(s: &[char]) -> Option<usize> {
    let value = text(s);
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16).ok()
    } else {
        value.parse().ok()
    }
}

fn evidence(asm: &[char]) -> (BTreeSet<usize>, BTreeSet<(usize, usize)>) {
    let mut starts = BTreeSet::new();
    let mut stores = BTreeSet::new();
    let argument = re(&format!(r"^\$a[0-3],\s*\$sp,\s*({NUMBER})$"));
    let store = re(&format!(r"^\$\w+,\s*({NUMBER})\(\$sp\)$"));
    for (op, args) in super::target_call_arity_repairs::instructions(asm) {
        if op == "addiu" {
            if let Some(offset) = argument
                .match_at(&args, 0)
                .and_then(|hit| number(group(&args, &hit, 1)))
            {
                starts.insert(offset);
            }
        }
        if let Some(width) = match op.as_str() {
            "sb" => Some(1),
            "sh" => Some(2),
            "sw" => Some(4),
            _ => None,
        } {
            if let Some(offset) = store
                .match_at(&args, 0)
                .and_then(|hit| number(group(&args, &hit, 1)))
            {
                stores.insert((offset, width));
            }
        }
    }
    (starts, stores)
}

fn argument_start(body: &[char], start: usize, end: usize, array: bool) -> Option<usize> {
    let next = body[end..].iter().find(|c| !c.is_whitespace());
    if !matches!(next, Some(')' | ',')) {
        return None;
    }
    let before = body[..start].iter().rposition(|c| !c.is_whitespace())?;
    if body[before] == '&' {
        return body[..before]
            .iter()
            .rev()
            .find(|c| !c.is_whitespace())
            .filter(|c| matches!(c, '(' | ','))
            .map(|_| before);
    }
    (array && matches!(body[before], '(' | ',')).then_some(start)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (starts, stores) = evidence(asm);
    if starts.is_empty() || stores.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let top = after_declarations(clean, part.opening + 1, part.end);
    let declaration = re_m(&format!(
        r"^[ \t]*(s8|u8|s16|u16|s32|u32)\s+(sp([0-9A-Fa-f]+))(?:\[({NUMBER})\])?\s*;[ \t]*\n?"
    ));
    let mut members = Vec::new();
    for decl in finditer(&declaration, clean, part.opening + 1, top) {
        let ty = text(group(clean, &decl, 1));
        let Ok(offset) = usize::from_str_radix(&text(group(clean, &decl, 3)), 16) else {
            continue;
        };
        let array = decl[8].is_some();
        let width: usize = match ty.as_str() {
            "s8" | "u8" => 1,
            "s16" | "u16" => 2,
            _ => 4,
        };
        let elements = if array {
            number(group(clean, &decl, 4)).unwrap_or(0)
        } else {
            1
        };
        let Some(width) = width.checked_mul(elements).filter(|&n| n != 0 && n <= 128) else {
            continue;
        };
        let (start, end) = span(&decl, 0);
        members.push(Member {
            name: text(group(clean, &decl, 2)),
            offset,
            width,
            array,
            start,
            end,
        });
    }
    members.sort_by_key(|m| m.offset);
    if members.windows(2).any(|m| m[0].offset == m[1].offset) {
        return vec![];
    }
    let body = &clean[top..part.end];
    let mut groups: Vec<Vec<Edit>> = Vec::new();
    for (index, root) in members.iter().enumerate() {
        if !starts.contains(&root.offset) {
            continue;
        }
        let mut end = index + 1;
        let mut offset = root.offset + root.width;
        while let Some(next) = members.get(end) {
            if next.offset != offset
                || starts.contains(&next.offset)
                || next.array
                || !stores.contains(&(next.offset, next.width))
            {
                break;
            }
            end += 1;
            offset += next.width;
        }
        if end == index + 1 {
            continue;
        }

        let block = &members[index..end];
        let instance = format!("stackBlock{:X}", root.offset);
        if re(&format!(r"\b{instance}\b")).search(clean, 0).is_some() {
            continue;
        }
        let mut edits = Vec::new();
        let mut passed = false;
        for (n, member) in block.iter().enumerate() {
            let token = re(&format!(r"(?<![\w.>]){}\b", member.name));
            for hit in token.find_all(body) {
                let (start, end) = span(&hit, 0);
                let (start, value) = if n == 0 {
                    if let Some(at) = argument_start(body, start, end, member.array) {
                        passed = true;
                        (at, format!("&{instance}"))
                    } else {
                        (start, format!("{instance}.{}", member.name))
                    }
                } else {
                    (start, format!("{instance}.{}", member.name))
                };
                edits.push((top + start, top + end, cs(&value)));
            }
        }
        if !passed {
            continue;
        }
        let fields = block
            .iter()
            .map(|member| text(&source[member.start..member.end]).trim().to_string())
            .collect::<Vec<_>>()
            .join(" ");
        edits.push((
            root.start,
            root.end,
            cs(&format!("    struct {{ {fields} }} {instance};\n")),
        ));
        edits.extend(block[1..].iter().map(|m| (m.start, m.end, vec![])));
        groups.push(edits);
    }

    if groups.is_empty() {
        return vec![];
    }
    let all = groups.iter().flatten().cloned().collect::<Vec<_>>();
    let mut children = vec![(cs(REPAIR_META.module), edit(source, &all))];
    if groups.len() > 1 {
        children.extend(
            groups
                .into_iter()
                .take(6)
                .map(|edits| (cs(REPAIR_META.module), edit(source, &edits))),
        );
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_argument_records.variants" => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {
    u8 sp10[0x14];
    s32 sp24;
    s16 sp28;
    s16 sp2A;
    fill(sp10);
    sp24 = 0;
    sp28 = 1;
    sp2A = 2;
    draw(sp10, &sp28);
}";
    const ASM: &str = "addiu $a0, $sp, 0x10
sw $zero, 0x24($sp)
sh $v0, 0x28($sp)
sh $v0, 0x2A($sp)
addiu $a1, $sp, 0x28";

    #[test]
    fn groups_two_separately_passed_blocks() {
        let variants = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        let child = text(&variants[0].1);
        assert!(child.contains("struct { u8 sp10[0x14]; s32 sp24; } stackBlock10;"));
        assert!(child.contains("struct { s16 sp28; s16 sp2A; } stackBlock28;"));
        assert!(child.contains("fill(&stackBlock10);"));
        assert!(child.contains("stackBlock10.sp24 = 0;"));
        assert!(child.contains("draw(&stackBlock10, &stackBlock28);"));
    }

    #[test]
    fn requires_matching_store_width_for_each_extra_field() {
        let asm = ASM.replace("sw $zero, 0x24", "sh $zero, 0x24");
        let children = variants(&cs(SOURCE), &cs("f"), &cs(&asm));
        assert_eq!(children.len(), 1);
        assert!(!text(&children[0].1).contains("stackBlock10"));
    }
}
