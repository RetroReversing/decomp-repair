//! Give a repeated short-vector projection the three stack slots observed in the target.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_bounded_vertex_texture_locals;
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "share_measured_projection_workspace";
type Text = Vec<char>;
type Row = (Text, Text, Text);
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, "reuse_bounded_vertex_texture_locals"],
    needs: &["source", "name", "rows", "header"],
    order: 132,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spell(text: &[char]) -> String {
    text.iter().collect()
}

fn stack_address(instruction: &[char]) -> Option<(&[char], &[char], u32)> {
    let op_end = instruction.iter().position(|&c| c == ' ')?;
    let argument_end = instruction.iter().position(|&c| c == ',')?;
    let address = instruction.get(argument_end + 2..)?;
    let plain = address.strip_suffix(&['(', '$', 's', 'p', ')'])?;
    let offset = spell(plain);
    let offset = if let Some(hex) = offset.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        offset.parse().ok()?
    };
    Some((
        &instruction[..op_end],
        &instruction[op_end + 1..argument_end],
        offset,
    ))
}

fn target_layout(rows: &[Row]) -> Option<[u32; 4]> {
    let target: Vec<_> = rows
        .iter()
        .map(|row| row.1.as_slice())
        .filter(|t| !t.is_empty())
        .collect();
    let mut copies = BTreeMap::new();
    for run in target.windows(8) {
        let Some(stack) = run
            .iter()
            .map(|instruction| stack_address(instruction))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let names = ["lwl", "lwr", "lwl", "lwr", "swl", "swr", "swl", "swr"];
        if !stack
            .iter()
            .zip(names)
            .all(|((op, _, _), name)| *op == cs(name))
            || [1, 4, 5].into_iter().any(|i| stack[i].1 != stack[0].1)
            || [3, 6, 7].into_iter().any(|i| stack[i].1 != stack[2].1)
            || stack[0].1 == stack[2].1
        {
            continue;
        }
        let model = [0, 3, 4, 7];
        let is_pair = |start: usize| {
            stack[start..start + 4]
                .iter()
                .zip(model)
                .all(|((_, _, offset), delta)| stack[start].2.checked_add(delta) == Some(*offset))
        };
        if is_pair(0) && is_pair(4) {
            *copies.entry((stack[0].2, stack[4].2)).or_insert(0) += 1;
        }
    }
    let camera = target.iter().take(32).find_map(|insn| {
        let (op, reg, offset) = stack_address(insn)?;
        (op == cs("sw") && reg == cs("$a1")).then_some(offset)
    })?;
    if target
        .iter()
        .filter(|insn| {
            stack_address(insn).is_some_and(|(op, _, off)| op == cs("lw") && off == camera)
        })
        .count()
        < 2
    {
        return None;
    }
    let mut layouts =
        copies
            .iter()
            .filter(|(_, count)| **count >= 2)
            .flat_map(|(&(input, position), &count)| {
                copies.iter().filter_map(move |(&(rotated, dest), &other)| {
                    let ordered = input >= 0x10
                        && input % 4 == 0
                        && position % 4 == 0
                        && rotated % 4 == 0
                        && camera % 4 == 0
                        && camera <= 0x200
                        && input.checked_add(8)? <= position
                        && position.checked_add(8)? <= rotated
                        && rotated.checked_add(8)? <= camera;
                    (dest == position && count == other && ordered)
                        .then_some([input, position, rotated, camera])
                })
            });
    let found = layouts.next()?;
    layouts.next().is_none().then_some(found)
}

fn statement_body(
    clean: &[char],
    hit: &[Option<usize>],
    position: &str,
    rotated: &str,
) -> Option<String> {
    let initials = [
        spell(group(clean, hit, 4)),
        spell(group(clean, hit, 5)),
        spell(group(clean, hit, 6)),
    ];
    let matrix = spell(group(clean, hit, 3));
    let body = spell(group(clean, hit, 7));
    let mut expected = String::new();
    for (axis, field) in ['x', 'y', 'z'].into_iter().enumerate() {
        let dot = &initials[axis];
        expected.push_str(&format!(
            "{dot} = ({matrix}->rotation[{axis}][0] * {position}.x) + ({matrix}->rotation[{axis}][1] * {position}.y) + ({matrix}->rotation[{axis}][2] * {position}.z);\n\
             if ({dot} < 0) {{\n{dot} += 0xFFF;\n}}\n\
             {rotated}.{field} = ({dot} >> 0xC) + {matrix}->translation[{axis}];\n"
        ));
    }
    let stripped = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    (stripped(&body) == stripped(&expected)).then_some(body)
}

pub fn variants(
    source: &[char],
    name: &[char],
    rows: &[Row],
    header: &[char],
) -> Vec<(Text, Text)> {
    if !contains(source, "->rotation[") || !contains(source, "->translation[") {
        return vec![];
    }
    let Some([input_slot, position_slot, rotated_slot, camera_slot]) = target_layout(rows) else {
        return vec![];
    };
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let end = function.end;
    let make = re_m(&format!(
        r"^([ \t]*)struct ({IDENT}) ({IDENT}), ({IDENT}), ({IDENT});(\r?\n)"
    ));
    let Some(work) = finditer(&make, clean, start, end).into_iter().find(|hit| {
        enclosing_block(clean, span(hit, 0).0 as isize, start as isize) == Some(start as isize)
    }) else {
        return vec![];
    };
    let vector = spell(group(clean, &work, 2));
    let input = spell(group(clean, &work, 3));
    let position = spell(group(clean, &work, 4));
    let rotated = spell(group(clean, &work, 5));
    if re(&format!(
        r"\bstruct\s+{vector}\s*\{{\s*s16\s+x,\s*y,\s*z,\s*{IDENT};\s*\}}"
    ))
    .search(&clean[..start], 0)
    .is_none()
    {
        return vec![];
    }
    let helper = re_m(&format!(
        concat!(
            r"^static __inline__ struct ({vector}) ({id})\({id} \*({id}), struct {vector} {position}\) \{{\r?\n",
            r"[ \t]*struct {vector} {rotated};\r?\n[ \t]*s32 ({id}), ({id}), ({id});\r?\n",
            r"(?s:(.*?))^[ \t]*return {rotated};\r?\n[ \t]*\}}"
        ),
        vector = vector,
        position = position,
        rotated = rotated,
        id = IDENT,
    ));
    let Some(helper) = helper.search(&clean[..start], 0) else {
        return vec![];
    };
    let Some(rotation) = statement_body(clean, &helper, &position, &rotated) else {
        return vec![];
    };
    let callee = spell(group(clean, &helper, 2));
    let matrix = spell(group(clean, &helper, 3));
    let camera = re_m(&format!(r"^[ \t]*const struct ({IDENT}) \*({IDENT});\r?\n"));
    let mut cameras = finditer(&camera, clean, start, end)
        .into_iter()
        .filter(|hit| {
            enclosing_block(clean, span(hit, 0).0 as isize, start as isize) == Some(start as isize)
        });
    let Some(camera) = cameras.next() else {
        return vec![];
    };
    if cameras.next().is_some() {
        return vec![];
    }
    let camera_type = spell(group(clean, &camera, 1));
    let camera_name = spell(group(clean, &camera, 2));
    let context = [header, &['\n'], &clean[..start]].concat();
    let relevant = [&input, &position, &rotated, &camera_name]
        .map(|s| s.as_str())
        .join("|");
    if re(r"\bprojectionScratch\b").search(clean, 0).is_some()
        || re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)\b[^\r\n]*\b(?:{relevant}|{callee}|{vector}|projectionScratch)\b"))
            .search(&context, 0).is_some()
        || [&input, &position, &rotated].iter().any(|role| address_taken(function.body(), &cs(role)))
    {
        return vec![];
    }

    let local = re_m(&format!(
        r"^[ \t]*struct {vector} {position}, {rotated};\r?\n"
    ));
    let call = re_m(&format!(
        r"^([ \t]*){position} = {callee}\({matrix}, {input}\);(\r?\n)"
    ));
    let local = finditer(&local, clean, start, end);
    let calls = finditer(&call, clean, start, end);
    if local.len() < 2 || calls.len() != local.len() {
        return vec![];
    }
    let local_blocks: Option<Vec<_>> = local
        .iter()
        .map(|hit| {
            let at = enclosing_block(clean, span(hit, 0).0 as isize, start as isize)? as usize;
            Some((at, close(clean, at, '{', '}')?))
        })
        .collect();
    let Some(local_blocks) = local_blocks else {
        return vec![];
    };
    if !local_blocks.iter().all(|&(lo, hi)| {
        calls
            .iter()
            .filter(|hit| (lo..hi).contains(&span(hit, 0).0))
            .count()
            == 1
    }) || super::loaded_byte_repairs::declarators(function.body(), &cs(&input)).len() != 1
        || super::loaded_byte_repairs::declarators(function.body(), &cs(&camera_name)).len() != 1
        || [&position, &rotated].iter().any(|role| {
            super::loaded_byte_repairs::declarators(function.body(), &cs(role))
                .into_iter()
                .map(|offset| offset + start + 1)
                .any(|offset| {
                    !std::iter::once(&work).chain(&local).any(|declaration| {
                        let (a, b) = span(declaration, 0);
                        (a..b).contains(&offset)
                    })
                })
        })
    {
        return vec![];
    }

    let reference = re(&format!(r"\b(?:{position}|{rotated})\b"));
    let label = re_m(r"^[ \t]*[A-Za-z_]\w*[ \t]*:");
    for (declaration, &(lo, hi)) in local.iter().zip(&local_blocks) {
        let call = calls
            .iter()
            .find(|hit| (lo..hi).contains(&span(hit, 0).0))
            .expect("exactly one checked call in the local block");
        if span(declaration, 0).1 > span(call, 0).0
            || !finditer(&reference, clean, span(declaration, 0).1, span(call, 0).0).is_empty()
            || !finditer(&label, clean, lo, hi).is_empty()
        {
            return vec![];
        }
    }

    let mut members = format!("struct {vector} {input};");
    let mut used_until = input_slot + 8;
    for (offset, kind, field, width) in [
        (position_slot, format!("struct {vector}"), &position, 8),
        (rotated_slot, format!("struct {vector}"), &rotated, 8),
        (
            camera_slot,
            format!("const struct {camera_type} *"),
            &camera_name,
            4,
        ),
    ] {
        if offset > used_until {
            members.push_str(&format!(
                " u8 reserved_{used_until:x}[0x{:x}];",
                offset - used_until
            ));
        }
        members.push_str(&format!(" {kind} {field};"));
        used_until = offset + width;
    }
    let indent = spell(group(clean, &work, 1));
    let newline = spell(group(clean, &work, 6));
    let (scope_lo, scope_hi) = span(&work, 0);
    let (camera_lo, camera_hi) = span(&camera, 0);
    let mut edits: Vec<Edit> = vec![
        (
            scope_lo,
            scope_hi,
            cs(&format!(
                "{indent}struct {{ {members} }} projectionScratch;{newline}"
            )),
        ),
        (camera_lo, camera_hi, vec![]),
    ];
    edits.extend(local.iter().map(|hit| {
        let (a, b) = span(hit, 0);
        (a, b, vec![])
    }));
    let token = re(&format!(r"\b(?:{relevant})\b"));
    let carried_rotation = spell(&edit(
        &cs(&rotation),
        &token
            .find_all(&cs(&rotation))
            .into_iter()
            .map(|hit| {
                let (a, b) = span(&hit, 0);
                (
                    a,
                    b,
                    cs(&format!(
                        "projectionScratch.{}",
                        spell(group(&cs(&rotation), &hit, 0))
                    )),
                )
            })
            .collect::<Vec<_>>(),
    ));
    let dots: Vec<_> = (4..=6).map(|n| spell(group(clean, &helper, n))).collect();
    for call in &calls {
        let (a, b) = span(call, 0);
        let indent = spell(group(clean, call, 1));
        let line = spell(group(clean, call, 2));
        let copy_in = format!("projectionScratch.{position} = projectionScratch.{input};");
        let copy_out = format!("projectionScratch.{position} = projectionScratch.{rotated};");
        edits.push((a, b, cs(&format!(
            "{indent}{{{line}{indent}s32 {};{line}{indent}{copy_in}{line}{carried_rotation}{indent}{copy_out}{line}{indent}}}{line}",
            dots.join(", ")
        ))));
    }
    let claimed: Vec<Span> = edits.iter().map(|(a, b, _)| (*a, *b)).collect();
    for hit in finditer(&token, clean, start, end) {
        let (a, b) = span(&hit, 0);
        if !claimed.iter().any(|&(lo, hi)| lo <= a && b <= hi) {
            edits.push((
                a,
                b,
                cs(&format!(
                    "projectionScratch.{}",
                    spell(group(clean, &hit, 0))
                )),
            ));
        }
    }
    let workspace = edit(source, &edits);
    let mut result = reuse_bounded_vertex_texture_locals::variants(&workspace, name, header);
    result.push((cs(FAMILY), workspace));
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "share_measured_projection_workspace.variants" {
        return None;
    }
    let [source, name, rows, header] = args else {
        return None;
    };
    Some(list(
        &variants(
            &text(source),
            &text(name),
            &decode_rows(rows),
            &text(header),
        ),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn witness(duplicates: usize) -> Vec<Row> {
        let mut target = vec!["sw $a1, 0x8c($sp)".to_string()];
        for _ in 0..duplicates {
            for from in [0x20, 0x80] {
                for (op, reg, offset) in [
                    ("lwl", "v0", from),
                    ("lwr", "v0", from + 3),
                    ("lwl", "v1", from + 4),
                    ("lwr", "v1", from + 7),
                    ("swl", "v0", 0x78),
                    ("swr", "v0", 0x7b),
                    ("swl", "v1", 0x7c),
                    ("swr", "v1", 0x7f),
                ] {
                    target.push(format!(
                        "{op} {dollar}{reg}, 0x{offset:x}($sp)",
                        dollar = "$"
                    ));
                }
            }
            target.push("lw $s5, 0x8c($sp)".to_string());
        }
        target.iter().map(|op| (vec![], cs(op), vec![])).collect()
    }

    #[test]
    fn identifies_the_repeated_input_and_rotated_copies_into_one_stack_slot() {
        assert_eq!(target_layout(&witness(3)), Some([0x20, 0x78, 0x80, 0x8c]));
    }

    #[test]
    fn requires_repeated_matched_pairs_and_a_saved_second_argument() {
        assert_eq!(target_layout(&witness(1)), None);
        let mut rows = witness(3);
        rows[0].1 = cs("sw $a0, 0x8c($sp)");
        assert_eq!(target_layout(&rows), None);
        let mut rows = witness(3);
        for (_, target, _) in &mut rows {
            if target.as_slice() == cs("swr $v1, 0x7f($sp)") {
                *target = cs("swr $a1, 0x7f($sp)");
            }
        }
        assert_eq!(target_layout(&rows), None);
    }
}
