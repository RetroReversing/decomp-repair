//! Keep bounded texture coordinates local to their emission phase.
use std::collections::{BTreeMap, BTreeSet};

use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_web_split::{blocks_of, is_loop, plans_with_forward_labels};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "stage_overlay_coordinate_pair";
const SPLIT: &str = "split_bounded_overlay_coordinate";
const EARLY_WORD: &str = "stage_triangle_overlay_texture_word";
const MACRO: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SPLIT, EARLY_WORD],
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

/// Capture only the incoming halfword. Its scratch write still follows both
/// coordinate reads and therefore keeps their earlier scratch bytes visible.
fn early_triangle_word(
    source: &[char], clean: &[char], header: &[char], body: (usize, usize),
    block: (usize, usize), scratch: &str, local: &str,
) -> Vec<Edit> {
    let (open, end) = block;
    let scratch = text(&escape(&cs(scratch)));
    let scaled = format!(r" = M2C_FIELD\({scratch}, u8 \*,");
    let capture = re_m(&format!(
        r"^([ \t]*)({IDENT}){scaled} 1\) \* (?:0x10|16);\n[ \t]*({IDENT}){scaled} 2\) \* (?:0x10|16);\n[ \t]*M2C_FIELD\({scratch}, u16 \*, 4\) = (\(u16\) \(\(({IDENT}) \*\)({IDENT})\)->({IDENT})\.({IDENT})\[[0-9]+\]);"
    ));
    let hits = finditer(&capture, clean, open + 1, end - 1);
    if hits.len() != 1 { return vec![]; }
    let hit = &hits[0];
    let (start, end) = span(hit, 0);
    if !at_block_level(clean, open, start) || clean[start..end] != source[start..end] {
        return vec![];
    }
    let store2 = re(&format!(r"(?m)^[ \t]*M2C_FIELD\({scratch}, u16 \*, 2\) = [^;\n]+;\n$"));
    let before = &clean[open + 1..start];
    let Some(prefix) = before.strip_suffix(&['\n']) else { return vec![] };
    let last_line = prefix.iter().rposition(|&ch| ch == '\n').map_or(0, |n| n + 1);
    if store2.search(&before[last_line..], 0).is_none() {
        return vec![];
    }
    let outer = &clean[..body.0];
    let kind = text(group(clean, hit, 5));
    let nested = text(group(clean, hit, 7));
    let field = text(group(clean, hit, 8));
    let definition = re(&format!(
        r"\btypedef\s+union\s*\{{\s*struct\s*\{{\s*u16\s+(?:{IDENT}\[[0-9]+\]\s*,\s*)*{field}\[[0-9]+\];\s*\}}\s*{nested}\s*;[^{{}}]*\}}\s*{kind}\s*;"
    ));
    if [outer, header].iter().all(|section| definition.search(section, 0).is_none()) {
        return vec![];
    }
    for ix in [2, 3] {
        let axis = text(group(clean, hit, ix));
        let decl = re_m(&format!(r"^[ \t]*(?:u16|s16|u32|s32) {axis};"));
        let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{axis}\b"));
        if decl.search(&clean[body.0..start], 0).is_none()
            || address.search(&clean[body.0..body.1], 0).is_some() {
            return vec![];
        }
    }
    let face = text(group(clean, hit, 6));
    let face_decl = re_m(&format!(r"^[ \t]*(?:const )?(?:void|u8|s8|{kind}) \*{face};"));
    if face_decl.search(&clean[body.0..start], 0).is_none() {
        return vec![];
    }
    let mut names = vec![kind, nested, field, scratch, face];
    names.extend([2, 3].iter().map(|&ix| text(group(clean, hit, ix))));
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:{})\b", names.join("|")));
    if [outer, header].iter().any(|section| macros.search(section, 0).is_some()) {
        return vec![];
    }
    let indent = text(group(clean, hit, 1));
    let rhs = text(group(clean, hit, 4));
    let (rhs_start, rhs_end) = span(hit, 4);
    vec![
        (open + 1, open + 1, cs(&format!("\n{indent}u16 {local};"))),
        (start, start, cs(&format!("{indent}{local} = {rhs};\n"))),
        (rhs_start, rhs_end, cs(local)),
    ]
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
    let macro_directive = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b");
    let canonical_macro = macro_directive.find_all(clean).len() + macro_directive.find_all(header).len() == 1;
    let header_has_jump = re(r"\b(?:goto|asm|__asm__|setjmp|longjmp)\b").search(header, 0).is_some();
    let bytes = re_m(&format!(r"^([ \t]*)({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([0-7])\) \* (?:0x10|16);"));
    let coords = re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT});\n[ \t]*\1->t = ({IDENT});"));
    let labels = re_m(&format!(r"^[ \t]*(?:{IDENT}|case\s+[^:\n]+)\s*:"));
    let mut seen_blocks = BTreeSet::new();
    let mut choices: [Vec<Edit>; 3] = std::array::from_fn(|_| Vec::new());
    let mut narrow: [BTreeMap<usize, Vec<Edit>>; 14] = std::array::from_fn(|_| BTreeMap::new());
    let mut webs = None;
    let staged_word = fresh(clean, header, "thirdOverlayWord");
    let mut word_choices = vec![];
    for site in finditer(&bytes, clean, part.opening + 1, part.end) {
        let (start, finish) = span(&site, 0);
        let Some((open, end)) = (part.opening + 1..start).rev().find_map(|open| {
            (clean[open] == '{').then(|| close(clean, open, '{', '}')).flatten()
                .filter(|&end| end > finish).map(|end| (open, end))
        }) else {
            continue;
        };
        if !seen_blocks.insert(open) {
            continue;
        }
        let scratch = text(group(clean, &site, 3));
        let publish = re_m(&format!(r"^[ \t]*M2C_FIELD\({scratch}, u16 \*, [0246]\) = [^;\n]+;"));
        let word_writes = finditer(&publish, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).count();
        if !matches!(word_writes, 3 | 4) {
            continue;
        }
        let is_quad = word_writes == 4;
        let labeled = labels.search(&clean[open + 1..end - 1], 0).is_some();
        let can_stage_pair = !is_quad && !labeled;
        let inputs: Vec<_> = finditer(&bytes, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).collect();
        let outputs: Vec<_> = finditer(&coords, clean, open + 1, end - 1)
            .into_iter().filter(|m| at_block_level(clean, open, span(m, 0).0)).collect();
        if inputs.len() != word_writes * 2 || outputs.len() != word_writes {
            continue;
        }
        let cursor = group(clean, &outputs[0], 1);
        if outputs.iter().any(|m| group(clean, m, 1) != cursor)
            || inputs.iter().any(|m| group(clean, m, 3) != cs(&scratch))
        {
            continue;
        }
        if canonical_macro && !is_quad {
            word_choices.extend(early_triangle_word(
                source, clean, header, (part.opening, part.end), (open, end), &scratch, &staged_word,
            ));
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
                let wide_decl = re_m(&format!(r"^[ \t]*(?:s32|u32) {coord};"));
                let unsigned_halfword = is_quad && re_m(&format!(r"^[ \t]*u16 {coord};"))
                    .find_all(part.body()).len() == 1;
                if canonical_macro && (!labeled || !header_has_jump)
                    && (wide_decl.find_all(part.body()).len() == 1 || unsigned_halfword)
                    && name_re.search(&clean[..part.opening], 0).is_none()
                    && name_re.search(header, 0).is_none()
                {
                    let (input_start, input_end) = span(input, 2);
                    let (blocks, plans) = webs.get_or_insert_with(|| {
                        (blocks_of(clean, part.opening, part.end), plans_with_forward_labels(source, name).1)
                    });
                    // Require the proven assignment web to consist only of the bounded
                    // byte scale and this store. Other phases keep the original local.
                    let isolated = plans.iter().find(|plan| plan.var == cs(&coord)).is_some_and(|plan| {
                        plan.webs.iter().any(|(members, refs, safe, _)| {
                            *safe && members.len() == 1 && refs.len() == 2
                                && refs.contains(&(input_start, input_end))
                                && refs.contains(&(output_start, output_end))
                        })
                    });
                    let enclosing_loop = blocks.iter().rev().find(|&&(start, finish)| {
                        start < open && finish >= end && is_loop(clean, (start, finish))
                    });
                    if let Some(&(loop_open, _)) = enclosing_loop.filter(|_| isolated) {
                        let axis = if slot % 2 == 0 { "S" } else { "T" };
                        let (bank, stem) = if is_quad {
                            let vertex = ["First", "Second", "Third", "Last"][ordinal];
                            (6 + slot, format!("quadOverlay{vertex}{axis}"))
                        } else {
                            (slot, format!("triangleVertex{axis}"))
                        };
                        let local = fresh(clean, header, &stem);
                        let scope = if unsigned_halfword { open } else { loop_open };
                        let edits = narrow[bank].entry(scope).or_insert_with(|| {
                            vec![(scope + 1, scope + 1, cs(&format!("\n{indent}s16 {local};")))]
                        });
                        edits.push((input_start, input_end, cs(&local)));
                        edits.push((output_start, output_end, cs(&local)));
                    }
                }
                declaration.push_str(&format!("\n{indent}s16 {local};"));
                changes.push((assigned, assigned, cs(&format!("\n{indent}{local} = {coord};"))));
                changes.push((output_start, output_end, cs(&local)));
            }
            if can_stage_pair && changes.len() == 4 {
                choices[ordinal].push((open + 1, open + 1, cs(&declaration)));
                choices[ordinal].extend(changes);
            }
        }
    }
    let mut narrow_choices: Vec<Vec<Edit>> = Vec::new();
    for (slot, scopes) in narrow.into_iter().enumerate() {
        let scopes: Vec<_> = scopes.into_values().collect();
        if scopes.is_empty() {
            continue;
        }
        narrow_choices.push(scopes.iter().flatten().cloned().collect());
        // A quad loop can spill the same value that the other loops keep
        // in registers. Let the judge try the three pairs independently.
        if slot >= 6 && scopes.len() == 3 {
            for skip in 0..scopes.len() {
                narrow_choices.push(scopes.iter().enumerate().filter(|(i, _)| *i != skip)
                    .flat_map(|(_, edits)| edits).cloned().collect());
            }
        }
    }
    choices.into_iter().map(|changes| (FAMILY, changes))
        .chain(narrow_choices.into_iter().map(|changes| (SPLIT, changes)))
        .chain([(EARLY_WORD, word_choices)])
        .filter(|(_, changes)| !changes.is_empty())
        .map(|(family, mut changes)| {
            changes.sort_by_key(|&(start, _, _)| start);
            (cs(family), edit(source, &changes))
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
    fn stages_the_incoming_halfword_before_reading_coordinates_from_earlier_words() {
        let shape = BODY.replace("u32 u0;","void *face;\nu32 u0;")
            .replace(
                "v0 = M2C_FIELD(image, u8 *, 1) * 0x10;\nM2C_FIELD(image, u16 *, 2) = texture[1];",
                "M2C_FIELD(image, u16 *, 2) = texture[1];\nv0 = M2C_FIELD(image, u8 *, 1) * 0x10;",
            )
            .replace("v1 = M2C_FIELD(image, u8 *, 3) * 0x10;\nM2C_FIELD(image, u16 *, 4) = texture[2];",
                "M2C_FIELD(image, u16 *, 4) = (u16) ((Face *)face)->fields.texture[0];\nv1 = M2C_FIELD(image, u8 *, 3) * 0x10;");
        let input = format!("{MACRO}\ntypedef union {{ struct {{ u16 indices[3], texture[3]; }} fields; u16 words[6]; }} Face;\n{shape}");
        let staged = |src: &str| variants(&cs(src), &cs("paint"), &[]).into_iter()
            .find_map(|(family, child)| (family == cs(EARLY_WORD)).then(|| text(&child)));
        let candidate = staged(&input).unwrap();
        assert!(candidate.contains("if (pass) {\nu16 thirdOverlayWord;"));
        assert!(candidate.contains("M2C_FIELD(image, u16 *, 2) = texture[1];\nthirdOverlayWord = (u16) ((Face *)face)->fields.texture[0];\nv0 = "));
        assert!(candidate.contains("u1 = M2C_FIELD(image, u8 *, 2) * 0x10;\nM2C_FIELD(image, u16 *, 4) = thirdOverlayWord;"));
        assert!(staged(&input.replace("void *face;", "void *volatile face;")).is_none());
        assert!(staged(&input.replace("u32 v0;", "u32 v0;\nexpose(&v0);")).is_none());
        assert!(staged(&input.replace("v0 = M2C_FIELD", "observe();\nv0 = M2C_FIELD")).is_none());
    }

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

    fn loop_body() -> String {
        let body = BODY.replace("if (pass) {", "do {\nif (primary) {\nv2 = 0;\nout->t = v2;\n}\nif (pass) {");
        format!("{MACRO}\n{}\n}} while (--count);\n}}", body.rsplit_once('}').unwrap().0.trim_end())
    }

    #[test]
    fn narrows_an_isolated_coordinate_in_the_face_loop() {
        let source = loop_body();
        let candidate = variants(&cs(&source), &cs("paint"), &[]).into_iter().find_map(|(family, child)| {
            (family == cs(SPLIT) && text(&child).contains("out->t = triangleVertexT;")).then(|| text(&child))
        }).expect("isolated overlay T");
        assert!(candidate.contains("do {\ns16 triangleVertexT;"));
        assert!(candidate.contains("triangleVertexT = M2C_FIELD(image, u8 *, 5) * 0x10;"));
        assert!(candidate.contains("v2 = 0;\nout->t = v2;"));
        assert!(candidate.contains("out->s = u2;\nout->t = triangleVertexT;"));
    }

    #[test]
    fn keeps_a_coordinate_with_an_additional_read_in_its_original_web() {
        let source = loop_body().replace("out->t = v2;\nout++;", "out->t = v2;\nsave(v2);\nout++;");
        assert!(variants(&cs(&source), &cs("paint"), &[]).into_iter().all(|(family, child)| {
            family != cs(SPLIT) || !text(&child).contains("out->t = triangleVertexT;")
        }));
    }


    #[test]
    fn narrows_a_single_quad_coordinate_and_keeps_triangle_choices_separate() {
        let source = loop_body().replace("u32 v2;", "u32 v2;\nu32 u3;\nu32 v3;")
            .replace("if (pass) {", "if (pass) {\nM2C_FIELD(image, u16 *, 6) = texture[3];\nu3 = M2C_FIELD(image, u8 *, 6) * 0x10;\nv3 = M2C_FIELD(image, u8 *, 7) * 0x10;")
            .replace("out->t = v2;\nout++;", "out->t = v2;\nout++;\nout->s = u3;\nout->t = v3;\nout++;")
            .replace("out->s = u2;", "if (skip) goto emit;\nout->flag = 0;\nemit:\nout->s = u2;");
        let result = variants(&cs(&source), &cs("paint"), &[]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, cs(SPLIT));
        let candidate = text(&result[0].1);
        assert!(candidate.contains("do {\ns16 quadOverlayThirdT;"));
        assert!(candidate.contains("out->s = u2;\nout->t = quadOverlayThirdT;"));
        assert!(candidate.contains("out->s = u3;\nout->t = v3;"));
        let bypass = source.replace("if (pass) {", "if (pass) {\nif (skip) goto emit;");
        assert!(variants(&cs(&bypass), &cs("paint"), &[]).is_empty());
    }


    #[test]
    fn narrows_an_unsigned_quad_coordinate_in_its_overlay_block() {
        let source = loop_body().replace("u32 v2;", "u32 v2;\nu32 u3;\nu16 v3;")
            .replace("out->t = v2;\n}\nif (pass)", "out->t = v2;\nv3 = 1;\nout->t = v3;\n}\nif (pass)")
            .replace("if (pass) {", "if (pass) {\nM2C_FIELD(image, u16 *, 6) = texture[3];\nu3 = M2C_FIELD(image, u8 *, 6) * 0x10;\nv3 = M2C_FIELD(image, u8 *, 7) * 0x10;")
            .replace("out->t = v2;\nout++;", "out->t = v2;\nout++;\nout->s = u3;\nout->t = v3;\nout++;");
        let candidate = variants(&cs(&source), &cs("paint"), &[]).into_iter().find_map(|(family, child)| {
            (family == cs(SPLIT) && text(&child).contains("out->t = quadOverlayLastT;")).then(|| text(&child))
        }).expect("isolated last overlay T");
        assert!(candidate.contains("if (pass) {\ns16 quadOverlayLastT;"));
        assert!(candidate.contains("v3 = 1;\nout->t = v3;"));
    }


    #[test]
    fn offers_each_pair_of_three_quad_scopes() {
        let source = loop_body().replace("u32 v2;", "u32 v2;\nu32 u3;\nu32 v3;")
            .replace("if (pass) {", "if (pass) {\nM2C_FIELD(image, u16 *, 6) = texture[3];\nu3 = M2C_FIELD(image, u8 *, 6) * 0x10;\nv3 = M2C_FIELD(image, u8 *, 7) * 0x10;")
            .replace("out->t = v2;\nout++;", "out->t = v2;\nout++;\nout->s = u3;\nout->t = v3;\nout++;");
        let (head, body) = source.split_once("do {\n").unwrap();
        let loop_body = body.rsplit_once('}').unwrap().0;
        let joined = format!("{head}do {{\n{loop_body}do {{\n{loop_body}do {{\n{loop_body}}}");
        let counts: Vec<_> = variants(&cs(&joined), &cs("paint"), &[]).iter()
            .filter(|(family, _)| *family == cs(SPLIT))
            .map(|(_, child)| text(child).matches("s16 quadOverlayThirdT;").count())
            .filter(|count| *count > 0)
            .collect();
        assert_eq!(counts, vec![3, 2, 2, 2]);
    }

}
