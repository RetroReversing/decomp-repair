//! Move two overlapping RGB565 green values through an unused signed halfword.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::case_temporary_repairs::switches;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::independent_arms;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{initialized_region, jumps_stay_in_arm, switch_arms};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Span = (usize, usize);
const FAMILY: &str = "reuse_quad_green_chain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 140,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Green {
    local: Text,
    input: Text,
    write: Span,
    read: Span,
    region: Span,
}

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x7E0") || !contains(source, "->rg = ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [header.as_slice(), &['\n'], &clean[..part.opening]].concat();
    let arch = cs("mips");
    let context_risk = re_m(
        r"^[ \t]*#[ \t]*(?:include|undef)\b|\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|u32)\s*;",
    );
    if contains(&context, "##")
        || context_risk.search(&context, 0).is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
        || [
            ("s16", (16, true)),
            ("u16", (16, false)),
            ("u32", (32, false)),
        ]
        .into_iter()
        .any(|(ty, shape)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some(shape))
    {
        return vec![];
    }
    let define = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let macros: Vec<_> = define
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 0))
        .collect();
    let control =
        re(r"\b(?:goto|break|continue|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if macros.iter().any(|m| control.search(m, 0).is_some()) {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let cursors = texture_cursors(source, clean, &header, part.opening, part.end);
    let locals: Vec<_> = locals_for(&part).into_iter().filter(|decl| {
        let id = decl.name(&part);
        let name = spelling(id);
        let token = re(&format!(r"\b{name}\b"));
        let shadow = re(&format!(concat!(
            r",\s*\**\s*{name}\s*(?=[;=\[])",
            r"|(?:^|[;{{}}]|\bfor\s*\()\s*(?:{i}\s+)*{i}\s*\(\s*\**\s*{name}\s*\)\s*(?=[;=,\[])",
        ), name = name, i = IDENT));
        decl.type_(&part) == cs("s16")
            && enclosing_block(clean, decl.start as isize, part.opening as isize) == Some(part.opening as isize)
            && declarators(part.body(), id) == [decl.name_span.0 - part.opening - 1]
            && shadow.search(part.body(), 0).is_none()
            && !address_taken(part.body(), id)
            && !macros.iter().any(|m| token.search(m, 0).is_some())
    }).collect();
    let seed = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);"
    ));
    let mut children = Vec::new();

    for &arm in &scopes {
        let Some(switch_end) = close(clean, arm.2, '{', '}') else {
            continue;
        };
        if !switches(clean, part.opening, part.end).contains(&(arm.2, switch_end)) {
            continue;
        }
        let Some(ranges) = arms(clean, arm.2, switch_end) else {
            continue;
        };
        let safe = |id: &[char]| {
            let Some(decl) = locals.iter().find(|d| d.name(&part) == id) else {
                return false;
            };
            let name = spelling(id);
            let token = re(&format!(r"\b{name}\b"));
            let declaration = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
            ));
            independent_arms(&part, &ranges, id, decl.name_span.0, &token, &declaration)
        };

        for cursor in &cursors {
            let mut greens = Vec::new();
            for seed in finditer(&seed, clean, arm.0, arm.1) {
                let id = group(clean, &seed, 1);
                let name = spelling(id);
                if !safe(id) {
                    continue;
                }
                let write = span(&seed, 1);
                let packed = re_m(&format!(
                    r"^[ \t]*{cursor}->rg = \(s16\) \({IDENT} \+ ({name})\);"
                ));
                let uses = finditer(&packed, clean, write.1, arm.1);
                let [use_site] = uses.as_slice() else {
                    continue;
                };
                let read = span(use_site, 1);
                let token = re(&format!(r"\b{name}\b"));
                if finditer(&token, clean, arm.0, arm.1)
                    .iter()
                    .map(|m| span(m, 0))
                    .ne([write, read])
                {
                    continue;
                }
                let Some(region) = initialized_region(clean, arm, write.0, read.0) else {
                    continue;
                };
                greens.push(Green {
                    local: id.to_vec(),
                    input: group(clean, &seed, 2).to_vec(),
                    write,
                    read,
                    region,
                });
            }

            greens.sort_by_key(|green| green.read.0);
            for pair in greens.windows(2) {
                let [first, second] = pair else { continue };
                let advance = re_m(&format!(r"^[ \t]*{cursor}\+\+;"));
                if first.input == second.input
                    || !(first.write.0 < second.write.0 && second.write.0 < first.read.0)
                    || finditer(&advance, clean, first.read.1, second.read.0).len() != 1
                    || !jumps_stay_in_arm(
                        clean,
                        part.opening,
                        part.end,
                        &scopes,
                        &BTreeSet::new(),
                        arm,
                        &[first.region, second.region],
                    )
                {
                    continue;
                }
                for spare in &locals {
                    let spare = spare.name(&part);
                    let name = spelling(spare);
                    let token = re(&format!(r"\b{name}\b"));
                    if token.search(&clean[arm.0..arm.1], 0).is_some() || !safe(spare) {
                        continue;
                    }
                    let coordinate = re_m(&format!(
                        concat!(
                            r"^[ \t]*(?:{cursor}->t|\*\(s16\s*\*\)\(\(u8\s*\*\){cursor} \+ 10\))",
                            r" = (?:\(s16\)[ \t]*)?{name};",
                        ),
                        cursor = cursor,
                        name = name
                    ));
                    if !ranges
                        .iter()
                        .any(|&(from, to)| coordinate.search(&clean[from..to], 0).is_some())
                    {
                        continue;
                    }
                    // Both channels are live before the first output. Keep
                    // distinct bindings by moving the earlier one first.
                    children.push((
                        cs(FAMILY),
                        edit(
                            source,
                            &[
                                (first.write.0, first.write.1, spare.to_vec()),
                                (first.read.0, first.read.1, spare.to_vec()),
                                (second.write.0, second.write.1, first.local.clone()),
                                (second.read.0, second.read.1, first.local.clone()),
                            ],
                        ),
                    ));
                    if children.len() == 8 {
                        return children;
                    }
                }
            }
        }
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_quad_green_chain.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef short s16; typedef unsigned short u16; typedef unsigned int u32;";
    const SOURCE: &str = r#"typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
void f(void) {
s16 greenSecond;
s16 greenThird;
s16 textureT;
switch (mode) {
case 0:
{
greenSecond = (u16) ((u32) (firstWord & 0x7E0) >> 3);
greenThird = (u16) ((u32) (secondWord & 0x7E0) >> 3);
out->rg = (s16) (packedSecond + greenSecond);
out++;
out->rg = (s16) (packedThird + greenThird);
}
break;
case 1:
{
textureT = 8;
out->t = textureT;
}
break;
}
}"#;

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn rotates_two_overlapping_values_into_distinct_storage() {
        let children = proposals(SOURCE);
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert!(child.contains("textureT = (u16) ((u32) (firstWord & 0x7E0) >> 3);"));
        assert!(child.contains("greenSecond = (u16) ((u32) (secondWord & 0x7E0) >> 3);"));
        assert!(
            child.contains("packedSecond + textureT")
                && child.contains("packedThird + greenSecond")
        );
        assert!(child.contains("textureT = 8;\nout->t = textureT;"));
        for (from, to) in [
            ("s16 textureT;", "volatile s16 textureT;"),
            ("out++;", "touch(&greenSecond);\nout++;"),
            ("out++;", "out++;\nobserve(greenSecond + 1);"),
            (
                "packedThird + greenThird",
                "packedThird + textureT + greenThird",
            ),
            ("textureT = 8;", "observe(textureT + 1);\ntextureT = 8;"),
            ("textureT = 8;", "goto inside;\ntextureT = 8;"),
        ] {
            let mut source = SOURCE.replace(from, to);
            if to.contains("goto inside") {
                source = source.replace(
                    "out->rg = (s16) (packedThird",
                    "inside:\nout->rg = (s16) (packedThird",
                );
            }
            assert!(proposals(&source).is_empty(), "{from} => {to}");
        }
    }
}
