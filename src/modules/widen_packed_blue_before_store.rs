//! Use a halfword for a decoded blue component committed as the upper byte of a halfword store.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "widen_packed_blue_before_store";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 121,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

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
