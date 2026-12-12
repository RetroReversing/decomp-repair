//! Stage the shifted high component in runs of consecutive packed vertex stores.
//! A four-vertex run can also stage only the final two blue/alpha stores.
use std::collections::BTreeMap;

use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_output_high_byte";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

struct Store {
    range: (usize, usize),
    indent: String,
    cursor: String,
    member: String,
    low: String,
    high: String,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->rg") || !contains(source, "->ba") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let pattern = re_m(&format!(concat!(
        r"(?x)^([ \t]*)({i})->(rg|ba)[ \t]*=[ \t]*",
        r"\(s16\)[ \t]*\(((?:{i}(?:\.{i})?|\({i}[ \t]*&[ \t]*0[xX][fF]{{2}}\)))",
        r"[ \t]*\+[ \t]*(\(\(s32\)[ \t]*\(({i})[ \t]*<<[ \t]*0[xX]10\)[ \t]*>>[ \t]*8\))\);"
    ), i = IDENT));
    let taken = |candidate: &str| {
        let name = re(&format!(r"\b{candidate}\b"));
        name.search(clean, 0).is_some() || name.search(header, 0).is_some()
    };
    let unused = |names: [&str; 2]| {
        names.into_iter().find(|&name| !taken(name)).map(str::to_owned)
            .unwrap_or_else(|| fresh(clean, header, names[1]))
    };
    let temporary = unused(["highByte", "packedHighByte"]);
    let stores: Vec<_> = finditer(&pattern, clean, part.opening + 1, part.end)
        .into_iter()
        .filter_map(|site| {
            let scalar = text(group(clean, &site, 6));
            let declaration = re_m(&format!(r"^[ \t]*(?:u16|s16|u32|s32) {scalar};"));
            let address = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{scalar}\b"));
            if declaration.find_all(part.body()).len() != 1
                || address.search(part.body(), 0).is_some()
            {
                return None;
            }
            let macro_ = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{scalar}\b"));
            if macro_.search(header, 0).is_some() || macro_.search(clean, 0).is_some() {
                return None;
            }
            Some(Store {
                range: span(&site, 0),
                indent: text(group(clean, &site, 1)),
                cursor: text(group(clean, &site, 2)),
                member: text(group(clean, &site, 3)),
                low: text(group(source, &site, 4)),
                high: text(group(source, &site, 5)),
            })
        })
        .collect();
    let pairs: Vec<_> = stores.windows(2).filter_map(|pair| {
        let [red_green, blue_alpha] = pair else { return None };
        (red_green.member == "rg" && blue_alpha.member == "ba"
            && red_green.cursor == blue_alpha.cursor
            && clean[red_green.range.1..blue_alpha.range.0].iter().all(|c| c.is_whitespace()))
            .then_some((red_green, blue_alpha))
    }).collect();
    let continues = |first: &Store, next: &Store| {
        if first.cursor != next.cursor {
            return false;
        }
        let ptr = &first.cursor;
        let pattern = re(&format!(concat!(
            r"(?x)\A\s*{ptr}\+\+;\s*",
            r"(?:\*\(s16[ \t]*\*\){ptr}|{ptr}->x)[ \t]*=[^;\n]*;\s*",
            r"{ptr}->y[ \t]*=[^;\n]*;\s*{ptr}->z[ \t]*=[^;\n]*;\s*",
            r"{ptr}->s[ \t]*=[^;\n]*;\s*{ptr}->t[ \t]*=[^;\n]*;\s*\Z"
        ), ptr = ptr));
        pattern.search(&clean[first.range.1..next.range.0], 0).is_some()
    };
    let stage = |store: &Store| {
        let Store { range, indent, cursor, member, low, high } = store;
        (range.0, range.1, cs(&format!(
            "{indent}{{\n{indent}s32 {temporary} = {high};\n\
             {indent}{cursor}->{member} = (s16) ({low} + {temporary});\n{indent}}}"
        )))
    };
    let mut by_count: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();
    let mut final_blue_alpha = vec![];
    let mut start = 0;
    while start < pairs.len() {
        let mut end = start + 1;
        while end < pairs.len() && continues(pairs[end - 1].1, pairs[end].0) {
            end += 1;
        }
        if end - start >= 2 {
            let changes = by_count.entry(end - start).or_default();
            for &(red_green, blue_alpha) in &pairs[start..end] {
                changes.extend([stage(red_green), stage(blue_alpha)]);
            }
            if end - start == 4 {
                final_blue_alpha.extend(pairs[end - 2..end].iter().map(|pair| stage(pair.1)));
            }
        }
        start = end;
    }
    let mut result: Vec<_> = by_count.into_values()
        .chain((!final_blue_alpha.is_empty()).then_some(final_blue_alpha))
        .map(|changes| (cs(FAMILY), edit(source, &changes)))
        .collect();
    let shifted_byte = unused(["highWord", "packedHighWord"]);
    result.extend(stage_unsigned_field_bytes(source, &part, header, &shifted_byte));
    result
}

fn stage_unsigned_field_bytes(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    temporary: &str,
) -> Vec<(Text, Text)> {
    let directive = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b");
    let definition = re_m(concat!(
        r"(?x)^[ \t]*\#[ \t]*define[ \t]+M2C_FIELD\(expr,[ \t]*type_ptr,[ \t]*offset\)[ \t]+",
        r"\(\*\(type_ptr\)\(\(s8[ \t]*\*\)\(expr\)[ \t]*\+[ \t]*\(offset\)\)\)[ \t]*$"
    ));
    let clean = &part.clean;
    if directive.find_all(clean).len() + directive.find_all(header).len() != 1
        || (definition.search(clean, 0).is_none() && definition.search(header, 0).is_none())
    {
        return vec![];
    }

    let pattern = re_m(&format!(concat!(
        r"(?x)^([ \t]*)({i})->rg[ \t]*=[^;\n]+;\n",
        r"([ \t]*)(\2->ba)[ \t]*=[ \t]*\(s16\)[ \t]*",
        r"\(({i}(?:\.{i})?)[ \t]*\+[ \t]*",
        r"\((M2C_FIELD\({i},[ \t]*u8[ \t]*\*,[ \t]*(?:0[xX][0-9a-fA-F]+|[0-9]+)\)",
        r"[ \t]*<<[ \t]*8)\)\);[ \t]*$"
    ), i = IDENT));
    // Keep individual vertex choices. Staging every store together also reshapes
    // unrelated register lifetimes in renderers with several emission paths.
    finditer(&pattern, clean, part.opening + 1, part.end)
        .into_iter()
        .take(24)
        .map(|site| {
            let start = span(&site, 3).0;
            let end = span(&site, 0).1;
            let indent = text(group(source, &site, 3));
            let dest = text(group(source, &site, 4));
            let low = text(group(source, &site, 5));
            let high = text(group(source, &site, 6));
            let replacement = cs(&format!(
                "{indent}{{\n{indent}s32 {temporary} = {high};\n\
                 {indent}{dest} = (s16) ({temporary} + {low});\n{indent}}}"
            ));
            (cs(FAMILY), edit(source, &[(start, end, replacement)]))
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_output_high_byte.variants" {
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

    const SOURCE: &str = "void put(void) {
u16 red;
u16 blue;
s16 green;
u8 alpha;
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out->ba = (s16) (alpha + ((s32) (blue << 0x10) >> 8));
out++;
out->x = point->x;
out->y = point->y;
out->z = point->z;
out->s = s;
out->t = t;
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out->ba = (s16) (alpha + ((s32) (blue << 0x10) >> 8));
out++;
}";

    #[test]
    fn stages_each_store_in_a_consecutive_run() {
        let result = variants(&cs(SOURCE), &cs("put"), &[]);
        assert_eq!(result.len(), 1);
        let child = text(&result[0].1);
        assert_eq!(child.matches("s32 highByte =").count(), 4);
        assert!(child.contains("out->ba = (s16) (alpha + highByte);"));
    }

    #[test]
    fn also_stages_only_the_last_two_blue_alpha_stores_of_a_quad() {
        let append = SOURCE.rsplit_once("out++;\n").unwrap().0.split_once("out++;\n").unwrap().1;
        let quad = SOURCE.replace("\n}", &format!("\n{append}out++;\n{append}out++;\n}}"));
        let result = variants(&cs(&quad), &cs("put"), &[]);
        assert_eq!(result.len(), 2);
        let tail = text(&result[1].1);
        assert_eq!(tail.matches("s32 highByte =").count(), 2);
        assert_eq!(tail.matches("out->ba = (s16) (alpha + highByte);").count(), 2);
        assert_eq!(tail.matches("out->rg = (s16) (green + ((s32)").count(), 4);
        assert!(tail.find("s32 highByte =").unwrap() > tail.match_indices("out++;").nth(1).unwrap().0);
    }

    #[test]
    fn leaves_address_taken_high_components_and_separate_vertices() {
        let source = SOURCE.replace("u8 alpha;", "u8 alpha;\nload(&red);");
        assert!(variants(&cs(&source), &cs("put"), &[]).is_empty());
        let source = SOURCE.replace("out->s = s;", "observe();\nout->s = s;");
        assert!(variants(&cs(&source), &cs("put"), &[]).is_empty());
    }

    const BYTE_FIELD: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void put(void) {
out->rg = (s16) (green + (red << 8));
out->ba = (s16) (opacity.value + (M2C_FIELD(colors, u8 *, 0xA) << 8));
out++;
out->rg = (s16) (green2 + (red2 << 8));
out->ba = (s16) (opacity2 + (M2C_FIELD(colors, u8 *, 14) << 8));
out++;
}";

    #[test]
    fn stages_a_shifted_field_byte_in_each_vertex_independently() {
        let children = variants(&cs(BYTE_FIELD), &cs("put"), &[]);
        assert_eq!(children.len(), 2);
        let first = text(&children[0].1);
        assert!(first.contains("s32 highWord = M2C_FIELD(colors, u8 *, 0xA) << 8;"));
        assert!(first.contains("out->ba = (s16) (highWord + opacity.value);"));
        assert!(first.contains("out->ba = (s16) (opacity2 + (M2C_FIELD(colors, u8 *, 14) << 8));"));
    }

    #[test]
    fn stages_more_vertices_when_the_usual_temporaries_are_already_used() {
        let byte_fields = BYTE_FIELD.replace("void put(void) {", concat!(
            "void put(void) {\n",
            "{ s32 highWord = 0; observe(highWord); }\n",
            "{ s32 packedHighWord = 0; observe(packedHighWord); }"
        ));
        let header = cs("#define packedHighWord_ replacement");
        let children = variants(&cs(&byte_fields), &cs("put"), &header);
        assert_eq!(children.len(), 2);
        assert!(text(&children[1].1).contains("s32 packedHighWord__ = M2C_FIELD(colors, u8 *, 14) << 8;"));

        let shift_pair = SOURCE.replace("u16 red;", concat!(
            "u16 red;\ns32 highByte;\ns32 packedHighByte;"
        ));
        let result = variants(&cs(&shift_pair), &cs("put"), &[]);
        assert_eq!(result.len(), 1);
        assert_eq!(text(&result[0].1).matches("s32 packedHighByte_ = ").count(), 4);
    }

    #[test]
    fn rejects_unknown_field_macros_and_store_expressions() {
        let custom = BYTE_FIELD.replace("(s8 *)(expr) + (offset)", "(s8 *)load(expr) + (offset)");
        assert!(variants(&cs(&custom), &cs("put"), &[]).is_empty());
        let wide = BYTE_FIELD.replace("u8 *", "s32 *");
        assert!(variants(&cs(&wide), &cs("put"), &[]).is_empty());
        let effectful = BYTE_FIELD.replace("M2C_FIELD(colors,", "M2C_FIELD(next_colors(),");
        assert!(variants(&cs(&effectful), &cs("put"), &[]).is_empty());
    }

}
