//! Recover a loop's current halfword when the target compares and stores it but the C store uses the entry snapshot.
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, span};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "target_loop_minimum_carrier";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Instruction<'a> {
    opcode: &'a str,
    args: Vec<&'a str>,
}

fn listing(text: &str) -> (Vec<Instruction<'_>>, BTreeMap<&str, usize>) {
    let mut code = Vec::new();
    let mut labels = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.split_once("*/").map_or(raw, |(_, tail)| tail).trim();
        let line = line.split_once('#').map_or(line, |(head, _)| head).trim();
        if let Some(label) = line.strip_suffix(':') {
            labels.insert(label, code.len());
        } else if !line.is_empty() && !line.starts_with('.') {
            let end = line.find(char::is_whitespace).unwrap_or(line.len());
            code.push(Instruction {
                opcode: &line[..end],
                args: line[end..]
                    .split(',')
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .collect(),
            });
        }
    }
    (code, labels)
}

// An unknown instruction or a control transfer obstructs the register proof.
fn preserves(instructions: &[Instruction<'_>], registers: &[&str]) -> bool {
    instructions.iter().all(|insn| match insn.opcode {
        "nop" | "sb" | "sh" | "sw" => true,
        "move" | "addu" | "addiu" | "subu" | "and" | "andi" | "or" | "ori" | "xor" | "sll"
        | "sra" | "srl" | "slt" | "sltu" | "lui" | "lb" | "lbu" | "lh" | "lhu" | "lw" => insn
            .args
            .first()
            .is_some_and(|dst| !registers.contains(dst)),
        _ => false,
    })
}

fn sign_shift(amount: &str) -> bool {
    matches!(amount, "16" | "0x10")
}

fn materializes_address(insn: &Instruction<'_>, operand: &str, low: &str, high: &str) -> bool {
    let Some(base) = operand.strip_prefix(low).and_then(|s| s.strip_suffix(')')) else {
        return false;
    };
    insn.opcode == "lui" && insn.args == [base, high]
}

fn proves_current_halfword(assembly: &str, minimum: &str) -> bool {
    let (code, labels) = listing(assembly);
    let address = format!("%lo({minimum})(");
    let high = format!("%hi({minimum})");
    let mut matches = 0;
    for (index, test) in code.windows(6).enumerate() {
        let [read, compare, guard, delay, address_high, store] = test else {
            unreachable!()
        };
        let (
            [loaded, read_mem],
            [predicate, current, bound],
            [guard_reg, skip],
            [carrier, store_mem],
        ) = (
            read.args.as_slice(),
            compare.args.as_slice(),
            guard.args.as_slice(),
            store.args.as_slice(),
        )
        else {
            continue;
        };
        if read.opcode != "lh"
            || compare.opcode != "slt"
            || guard.opcode != "beqz"
            || delay.opcode != "nop"
            || address_high.opcode != "lui"
            || store.opcode != "sh"
            || loaded != bound
            || current == loaded
            || carrier == current
            || carrier == loaded
            || predicate != guard_reg
            || carrier == predicate
            || address_high.args.first() == Some(carrier)
            || index == 0
            || !materializes_address(&code[index - 1], read_mem, &address, &high)
            || !materializes_address(address_high, store_mem, &address, &high)
            || labels.get(skip) != Some(&(index + test.len()))
        {
            continue;
        }
        let after_store = index + test.len();
        let tail_limit = code.len().min(after_store + 80);
        for (n, reload_and_shift) in code[after_store..tail_limit].windows(2).enumerate() {
            let [reload, shift] = reload_and_shift else {
                unreachable!()
            };
            let [shifted, input, amount] = shift.args.as_slice() else {
                continue;
            };
            if reload.opcode != "lhu"
                || reload.args.first() != Some(carrier)
                || shift.opcode != "sll"
                || input != carrier
                || !sign_shift(amount)
                || !preserves(&code[after_store..after_store + n], &[])
            {
                continue;
            }
            let from = after_store + n + 2;
            for (distance, edge) in code[from..tail_limit].windows(2).enumerate() {
                let [branch, delay] = edge else {
                    unreachable!()
                };
                let [_, destination] = branch.args.as_slice() else {
                    continue;
                };
                let [dst, src, amount] = delay.args.as_slice() else {
                    continue;
                };
                let Some(&head) = labels.get(destination) else {
                    continue;
                };
                if branch.opcode == "bnez"
                    && delay.opcode == "sra"
                    && dst == current
                    && src == shifted
                    && sign_shift(amount)
                    && head < index
                    && preserves(&code[from..from + distance], &[carrier, shifted])
                    && preserves(&code[head..index], &[carrier, current])
                {
                    matches += 1;
                }
            }
        }
    }
    matches == 1
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if asm.is_empty()
        || re(r"\b(?:goto|volatile|switch)\b")
            .search(part.body(), 0)
            .is_some()
    {
        return vec![];
    }
    let locals = locals_for(&part);
    let guard = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*<\s*({IDENT})\s*\)\s*\{{\s*\2\s*=\s*(\(\s*s16\s*\)\s*(?:\(\s*)?({IDENT})(?:\s*&\s*0x[Ff]{{4}}[uU]?)?\s*\)?)\s*;\s*\}}"
    ));
    let while_head = re(r"\bwhile\s*\(");
    let unsigned_load = re(r"\*\s*\(\s*u16\s*\*\s*\)");
    let body = part.body();
    let at = part.opening + 1;
    let assembly = text(asm);
    let mut out = Vec::new();
    for test in guard.find_all(body) {
        let current = group(body, &test, 1);
        let minimum = text(group(body, &test, 2));
        let snapshot = group(body, &test, 4);
        if current == snapshot
            || re(&format!(r"\b{minimum}\b"))
                .find_all(&part.clean[..part.end])
                .len()
                != 3
            || re(&format!(r"\bextern\s+s16\s+{minimum}\s*;"))
                .search(&part.clean[..part.opening], 0)
                .is_none()
        {
            continue;
        }
        let Some(current_decl) = locals
            .iter()
            .find(|d| d.name(&part) == current && d.type_(&part) == cs("s16"))
        else {
            continue;
        };
        let Some(snapshot_decl) = locals.iter().find(|d| {
            d.name(&part) == snapshot
                && matches!(text(d.type_(&part)).as_str(), "s32" | "u32" | "u16" | "int")
        }) else {
            continue;
        };
        let snapshot_refs = refs(&part, snapshot_decl);
        let [(initial, _), (copy, _), (store, _)] = snapshot_refs.as_slice() else {
            continue;
        };
        let current_name = text(current);
        let snapshot_name = text(snapshot);
        let initialize = re(&format!(r"{snapshot_name}\s*=\s*[^;{{}}]+;"));
        let Some(initial_assign) = initialize.match_at(&part.clean[*initial..*copy], 0) else {
            continue;
        };
        if *store != at + span(&test, 4).0
            || unsigned_load
                .search(group(&part.clean[*initial..*copy], &initial_assign, 0), 0)
                .is_none()
        {
            continue;
        }
        let first_current = refs(&part, current_decl).first().map(|&(start, _)| start);
        let Some(first_current) = first_current else {
            continue;
        };
        let signed_copy = re(&format!(
            r"{current_name}\s*=\s*\(\s*s16\s*\)\s*{snapshot_name}\s*;"
        ));
        if first_current <= *initial
            || first_current >= *copy
            || signed_copy
                .match_at(&part.clean[first_current..*store], 0)
                .is_none()
        {
            continue;
        }
        let (start, end) = span(&test, 0);
        let current_ref = re(&format!(r"\b{current_name}\b"));
        let update = re(&format!(r"\b{current_name}\s*=(?!=)\s*([^;{{}}]+);"));
        let copied_into_loop = while_head.find_all(&body[..start]).into_iter().any(|head| {
            let head_start = span(&head, 0).0;
            let old = at + head_start;
            // The snapshot/copy precede the loop. Allow only the close of a zero-trip statement fence before it.
            if *copy >= old
                || re(r"\w")
                    .search(&part.clean[*copy + snapshot.len()..old], 0)
                    .is_some()
                    && re(r"^\s*;\s*\}\s*while\s*\(\s*0\s*\)\s*;\s*\Z")
                        .match_at(&part.clean[*copy + snapshot.len()..old], 0)
                        .is_none()
            {
                return false;
            }
            let open = span(&head, 0).1 - 1;
            let Some(close_test) = close_paren(body, open) else {
                return false;
            };
            if current_ref.search(&body[open..close_test], 0).is_none() {
                return false;
            }
            let tail = &body[close_test..];
            let Some(brace) = re(r"\s*\{").match_at(tail, 0) else {
                return false;
            };
            let opening = close_test + span(&brace, 0).1 - 1;
            let Some(closing) = close(body, opening, '{', '}') else {
                return false;
            };
            if opening >= start || closing <= end || body[opening + 1..start].contains(&'{') {
                return false;
            }
            let in_loop = &body[opening + 1..closing - 1];
            let updates = update.find_all(in_loop);
            let [reload] = updates.as_slice() else {
                return false;
            };
            let value = strip(group(in_loop, reload, 1));
            opening + 1 + span(reload, 0).0 >= end
                && re(r"\(\s*s16\s*\)").match_at(value, 0).is_some()
                && unsigned_load.search(value, 0).is_some()
        });
        if copied_into_loop && proves_current_halfword(&assembly, &minimum) {
            let (start, end) = span(&test, 3);
            out.push((
                FAMILY.to_owned(),
                edit(source, &[(at + start, at + end, current.to_vec())]),
            ));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt;
    (name == "target_loop_minimum_carrier.variants" && args.len() == 3).then(|| {
        let proposals = variants(
            &fmt::text(args[0]),
            &fmt::text(args[1]),
            &fmt::text(args[2]),
        );
        fmt::list(&proposals, |(family, child)| {
            fmt::tuple(&[fmt::s(&cs(family)), fmt::s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s16 low;
void traverse(void) {
    s16 current;
    s32 entry;
    do { entry = (*(u16 *)(starts + offset) & 0xFFFFU); } while (0);
    do { current = (s16) entry; } while (0);
    while (current != -2) {
        if (current < low) {
            low = (s16)(entry & 0xffff);
        }
        current = (s16) *(u16 *)(links + current * 4);
    }
}
";

    const TARGET: &str = ".Lbody:
    lui $v1, %hi(low)
    lh $v1, %lo(low)($v1)
    slt $v0, $v0, $v1
    beqz $v0, .Lskip
    nop
    lui $at, %hi(low)
    sh $a1, %lo(low)($at)
.Lskip:
    lhu $a1, %lo(links)($at)
    sll $a2, $a1, 16
    sra $v0, $a2, 16
    xor $v1, $v0, $t2
    bnez $v1, .Lbody
    sra $v0, $a2, 16
";

    #[test]
    fn derives_store_source_from_the_target_backedge() {
        let proposals = variants(&cs(SOURCE), &cs("traverse"), &cs(TARGET));
        assert_eq!(proposals.len(), 1);
        assert!(text(&proposals[0].1).contains("low = current;"));
    }

    #[test]
    fn declines_a_shadowed_minimum() {
        let shadowed = SOURCE.replace("traverse(void)", "traverse(s16 low)");
        assert!(variants(&cs(&shadowed), &cs("traverse"), &cs(TARGET)).is_empty());
    }

    #[test]
    fn declines_without_matching_target_dataflow() {
        for target in [
            String::new(),
            TARGET.replace("sh $a1", "sh $a0"),
            TARGET.replace("lhu $a1", "lhu $a0"),
            TARGET.replace("sh $a1, %lo(low)", "sh $a1, %lo(other)"),
            TARGET.replace("lui $at, %hi(low)", "lui $at, %hi(other)"),
            TARGET.replace("bnez $v1, .Lbody", "bnez $v1, .Lskip"),
            TARGET.replace(".Lbody:\n", ".Lbody:\n    move $v0, $t0\n"),
            TARGET.replace("xor $v1", "xor $a1"),
        ] {
            assert!(
                variants(&cs(SOURCE), &cs("traverse"), &cs(&target)).is_empty(),
                "{target}"
            );
        }
    }
}
