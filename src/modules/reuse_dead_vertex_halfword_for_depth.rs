//! Reuse a dead signed halfword for a narrowed vertex depth.
use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::enclosing_block;
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::{arm_flow, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::loop_storage_shapes::fresh;
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reuse_dead_vertex_halfword_for_depth";
const MOVE_DEPTH_ARM: &str = "move_signed_native_depth_between_arms";
const INLINE_TERMINAL_DEPTH: &str = "inline_terminal_native_vertex_depth";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, MOVE_DEPTH_ARM, INLINE_TERMINAL_DEPTH],
    needs: &["source", "name", "header"],
    order: 139,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

// Parenthesized declarations and comma declarators could hide the scalar.
// A sole parenthesized argument on the right of an assignment is a read.
fn ambiguous_binding(body: &[char], name: &str) -> bool {
    re(&format!(
        concat!(
            r"\(\s*\*+\s*(?:(?:const|volatile|restrict)\s+)*{name}\s*\)\s*(?=[;=(,\[])",
            r"|,\s*\**\s*{name}\s*(?=[;=)\[])",
            r"|(?:^|[;{{}}]|\bfor\s*\()\s*(?:{id}\s+)*{id}\s*\(\s*{name}\s*\)\s*(?=[;=,\[])",
        ),
        name = name,
        id = IDENT,
    ))
    .search(body, 0)
    .is_some()
}

// Give a delayed quad store its own raw value and use the signed halfword
// for an immediately published triangle depth in an independent arm.
fn move_signed_depth_between_arms(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    context: &[char],
    scopes: &[(usize, usize, usize)],
    locals: &[super::integer_repair_support::Decl],
    macro_mentions: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let body = part.body();
    if body.contains(&'#') || !contains(body, " = (s16) -(s32) (u16) ") {
        return vec![];
    }
    let cursor_sites = super::vertex_texture_scalar_stores::texture_cursors(
        source, clean, header, part.opening, part.end,
    );
    let split = re_m(&format!(r"^[ \t]*({IDENT}) = \(s16\) -\(s32\) \(u16\) ({IDENT})->z;"));
    let fresh_depth = spelling(&fresh(source, context, &cs("rawThirdNativeDepth")));
    let mut result = Vec::new();
    for hit in finditer(&split, clean, part.opening + 1, part.end) {
        let (start, stop) = span(&hit, 0);
        let carrier = group(clean, &hit, 1);
        let input = group(clean, &hit, 2);
        let name = spelling(carrier);
        let Some(decl) = locals.iter().find(|decl| decl.name(part) == carrier) else { continue };
        let Some(origin) = arm_at(scopes, start) else { continue };
        let Some(switch_end) = close(clean, origin.2, '{', '}') else { continue };
        let Some(ranges) = arms(clean, origin.2, switch_end) else { continue };
        let token = re(&format!(r"\b{name}\b"));
        let declaration = re(&format!(r"\b{IDENT}(?:[ \t]+|\s*\*+\s*){name}\b[ \t]*(?=[,;=)\[])"));
        if decl.type_(part) != cs("s16")
            || decl.end >= origin.0
            || depth_at(clean, part.opening + 1, decl.start) != 0
            || declarators(body, carrier) != [decl.name_span.0 - part.opening - 1]
            || ambiguous_binding(body, &name)
            || address_taken(body, carrier)
            || macro_mentions(carrier)
            || macro_mentions(input)
            || super::integer_repair_support::macro_argument_mentions(context, body, &token)
            || !independent_arms(part, &ranges, carrier, decl.name_span.0, &token, &declaration)
            || source[start..stop] != clean[start..stop]
        {
            continue;
        }
        let screen = spelling(input);
        let screen_local = re_m(&format!(r"^([ \t]*){IDENT} \*({screen});(\r?\n)"));
        let declarations = finditer(&screen_local, clean, origin.0, start);
        let [screen_decl] = declarations.as_slice() else { continue };
        let (_, insert) = span(screen_decl, 0);
        let Some(block_end) = enclosing_block(clean, span(screen_decl, 2).0 as isize, origin.0 as isize)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| close(clean, at, '{', '}'))
            .filter(|&end| stop < end)
        else {
            continue;
        };
        let indent = spelling(group(clean, screen_decl, 1));
        let newline = spelling(group(clean, screen_decl, 3));
        for cursor in &cursor_sites {
            let vertex = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({IDENT})->x;\r?$"
            ));
            let vertices = finditer(&vertex, clean, origin.0, origin.1);
            if vertices.len() != 4 || group(clean, &vertices[2], 1) != input
                || start <= span(&vertices[2], 0).0 || start >= span(&vertices[3], 0).0
            {
                continue;
            }
            let publish = re_m(&format!(
                r"^[ \t]*{cursor}->z = (\(s16\) \({name}\));\r?\n[ \t]*{cursor}\+\+;"
            ));
            let stores = finditer(&publish, clean, stop, block_end);
            let [store] = stores.as_slice() else { continue };
            let uses = finditer(&token, clean, origin.0, origin.1);
            let [_, _, write, read] = uses.as_slice() else { continue };
            let stage_site = span(&hit, 1);
            let final_site = span(store, 1);
            if span(write, 0) != stage_site
                || span(read, 0) != (final_site.0 + "(s16) (".len(), final_site.1 - 1)
            {
                continue;
            }
            let Some(region) = initialized_region(clean, origin, stage_site.0, final_site.0) else { continue };
            let direct = re_m(&format!(
                r"^([ \t]*){cursor}->z = \(s16\) -\(s16\) \(u16\) ({IDENT})->z;(\r?\n)"
            ));
            for &other in scopes.iter().filter(|&&other| other != origin && other.2 == origin.2) {
                if token.search(&clean[other.0..other.1], 0).is_some() {
                    continue;
                }
                let triangle = finditer(&vertex, clean, other.0, other.1);
                let [_, _, last] = triangle.as_slice() else { continue };
                let screen = group(clean, last, 1);
                if super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type(
                    part, context, &spelling(screen), cursor,
                ).is_none() || macro_mentions(screen) {
                    continue;
                }
                let writes = finditer(&direct, clean, span(last, 0).1, other.1);
                let [write] = writes.as_slice() else { continue };
                let (lo, hi) = span(write, 0);
                if group(clean, write, 2) != screen || source[lo..hi] != clean[lo..hi]
                    || !matches!(clean[..lo].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{'))
                    || !jumps_stay_in_arm(
                        clean, part.opening, part.end, scopes,
                        &BTreeSet::from([other]), origin, &[region, (lo, hi)],
                    )
                {
                    continue;
                }
                let capture = format!("{fresh_depth} = (u16) {}->z;", spelling(input));
                let padding = spelling(group(clean, write, 1));
                let eol = spelling(group(clean, write, 3));
                result.push((cs(MOVE_DEPTH_ARM), edit(source, &[
                    (insert, insert, cs(&format!("{indent}u16 {fresh_depth};{newline}"))),
                    (stage_site.0, stop, cs(&capture)),
                    (final_site.0, final_site.1, cs(&format!("(s16) -(s32) (u16) {fresh_depth}"))),
                    (lo, hi, cs(&format!(
                        "{padding}{name} = (s16) -(s32) (u16) {}->z;{eol}\
                         {padding}{cursor}->z = {name};{eol}", spelling(screen),
                    ))),
                ])));
                if result.len() == 8 { return result; }
            }
        }
    }
    result
}

// A reused color carrier can be dead after publishing the already captured
// depth. Keep its earlier RGB lifetime and inline only the final conversion.
fn inline_terminal_depth(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    context: &[char],
    scopes: &[Scope],
    locals: &[super::integer_repair_support::Decl],
    macro_mentions: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let body = part.body();
    if body.contains(&'#') || !contains(body, " = (s16) -(s32) ") {
        return vec![];
    }
    let cursors = super::vertex_texture_scalar_stores::texture_cursors(
        source, clean, header, part.opening, part.end,
    );
    let terminal = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = (\(s16\) -\(s32\) ({id}));\r?\n",
            r"[ \t]*({id})->z = (\1);\r?\n[ \t]*\4\+\+;\r?$",
        ),
        id = IDENT,
    ));
    let mut result = Vec::new();
    for hit in finditer(&terminal, clean, part.opening + 1, part.end) {
        let (lo, hi) = span(&hit, 0);
        let carrier = group(clean, &hit, 1);
        let raw = group(clean, &hit, 3);
        let cursor = spelling(group(clean, &hit, 4));
        if source[lo..hi] != clean[lo..hi]
            || !cursors.contains(&cursor)
            || !matches!(clean[..lo].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{' | '}'))
            || [carrier, raw].into_iter().any(|word| address_taken(body, word) || macro_mentions(word))
        {
            continue;
        }
        let Some(origin) = arm_at(scopes, lo) else { continue };
        let Some(switch_end) = close(clean, origin.2, '{', '}') else { continue };
        let Some(ranges) = arms(clean, origin.2, switch_end) else { continue };
        let Some(decl) = locals.iter().find(|decl| decl.name(part) == carrier) else { continue };
        let name = spelling(carrier);
        let word = re(&format!(r"\b{name}\b"));
        let declaration = re(&format!(r"\b{IDENT}(?:[ \t]+|\s*\*+\s*){name}\b[ \t]*(?=[,;=)\[])"));
        let uses = finditer(&word, clean, origin.0, origin.1);
        if decl.type_(part) != cs("s16")
            || depth_at(clean, part.opening + 1, decl.start) != 0
            || declarators(body, carrier) != [decl.name_span.0 - part.opening - 1]
            || ambiguous_binding(body, &name)
            || !independent_arms(part, &ranges, carrier, decl.name_span.0, &word, &declaration)
            || super::integer_repair_support::macro_argument_mentions(context, body, &word)
            || uses.len() < 4
            || uses[uses.len() - 2..].iter().map(|m| span(m, 0)).ne([span(&hit, 1), span(&hit, 5)])
        {
            continue;
        }
        let Some(block) = enclosing_block(clean, lo as isize, origin.0 as isize)
            .and_then(|at| usize::try_from(at).ok())
        else { continue };
        let Some(block_end) = close(clean, block, '{', '}').filter(|&end| hi <= end)
        else { continue };
        let raw_name = spelling(raw);
        let raw_decl = re_m(&format!(r"^[ \t]*u16 ({raw_name});\r?$"));
        let declarations = finditer(&raw_decl, clean, block, lo);
        let [raw_binding] = declarations.as_slice() else { continue };
        let raw_at = span(raw_binding, 1).0;
        if declarators(body, raw) != [raw_at - part.opening - 1]
            || enclosing_block(clean, raw_at as isize, origin.0 as isize) != Some(block as isize)
        {
            continue;
        }
        let capture = re_m(&format!(r"^[ \t]*({raw_name}) = \(u16\) {IDENT}->z;\r?$"));
        let captures = finditer(&capture, clean, raw_at, lo);
        let [capture] = captures.as_slice() else { continue };
        let raw_word = re(&format!(r"\b{raw_name}\b"));
        if finditer(&raw_word, clean, block, block_end).iter().map(|m| span(m, 0))
            .ne([span(raw_binding, 1), span(capture, 1), span(&hit, 3)])
            || super::integer_repair_support::macro_argument_mentions(context, body, &raw_word)
        {
            continue;
        }
        let raw_written = span(capture, 0).1;
        let packed = re_m(&format!(r"^[ \t]*{cursor}->(rg|ba)[ \t]*="));
        let colors = finditer(&packed, clean, raw_written, lo);
        if !matches!(colors.as_slice(), [rg, ba]
            if group(clean, rg, 1) == cs("rg") && group(clean, ba, 1) == cs("ba"))
        {
            continue;
        }
        let Some(raw_region) = initialized_region(clean, origin, span(capture, 1).0, span(&hit, 3).0)
        else { continue };
        if !jumps_stay_in_arm(clean, part.opening, part.end, scopes, &BTreeSet::new(), origin,
            &[raw_region, (lo, block_end)])
        {
            continue;
        }
        let expr = span(&hit, 2);
        let read = span(&hit, 5);
        let line_end = clean[expr.1..read.0].iter().position(|&c| c == '\n')
            .map(|offset| expr.1 + offset + 1);
        let Some(line_end) = line_end else { continue };
        result.push((cs(INLINE_TERMINAL_DEPTH), edit(source, &[
            (lo, line_end, vec![]),
            (read.0, read.1, source[expr.0..expr.1].to_vec()),
        ])));
        if result.len() == 4 { break; }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !(contains(source, "= -(s32) (u16) ") || contains(source, "= (s16) -(s32) "))
        || !contains(source, "& 0xF800")
    {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        super::csource::blank(header),
        cs("\n"),
        clean[..part.opening].to_vec(),
    ]
    .concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
        || [
            ("s16", (16, true)),
            ("u16", (16, false)),
            ("s32", (32, true)),
        ]
        .into_iter()
        .any(|(ty, shape)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some(shape))
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let macros: Vec<_> = definitions
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 0))
        .collect();
    let control =
        re(r"\b(?:goto|break|continue|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if macros.iter().any(|body| control.search(body, 0).is_some()) {
        return vec![];
    }
    let macro_mentions = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        macros.iter().any(|body| token.search(body, 0).is_some())
    };

    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let negate = re_m(&format!(r"^[ \t]*({IDENT}) = -\(s32\) \(u16\) {IDENT}->z;"));
    let seed = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);"
    ));
    let labels = re(&format!(r"(?:^|[;{{}}\n])[ \t]*({IDENT})[ \t]*:(?!:)"));
    let gotos = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let mut result = vec![];

    'depth_candidates: for hit in finditer(&negate, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let depth = group(clean, &hit, 1);
        if source[start..end] != clean[start..end]
            || macro_mentions(depth)
            || address_taken(part.body(), depth)
        {
            continue;
        }
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        let Some(switch_end) = close(clean, arm.2, '{', '}') else {
            continue;
        };
        if !switches(clean, part.opening, part.end).contains(&(arm.2, switch_end)) {
            continue;
        }
        let Some(ranges) = arms(clean, arm.2, switch_end) else {
            continue;
        };
        let Some(range) = ranges
            .iter()
            .find(|&&(from, to)| from <= start && start < to)
        else {
            continue;
        };

        let depth_name = spelling(depth);
        let depth_decl = re_m(&format!(r"^[ \t]*s32[ \t]+({depth_name})[ \t]*;"));
        let depth_decls = finditer(&depth_decl, clean, arm.0, start);
        let [depth_decl] = depth_decls.as_slice() else {
            continue;
        };
        let depth_decl_at = span(depth_decl, 1).0;
        let arm_text = &clean[arm.0..arm.1];
        let compound_depth_decl = re(&format!(r"\b{IDENT}\s+\(\s*(?:\*\s*)*{depth_name}\s*[)\[]"));
        if declarators(arm_text, depth) != [depth_decl_at - arm.0]
            || compound_depth_decl.search(arm_text, 0).is_some()
        {
            continue;
        }
        let Some(block_end) = enclosing_block(clean, depth_decl_at as isize, arm.0 as isize)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| close(clean, at, '{', '}'))
            .filter(|&block_end| end < block_end)
        else {
            continue;
        };
        let depth_token = re(&format!(r"\b{depth_name}\b"));
        let uses = finditer(&depth_token, clean, end, block_end);
        let [only_use] = uses.as_slice() else {
            continue;
        };
        let depth_use = span(only_use, 0);
        let direct = re_m(&format!(
            concat!(
                r"^[ \t]*({id})->z = \(s16\) \(({depth})\);\r?\n",
                r"[ \t]*\1\+\+;",
            ),
            id = IDENT,
            depth = depth_name
        ));
        let direct_uses = finditer(&direct, clean, end, block_end);
        let direct_use = direct_uses.iter().any(|m| span(m, 2) == depth_use);
        if !direct_use {
            let tail = re_m(&format!(
                concat!(
                    r"^[ \t]*({id})\(({id}), {id}, {id}, {id}, {id}, {id}, {id}, \(s16\) ({depth})\);\r?\n",
                    r"[ \t]*\2\+\+;",
                ),
                id = IDENT,
                depth = depth_name
            ));
            let calls = finditer(&tail, clean, end, block_end);
            let Some(call) = calls.iter().find(|m| span(m, 3) == depth_use) else {
                continue;
            };
            let helper = group(clean, call, 1);
            let signature = re_m(&format!(
                r"^[ \t]*static __inline__ void {}\({IDENT} \*{IDENT}, s16 {IDENT}, s16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u8 {IDENT}, s16 {IDENT}\) \{{",
                spelling(helper)
            ));
            if macro_mentions(helper) || signature.find_all(&context).len() != 1 {
                continue;
            }
        }
        let Some(depth_region) = initialized_region(clean, arm, span(&hit, 1).0, depth_use.0)
        else {
            continue;
        };
        let label_positions: BTreeMap<_, _> = finditer(&labels, clean, arm.0, arm.1)
            .iter()
            .map(|m| (spelling(group(clean, m, 1)), span(m, 1).0))
            .collect();
        if finditer(&gotos, clean, arm.0, arm.1).iter().any(|m| {
            label_positions
                .get(&spelling(group(clean, m, 1)))
                .is_none_or(|&to| to < span(m, 0).0)
        }) {
            continue;
        }

        for seed_hit in finditer(&seed, clean, arm.0, start) {
            let carrier = group(clean, &seed_hit, 1);
            let Some(decl) = locals.iter().find(|d| d.name(&part) == carrier) else {
                continue;
            };
            if decl.type_(&part) != cs("s16")
                || decl.end >= arm.0
                || depth_at(clean, part.opening + 1, decl.start) != 0
                || declarators(part.body(), carrier) != [decl.name_span.0 - part.opening - 1]
                || ambiguous_binding(part.body(), &spelling(carrier))
                || address_taken(part.body(), carrier)
                || macro_mentions(carrier)
            {
                continue;
            }
            let carrier_name = spelling(carrier);
            let pack = re_m(&format!(
                r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({carrier_name}) << 0x10\) >> 8\);"
            ));
            let reads = finditer(&pack, clean, span(&seed_hit, 0).1, start);
            let [read] = reads.as_slice() else { continue };
            let token = re(&format!(r"\b{carrier_name}\b"));
            let write = span(&seed_hit, 1);
            let read = span(read, 1);
            let Some(shade_region) = initialized_region(clean, arm, write.0, read.0) else {
                continue;
            };
            let declaration = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{carrier_name}\b[ \t]*(?=[,;=)\[])"
            ));
            if finditer(&token, clean, arm.0, arm.1)
                .iter()
                .map(|m| span(m, 0))
                .ne([write, read])
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[shade_region, depth_region],
                )
                || !independent_arms(
                    &part,
                    &ranges,
                    carrier,
                    decl.name_span.0,
                    &token,
                    &declaration,
                )
            {
                continue;
            }

            let Some((flow, offset)) = arm_flow(&clean[range.0..range.1], carrier) else {
                continue;
            };
            if !flow.dead(carrier, offset + span(&hit, 1).0 - range.0) {
                continue;
            }

            // The earlier packed channel is dead, including on return to the
            // next face. The only later depth use already converts to s16.
            let (lhs, lhs_end) = span(&hit, 1);
            let rhs = lhs_end + " = ".len();
            result.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (lhs, lhs_end, carrier.to_vec()),
                        (rhs, rhs, cs("(s16) ")),
                        (depth_use.0, depth_use.1, carrier.to_vec()),
                    ],
                ),
            ));
            if result.len() == 8 {
                break 'depth_candidates;
            }
        }
    }
    result.extend(move_signed_depth_between_arms(
        source, &part, header, &context, &scopes, &locals, &macro_mentions,
    ));
    result.extend(inline_terminal_depth(
        source, &part, header, &context, &scopes, &locals, &macro_mentions,
    ));
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_dead_vertex_halfword_for_depth.variants" {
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

    #[test]
    fn publishes_terminal_depth_without_overwriting_the_dead_color() {
        let header = concat!(
            "typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 pad, x, y, z; int projected; } Screen;\n",
            "extern Output *out; extern Screen *vertex;\n",
        );
        let source = concat!(
            "void draw(int mode, u16 packed) {\ns16 shade;\n",
            "switch (mode) {\ncase 1:\n{\nu16 rawDepth;\n",
            "shade = (u16) ((u32) (packed & 0xF800) >> 8);\n",
            "*(s16 *)out = (u16) (u16) vertex->x;\n",
            "rawDepth = (u16) vertex->z;\n",
            "{\nout->rg = (s16) (shade + 1);\nout->ba = 0;\n}\n",
            "shade = (s16) -(s32) rawDepth;\nout->z = shade;\nout++;\n",
            "}\nbreak;\ncase 2:\nshade = 7;\nout->s = shade;\nbreak;\n}\n}\n",
        );
        let expected = source.replace(
            "shade = (s16) -(s32) rawDepth;\nout->z = shade;",
            "out->z = (s16) -(s32) rawDepth;",
        );
        let propose = |src: &str| variants(&cs(src), &cs("draw"), &cs(header)).into_iter()
            .filter_map(|(family, child)| (family == cs(INLINE_TERMINAL_DEPTH)).then_some(child))
            .collect::<Vec<_>>();
        assert_eq!(propose(source), [cs(&expected)]);
        for unsafe_input in [
            source.replace("out++;", "out++;\nkeep(shade);"),
            source.replace("out->rg = ", "keep(&shade);\nout->rg = "),
            source.replace("u16 rawDepth;", "s32 rawDepth;"),
            source.replace("rawDepth = (u16) vertex->z;", "rawDepth = (u16) vertex->z;\nkeep(rawDepth);"),
            source.replace("out->ba = 0;", "other->ba = 0;"),
        ] {
            assert!(propose(&unsafe_input).is_empty(), "{unsafe_input}");
        }
    }

    #[test]
    fn transfers_the_signed_depth_lifetime_to_an_independent_triangle() {
        let types = concat!(
            "typedef short s16;\ntypedef unsigned short u16;\n",
            "typedef int s32;\ntypedef unsigned int u32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 pad, x, y, z; int projected; } Screen;\n",
            "extern Output *out;\nextern Screen *p0;\nextern Screen *p1;\n",
            "extern Screen *p2;\nextern Screen *p3;\n",
        );
        let source = concat!(
            "void draw(int mode, u16 raw) {\ns16 shade;\n",
            "switch (mode) {\ncase 0:\n{\n",
            "shade = (u16) ((u32) (raw & 0xF800) >> 8);\n",
            "*(s16 *)out = (u16) (u16) p0->x;\nout++;\n",
            "{\nScreen *sample;\n",
            "*(s16 *)out = (u16) (u16) p1->x;\n",
            "out->rg = (s16) (((s32) (shade << 0x10) >> 8));\nout++;\n",
            "sample = p2;\n*(s16 *)out = (u16) (u16) sample->x;\n",
            "shade = (s16) -(s32) (u16) sample->z;\nout->ba = 0;\n",
            "out->z = (s16) (shade);\nout++;\n}\n",
            "*(s16 *)out = (u16) (u16) p3->x;\nout++;\n}\nbreak;\n",
            "case 1:\n{\n*(s16 *)out = (u16) (u16) p0->x;\nout++;\n",
            "*(s16 *)out = (u16) (u16) p1->x;\nout++;\n",
            "*(s16 *)out = (u16) (u16) p2->x;\n",
            "out->z = (s16) -(s16) (u16) p2->z;\nout++;\n}\nbreak;\n}\n}\n",
        );
        let expected = source.replace("Screen *sample;\n", "Screen *sample;\nu16 rawThirdNativeDepth;\n")
            .replace("shade = (s16) -(s32) (u16) sample->z;", "rawThirdNativeDepth = (u16) sample->z;")
            .replace("out->z = (s16) (shade);", "out->z = (s16) -(s32) (u16) rawThirdNativeDepth;")
            .replace("out->z = (s16) -(s16) (u16) p2->z;", "shade = (s16) -(s32) (u16) p2->z;\nout->z = shade;");
        let propose = |source: &str| variants(&cs(source), &cs("draw"), &cs(types))
            .into_iter().filter_map(|(family, child)| (family == cs(MOVE_DEPTH_ARM)).then_some(child))
            .collect::<Vec<_>>();
        assert_eq!(propose(source), [cs(&expected)]);
        for changed in [
            source.replace("out->ba = 0;", "out->ba = shade;"),
            source.replace("sample = p2;", "observe(&shade);\nsample = p2;"),
            source.replace("out->z = (s16) -(s16) (u16) p2->z;", "out->z = (s16) -(s16) (u16) p3->z;"),
            source.replace("case 1:\n{", "case 1:\n{\nobserve(shade);"),
        ] {
            assert!(propose(&changed).is_empty(), "{changed}");
        }
    }

    const HEADER: &str =
        "typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;";
    const SOURCE: &str = r#"static __inline__ void tail(Vertex *out, s16 s, s16 t, u16 r, u16 g, u16 b, u8 a, s16 z) {
out->z = z;
}
void f(void) {
s16 shade;
switch (mode) {
case 0:
{
shade = (u16) ((u32) (raw & 0xF800) >> 8);
{
s32 depth;
s32 packed = ((s32) (shade << 0x10) >> 8);
out->rg = (s16) (packed + g);
out++;
depth = -(s32) (u16) next->z;
tail(out, s, t, r, g, b, a, (s16) depth);
out++;
}
}
break;
case 1:
{
shade = 0;
observe(shade + 1);
}
break;
}
}"#;

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn shares_only_an_unescaped_depth_carrier_after_its_last_read() {
        let children = proposals(SOURCE);
        assert_eq!(children.len(), 1);
        let body = spelling(&children[0].1);
        assert!(body.contains("shade = (s16) -(s32) (u16) next->z;"));
        assert!(body.contains("tail(out, s, t, r, g, b, a, (s16) shade);"));
        for (from, to) in [
            ("s16 shade;", "volatile s16 shade;"),
            ("out->rg", "share(&shade);\nout->rg"),
            ("shade = 0;", "observe(shade + 1);\nshade = 0;"),
            ("shade = 0;", "goto resume;\nshade = 0;"),
            ("depth = -", "resume:\ndepth = -"),
            ("(s16) depth", "(s32) depth"),
            ("(s16) depth);", "(s16) depth);\nobserve(depth);"),
        ]
        .into_iter()
        {
            let mut source = SOURCE.replace(from, to);
            if from == "shade = 0;" && to.contains("goto") {
                source = source.replace("depth = -", "resume:\ndepth = -");
            } else if from == "depth = -" {
                source = source.replace("out++;\n}\n}", "out++;\ngoto resume;\n}\n}");
            }
            assert!(proposals(&source).is_empty(), "{from} => {to}");
        }
    }

    #[test]
    fn reuses_the_halfword_for_a_direct_depth_store_in_a_nested_block() {
        let source = SOURCE
            .replace("depth = -(s32)", "{\ndepth = -(s32)")
            .replace(
                "tail(out, s, t, r, g, b, a, (s16) depth);\nout++;",
                "out->s = s;\nout->z = (s16) (depth);\nout++;\n}",
            );
        let children = proposals(&source);
        assert_eq!(children.len(), 1);
        assert!(spelling(&children[0].1).contains("out->z = (s16) (shade);"));
        assert!(proposals(&source.replace("out++;\n}", "out++;\nobserve(depth);\n}")).is_empty());
    }
}
