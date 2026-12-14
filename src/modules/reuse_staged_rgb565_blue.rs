//! Reuse the masked blue temporary when separate switch arms compute the same shade field.
use super::case_temporary_repairs::{depth_at, mentions, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, IDENT};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{contains, group, re, re_m, span};
use super::wave3_m_util::strip;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reuse_staged_rgb565_blue";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Stage<'a> {
    declaration: &'a Decl,
    destination: &'a [char],
    arms: Vec<usize>,
    uses: Vec<(usize, usize)>,
}

pub(super) struct StagePattern {
    pub family: &'static str,
    pub temporary: &'static str,
    pub casts: &'static [(&'static str, u32, bool)],
    pub expression: &'static str,
    pub other_masks: [&'static str; 2],
    pub look_before: bool,
    pub limit: usize,
}

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0x1F") || !contains(source, "0xF800") || !contains(source, "0x7E0") {
        return vec![];
    }
    variants_for(source, function, header, StagePattern {
        family: FAMILY,
        temporary: "s32",
        casts: &[("s32", 32, true)],
        expression: concat!(
            r"^[ \t]*({id})\s*=\s*({id})\s*&\s*0x1F;[ \t]*\r?\n",
            r"[ \t]*({id})\s*=\s*(\1)\s*\*\s*8;"
        ),
        other_masks: ["0xF800", "0x7E0"],
        look_before: true,
        limit: 8,
    })
}

/// Share an initialized, fully accounted-for stage between disjoint switch arms.
pub(super) fn variants_for(
    source: &[char],
    function: &[char],
    header: &[char],
    pattern: StagePattern,
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &super::csource::blank(header)].concat();
    if contains(&context, "##")
        || pattern.casts.iter().any(|&(name, bits, signed)| {
            scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
                || re(&format!(r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{name}\s*;"))
                    .search(&context, 0)
                    .is_some()
        })
    {
        return vec![];
    }
    let define = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = define.find_all(&context);
    let staged = re_m(&pattern.expression.replace("{id}", IDENT));
    let declarations = locals_for(&part);
    let mut out = Vec::new();
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(arms) = arms(clean, switch, end) else {
            continue;
        };
        let mut stages: Vec<Stage<'_>> = Vec::new();
        for (arm, (begin, stop)) in arms.into_iter().enumerate() {
            let body = &clean[begin..stop];
            for hit in staged.find_all(body) {
                let name = group(body, &hit, 1);
                let Some(decl) = declarations.iter().find(|d| d.name(&part) == name) else {
                    continue;
                };
                if decl.start >= switch
                    || depth_at(clean, part.opening + 1, decl.start) != 0
                    || strip(decl.type_(&part)) != cs(pattern.temporary)
                    || definitions.iter().any(|m| mentions(name).search(group(&context, m, 0), 0).is_some())
                {
                    continue;
                }
                let offsets = [1, 4].map(|i| {
                    let (a, b) = span(&hit, i);
                    (begin + a, begin + b)
                });
                let packed: String = escape(group(body, &hit, 2)).iter().collect();
                let shade = if pattern.look_before { &body[..hit[0].unwrap()] } else { body };
                if pattern.other_masks.iter().any(|mask| {
                    re(&format!(r"\b{packed}\s*&\s*{mask}\b")).search(shade, 0).is_none()
                }) {
                    continue;
                }
                let destination = group(body, &hit, 3);
                if let Some(stage) = stages.iter_mut().find(|s| s.declaration == decl) {
                    if stage.destination == destination && !stage.arms.contains(&arm) {
                        stage.arms.push(arm);
                        stage.uses.extend(offsets);
                    }
                } else {
                    stages.push(Stage {
                        declaration: decl,
                        destination,
                        arms: vec![arm],
                        uses: offsets.to_vec(),
                    });
                }
            }
        }
        // Account for every reference, including any additional stages a
        // previous search step already joined into this temporary.
        stages.retain(|stage| refs(&part, stage.declaration) == stage.uses);
        for (i, first) in stages.iter().enumerate() {
            let keep = first.declaration.name(&part);
            for second in &stages[i + 1..] {
                if first.destination != second.destination
                    || first.arms.iter().any(|arm| second.arms.contains(arm))
                {
                    continue;
                }
                let decl = second.declaration;
                let line_start = source[..decl.start].iter().rposition(|&c| c == '\n')
                    .map_or(0, |i| i + 1);
                let line_end = source[decl.end..].iter().position(|&c| c == '\n')
                    .map_or(source.len(), |i| decl.end + i);
                let (lo, hi) = if source[line_start..decl.start].iter().all(|c| c.is_whitespace())
                    && source[decl.end..line_end].iter().all(|c| c.is_whitespace())
                {
                    (line_start, (line_end + 1).min(source.len()))
                } else {
                    (decl.start, decl.end)
                };
                let mut edits = vec![(lo, hi, vec![])];
                edits.extend(second.uses.iter().map(|&(lo, hi)| (lo, hi, keep.to_vec())));
                out.push((cs(pattern.family), edit(source, &edits)));
                if out.len() == pattern.limit {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else { return None };
    if method != "reuse_staged_rgb565_blue.variants" {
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

    const HEADER: &str = "typedef int s32;";
    const SOURCE: &str = r#"void f(s32 which, s32 packed) {
    s32 blue1;
    s32 blue2;
    switch (which) {
    case 1: {
        red = (packed & 0xF800) >> 8;
        green = (packed & 0x7E0) >> 3;
        blue1 = packed & 0x1F;
        shade = blue1 * 8;
    } break;
    case 2: {
        red = (packed & 0xF800) >> 8;
        green = (packed & 0x7E0) >> 3;
        blue2 = packed & 0x1F;
        shade = blue2 * 8;
    } break;
    }
}
"#;

    #[test]
    fn merges_the_two_private_blue_temporaries() {
        let result = variants(&cs(SOURCE), &cs("f"), &cs(HEADER));
        assert_eq!(
            result,
            vec![(cs(FAMILY), cs(&SOURCE.replace("    s32 blue2;\n", "").replace("blue2", "blue1")))]
        );
    }

    #[test]
    fn can_extend_an_existing_shared_temporary() {
        let third = r#"    case 3: {
        red = (packed & 0xF800) >> 8;
        green = (packed & 0x7E0) >> 3;
        blue1 = packed & 0x1F;
        shade = blue1 * 8;
    } break;
"#;
        let source = SOURCE.replace("    } break;\n    }", &format!("    }} break;\n{third}    }}"));
        let result = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(
            result,
            vec![(cs(FAMILY), cs(&source.replace("    s32 blue2;\n", "").replace("blue2", "blue1")))]
        );
    }

    #[test]
    fn requires_the_same_field_and_a_private_staged_value() {
        for source in [
            SOURCE.replace("shade = blue2", "other = blue2"),
            SOURCE.replace("shade = blue2 * 8;", "shade = blue2 * 8;\n        inspect(blue2);"),
            SOURCE.replace("0x7E0", "0x7C0"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
