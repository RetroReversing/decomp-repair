//! Keep the halfword index live separately when the target copies the load before expanding its stride.
//! On a 103-instruction N64 function with SN GCC 2.7.2 at -O1, the combined edit scored 30 → 0.
//! A widened copy followed by the original multiplication scored 95.
use super::csource::sub;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "narrow_index_stride_copy";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|0|[1-9][0-9]*)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 1440,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn target_shapes(asm: &[char]) -> Vec<(i128, i128, i128, i128, i128)> {
    // The original load must feed all three operands and the copy must survive the scale chain.
    let shape = re(&format!(
        r"(?m)^lh (?P<idx>\$\w+), *(?P<offset>{NUM})\(\$\w+\)\n(?:move (?P<copy>\$\w+), *(?P=idx)|addu (?P<other>\$\w+), *(?P=idx), *\$zero)\nsll (?P<dst>\$\w+), *(?P=idx), *(?P<add>{NUM})\naddu (?P=dst), *(?P=dst), *(?P=idx)\nsll (?P=dst), *(?P=dst), *(?P<scale>{NUM})\nsubu (?P=dst), *(?P=dst), *(?P=idx)\nsll (?P=dst), *(?P=dst), *(?P<shift>{NUM})$"
    ));
    let asm = sub(&re(r"/\*[^\n]*?\*/"), asm, &[]);
    let asm: String = asm.iter().collect();
    let lines = cs(&asm
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n"));
    shape
        .find_all(&lines)
        .into_iter()
        .filter_map(|hit| {
            let field = |key| group(&lines, &hit, shape.names[key]);
            let number = |key| integer(field(key));
            let (add, scale, shift) = (number("add")?, number("scale")?, number("shift")?);
            let (idx, dst) = (field("idx"), field("dst"));
            let copy = if hit[shape.names["copy"] * 2].is_some() {
                field("copy")
            } else {
                field("other")
            };
            if idx == dst
                || idx == copy
                || dst == copy
                || idx == cs("$zero")
                || dst == cs("$zero")
                || copy == cs("$zero")
                || !(1..=15).contains(&add)
                || !(1..=15).contains(&scale)
                || !(1..=15).contains(&shift)
            {
                return None;
            }
            let multiplier = (((1_i128 << add) + 1) << scale) - 1;
            // No intermediate may overflow for a nonnegative signed halfword on a 32-bit compiler.
            if ((multiplier + 1) << shift) > (1 << 16) {
                return None;
            }
            Some((number("offset")?, multiplier, add, scale, shift))
        })
        .collect()
}

pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    asm: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    let shapes = target_shapes(asm);
    if shapes.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let narrow = re(&format!(
        r"(?m)^(?P<indent>[ \t]+)s16[ \t]+(?P<idx>{IDENT});"
    ));
    let entry = re(&format!(
        r"(?m)^(?P<indent>[ \t]+)(?P<idx>{IDENT})\s*=\s*\(*\*\(s16\s*\*\)\(\(s8\s*\*\){IDENT}\s*\+\s*(?P<offset>{NUM})\)\)*\s*;[ \t]*\n(?P<scale_line>(?P=indent)){IDENT}[ \t]*=[ \t]*(?P<product>\((?P=idx)\s*\*\s*(?P<factor>{NUM})\)\s*<<\s*(?P<shift>{NUM}))[ \t]*;"
    ));
    let local_decls = re(&format!(
        r"\A(?:\s*{IDENT}(?:[ \t]+{IDENT})?[ \t]+\**{IDENT}\s*;)*\s*\Z"
    ));
    let identifiers = re(IDENT);
    let used: Vec<_> = [source, header]
        .into_iter()
        .flat_map(|text| {
            identifiers
                .find_all(text)
                .into_iter()
                .map(move |hit| group(text, &hit, 0))
        })
        .collect();
    for hit in finditer(&entry, clean, part.opening + 1, part.end) {
        let field = |key| group(clean, &hit, entry.names[key]);
        let idx = field("idx");
        let start = span(&hit, 0).0;
        let tail = &clean[span(&hit, 0).1..part.end];
        if local_decls
            .match_at(&clean[part.opening + 1..start], 0)
            .is_none()
            || identifiers
                .find_all(tail)
                .iter()
                .all(|m| group(tail, m, 0) != idx)
        {
            continue;
        }
        let (Some(offset), Some(factor), Some(shift)) = (
            integer(field("offset")),
            integer(field("factor")),
            integer(field("shift")),
        ) else {
            continue;
        };
        let Some(&(_, _, add, scale, _)) = shapes
            .iter()
            .find(|&&(o, f, _, _, s)| (o, f, s) == (offset, factor, shift))
        else {
            continue;
        };
        let Some(decl) = finditer(&narrow, clean, part.opening + 1, start)
            .into_iter()
            .find(|d| group(clean, d, narrow.names["idx"]) == idx)
        else {
            continue;
        };
        let decl_end = span(&decl, 0).1;
        let idx: String = idx.iter().collect();
        let fresh = (0..)
            .map(|i| format!("{idx}_wide{i}"))
            .find(|s| !used.contains(&cs(s).as_slice()))
            .unwrap();
        let decl_indent: String = group(clean, &decl, narrow.names["indent"]).iter().collect();
        let indent: String = field("indent").iter().collect();
        let product = span(&hit, entry.names["product"]);
        let start_scale = span(&hit, entry.names["scale_line"]).0;
        return vec![(
            cs(FAMILY),
            edit(
                source,
                &[
                    (
                        decl_end,
                        decl_end,
                        cs(&format!("\n{decl_indent}s32 {fresh};")),
                    ),
                    (
                        start_scale,
                        start_scale,
                        cs(&format!("{indent}{fresh} = {idx};\n")),
                    ),
                    (
                        product.0,
                        product.1,
                        cs(&format!(
                            "(((({fresh} << {add}) + {fresh}) << {scale}) - {fresh}) << {shift}"
                        )),
                    ),
                ],
            ),
        )];
    }
    vec![]
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header, asm] = args else {
        return None;
    };
    (name == "narrow_index_stride_copy.variants").then(|| {
        list(
            &variants(&text(source), &text(function), &text(header), &text(asm)),
            |(family, body)| tuple(&[s(family), s(body)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "
/* load */ lh   $v0, 12($a0)
addu $s2, $v0, $zero
sll $s0, $v0, 2
addu $s0, $s0, $v0
sll $s0, $s0, 3
subu $s0, $s0, $v0
sll $s0, $s0, 4";

    const SOURCE: &str = "void example(void *row) {
    s16 slot;
    s32 stride;

    slot = (*(s16 *)((s8 *)row + 0xc));
    stride = (slot * 39) << 4;
    emit(stride, slot);
}";

    #[test]
    fn widens_a_copy_and_expands_the_measured_chain_together() {
        let output = variants(
            &cs(SOURCE),
            &cs("example"),
            &cs("extern int slot_wide0;"),
            &cs(ASM),
        );
        assert_eq!(output.len(), 1);
        let child: String = output[0].1.iter().collect();
        assert!(child.contains("s16 slot;\n    s32 slot_wide1;"));
        assert!(child.contains("slot_wide1 = slot;\n    stride = ((((slot_wide1 << 2) + slot_wide1) << 3) - slot_wide1) << 4;"));
        assert!(child.contains("emit(stride, slot);"));
    }

    #[test]
    fn declines_without_matching_load_and_separate_register_copy() {
        for asm in [
            ASM.replace("12(", "16("),
            ASM.replace("addu $s2", "addu $s0"),
            ASM.replace("subu", "addu"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("example"), &[], &cs(&asm)).is_empty());
        }
    }
}
