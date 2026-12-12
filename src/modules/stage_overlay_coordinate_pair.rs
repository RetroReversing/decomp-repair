//! Keep a bounded coordinate pair local to the block that publishes its texture words.
use std::collections::BTreeSet;

use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_overlay_coordinate_pair";
const MACRO: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn at_block_level(clean: &[char], opening: usize, point: usize) -> bool {
    crate::scan::brace_balance(clean, opening as isize, point as isize) == Some(1)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->s") || !contains(source, "->t") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    if ![&clean[..part.opening], header].iter().any(|section| {
        section.split(|&ch| ch == '\n').any(|line| line == cs(MACRO))
    }) {
        return vec![];
    }
    let bytes = re_m(&format!(r"^([ \t]*)({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([0-5])\) \* (?:0x10|16);"));
    let coords = re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT});\n[ \t]*\1->t = ({IDENT});"));
    let labels = re_m(&format!(r"^[ \t]*(?:{IDENT}|case\s+[^:\n]+)\s*:"));
    let mut seen_blocks = BTreeSet::new();
    let mut choices: [Vec<Edit>; 3] = std::array::from_fn(|_| Vec::new());
    for site in finditer(&bytes, clean, part.opening + 1, part.end) {
        let (start, finish) = span(&site, 0);
        let Some((open, end)) = (part.opening + 1..start).rev().find_map(|open| {
            (clean[open] == '{').then(|| close(clean, open, '{', '}')).flatten()
                .filter(|&end| end > finish).map(|end| (open, end))
        }) else {
            continue;
        };
        if !seen_blocks.insert(open) || labels.search(&clean[open + 1..end - 1], 0).is_some() {
            continue;
        }
        let scratch = text(group(clean, &site, 3));
        let publish = re_m(&format!(r"^[ \t]*M2C_FIELD\({scratch}, u16 \*, [024]\) = [^;\n]+;"));
        let word_writes = finditer(&publish, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).count();
        if word_writes != 3 {
            continue;
        }
        let inputs: Vec<_> = finditer(&bytes, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).collect();
        let outputs: Vec<_> = finditer(&coords, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).collect();
        if inputs.len() != 6 || outputs.len() != 3 {
            continue;
        }
        let cursor = group(clean, &outputs[0], 1);
        if outputs.iter().any(|m| group(clean, m, 1) != cursor)
            || inputs.iter().any(|m| group(clean, m, 3) != cs(&scratch))
        {
            continue;
        }
        for (ordinal, output) in outputs.iter().enumerate() {
            let mut declaration = String::new();
            let mut changes = Vec::new();
            for (slot, argument) in (ordinal * 2..ordinal * 2 + 2).zip(2..=3) {
                let coord = text(group(clean, output, argument));
                let Some(input) = inputs.iter().find(|m| group(clean, m, 4) == cs(&slot.to_string()) && group(clean, m, 2) == cs(&coord)) else {
                    break;
                };
                let (_, assigned) = span(input, 0);
                let (output_start, output_end) = span(output, argument);
                let decl = re_m(&format!(r"^[ \t]*(?:u16|s16|u32|s32) {coord};"));
                let name_re = re(&format!(r"\b{coord}\b"));
                let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{coord}\b"));
                if assigned >= output_start
                    || decl.find_all(part.body()).len() != 1
                    || name_re.search(&clean[assigned..output_start], 0).is_some()
                    || address.search(part.body(), 0).is_some()
                {
                    break;
                }
                let local = fresh(clean, header, &format!("overlayTriCoord{slot}"));
                let indent = text(group(clean, input, 1));
                declaration.push_str(&format!("\n{indent}s16 {local};"));
                changes.push((assigned, assigned, cs(&format!("\n{indent}{local} = {coord};"))));
                changes.push((output_start, output_end, cs(&local)));
            }
            if changes.len() == 4 {
                choices[ordinal].push((open + 1, open + 1, cs(&declaration)));
                choices[ordinal].extend(changes);
            }
        }
    }
    choices.into_iter().filter(|changes| !changes.is_empty()).map(|mut changes| {
        changes.sort_by_key(|&(start, _, _)| start);
        (cs(FAMILY), edit(source, &changes))
    }).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_overlay_coordinate_pair.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "void paint(void) {
u32 u0;
u32 v0;
u32 u1;
s16 v1;
u32 u2;
u32 v2;
if (pass) {
M2C_FIELD(image, u16 *, 0) = texture[0];
u0 = M2C_FIELD(image, u8 *, 0) * 0x10;
v0 = M2C_FIELD(image, u8 *, 1) * 0x10;
M2C_FIELD(image, u16 *, 2) = texture[1];
u1 = M2C_FIELD(image, u8 *, 2) * 0x10;
v1 = M2C_FIELD(image, u8 *, 3) * 0x10;
M2C_FIELD(image, u16 *, 4) = texture[2];
u2 = M2C_FIELD(image, u8 *, 4) * 0x10;
v2 = M2C_FIELD(image, u8 *, 5) * 0x10;
out->s = u0;
out->t = v0;
out++;
out->s = u1;
out->t = v1;
out++;
out->s = u2;
out->t = v2;
out++;
}
}";

    #[test]
    fn splits_pairs_without_losing_the_original_coordinate_write() {
        let source = cs(&format!("{MACRO}\n{BODY}"));
        let variants = variants(&source, &cs("paint"), &[]);
        assert_eq!(variants.len(), 3);
        let middle = text(&variants[1].1);
        assert!(middle.contains("u1 = M2C_FIELD(image, u8 *, 2) * 0x10;\noverlayTriCoord2 = u1;"));
        assert!(middle.contains("out->s = overlayTriCoord2;\nout->t = overlayTriCoord3;"));
        assert!(middle.contains("out->s = u2;\nout->t = v2;"));
    }

    #[test]
    fn declines_a_label_that_could_bypass_the_copy() {
        let body = BODY.replace("out->s = u2;", "published:\nout->s = u2;");
        let source = cs(&format!("{MACRO}\n{body}"));
        assert!(variants(&source, &cs("paint"), &[]).is_empty());
    }
}
