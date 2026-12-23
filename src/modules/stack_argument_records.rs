//! Group adjacent decompiler stack locals passed as separate matrix or vector
//! blocks. Target stack-address arguments mark the start of each block.
use super::entry_parameter_copy_repairs::after_declarations;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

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
            "sw" | "swc1" => Some(4),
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

/// The frame offsets the target reads as floats: a callee's output block is only ever loaded, never stored.
fn float_loads(asm: &[char]) -> BTreeSet<(usize, usize)> {
    let load = re(&format!(r"^\$\w+,\s*({NUMBER})\(\$sp\)$"));
    super::target_call_arity_repairs::instructions(asm)
        .into_iter()
        .filter(|(op, _)| op == "lwc1")
        .filter_map(|(_, args)| load.match_at(&args, 0).and_then(|hit| number(group(&args, &hit, 1))))
        .map(|offset| (offset, 4))
        .collect()
}

/// Each callee with the `$sp` offsets the target passes it in `$a0`..`$a3`.
fn stack_calls(asm: &[char]) -> Vec<(String, BTreeMap<usize, usize>)> {
    let argument = re(&format!(r"^\$a([0-3]),\s*\$sp,\s*({NUMBER})$"));
    let code = super::target_call_arity_repairs::instructions(asm);
    let mut calls = vec![];
    let mut set = BTreeMap::new();
    let mut note = |set: &mut BTreeMap<usize, usize>, (op, args): &(String, Vec<char>)| {
        if op == "addiu" {
            if let Some(hit) = argument.match_at(args, 0) {
                if let (Some(n), Some(at)) = (number(group(args, &hit, 1)), number(group(args, &hit, 2))) {
                    set.insert(n, at);
                }
            }
        }
    };
    for (i, instruction) in code.iter().enumerate() {
        if instruction.0 == "jal" {
            let mut passed = std::mem::take(&mut set);
            if let Some(slot) = code.get(i + 1) {
                note(&mut passed, slot);
            }
            calls.push((text(&instruction.1).trim().to_string(), passed));
        } else if i == 0 || code[i - 1].0 != "jal" {
            note(&mut set, instruction);
        }
    }
    calls
}

/// `f32 spD4, spD0;` as one declaration a line, so each scalar can join its block.
fn one_a_line(source: &[char]) -> Option<Vec<char>> {
    let list = re_m(r"^([ \t]*)(s8|u8|s16|u16|s32|u32|f32)[ \t]+(sp[0-9A-Fa-f]+(?:[ \t]*,[ \t]*sp[0-9A-Fa-f]+)+)[ \t]*;");
    let edits: Vec<Edit> = finditer(&list, source, 0, source.len())
        .iter()
        .map(|hit| {
            let (indent, ty) = (text(group(source, hit, 1)), text(group(source, hit, 2)));
            let lines: Vec<String> = text(group(source, hit, 3)).split(',').map(|n| format!("{indent}{ty} {};", n.trim())).collect();
            let (start, end) = span(hit, 0);
            (start, end, cs(&lines.join("\n")))
        })
        .collect();
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    match one_a_line(source) {
        Some(split) => grouped(&split, name, asm),
        None => grouped(source, name, asm),
    }
}

fn grouped(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (starts, mut stores) = evidence(asm);
    let loads = float_loads(asm);
    if starts.is_empty() || stores.is_empty() && loads.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let top = after_declarations(clean, part.opening + 1, part.end);
    let declaration = re_m(&format!(
        r"^[ \t]*(s8|u8|s16|u16|s32|u32|f32)\s+(sp([0-9A-Fa-f]+))(?:\[({NUMBER})\])?\s*;[ \t]*\n?"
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
    // only a float's load says it is in the block
    let floats: BTreeSet<usize> = members.iter().filter(|m| text(&source[m.start..m.end]).trim_start().starts_with("f32")).map(|m| m.offset).collect();
    stores.extend(loads.into_iter().filter(|(offset, _)| floats.contains(offset)));
    members.sort_by_key(|m| m.offset);
    if members.windows(2).any(|m| m[0].offset == m[1].offset) {
        return vec![];
    }
    let body = &clean[top..part.end];
    let mut groups: Vec<Vec<Edit>> = Vec::new();
    // blocks the C never passes, waiting for a call the target gives them to
    let mut unpassed: BTreeMap<usize, (String, Vec<Edit>)> = BTreeMap::new();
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
        if passed {
            groups.push(edits);
        } else {
            unpassed.insert(root.offset, (instance, edits));
        }
    }
    // A call the C gives fewer arguments than the target: `$a1`.. are `$sp` addresses of blocks it never passes.
    let mut added: Vec<Edit> = vec![];
    for (callee, args) in stack_calls(asm) {
        if !callee.chars().all(|c| c.is_alphanumeric() || c == '_') || callee.is_empty() {
            continue;
        }
        let call = re(&format!(r"(?<![\w.>]){callee}\s*\(\s*(&\s*sp([0-9A-Fa-f]+))\s*\)\s*;"));
        let Some(hit) = call.search(body, 0) else { continue };
        let Ok(first) = usize::from_str_radix(&text(group(body, &hit, 2)), 16) else { continue };
        if args.get(&0) != Some(&first) {
            continue;
        }
        let mut more = String::new();
        let mut taken = vec![];
        for n in 1.. {
            let Some(offset) = args.get(&n) else { break };
            let Some((instance, _)) = unpassed.get(offset) else { break };
            more.push_str(&format!(", &{instance}"));
            taken.push(*offset);
        }
        if taken.len() + 1 != args.len() {
            continue;
        }
        for offset in taken {
            if let Some((_, edits)) = unpassed.remove(&offset) {
                groups.push(edits);
            }
        }
        let after = top + span(&hit, 1).1;
        added.push((after, after, cs(&more)));
        // a prototype that names fewer parameters would refuse the call: leave the list open
        let prototype = re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t*]*[ \t*]{callee}[ \t]*\(([^()]*)\)[ \t]*;"));
        if let Some(declared) = prototype.search(&clean[..part.opening], 0) {
            let (start, end) = span(&declared, 1);
            added.push((start, end, vec![]));
        }
    }

    if groups.is_empty() {
        return vec![];
    }
    let mut all = groups.iter().flatten().cloned().collect::<Vec<_>>();
    if !added.is_empty() {
        all.extend(added);
        // one child: a block without its argument, or the argument without its block, is worse
        return vec![(cs(REPAIR_META.module), edit(source, &all))];
    }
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
    fn passes_float_blocks_the_draft_dropped_from_the_call() {
        let src = "void g(f32 *);\nvoid f(void) {\n    f32 sp14, sp10;\n    f32 sp1C, sp18;\n\n    sp18 = 1.0f;\n    sp1C = 2.0f;\n    g(&sp10);\n    h(sp10, sp14);\n}";
        let asm = "swc1 $f0, 0x18($sp)\nswc1 $f2, 0x1C($sp)\naddiu $a0, $sp, 0x10\njal g\naddiu $a1, $sp, 0x18\nlwc1 $f4, 0x10($sp)\nlwc1 $f6, 0x14($sp)";
        let out = variants(&cs(src), &cs("f"), &cs(asm));
        assert_eq!(out.len(), 1);
        let child = text(&out[0].1);
        assert!(child.contains("void g();"), "{child}");
        assert!(child.contains("g(&stackBlock10, &stackBlock18);"), "{child}");
        assert!(child.contains("stackBlock18.sp1C = 2.0f;") && child.contains("h(stackBlock10.sp10, stackBlock10.sp14);"), "{child}");
    }

    #[test]
    fn requires_matching_store_width_for_each_extra_field() {
        let asm = ASM.replace("sw $zero, 0x24", "sh $zero, 0x24");
        let children = variants(&cs(SOURCE), &cs("f"), &cs(&asm));
        assert_eq!(children.len(), 1);
        assert!(!text(&children[0].1).contains("stackBlock10"));
    }
}
