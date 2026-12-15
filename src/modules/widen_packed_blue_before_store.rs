//! Use a halfword for a decoded blue component committed as the upper byte of a halfword store.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, rstrip, span, Edit};
use super::stage_repeated_vertex_depth_stores::independent_payload_scalar;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "widen_packed_blue_before_store";
const HIGH_BYTE: &str = "stage_packed_blue_high_byte";
const HIGH_BLUE: &str = "thirdOverlayBlueHigh";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, HIGH_BYTE],
    needs: &["source", "name", "header"],
    order: 121,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn stage_high_byte(part: &View, source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(part.body(), "& 0x1F) * 8) << 0x10) >> 8") {
        return vec![];
    }
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || ["u16", "u32"].iter().any(|name| macros.contains(&cs(name)))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("s32", 32, true), ("u16", 16, false), ("u32", 32, false)]
            .into_iter()
            .any(|(ty, bits, signed)| scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed)))
    {
        return vec![];
    }

    let blue = fresh(clean, &context, HIGH_BLUE);
    let tokens = re(IDENT);
    let mut proposals = Vec::new();
    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        let stores = re_m(&format!(
            concat!(
                r"^([ \t]*){cursor}->rg = \(s16\) \({id} \+ \(\(s32\) \({id} << 0x10\) >> 8\)\);(\r?\n)",
                r"(?:[ \t]*{cursor}->z = {id};\r?\n)?",
                r"[ \t]*{cursor}->ba = \(s16\) \(\({id} & 0xFF\) \+ ",
                r"(\(\(s32\) \(\(\(({id}) & 0x1F\) \* 8\) << 0x10\) >> 8\))\);\r?\n",
                r"[ \t]*{cursor}\+\+;"
            ),
            cursor = cursor,
            id = IDENT,
        ));
        for hit in finditer(&stores, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let packed = group(clean, &hit, 4);
            if clean[start..end] != source[start..end]
                || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || tokens.find_all(&clean[start..end]).iter()
                    .any(|word| macros.contains(group(&clean[start..end], word, 0)))
                || !independent_payload_scalar(part, packed, start)
            {
                continue;
            }
            let Some(opening) = enclosing_block(clean, start as isize, part.opening as isize) else {
                continue;
            };
            let declaration = opening as usize + 1;
            let indent: String = group(clean, &hit, 1).iter().collect();
            let newline: String = group(clean, &hit, 2).iter().collect();
            if !clean[declaration..].starts_with(&cs(&newline)) {
                continue;
            }
            let packed: String = packed.iter().collect();
            let (lo, hi) = span(&hit, 3);
            // A five-bit component shifted by 11 fits exactly in a halfword.
            // The ordinary scalar cannot alias either of the prior vertex stores.
            let edits = [
                (declaration, declaration, cs(&format!("{newline}{indent}u16 {blue};"))),
                (start, start, cs(&format!("{indent}{blue} = (u32) ({packed} & 0x1F) << 11;{newline}"))),
                (lo, hi, cs(&blue)),
            ];
            proposals.push((cs(HIGH_BYTE), edit(source, &edits)));
            if proposals.len() == 8 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let declaration = re_m(&format!(r"^[ \t]*(s8)[ \t]+({IDENT})[ \t]*;"));
    let mut groups: Vec<Vec<Edit>> = vec![];
    for declared in finditer(&declaration, clean, part.opening + 1, part.end) {
        let scalar: String = group(clean, &declared, 2).iter().collect();
        let is_macro = re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s8|s16|s32|{scalar})\b"
        ));
        if is_macro.search(source, 0).is_some() || is_macro.search(header, 0).is_some() {
            continue;
        }
        let (start, _) = span(&declared, 0);
        let Some(opening) = enclosing_block(clean, start as isize, part.opening as isize) else {
            continue;
        };
        let opening = opening as usize;
        let Some(end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let body = &clean[opening..end];
        if re(&format!(r"\b{scalar}\b")).find_all(body).len() != 3 {
            continue;
        }
        let decode = re_m(&format!(
            r"^[ \t]*{scalar}[ \t]*=[ \t]*\((s8)\)[ \t]*\(\(({IDENT})[ \t]*&[ \t]*0[xX]1[fF]\)[ \t]*<<[ \t]*3\);"
        ));
        let packing = re_m(&format!(
            r"(?x)^[ \t]*s32[ \t]+({IDENT})[ \t]*=[ \t]*(\(\(s32\)[ \t]*{scalar}[ \t]*\*[ \t]*256\));"
        ));
        let (defs, fin) = (decode.find_all(body), packing.find_all(body));
        let ([packed_source], [packed_value]) = (defs.as_slice(), fin.as_slice()) else {
            continue;
        };
        let (_, decode_end) = span(packed_source, 0);
        let (packed_start, packed_end) = span(packed_value, 0);
        if decode_end > packed_start {
            continue;
        }
        let tmp: String = group(body, packed_value, 1).iter().collect();
        let sink = re(&format!(
            r"\s*{IDENT}->ba[ \t]*=[ \t]*\(s16\)[ \t]*\({tmp}[ \t]*\+[ \t]*\({IDENT}[ \t]*&[ \t]*0[xX][Ff][Ff]\)\);\s*\}}"
        ));
        if sink.match_at(body, packed_end).is_none()
            || re(&format!(r"\b{tmp}\b")).find_all(body).len() < 2
        {
            continue;
        }
        let Some(packing_block) =
            enclosing_block(clean, (opening + packed_start) as isize, opening as isize)
        else {
            continue;
        };
        let packing_block = packing_block as usize;
        let Some(packing_end) = close(clean, packing_block, '{', '}') else {
            continue;
        };
        if re(&format!(r"\b{tmp}\b"))
            .find_all(&clean[packing_block..packing_end])
            .len()
            != 2
        {
            continue;
        }
        let (a, b) = span(&declared, 1);
        let (c, d) = span(packed_source, 1);
        let (e, f) = span(packed_value, 2);
        if [
            [a, b],
            [opening + c, opening + d],
            [opening + e, opening + f],
        ]
        .iter()
        .any(|&[l, r]| clean[l..r] != source[l..r])
        {
            continue;
        }
        groups.push(vec![
            (a, b, cs("s16")),
            (opening + c, opening + d, cs("s16")),
            (
                opening + e,
                opening + f,
                cs(&format!("((s32) ({scalar} << 0x10) >> 8)")),
            ),
        ]);
        if groups.len() == 8 {
            break;
        }
    }
    let combined: Vec<_> = groups.iter().flatten().cloned().collect();
    let mut choices = Vec::new();
    if groups.len() > 1 {
        choices.push((cs(FAMILY), edit(source, &combined)));
    }
    choices.extend(groups.iter().map(|site| (cs(FAMILY), edit(source, site))));
    choices.extend(stage_high_byte(&part, source, header));
    choices
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "widen_packed_blue_before_store.variants" {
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
    const SAMPLE: &str = "void f(u16 value) {\nif (ready) {\ns8 blue;\nblue = (s8)((value & 0x1F) << 3);\n{\ns32 high = ((s32)blue * 256);\nout->ba = (s16) (high + (alpha & 0xFF));\n}\n}\n}";

    const HIGH_HEADER: &str = r#"
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;

    const HIGH_SAMPLE: &str = r#"void f(void) {
u16 packed;
s16 red;
s16 green;
s16 alpha;
s16 depth;
if (ready) {
packed = read_color();
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out->z = depth;
out->ba = (s16) ((alpha & 0xFF) + ((s32) (((packed & 0x1F) * 8) << 0x10) >> 8));
out++;
}
}"#;

    #[test]
    fn stages_the_bounded_packed_blue_before_the_color_stores() {
        let expected = HIGH_SAMPLE
            .replace("if (ready) {", "if (ready) {\nu16 thirdOverlayBlueHigh;")
            .replace("out->rg", "thirdOverlayBlueHigh = (u32) (packed & 0x1F) << 11;\nout->rg")
            .replace("((s32) (((packed & 0x1F) * 8) << 0x10) >> 8)", "thirdOverlayBlueHigh");
        assert_eq!(
            variants(&cs(HIGH_SAMPLE), &cs("f"), &cs(HIGH_HEADER)),
            [(cs(HIGH_BYTE), cs(&expected))]
        );
    }

    #[test]
    fn rejects_aliased_or_volatile_input_and_a_conditionally_entered_store() {
        for (old, new) in [
            ("u16 packed;", "volatile u16 packed;"),
            ("packed = read_color();", "packed = read_color();\nobserve(&packed);"),
            ("out->rg", "if (ready)\nout->rg"),
            ("out->z = depth;", "again: out->z = depth;"),
            ("packed & 0x1F", "packed & 0x3F"),
        ] {
            let source = HIGH_SAMPLE.replace(old, new);
            assert!(variants(&cs(&source), &cs("f"), &cs(HIGH_HEADER)).is_empty(), "{new}");
        }
    }

    #[test]
    fn keeps_the_low_halfword_and_preserves_the_blue_scale() {
        let out = variants(&cs(SAMPLE), &cs("f"), &[]);
        let expected = SAMPLE
            .replace("s8 blue;", "s16 blue;")
            .replace("= (s8)", "= (s16)")
            .replace("((s32)blue * 256)", "((s32) (blue << 0x10) >> 8)");
        assert_eq!(out, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn rejects_an_observable_wider_temporary_or_unsafe_sink() {
        for c in [
            SAMPLE.replace("s8 blue;", "s8 blue;\nuse(&blue);"),
            SAMPLE.replace("(s16) (high", "(s32) (high"),
            SAMPLE.replace("0x1F", "0x3F"),
            SAMPLE.replace("alpha & 0xFF", "alpha"),
        ] {
            assert!(variants(&cs(&c), &cs("f"), &[]).is_empty());
        }
    }
}
