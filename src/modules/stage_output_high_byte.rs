//! Stage the shifted high component in runs of consecutive packed vertex stores.
use std::collections::BTreeMap;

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
    let Some(temporary) = ["highByte", "packedHighByte"].into_iter().find(|&name| !taken(name)) else {
        return vec![];
    };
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
    let mut by_count: BTreeMap<usize, Vec<Edit>> = BTreeMap::new();
    let mut start = 0;
    while start < pairs.len() {
        let mut end = start + 1;
        while end < pairs.len() && continues(pairs[end - 1].1, pairs[end].0) {
            end += 1;
        }
        if end - start >= 2 {
            let changes = by_count.entry(end - start).or_default();
            for &(red_green, blue_alpha) in &pairs[start..end] {
                for store in [red_green, blue_alpha] {
                    let Store { range, indent, cursor, member, low, high } = store;
                    changes.push((range.0, range.1, cs(&format!(
                        "{indent}{{\n{indent}s32 {temporary} = {high};\n\
                         {indent}{cursor}->{member} = (s16) ({low} + {temporary});\n{indent}}}"
                    ))));
                }
            }
        }
        start = end;
    }
    by_count.into_values()
        .map(|changes| (cs(FAMILY), edit(source, &changes)))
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
    fn leaves_address_taken_high_components_and_separate_vertices() {
        let source = SOURCE.replace("u8 alpha;", "u8 alpha;\nload(&red);");
        assert!(variants(&cs(&source), &cs("put"), &[]).is_empty());
        let source = SOURCE.replace("out->s = s;", "observe();\nout->s = s;");
        assert!(variants(&cs(&source), &cs("put"), &[]).is_empty());
    }
}
