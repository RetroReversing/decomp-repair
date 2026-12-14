//! Reuse the signed word that carries consecutive fixed-point shade results.
//! Each result is clamped and copied before the next product is evaluated,
//! with the comparison either before or after the narrowing assignment.
use super::case_temporary_repairs::{depth_at, mentions};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, view_cached, Decl, IDENT};
use super::pattern_repairs::{contains, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_clamped_scale_results";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const RESULT: &str = concat!(
    r"^[ \t]*({id})[ \t]*=[ \t]*\(s32\)[ \t]*\(\(s16\)[ \t]*({id})[ \t]*\*[ \t]*({id})\)",
    r"[ \t]*/[ \t]*4096;[ \t]*\r?\n",
);
const CLAMP_IF: &str = concat!(
    r"[ \t]*\2[ \t]*=[ \t]*\(u16\)[ \t]*(\1);[ \t]*\r?\n",
    r"[ \t]*if[ \t]*\([ \t]*(?:\(s16\)[ \t]*)?(\1)[ \t]*>=[ \t]*(?:0x100|256)[ \t]*\)[ \t]*\{[ \t]*\r?\n",
    r"[ \t]*\2[ \t]*=[ \t]*(?:0xFF|255);[ \t]*\r?\n[ \t]*\}",
);
const CLAMP_SELECT: &str = concat!(
    r"[ \t]*\2[ \t]*=[ \t]*\([ \t]*(?:\(s16\)[ \t]*)?(\1)[ \t]*>=[ \t]*(?:0x100|256)[ \t]*\)",
    r"[ \t]*\?[ \t]*(?:0xFF|255)[ \t]*:[ \t]*\(u16\)[ \t]*(\1);",
);

const CLAMP_BEFORE_NARROW: &str = concat!(
    r"[ \t]*if[ \t]*\([ \t]*(?:\(s16\)[ \t]*)?(\1)[ \t]*>=[ \t]*(?:0x100|256)[ \t]*\)[ \t]*\{[ \t]*\r?\n",
    r"[ \t]*(\1)[ \t]*=[ \t]*(?:0xFF|255);[ \t]*\r?\n[ \t]*\}[ \t]*\r?\n",
    r"[ \t]*\2[ \t]*=[ \t]*\(u16\)[ \t]*(\1);",
);

#[derive(Clone)]
struct Stage {
    start: usize,
    end: usize,
    scale: (usize, usize),
    name_uses: Vec<(usize, usize)>,
}

fn stages(part: &super::integer_repair_support::View) -> Vec<Stage> {
    view_cached(part, FAMILY, || {
        let mut out = vec![];
        let offset = part.opening + 1;
        let body = part.body();
        for (clamp, use_groups) in [
            (CLAMP_IF, 4..=5),
            (CLAMP_SELECT, 4..=5),
            (CLAMP_BEFORE_NARROW, 4..=6),
        ] {
            let pattern = format!("{RESULT}{clamp}").replace("{id}", IDENT);
            for hit in re_m(&pattern).find_all(body) {
                let (start, end) = span(&hit, 0);
                let absolute = |index| {
                    let (lo, hi) = span(&hit, index);
                    (offset + lo, offset + hi)
                };
                out.push(Stage {
                    start: offset + start,
                    end: offset + end,
                    scale: absolute(3),
                    name_uses: std::iter::once(1)
                        .chain(use_groups.clone())
                        .map(absolute)
                        .collect(),
                });
            }
        }
        out.sort_by_key(|stage| stage.start);
        out
    })
}

fn remove_declaration(source: &[char], decl: &Decl) -> Edit {
    let start = source[..decl.start]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let end = source[decl.end..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(source.len(), |i| decl.end + i);
    let own_line = source[start..decl.start].iter().all(|c| c.is_whitespace())
        && source[decl.end..end].iter().all(|c| c.is_whitespace());
    let (start, end) = if own_line {
        (start, (end + 1).min(source.len()))
    } else {
        (decl.start, decl.end)
    };
    (start, end, vec![])
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, "4096") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let work = stages(&part);
    if work.len() < 3 {
        return vec![];
    }
    let clean = &part.clean;
    let context = [
        super::csource::blank(header),
        cs("\n"),
        clean[..part.opening].to_vec(),
    ]
    .concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || [("s32", 32, true), ("s16", 16, true), ("u16", 16, false)]
            .iter()
            .any(|&(name, bits, signed)| {
                scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
                    || re(&format!(
                        r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{name}\s*;"
                    ))
                    .search(&context, 0)
                    .is_some()
            })
    {
        return vec![];
    }
    let definitions =
        re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*").find_all(&context);
    let declarations = locals_for(&part);
    let declaration = |stage: &Stage| {
        let (start, end) = stage.name_uses[0];
        let name = &clean[start..end];
        let decl = declarations.iter().find(|item| item.name(&part) == name)?;
        (decl.end < stage.start
            && depth_at(clean, part.opening + 1, decl.start) == 0
            && decl.type_(&part) == cs("s32")
            && refs(&part, decl) == stage.name_uses
            && !definitions
                .iter()
                .any(|hit| mentions(name).search(group(&context, hit, 0), 0).is_some()))
        .then_some(decl)
    };

    let mut out = vec![];
    for region in work.windows(3) {
        let [a, b, c] = region else { unreachable!() };
        let scale = |stage: &Stage| &clean[stage.scale.0..stage.scale.1];
        if scale(a) != scale(b)
            || scale(a) != scale(c)
            || !clean[a.end..b.start].iter().all(|c| c.is_whitespace())
            || !clean[b.end..c.start].iter().all(|c| c.is_whitespace())
        {
            continue;
        }
        // All three declarations are private to these assignments and the
        // following clamps. A name shared by two stages fails the reference check.
        let (Some(keep), Some(second), Some(third)) =
            (declaration(a), declaration(b), declaration(c))
        else {
            continue;
        };
        let mut edits = vec![
            remove_declaration(source, second),
            remove_declaration(source, third),
        ];
        edits.extend(
            b.name_uses
                .iter()
                .chain(c.name_uses.iter())
                .map(|&(lo, hi)| (lo, hi, keep.name(&part).to_vec())),
        );
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "reuse_clamped_scale_results.variants" {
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

    const HEADER: &str = "typedef int s32; typedef short s16; typedef unsigned short u16;";
    const SOURCE: &str = r#"void f(s32 factor, u16 red, u16 green, u16 blue) {
    s32 redResult;
    s32 greenResult;
    s32 blueResult;
    if (factor != 4096) {
        redResult = (s32) ((s16) red * factor) / 4096;
        red = (u16) redResult;
        if (redResult >= 0x100) {
            red = 0xFF;
        }
        greenResult = (s32) ((s16) green * factor) / 4096;
        green = (u16) greenResult;
        if (greenResult >= 0x100) {
            green = 0xFF;
        }
        blueResult = (s32) ((s16) blue * factor) / 4096;
        blue = ((s16) blueResult >= 0x100) ? 0xFF : (u16) blueResult;
    }
    output(red, green, blue);
}
"#;

    #[test]
    fn shares_three_results_without_moving_the_clamps() {
        let expected = SOURCE
            .replace("    s32 greenResult;\n", "")
            .replace("    s32 blueResult;\n", "")
            .replace("greenResult", "redResult")
            .replace("blueResult", "redResult");
        assert_eq!(
            variants(&cs(SOURCE), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn shares_the_result_when_the_clamp_precedes_the_narrowing_copy() {
        let source = SOURCE.replace(
            "        red = (u16) redResult;\n        if (redResult >= 0x100) {\n            red = 0xFF;\n        }",
            "        if (redResult >= 0x100) {\n            redResult = 0xFF;\n        }\n        red = (u16) redResult;",
        );
        let expected = source
            .replace("    s32 greenResult;\n", "")
            .replace("    s32 blueResult;\n", "")
            .replace("greenResult", "redResult")
            .replace("blueResult", "redResult");
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn rejects_observable_or_nonconsecutive_changes() {
        for source in [
            SOURCE.replace(
                "output(red, green, blue);",
                "output(redResult, green, blue);",
            ),
            SOURCE.replace("s32 greenResult;", "volatile s32 greenResult;"),
            SOURCE.replace(
                "s32 blueResult;",
                "s32 blueResult;\n    inspect(&blueResult);",
            ),
            SOURCE.replace(
                "greenResult = (s32)",
                "inspect(red);\n        greenResult = (s32)",
            ),
            SOURCE.replace("blue * factor", "blue * otherFactor"),
            SOURCE.replace("green = 0xFF;", "red = 0xFF;"),
            format!("#define keepResult redResult\n{SOURCE}"),
        ] {
            assert!(
                variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty(),
                "{source}"
            );
        }
    }

    #[test]
    fn requires_the_signed_word_and_ordinary_halfwords() {
        for header in [
            HEADER.replace("typedef int s32;", "typedef unsigned int s32;"),
            HEADER.replace("typedef short s16;", "typedef volatile short s16;"),
        ] {
            assert!(variants(&cs(SOURCE), &cs("f"), &cs(&header)).is_empty());
        }
    }
}
