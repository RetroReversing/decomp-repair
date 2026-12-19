//! Reuse a completed base draw shade when the overlay decodes a texture coordinate.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, macro_argument_mentions, view, View, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::independent_arms;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reorder_vertex_texture_halfwords::normalizers;
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_draw_shade_for_overlay_texture";
const TRIANGLE_S: &str = "reuse_shared_halfword_for_overlay_triangle_s";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, TRIANGLE_S],
    needs: &["source", "name", "header"],
    order: 135,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn goto_returns_to_base(clean: &[char], arm: Scope, overlay: usize) -> bool {
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:(?!:)"));
    let jumps = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let earlier: BTreeSet<_> = finditer(&labels, clean, arm.0, overlay)
        .iter()
        .map(|hit| group(clean, hit, 1))
        .collect();
    finditer(&jumps, clean, overlay, arm.1)
        .iter()
        .any(|hit| earlier.contains(group(clean, hit, 1)))
}

fn clean_binding(clean: &[char], arm: Scope, value: &[char], declaration: usize) -> bool {
    let body = &clean[arm.0..arm.1];
    declarators(body, value) == [declaration - arm.0]
        && !complex_declarator(body, value)
        && re(&format!(r"(?&)\s*(?:\(\s*)*{}\b", spelling(value)))
            .search(body, 0)
            .is_none()
}

fn token_ranges(clean: &[char], arm: Scope, value: &str) -> Vec<Span> {
    finditer(&re(&format!(r"\b{value}\b")), clean, arm.0, arm.1)
        .iter()
        .map(|hit| span(hit, 0))
        .collect()
}

// A later S coordinate can use a function halfword already used for
// texture S in another arm. Both decodes multiply an unsigned byte by 16.
fn shared_triangle_s(
    source: &[char],
    part: &View,
    context: &[char],
    macros: &BTreeSet<Text>,
    helpers: &BTreeSet<Text>,
    scopes: &[Scope],
    cursors: &[String],
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([46])\) \* 0x10;\r?$"
    ));
    let normalized = re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT})\(({IDENT})\);\r?$"));
    let direct = re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT});\r?$"));
    let word = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
    let ordinary = |name: &[char]| {
        !macros.contains(name)
            && !address_taken(part.body(), name)
            && !macro_argument_mentions(context, part.body(), &word(name))
    };
    let mut donors = Vec::new();
    for (index, &(lo, hi, _)) in scopes.iter().enumerate() {
        for hit in finditer(&decode, clean, lo, hi) {
            let donor = group(clean, &hit, 1);
            let declaration = re_m(&format!(r"^[ \t]*u16 ({});[ \t]*\r?$", spelling(donor)));
            let matches = finditer(&declaration, clean, part.opening + 1, lo);
            let [decl] = matches.as_slice() else { continue };
            let at = span(decl, 1).0;
            if depth_at(clean, part.opening + 1, at) != 0
                || declarators(part.body(), donor) != [at - part.opening - 1]
                || !ordinary(donor)
            {
                continue;
            }
            if finditer(&normalized, clean, span(&hit, 0).1, hi).iter().any(|store| {
                group(clean, store, 3) == donor
                    && helpers.contains(group(clean, store, 2))
                    && cursors.contains(&spelling(group(clean, store, 1)))
            }) {
                donors.push((index, donor, at));
            }
        }
    }

    let mut result = Vec::new();
    for (index, &arm) in scopes.iter().enumerate() {
        for phase in finditer(&gate, clean, arm.0, arm.1) {
            let (open, _) = span(&phase, 1);
            let Some(end) = close(clean, open, '{', '}').filter(|&end| end < arm.1) else { continue };
            if goto_returns_to_base(clean, arm, open) {
                continue;
            }
            for capture in finditer(&decode, clean, open, end) {
                let coord = group(clean, &capture, 1);
                let buffer = group(clean, &capture, 2);
                if group(clean, &capture, 3) != cs("4")
                    || !ordinary(coord) || macros.contains(buffer)
                {
                    continue;
                }
                let decl_re = re_m(&format!(r"^[ \t]*s16 ({});[ \t]*\r?\n", spelling(coord)));
                let locals = finditer(&decl_re, clean, arm.0, open);
                let [decl] = locals.as_slice() else { continue };
                let decl_at = span(decl, 1).0;
                let stores: Vec<_> = finditer(&direct, clean, span(&capture, 0).1, end)
                    .into_iter()
                    .filter(|hit| group(clean, hit, 2) == coord
                        && cursors.contains(&spelling(group(clean, hit, 1))))
                    .collect();
                let [store] = stores.as_slice() else { continue };
                let write = span(&capture, 1);
                let read = span(store, 2);
                let retire = span(decl, 0);
                let Some(live) = initialized_region(clean, arm, write.0, read.0) else { continue };
                if !clean_binding(clean, arm, coord, decl_at)
                    || token_ranges(clean, arm, &spelling(coord)) != [span(decl, 1), write, read]
                    || !enclosing_block(clean, decl_at as isize, arm.0 as isize)
                        .and_then(|block| close(clean, block as usize, '{', '}'))
                        .is_some_and(|limit| read.1 < limit)
                    || !jumps_stay_in_arm(
                        clean, part.opening, part.end, scopes, &BTreeSet::new(), arm, &[live],
                    )
                    || [retire, span(&capture, 0), span(store, 0)].iter()
                        .any(|&(lo, hi)| source[lo..hi] != clean[lo..hi])
                {
                    continue;
                }

                let Some(ranges) = close(clean, arm.2, '{', '}')
                    .and_then(|end| arms(clean, arm.2, end)) else { continue };
                let mut seen = BTreeSet::new();
                for &(sibling, donor, at) in &donors {
                    if sibling == index || donor == coord || !seen.insert(donor)
                        || !token_ranges(clean, (open, arm.1, arm.2), &spelling(donor)).is_empty()
                    {
                        continue;
                    }
                    let word = word(donor);
                    let name = spelling(donor);
                    let declaration = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
                    ));
                    if !independent_arms(part, &ranges, donor, at, &word, &declaration) {
                        continue;
                    }
                    let edits = [
                        (retire.0, retire.1, vec![]),
                        (write.0, write.1, donor.to_vec()),
                        (read.0, read.1, donor.to_vec()),
                    ];
                    result.push((cs(TRIANGLE_S), edit(source, &edits)));
                    if result.len() == 12 { return result; }
                }
            }
        }
    }
    result
}

pub fn variants(source: &[char], function: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "M2C_FIELD") || !contains(source, "->rg = (s16)") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b(?:goto|case|default|setjmp|longjmp|asm|__asm__?)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|u8|s16|u16)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s8", 8, true), ("u8", 8, false), ("s16", 16, true), ("u16", 16, false)]
            .into_iter()
            .any(|(ty, size, signed)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some((size, signed)))
    {
        return vec![];
    }
    let field = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
    if fields.len() != 1 || group(&context, &fields[0], 0) != cs(FIELD) {
        return vec![];
    }
    let macro_re = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_re
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let helpers = normalizers(&context, &macros);
    let Some(arms) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let gate = re_m(&format!(
        r"^[ \t]*if \({IDENT} != (?:0x[0-9A-Fa-f]+|\d+)\) (\{{)[ \t]*\r?\n"
    ));
    let load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, 4\) \* (?:0x10|16);\r?\n"
    ));
    let cursors = texture_cursors(source, clean, &header, part.opening, part.end);
    let shared = shared_triangle_s(source, &part, &context, &macros, &helpers, &arms, &cursors);
    let mut proposals = Vec::new();
    for overlay in finditer(&gate, clean, part.opening + 1, part.end) {
        let (gate_at, from) = span(&overlay, 0);
        let (open, _) = span(&overlay, 1);
        let Some((arm, end)) = arm_at(&arms, open)
            .zip(close(clean, open, '{', '}'))
            .filter(|(arm, end)| *end < arm.1)
        else {
            continue;
        };
        if goto_returns_to_base(clean, arm, open) {
            continue;
        }
        let pack = re_m(&format!(
            r"^[ \t]*({IDENT})->rg = \(s16\) \(({IDENT}) \+ {IDENT}\);\r?\n"
        ));
        for packed in finditer(&pack, clean, arm.0, gate_at) {
            let cursor = spelling(group(clean, &packed, 1));
            let shade_text = group(clean, &packed, 2);
            let shade = spelling(shade_text);
            if !cursors.contains(&cursor) {
                continue;
            }
            let shade_decl = re_m(&format!(r"^[ \t]*u16 ({shade});[ \t]*\r?\n"));
            let shades = finditer(&shade_decl, clean, arm.0, gate_at);
            let [decl] = shades.as_slice() else {
                continue;
            };
            let shade_at = span(decl, 1).0;
            if !clean_binding(clean, arm, shade_text, shade_at)
                || !enclosing_block(clean, shade_at as isize, arm.0 as isize)
                    .and_then(|block| close(clean, block as usize, '{', '}'))
                    .is_some_and(|limit| end < limit)
            {
                continue;
            }
            let shade_write = re_m(&format!(r"^[ \t]*({shade}) = [^;{{}}\r\n]+;\r?\n"));
            let shade_writes = finditer(&shade_write, clean, shade_at, span(&packed, 0).0);
            let Some(first) = shade_writes.first() else {
                continue;
            };
            let first_write = span(first, 1).0;
            let old_read = span(&packed, 2);
            let Some(shade_region) = initialized_region(clean, arm, first_write, old_read.0) else {
                continue;
            };
            if enclosing_block(clean, first_write as isize, arm.0 as isize)
                != enclosing_block(clean, gate_at as isize, arm.0 as isize)
                || token_ranges(clean, arm, &shade)
                    != [span(decl, 1)]
                        .into_iter()
                        .chain(shade_writes.iter().map(|hit| span(hit, 1)))
                        .chain([old_read])
                        .collect::<Vec<_>>()
            {
                continue;
            }

            for capture in finditer(&load, clean, from, end) {
                let coord_text = group(clean, &capture, 1);
                let coord = spelling(coord_text);
                let coord_decl = re_m(&format!(r"^[ \t]*s16 ({coord});[ \t]*\r?\n"));
                let coords = finditer(&coord_decl, clean, arm.0, gate_at);
                let [coord_declaration] = coords.as_slice() else {
                    continue;
                };
                let coord_at = span(coord_declaration, 1).0;
                let (write, write_end) = span(&capture, 1);
                let store = re_m(&format!(
                    r"^[ \t]*{cursor}->s = ({IDENT})\(({coord})\);\r?\n"
                ));
                let stores = finditer(&store, clean, write_end, end);
                let [consume] = stores.as_slice() else {
                    continue;
                };
                let read_span = span(consume, 2);
                let helper = group(clean, consume, 1);
                let Some(phase) = initialized_region(clean, arm, write, read_span.0) else {
                    continue;
                };
                let decl_end = enclosing_block(clean, coord_at as isize, arm.0 as isize)
                    .and_then(|block| close(clean, block as usize, '{', '}'));
                if !helpers.contains(helper)
                    || token_ranges(clean, arm, &coord)
                        != [span(coord_declaration, 1), (write, write_end), read_span]
                    || !decl_end.is_some_and(|limit| read_span.1 < limit)
                    || !jumps_stay_in_arm(
                        clean,
                        part.opening,
                        part.end,
                        &arms,
                        &BTreeSet::new(),
                        arm,
                        &[shade_region, phase],
                    )
                {
                    continue;
                }
                let macro_mentions = |value: &[char]| {
                    let name = spelling(value);
                    re_m(&format!(
                        r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{name}\b"
                    ))
                    .search(&context, 0)
                    .is_some()
                };
                if [
                    coord_text,
                    shade_text,
                    group(clean, &capture, 2),
                    &cs(&cursor),
                ]
                .into_iter()
                .any(macro_mentions)
                {
                    continue;
                }
                let (a, b) = span(coord_declaration, 0);
                if [span(&capture, 0), span(consume, 0), (a, b)]
                    .iter()
                    .any(|&(lo, hi)| source[lo..hi] != clean[lo..hi])
                {
                    continue;
                }
                let edits = [
                    (a, b, vec![]),
                    (write, write_end, shade_text.to_vec()),
                    (read_span.0, read_span.1, shade_text.to_vec()),
                ];
                proposals.push((cs(FAMILY), edit(source, &edits)));
                if proposals.len() == 8 {
                    proposals.extend(shared);
                    return proposals;
                }
            }
        }
    }
    proposals.extend(shared);
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "reuse_draw_shade_for_overlay_texture.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"
typedef signed char s8;
typedef unsigned char u8;
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
extern u8 *texture;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
"#;

    const SOURCE: &str = r#"static __inline__ s16 halfword(s32 value) {
    value = (s32)((u32)value << 16);
    value >>= 16;
    return value;
}
void f(void) {
switch (mode) {
case 2:
case 4:
{
u16 shade;
do {
s16 coordinate;
if (visible) {
shade = green;
if (adjust) {
shade = 255;
}
{
s32 high = 128;
out->rg = (s16) (shade + high);
}
out++;
if (flags != 0x60) {
coordinate = M2C_FIELD(texture, u8 *, 4) * 0x10;
reserve_vertex();
out->s = halfword(coordinate);
out++;
}
}
} while (--count);
}
break;
}
}
"#;

    #[test]
    fn reuses_the_finished_shade_and_drops_the_replaced_local() {
        let expected = SOURCE
            .replace("s16 coordinate;\n", "")
            .replace("coordinate = ", "shade = ")
            .replace("halfword(coordinate)", "halfword(shade)");
        assert_eq!(
            variants(&cs(SOURCE), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    const TRIANGLE: &str = r#"static __inline__ s16 halfword(s32 value) {
    value = (s32)((u32)value << 16);
    value >>= 16;
    return value;
}
void f(void) {
u16 shared;
switch (mode) {
case 4:
{
if (flags != 0x60) {
shared = M2C_FIELD(texture, u8 *, 6) * 0x10;
out->s = halfword(shared);
out++;
}
}
break;
case 9:
{
while (count > 0) {
s16 coordinate;
if (flags != 0x60) {
coordinate = M2C_FIELD(texture, u8 *, 4) * 0x10;
out->s = coordinate;
out->rg = (s16) shade_value;
out++;
}
count--;
}
}
break;
}
}
"#;

    #[test]
    fn reuses_a_shared_texture_halfword_for_a_direct_overlay_store() {
        let children = |code: &str| variants(&cs(code), &cs("f"), &cs(HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(TRIANGLE_S))
            .collect::<Vec<_>>();
        let expected = TRIANGLE
            .replace("s16 coordinate;\n", "")
            .replace("coordinate = M2C_FIELD", "shared = M2C_FIELD")
            .replace("out->s = coordinate;", "out->s = shared;");
        assert_eq!(children(TRIANGLE), [(cs(TRIANGLE_S), cs(&expected))]);
        for bad in [
            TRIANGLE.replace("u16 shared;", "u8 shared;"),
            TRIANGLE.replace("out->s = halfword(shared);", "other_use(shared);"),
            TRIANGLE.replace("u8 *, 4) * 0x10;", "u8 *, 2) * 0x10;"),
            TRIANGLE.replace("out->s = coordinate;", "observe(&shared);\nout->s = coordinate;"),
            TRIANGLE.replace("out->s = coordinate;", "out->s = coordinate;\nobserve(shared);"),
            TRIANGLE.replace("out->s = coordinate;", "out->s = coordinate;\nobserve(&coordinate);"),
        ] {
            assert!(children(&bad).is_empty(), "{bad}");
        }
    }

    #[test]
    fn rejects_escape_live_overlap_and_a_backward_jump_into_the_base() {
        for (old, new) in [
            ("reserve_vertex();", "reserve_vertex();\nobserve(&shade);"),
            ("reserve_vertex();", "reserve_vertex();\nobserve(shade);"),
            (
                "reserve_vertex();",
                "reserve_vertex();\nobserve(&coordinate);",
            ),
            ("shade = green;", "if (ready)\nshade = green;"),
            ("u16 shade;", "volatile u16 shade;"),
            (
                "out->s = halfword(coordinate);",
                "out->s = unknown_halfword(coordinate);",
            ),
        ] {
            assert!(
                variants(&cs(&SOURCE.replace(old, new)), &cs("f"), &cs(HEADER)).is_empty(),
                "{new}"
            );
        }
        let backward = SOURCE
            .replace("out->rg", "base_again:\nout->rg")
            .replace("reserve_vertex();", "reserve_vertex();\ngoto base_again;");
        assert!(variants(&cs(&backward), &cs("f"), &cs(HEADER)).is_empty());
    }
}
