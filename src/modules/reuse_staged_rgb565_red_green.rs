//! Reuse RGB565 extraction temporaries whose definitions and reads are private to their switch arms.
use super::pattern_repairs::contains;
use super::reuse_staged_rgb565_blue::{variants_for, StagePattern};
use super::RustRepairMeta;

type Text = Vec<char>;
const FAMILY: &str = "reuse_staged_rgb565_red_green";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 133,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const RED: &str = concat!(
    r"^[ \t]*({id})\s*=\s*\(u32\)\s*\(({id})\s*&\s*0xF800\)\s*>>\s*8;[ \t]*\r?\n",
    r"[ \t]*({id})\s*=\s*\(u16\)\s*(\1);"
);
const GREEN: &str = concat!(
    r"^[ \t]*({id})\s*=\s*\(u32\)\s*\(({id})\s*&\s*0x7E0\)\s*>>\s*3;[ \t]*\r?\n",
    r"[ \t]*({id})\s*=\s*\(u16\)\s*(\1);"
);

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0x1F") || !contains(source, "0xF800") || !contains(source, "0x7E0") {
        return vec![];
    }
    [(RED, "0x7E0"), (GREEN, "0xF800")]
        .into_iter()
        .flat_map(|(expression, companion)| variants_for(source, function, header, StagePattern {
            family: FAMILY,
            temporary: "u32",
            casts: &[("u32", 32, false), ("u16", 16, false)],
            expression,
            other_masks: [companion, "0x1F"],
            look_before: false,
            limit: 16,
        }))
        .collect()
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else { return None };
    if method != "reuse_staged_rgb565_red_green.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const HEADER: &str = "typedef unsigned int u32; typedef unsigned short u16;";
    const SOURCE: &str = r#"void f(int which, u16 a, u16 b) {
    u32 firstRed;
    u32 secondRed;
    u32 firstGreen;
    u32 secondGreen;
    u16 red, green, blue;
    switch (which) {
    case 1: {
        firstRed = (u32) (a & 0xF800) >> 8;
        red = (u16) firstRed;
        firstGreen = (u32) (a & 0x7E0) >> 3;
        green = (u16) firstGreen;
        blue = (a & 0x1F) * 8;
    } break;
    case 2: {
        secondRed = (u32) (b & 0xF800) >> 8;
        red = (u16) secondRed;
        secondGreen = (u32) (b & 0x7E0) >> 3;
        green = (u16) secondGreen;
        blue = (b & 0x1F) * 8;
    } break;
    }
}
"#;

    #[test]
    fn reuses_the_red_and_green_stages_independently() {
        let expected = ["Red", "Green"].map(|channel| {
            let first = format!("first{channel}");
            let second = format!("second{channel}");
            (cs(FAMILY), cs(&SOURCE.replace(&format!("    u32 {second};\n"), "").replace(&second, &first)))
        });
        assert_eq!(variants(&cs(SOURCE), &cs("f"), &cs(HEADER)), expected);
    }

    #[test]
    fn rejects_a_stage_that_has_another_use_or_destination() {
        for source in [
            SOURCE.replace("red = (u16) secondRed;", "red = (u16) secondRed;\n        inspect(secondRed);"),
            SOURCE.replace("red = (u16) secondRed;", "other = (u16) secondRed;"),
        ] {
            let proposals = variants(&cs(&source), &cs("f"), &cs(HEADER));
            assert_eq!(proposals.len(), 1);
            assert!(contains(&proposals[0].1, "u32 secondRed;"));
        }
    }

    #[test]
    fn requires_an_unsigned_nonvolatile_word() {
        for header in [
            HEADER.replace("unsigned int", "int"),
            HEADER.replace("unsigned int", "volatile unsigned int"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("f"), &cs(&header)).is_empty());
        }
    }
}
