//! Exchange initialized texture halfwords within an overlay draw.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, Decl, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::reorder_vertex_texture_halfwords::normalizers;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "exchange_overlay_first_uv_carriers";
const SHARED: &str = "exchange_overlay_shared_uv_carriers";
const LATER_S: &str = "exchange_overlay_later_s_carriers";
const LATER_T: &str = "exchange_overlay_later_t_carriers";
const CYCLE: &str = "rotate_overlay_first_st_second_t";
const FRONT_CYCLE: &str = "rotate_overlay_quad_front_carriers";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SHARED, LATER_S, LATER_T, CYCLE, FRONT_CYCLE],
    needs: &["source", "name", "header"],
    order: 111,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(token: &[char]) -> String {
    token.iter().collect()
}

fn first_variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 0) * 0x10") || !contains(source, "*(s16 *)((u8 *)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let prelude = super::csource::blank(header);
    let context = [&prelude, &cs("\n"), &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u8)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u8", 8, false)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let field = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
    let [definition] = fields.as_slice() else {
        return vec![];
    };
    if group(&context, definition, 0)
        != cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))")
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = macros.find_all(&context);
    let control = re(r"\b(?:goto|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if definitions
        .iter()
        .any(|hit| control.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let cursors = texture_cursors(source, clean, &prelude, part.opening, part.end);
    let locals = locals_for(&part);
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([01235])\) \* 0x10;"
    ));
    let store = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({i}) \+ 8\) = ({i});\r?\n",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let consecutive_t = re_m(&format!(
        concat!(
            r"^[ \t]*({i})->t = ({i});\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1\+\+;\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    // A different switch arm can shadow an outer coordinate without affecting
    // the two overlay reads. Resolve the outer declaration, then check those
    // shadows and all of the outer lifetime boundaries below.
    let outer_declaration = re_m(&format!(r"^[ \t]*((?:s|u)(?:16|32))[ \t]+({IDENT});"));
    let outer: Vec<_> = finditer(&outer_declaration, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|hit| depth_at(clean, part.opening + 1, span(hit, 0).0) == 0)
        .map(|hit| Decl {
            start: span(&hit, 0).0,
            end: span(&hit, 0).1,
            type_span: span(&hit, 1),
            name_span: span(&hit, 2),
        })
        .collect();
    let later_t_stores = re_m(&format!(
        concat!(
            r"^[ \t]*({i})->t = ({i});\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1\+\+;\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1->t = (?:\(s16\)[ \t]*)?({i});"
        ),
        i = IDENT,
    ));
    let wider_types = [("s16", 16, true), ("u16", 16, false), ("s32", 32, true), ("u32", 32, false)];
    let safe_wide = |declaration: &[char]| wider_types.iter().any(|&(ty, width, signed)| {
        declaration == cs(ty) && scalar(&cs(ty), &context, Some(&cs("mips")), &[]) == Some((width, signed))
    });
    let volatile_wide = re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|s32|u32)\s*;")
        .search(&context, 0).is_some();
    let three_stores = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({i}) \+ 8\) = ({i});\r?\n",
            r"[ \t]*\1->t = ({i});\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1\+\+;\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let front_stores = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({i}) \+ 8\) = ({i});\r?\n",
            r"[ \t]*\1->t = ({i});\r?\n",
            r"(?:(?![ \t]*\1\+\+;)[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1\+\+;\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->[st] = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1->s = \(s16\)[ \t]*({i});\r?\n",
            r"(?:[ \t]*\}} while \(0\);\r?\n)?",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let fresh_second_t = cs("secondOverlayT");
    let mut regions = BTreeSet::new();
    for opening in finditer(&gate, clean, part.opening, part.end) {
        let from = span(&opening, 1).0;
        if let Some((arm, end)) = arm_at(&scopes, from).zip(close(clean, from, '{', '}')) {
            regions.insert((false, from, end, arm));
        }
    }
    // Base draws also stage consecutive T coordinates in a single submission block.
    for capture in finditer(&load, clean, part.opening, part.end) {
        let at = span(&capture, 0).0;
        if group(clean, &capture, 3) != cs("1") {
            continue;
        }
        let Some(arm) = arm_at(&scopes, at) else {
            continue;
        };
        let Some(from) = enclosing_block(clean, at as isize, arm.0 as isize) else {
            continue;
        };
        let from = from as usize;
        if let Some(end) = close(clean, from, '{', '}') {
            if !regions.contains(&(false, from, end, arm)) {
                regions.insert((true, from, end, arm));
            }
        }
    }
    let mut proposals = Vec::new();
    let mut later_t = Vec::new();
    let mut cycles = Vec::new();
    let mut front_cycles = Vec::new();
    let mut exchanges_before_reuse = Vec::new();
    for (base_draw, from, end, arm) in regions {
        let loads = finditer(&load, clean, from, end);
        let at = |byte| {
            let mut matches = loads.iter().filter(|hit| group(clean, hit, 3) == [byte]);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        };
        if !base_draw && !volatile_wide && cycles.len() < 6 {
            let rotate = || {
                let captures = [at('0')?, at('1')?, at('3')?];
                let [first_s, first_t, second_t] = captures.map(|hit| group(clean, hit, 1));
                let names = [first_s, first_t, second_t];
                let buffer = group(clean, captures[0], 2);
                if first_s == first_t || first_s == second_t || first_t == second_t
                    || captures.iter().any(|hit| group(clean, hit, 2) != buffer)
                {
                    return None;
                }
                let decl = |name: &[char]| locals.iter().find(|d| d.name(&part) == name);
                let declarations_at = [decl(first_s)?, decl(first_t)?, decl(second_t)?];
                if [declarations_at[0], declarations_at[2]].iter().any(|d| {
                    depth_at(clean, part.opening + 1, d.start) != 0 || d.end >= arm.2
                        || !safe_wide(d.type_(&part))
                }) || declarations_at[1].type_(&part) != cs("s16")
                    || enclosing_block(clean, declarations_at[1].start as isize, arm.0 as isize) != Some(from as isize)
                    || declarations_at[1].end >= span(captures[1], 0).0
                {
                    return None;
                }

                let after_loads = captures.iter().map(|hit| span(hit, 0).1).max()?;
                let stores = finditer(&three_stores, clean, after_loads, end).into_iter()
                    .find(|hit| names.iter().enumerate().all(|(i, &name)| group(clean, hit, i + 2) == name))?;
                let cursor = group(clean, &stores, 1);
                if !cursors.contains(&spelling(cursor)) { return None; }
                let restore = re_m(&format!(
                    r"^[ \t]*({first}) = {IDENT};\r?\n[ \t]*{cursor}->t = ({first});",
                    first = spelling(first_s), cursor = spelling(cursor),
                ));
                let restores = finditer(&restore, clean, span(&stores, 0).1, end);
                let [restore] = restores.as_slice() else { return None };
                let words = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
                if [first_s, first_t, second_t, buffer, cursor].into_iter().any(|name| {
                    definitions.iter().any(|hit| words(name).search(group(&context, hit, 0), 0).is_some())
                }) {
                    return None;
                }

                let refs = captures.map(|hit| span(hit, 1));
                let reads = [span(&stores, 2), span(&stores, 3), span(&stores, 4)];
                let checks = [
                    vec![refs[0], reads[0], span(restore, 1), span(restore, 2)],
                    vec![declarations_at[1].name_span, refs[1], reads[1]],
                    vec![refs[2], reads[2]],
                ];
                if names.iter().zip(checks).any(|(&name, expected)| {
                    finditer(&words(name), clean, from, end).iter()
                        .map(|hit| span(hit, 0)).ne(expected)
                }) || words(first_t).find_all(part.body()).len() != 3 {
                    return None;
                }
                let live = [
                    initialized_region(clean, arm, refs[0].0, reads[0].0)?,
                    initialized_region(clean, arm, refs[1].0, reads[1].0)?,
                    initialized_region(clean, arm, refs[2].0, reads[2].0)?,
                ];
                if live.iter().any(|&(_, stop)| stop != end)
                    || !jumps_stay_in_arm(clean, part.opening, part.end, &scopes, &BTreeSet::new(), arm, &live)
                {
                    return None;
                }
                let ranges = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))?;
                for index in [0, 2] {
                    let name = names[index];
                    let form = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{}\b[ \t]*(?=[,;=)\[])",
                        spelling(name)
                    ));
                    if !independent_arms(&part, &ranges, name, declarations_at[index].name_span.0, &words(name), &form)
                        || !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                            confines_live_range(&flow, name, offset + from - arm.0, offset + end - arm.0)
                        })
                    {
                        return None;
                    }
                }
                // The later restore starts a separate lifetime of first_s.
                // Rewrite only the three byte captures and their first reads.
                let rotated = [second_t, first_s, first_t];
                let changes: Vec<_> = (0..3).flat_map(|i| {
                    [refs[i], reads[i]].map(|(a,b)| (a,b,rotated[i].to_vec()))
                }).collect();
                Some((cs(CYCLE), edit(source, &changes)))
            };
            if let Some(cycle) = rotate() {
                cycles.push(cycle);
            }
        }
        if !base_draw && !volatile_wide && front_cycles.len() < 6 {
            let rotate_front = || {
                let captures = [at('0')?, at('1')?, at('2')?, at('3')?];
                let names = captures.map(|hit| group(clean, hit, 1));
                let [first_s, first_t, _, second_t] = names;
                let buffer = group(clean, captures[0], 2);
                if names.into_iter().collect::<BTreeSet<_>>().len() != names.len()
                    || captures.iter().any(|hit| group(clean, hit, 2) != buffer)
                {
                    return None;
                }
                let declarations_at = names.map(|name| outer.iter().find(|d| d.name(&part) == name));
                let [Some(first_s_decl), Some(first_t_decl), Some(second_s_decl), Some(second_t_decl)] = declarations_at else {
                    return None;
                };
                let decls = [first_s_decl, first_t_decl, second_s_decl, second_t_decl];
                if decls.iter().any(|d| d.end >= arm.2 || !safe_wide(d.type_(&part))) {
                    return None;
                }

                let after_loads = captures.iter().map(|hit| span(hit, 0).1).max()?;
                let stores = finditer(&front_stores, clean, after_loads, end).into_iter()
                    .find(|hit| names.iter().enumerate().all(|(i, &name)| group(clean, hit, i + 2) == name))?;
                let cursor = group(clean, &stores, 1);
                if !cursors.contains(&spelling(cursor)) { return None; }
                let restore = re_m(&format!(
                    r"^[ \t]*({first}) = {IDENT};\r?\n[ \t]*{cursor}->t = ({first});",
                    first = spelling(first_s), cursor = spelling(cursor),
                ));
                let restores = finditer(&restore, clean, span(&stores, 0).1, end);
                let [restore] = restores.as_slice() else { return None };
                let words = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
                if words(&fresh_second_t).search(clean, 0).is_some()
                    || words(&fresh_second_t).search(&prelude, 0).is_some()
                    || names.into_iter().chain([buffer, cursor]).any(|name| {
                        definitions.iter().any(|hit| words(name).search(group(&context, hit, 0), 0).is_some())
                    })
                {
                    return None;
                }

                let writes = captures.map(|hit| span(hit, 1));
                let reads = std::array::from_fn::<_, 4, _>(|i| span(&stores, i + 2));
                let ranges = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))?;
                let mut live = Vec::new();
                for (i, name) in names.into_iter().enumerate() {
                    let mut expected = vec![writes[i], reads[i]];
                    if i == 0 {
                        expected.extend([span(restore, 1), span(restore, 2)]);
                    }
                    let word = words(name);
                    let declaration = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{}\b[ \t]*(?=[,;=)\[])",
                        spelling(name)
                    ));
                    if finditer(&word, clean, from, end).iter().map(|hit| span(hit, 0)).ne(expected)
                        || address_taken(part.body(), name)
                        || declaration.search(&clean[arm.0..arm.1], 0).is_some()
                        || !independent_arms(&part, &ranges, name, decls[i].name_span.0, &word, &declaration)
                        || !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                            confines_live_range(&flow, name, offset + from - arm.0, offset + end - arm.0)
                        })
                    {
                        return None;
                    }
                    let run = initialized_region(clean, arm, writes[i].0, reads[i].0)?;
                    if run.1 != end { return None; }
                    live.push(run);
                }
                if !jumps_stay_in_arm(clean, part.opening, part.end, &scopes, &BTreeSet::new(), arm, &live) {
                    return None;
                }

                let newline = re(r"^\{(\r?\n)([ \t]*)").search(&clean[from..end], 0)?;
                let eol = group(&clean[from..end], &newline, 1);
                let indent = group(&clean[from..end], &newline, 2);
                let insert_at = from + span(&newline, 1).1;
                let declaration = [indent, &cs("s16 secondOverlayT;"), eol].concat();
                // Keep the later first_s assignment intact. A fresh local preserves
                // second T after its original carrier takes over first S.
                let rotated = [second_t, first_s, first_t, &fresh_second_t];
                let mut changes: Vec<_> = (0..4).flat_map(|i| {
                    [writes[i], reads[i]].map(|(start, stop)| (start, stop, rotated[i].to_vec()))
                }).collect();
                changes.push((insert_at, insert_at, declaration));
                Some((cs(FRONT_CYCLE), edit(source, &changes)))
            };
            if let Some(cycle) = rotate_front() {
                front_cycles.push(cycle);
            }
        }
        for (first_byte, second_byte, output) in [
            ('0', '1', &store),
            ('1', '3', &consecutive_t),
            ('3', '5', &later_t_stores),
        ] {
            let later = first_byte == '3';
            if (base_draw && first_byte != '1')
                || (later && (volatile_wide || later_t.len() == 6))
            {
                continue;
            }
            let Some((first, second)) = at(first_byte).zip(at(second_byte)) else {
                continue;
            };
            let first_name = group(clean, first, 1);
            let second_name = group(clean, second, 1);
            let buffer = group(clean, first, 2);
            if first_name == second_name || buffer != group(clean, second, 2) {
                continue;
            }
            let candidates = if later { &outer } else { &locals };
            let Some((first_decl, second_decl)) = candidates
                .iter()
                .find(|d| d.name(&part) == first_name)
                .zip(candidates.iter().find(|d| d.name(&part) == second_name))
            else {
                continue;
            };
            let first_local = enclosing_block(clean, first_decl.start as isize, arm.0 as isize)
                == Some(from as isize);
            let first_shared =
                depth_at(clean, part.opening + 1, first_decl.start) == 0 && first_decl.end < arm.2;
            let before_reuse = first_byte == '1' && first_local && !base_draw;
            if (before_reuse && exchanges_before_reuse.len() == 6)
                || (!before_reuse && !later && proposals.len() == 6)
            {
                continue;
            }
            let types_fit = if later {
                first_shared && safe_wide(first_decl.type_(&part)) && safe_wide(second_decl.type_(&part))
            } else {
                first_decl.type_(&part) == cs("s16") && second_decl.type_(&part) == cs("s16")
            };
            if !types_fit
                || (!first_local && !first_shared)
                || (first_byte == '1' && !first_shared && !before_reuse)
                || depth_at(clean, part.opening + 1, second_decl.start) != 0
                || second_decl.end >= arm.2
                || first_decl.end >= span(first, 0).0
            {
                continue;
            }
            let after_loads = span(first, 0).1.max(span(second, 0).1);
            let from_store = if later {
                // A direct T store may also end the preceding pair. Start at this
                // capture's own store so a non-overlapping scan cannot skip it.
                let start = re_m(&format!(r"^[ \t]*{IDENT}->t = {};", spelling(first_name)));
                let stores = finditer(&start, clean, after_loads, end);
                let [store] = stores.as_slice() else { continue };
                span(store, 0).0
            } else {
                after_loads
            };
            let pairs = finditer(output, clean, from_store, end);
            let Some(pair) = pairs
                .iter()
                .find(|m| group(clean, m, 2) == first_name && group(clean, m, 3) == second_name)
            else {
                continue;
            };
            let cursor = group(clean, pair, 1);
            if !cursors.contains(&spelling(cursor)) {
                continue;
            }
            let first_word = re(&format!(r"\b{}\b", spelling(first_name)));
            let second_word = re(&format!(r"\b{}\b", spelling(second_name)));
            let blocked = [first_name, second_name, buffer, cursor]
                .into_iter()
                .any(|name| {
                    let token = re(&format!(r"\b{}\b", spelling(name)));
                    definitions
                        .iter()
                        .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
                });
            let first_refs = [span(first, 1), span(pair, 2)];
            let second_refs = [span(second, 1), span(pair, 3)];
            let declarations = |name: &[char]| {
                let spelling = spelling(name);
                re(&format!(
                    r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
                ))
            };
            let Some(ranges) =
                close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
            else {
                continue;
            };
            let Some((first_run, second_run)) =
                initialized_region(clean, arm, first_refs[0].0, first_refs[1].0).zip(
                    initialized_region(clean, arm, second_refs[0].0, second_refs[1].0),
                )
            else {
                continue;
            };
            let late_reuse = if before_reuse {
                let restore = re_m(&format!(
                    r"^[ \t]*({second}) = {IDENT};\r?\n[ \t]*{cursor}->t = ({second});",
                    second = spelling(second_name),
                    cursor = spelling(cursor),
                ));
                let restores = finditer(&restore, clean, span(pair, 0).1, end);
                let [restore] = restores.as_slice() else { continue };
                let write = span(restore, 1);
                let read = span(restore, 2);
                if initialized_region(clean, arm, write.0, read.0).map(|(_, stop)| stop) != Some(end)
                    || !arm_flow(&clean[arm.0..arm.1], second_name).is_some_and(|(flow, offset)| {
                        confines_live_range(&flow, second_name, offset + from - arm.0, offset + end - arm.0)
                    })
                {
                    continue;
                }
                Some([write, read])
            } else {
                None
            };
            let shadowed_here = (later || before_reuse) && [first_name, second_name].into_iter().any(|name| {
                address_taken(part.body(), name)
                    || (name != first_name || later)
                        && declarations(name).search(&clean[arm.0..arm.1], 0).is_some()
            });
            if blocked
                || shadowed_here
                || first_run.1 != end
                || second_run.1 != end
                || (first_local && first_word.find_all(part.body()).len() != 3)
                || (first_local
                    && finditer(&second_word, clean, arm.0, arm.1)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(second_refs.into_iter().chain(late_reuse.into_iter().flatten())))
                || (base_draw
                    && [&first_word, &second_word]
                        .into_iter()
                        .zip([first_refs, second_refs])
                        .any(|(word, refs)| {
                            finditer(word, clean, arm.0, arm.1)
                                .iter()
                                .map(|m| span(m, 0))
                                .ne(refs)
                        }))
                || (first_shared
                    && finditer(&first_word, clean, from, end)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(first_refs))
                || (first_shared
                    && finditer(&second_word, clean, from, end)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(second_refs))
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[first_run, second_run],
                )
                || !independent_arms(
                    &part,
                    &ranges,
                    second_name,
                    second_decl.name_span.0,
                    &second_word,
                    &declarations(second_name),
                )
            {
                continue;
            }
            if first_shared {
                if !independent_arms(
                    &part,
                    &ranges,
                    first_name,
                    first_decl.name_span.0,
                    &first_word,
                    &declarations(first_name),
                ) || [first_name, second_name].into_iter().any(|name| {
                    !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                        confines_live_range(
                            &flow,
                            name,
                            offset + from - arm.0,
                            offset + end - arm.0,
                        )
                    })
                }) {
                    continue;
                }
            }
            let changes: Vec<_> = first_refs
                .into_iter()
                .map(|(a, b)| (a, b, second_name.to_vec()))
                .chain(
                    second_refs
                        .into_iter()
                        .map(|(a, b)| (a, b, first_name.to_vec())),
                )
                .collect();
            if later {
                // Both source bytes expand to at most 4080, so either integer carrier
                // holds the same value before the signed-halfword output.
                later_t.push((cs(LATER_T), edit(source, &changes)));
            } else if before_reuse {
                // The later assignment begins a new lifetime of the shared T.
                exchanges_before_reuse.push((cs(FAMILY), edit(source, &changes)));
            } else {
                proposals.push((
                    cs(if first_shared { SHARED } else { FAMILY }),
                    edit(source, &changes),
                ));
            }
        }
    }
    proposals.extend(later_t);
    proposals.extend(cycles);
    proposals.extend(front_cycles);
    proposals.extend(exchanges_before_reuse);
    proposals
}

fn later_s_variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 2) * 0x10") || !contains(source, "u8 *, 4) * 0x10") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let prelude = super::csource::blank(header);
    let context = [&prelude, &cs("\n"), &clean[..part.opening]].concat();
    let macro_line = re_m(r"^[ \t]*#[ \t]*define[ \t]+((?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*)");
    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_name.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec()).collect();
    let macro_lines = macro_line.find_all(&context);
    let side_effects = re(r"\b(?:goto|case|default|setjmp|longjmp|asm|__asm__?)\b");
    let field = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
    let [definition] = fields.as_slice() else { return vec![] };
    if group(&context, definition, 0)
        != cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))")
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        || re_m(r"^[ \t]*#|\btypedef\b").search(part.body(), 0).is_some()
        || macro_lines.iter().any(|hit| side_effects.search(group(&context, hit, 1), 0).is_some())
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|u8|s16|u16)\s*;")
            .search(&context, 0).is_some()
        || [("s8", 8, true), ("u8", 8, false), ("s16", 16, true), ("u16", 16, false)]
            .into_iter().any(|(ty, width, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((width, signed))
            })
    {
        return vec![];
    }
    let trusted = normalizers(&context, &macros);
    let cursors = texture_cursors(source, clean, &prelude, part.opening, part.end);
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else { return vec![] };
    let locals = locals_for(&part);
    let word = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
    let overlay = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([24])\) \* 0x10;"
    ));
    let cast_store = re_m(&format!(r"^[ \t]*({IDENT})->s = \(s16\)[ \t]*({IDENT});"));
    let normal_store = re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT})\(({IDENT})\);"));
    let mut out = Vec::new();
    for gate in finditer(&overlay, clean, part.opening, part.end) {
        let start = span(&gate, 1).0;
        let Some((arm, end)) = arm_at(&scopes, start).zip(close(clean, start, '{', '}')) else { continue };
        let captures = finditer(&decode, clean, start, end);
        let [first, second] = captures.as_slice() else { continue };
        let (early, late, buffer) = (group(clean, first, 1), group(clean, second, 1), group(clean, first, 2));
        if group(clean, first, 3) != cs("2") || group(clean, second, 3) != cs("4")
            || early == late || buffer != group(clean, second, 2) {
            continue;
        }
        let decl = |name: &[char]| {
            let mut matches = locals.iter().filter(|d| d.name(&part) == name);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        };
        let Some((early_decl, late_decl)) = decl(early).zip(decl(late)) else { continue };
        let Some(late_scope) = enclosing_block(clean, late_decl.start as isize, arm.0 as isize) else { continue };
        let Some(late_end) = close(clean, late_scope as usize, '{', '}') else { continue };
        if early_decl.end >= arm.2 || depth_at(clean, part.opening + 1, early_decl.start) != 0
            || late_scope as usize >= start || late_end < end || late_decl.end >= start
            || [early_decl, late_decl].iter()
                .any(|d| ![cs("s16"), cs("u16")].iter().any(|ty| ty == d.type_(&part)))
            || [early,late].iter().any(|name| address_taken(part.body(), name))
        {
            continue;
        }
        let writes = finditer(&cast_store, clean, span(second, 0).1, end);
        let Some(first_store) = writes.iter().find(|hit| group(clean, hit, 2) == early) else { continue };
        let cursor = group(clean, first_store, 1);
        if !cursors.contains(&spelling(cursor)) { continue; }
        let writes = finditer(&normal_store, clean, span(first_store, 0).1, end);
        let Some(second_store) = writes.iter().find(|hit| {
            group(clean, hit, 1) == cursor
                && group(clean, hit, 3) == late
                && trusted.contains(group(clean, hit, 2))
        }) else { continue };
        let advance = re(&format!(r"\b{}\+\+;", spelling(cursor)));
        if finditer(&advance, clean, span(first_store, 0).1, span(second_store, 0).0).len() != 1
            || [early, late, buffer, cursor].iter().any(|name| {
                macros.contains(*name) || macro_lines.iter()
                    .any(|hit| word(name).search(group(&context, hit, 1), 0).is_some())
            })
        {
            continue;
        }

        let first_refs = [span(first, 1), span(first_store, 2)];
        let second_refs = [span(second, 1), span(second_store, 3)];
        let names_stay_in_scope = finditer(&word(early), clean, start, end)
            .iter().map(|hit| span(hit, 0)).eq(first_refs)
            && finditer(&word(late), clean, part.opening, part.end)
                .iter().map(|hit| span(hit, 0))
                .eq([late_decl.name_span, second_refs[0], second_refs[1]]);
        let Some((early_region, late_region)) = initialized_region(clean, arm, first_refs[0].0, first_refs[1].0)
            .zip(initialized_region(clean, arm, second_refs[0].0, second_refs[1].0)) else { continue };
        if !names_stay_in_scope || early_region.1 != end || late_region.1 != end
            || !jumps_stay_in_arm(clean, part.opening, part.end, &scopes, &BTreeSet::new(), arm, &[early_region, late_region])
        {
            continue;
        }
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop)) else { continue };
        let declarations = re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{}\b[ \t]*(?=[,;=)\[])",
            spelling(early)
        ));
        if !independent_arms(&part, &ranges, early, early_decl.name_span.0, &word(early), &declarations)
            || !arm_flow(&clean[arm.0..arm.1], early).is_some_and(|(flow, offset)| {
                confines_live_range(&flow, early, offset + start - arm.0, offset + end - arm.0)
            })
        {
            continue;
        }
        // Both loads expand an unsigned byte to at most 4080. Either halfword
        // carries that value, and the casts and output store order remain intact.
        let changes: Vec<_> = first_refs.into_iter().map(|(a,b)| (a,b,late.to_vec()))
            .chain(second_refs.into_iter().map(|(a,b)| (a,b,early.to_vec()))).collect();
        out.push((cs(LATER_S), edit(source, &changes)));
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut result = first_variants(source, name, header);
    result.extend(later_s_variants(source, name, header));
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "exchange_overlay_first_uv_carriers.variants" {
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

    const HEADER: &str = r#"typedef signed char s8;
typedef unsigned char u8;
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;
    const SAMPLE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 t_coord;
switch (mode) {
case 0:
{
if (flags != 0x60) {
s16 s;
t_coord = M2C_FIELD(texture, u8 *, 1) * 0x10;
s = M2C_FIELD(texture, u8 *, 0) * 0x10;
out->z = 0;
*(s16 *)((u8 *)out + 8) = s;
out->t = t_coord;
out++;
}
}
break;
case 1:
{
t_coord = 16;
observe(t_coord);
}
break;
}
}
"#;

    const QUAD: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
static __inline__ s16 narrow(s32 value) { return (s16)(u16)value; }
void draw(void) {
u16 sharedS;
switch (mode) {
case 0:
{
s16 thirdS;
sharedS = 16;
observe(sharedS);
if (flags != 0x60) {
sharedS = M2C_FIELD(texture, u8 *, 2) * 0x10;
thirdS = M2C_FIELD(texture, u8 *, 4) * 0x10;
out->s = (s16)sharedS;
out++;
out->s = narrow(thirdS);
out++;
}
}
break;
case 1:
{
sharedS = 20;
observe(sharedS);
}
break;
}
}
"#;

    const FIRST_CYCLE_QUAD: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 firstS;
u16 secondT;
switch (mode) {
case 0:
{
if (flags != 0x60) {
s16 firstT;
firstS = M2C_FIELD(texture, u8 *, 0) * 0x10;
firstT = M2C_FIELD(texture, u8 *, 1) * 0x10;
secondT = M2C_FIELD(texture, u8 *, 3) * 0x10;
*(s16 *)((u8 *)out + 8) = firstS;
out->t = firstT;
out++;
out->t = secondT;
out++;
firstS = lateT;
out->t = firstS;
out++;
}
}
break;
case 1:
{
firstS = 20;
observe(firstS);
}
break;
}
}
"#;

    #[test]
    fn rotates_the_first_three_coordinates_without_touching_the_later_reuse() {
        let expected = FIRST_CYCLE_QUAD
            .replace("firstS = M2C_FIELD(texture, u8 *, 0)", "secondT = M2C_FIELD(texture, u8 *, 0)")
            .replace("firstT = M2C_FIELD(texture, u8 *, 1)", "firstS = M2C_FIELD(texture, u8 *, 1)")
            .replace("secondT = M2C_FIELD(texture, u8 *, 3)", "firstT = M2C_FIELD(texture, u8 *, 3)")
            .replace("+ 8) = firstS;", "+ 8) = secondT;")
            .replace("out->t = firstT;", "out->t = firstS;")
            .replace("out->t = secondT;", "out->t = firstT;");
        let cycles: Vec<_> = variants(&cs(FIRST_CYCLE_QUAD), &cs("draw"), &cs(HEADER))
            .into_iter().filter(|(family, _)| *family == cs(CYCLE)).collect();
        assert_eq!(cycles, [(cs(CYCLE), cs(&expected))]);
    }

    #[test]
    fn rejects_a_cycle_if_the_old_first_s_remains_live() {
        for source in [
            FIRST_CYCLE_QUAD.replace("firstS = lateT;", "observe(firstS);\nfirstS = lateT;"),
            FIRST_CYCLE_QUAD.replace("firstS = lateT;", "observe(firstS);"),
            FIRST_CYCLE_QUAD.replace("out->t = secondT;", "escape(&secondT);\nout->t = secondT;"),
        ] {
            assert!(!variants(&cs(&source), &cs("draw"), &cs(HEADER)).iter().any(|(family, _)| *family == cs(CYCLE)));
        }
    }

    const FRONT_CYCLE_QUAD: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 firstS;
s16 firstT;
u16 secondS;
u16 secondT;
switch (mode) {
case 0:
{
if (flags != 0x60) {
firstS = M2C_FIELD(texture, u8 *, 0) * 0x10;
firstT = M2C_FIELD(texture, u8 *, 1) * 0x10;
secondS = M2C_FIELD(texture, u8 *, 2) * 0x10;
secondT = M2C_FIELD(texture, u8 *, 3) * 0x10;
*(s16 *)((u8 *)out + 8) = firstS;
out->t = firstT;
out++;
do {
out->s = (s16)secondS;
} while (0);
out->t = secondT;
out++;
firstS = lateT;
out->t = firstS;
out++;
}
}
break;
}
}
"#;

    #[test]
    fn rotates_the_front_quad_coordinates_into_a_fresh_second_t() {
        let expected = FRONT_CYCLE_QUAD
            .replace("0x60) {\n", "0x60) {\ns16 secondOverlayT;\n")
            .replace("firstS = M2C_FIELD(texture, u8 *, 0)", "secondT = M2C_FIELD(texture, u8 *, 0)")
            .replace("firstT = M2C_FIELD(texture, u8 *, 1)", "firstS = M2C_FIELD(texture, u8 *, 1)")
            .replace("secondS = M2C_FIELD(texture, u8 *, 2)", "firstT = M2C_FIELD(texture, u8 *, 2)")
            .replace("secondT = M2C_FIELD(texture, u8 *, 3)", "secondOverlayT = M2C_FIELD(texture, u8 *, 3)")
            .replace("+ 8) = firstS;", "+ 8) = secondT;")
            .replace("out->t = firstT;", "out->t = firstS;")
            .replace("out->s = (s16)secondS;", "out->s = (s16)firstT;")
            .replace("out->t = secondT;", "out->t = secondOverlayT;");
        let cycles: Vec<_> = variants(&cs(FRONT_CYCLE_QUAD), &cs("draw"), &cs(HEADER))
            .into_iter().filter(|(family, _)| *family == cs(FRONT_CYCLE)).collect();
        assert_eq!(cycles, [(cs(FRONT_CYCLE), cs(&expected))]);
    }

    #[test]
    fn front_quad_rotation_rejects_live_carriers_and_unverified_stores() {
        for source in [
            FRONT_CYCLE_QUAD.replace("out->t = secondT;", "out->t = secondT;\nobserve(secondT);"),
            FRONT_CYCLE_QUAD.replace("firstS = lateT;", "firstS = firstS + lateT;"),
            FRONT_CYCLE_QUAD.replace("out->s = (s16)secondS;", "other->s = (s16)secondS;"),
            FRONT_CYCLE_QUAD.replace("s16 firstS;", "s16 firstS;\ns16 secondOverlayT;"),
            FRONT_CYCLE_QUAD.replace("out->t = secondT;", "escape(&secondS);\nout->t = secondT;"),
        ] {
            assert!(!variants(&cs(&source), &cs("draw"), &cs(HEADER)).iter()
                .any(|(family, _)| *family == cs(FRONT_CYCLE)));
        }
    }

    const FRONT_T_REUSE_QUAD: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 sharedT;
s16 firstS;
switch (mode) {
case 0:
{
if (flags != 0x60) {
s16 localT;
firstS = M2C_FIELD(texture, u8 *, 0) * 0x10;
localT = M2C_FIELD(texture, u8 *, 1) * 0x10;
sharedT = M2C_FIELD(texture, u8 *, 3) * 0x10;
*(s16 *)((u8 *)out + 8) = firstS;
out->t = localT;
out++;
out->t = sharedT;
out++;
out->t = thirdT;
out++;
sharedT = fourthT;
out->t = sharedT;
out++;
}
}
break;
case 1:
{
sharedT = 20;
observe(sharedT);
}
break;
}
}
"#;

    #[test]
    fn exchanges_front_t_coordinates_before_the_shared_carrier_is_reassigned() {
        let expected = FRONT_T_REUSE_QUAD
            .replace("localT = M2C_FIELD(texture, u8 *, 1)", "sharedT = M2C_FIELD(texture, u8 *, 1)")
            .replace("sharedT = M2C_FIELD(texture, u8 *, 3)", "localT = M2C_FIELD(texture, u8 *, 3)")
            .replace("out->t = localT;\nout++;\nout->t = sharedT;",
                "out->t = sharedT;\nout++;\nout->t = localT;");
        assert!(variants(&cs(FRONT_T_REUSE_QUAD), &cs("draw"), &cs(HEADER))
            .contains(&(cs(FAMILY), cs(&expected))));
    }

    #[test]
    fn refuses_to_exchange_a_front_t_coordinate_still_needed_at_the_last_store() {
        for source in [
            FRONT_T_REUSE_QUAD.replace("sharedT = fourthT;\n", ""),
            FRONT_T_REUSE_QUAD.replace("sharedT = fourthT;", "sharedT = sharedT;"),
            FRONT_T_REUSE_QUAD.replace("sharedT = fourthT;", "observe(localT);\nsharedT = fourthT;"),
            FRONT_T_REUSE_QUAD.replace("sharedT = 20;", "escape(&sharedT);\nsharedT = 20;"),
        ] {
            assert!(!variants(&cs(&source), &cs("draw"), &cs(HEADER))
                .iter().any(|(family, _)| *family == cs(FAMILY)));
        }
    }

    const LATER_T_QUAD: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 firstS;
s32 secondT;
u16 thirdT;
switch (mode) {
case 0:
{
if (flags != 0x60) {
firstS = M2C_FIELD(texture, u8 *, 0) * 0x10;
secondT = M2C_FIELD(texture, u8 *, 3) * 0x10;
thirdT = M2C_FIELD(texture, u8 *, 5) * 0x10;
*(s16 *)((u8 *)out + 8) = firstS;
out++;
out->t = secondT;
out++;
out->t = (s16) thirdT;
out++;
}
}
break;
case 1:
{
secondT = 32;
observe(secondT);
}
break;
}
}
"#;

    #[test]
    fn exchanges_bounded_later_t_coordinates_of_different_widths() {
        let expected = LATER_T_QUAD
            .replace("secondT = M2C_FIELD(texture, u8 *, 3)", "thirdT = M2C_FIELD(texture, u8 *, 3)")
            .replace("thirdT = M2C_FIELD(texture, u8 *, 5)", "secondT = M2C_FIELD(texture, u8 *, 5)")
            .replace("out->t = secondT;", "out->t = thirdT;")
            .replace("out->t = (s16) thirdT;", "out->t = (s16) secondT;");
        assert_eq!(variants(&cs(LATER_T_QUAD), &cs("draw"), &cs(HEADER)), [(cs(LATER_T), cs(&expected))]);
        let independent = |text: &str| text.replace("case 1:\n{\n", "case 1:\n{\nu16 secondT;\n");
        assert_eq!(
            variants(&cs(&independent(LATER_T_QUAD)), &cs("draw"), &cs(HEADER)),
            [(cs(LATER_T), cs(&independent(&expected)))],
        );
    }

    #[test]
    fn exchanges_consecutive_direct_t_stores() {
        let source = LATER_T_QUAD.replace("out->t = (s16) thirdT;", "out->t = thirdT;")
            .replace("+ 8) = firstS;\nout++;", "+ 8) = firstS;\nout->t = firstS;\nout++;");
        let expected = source
            .replace("secondT = M2C_FIELD(texture, u8 *, 3)", "thirdT = M2C_FIELD(texture, u8 *, 3)")
            .replace("thirdT = M2C_FIELD(texture, u8 *, 5)", "secondT = M2C_FIELD(texture, u8 *, 5)")
            .replace("out->t = secondT;\nout++;\nout->t = thirdT;", "out->t = thirdT;\nout++;\nout->t = secondT;");
        assert_eq!(variants(&cs(&source), &cs("draw"), &cs(HEADER)), [(cs(LATER_T), cs(&expected))]);
    }

    #[test]
    fn refuses_an_extra_read_or_volatile_later_t() {
        for source in [
            LATER_T_QUAD.replace("out->t = secondT;", "observe(secondT);\nout->t = secondT;"),
            LATER_T_QUAD.replace("u16 thirdT;", "volatile u16 thirdT;"),
            LATER_T_QUAD.replace("out->t = (s16) thirdT;", "out->t = thirdT + 1;"),
            LATER_T_QUAD.replace("case 0:\n{\n", "case 0:\n{\nu16 secondT;\n"),
        ] {
            assert!(!variants(&cs(&source), &cs("draw"), &cs(HEADER)).iter().any(|(family, _)| *family == cs(LATER_T)));
        }
    }

    #[test]
    fn exchanges_complete_second_and_third_s_carriers() {
        let expected = QUAD
            .replace("sharedS = M2C_FIELD(texture, u8 *, 2)", "thirdS = M2C_FIELD(texture, u8 *, 2)")
            .replace("thirdS = M2C_FIELD(texture, u8 *, 4)", "sharedS = M2C_FIELD(texture, u8 *, 4)")
            .replace("out->s = (s16)sharedS;", "out->s = (s16)thirdS;")
            .replace("out->s = narrow(thirdS);", "out->s = narrow(sharedS);");
        assert_eq!(variants(&cs(QUAD), &cs("draw"), &cs(HEADER)), [(cs(LATER_S), cs(&expected))]);
    }

    #[test]
    fn rejects_escaping_live_or_unproven_later_coordinates() {
        for source in [
            QUAD.replace("out->s = narrow(thirdS);", "inspect(&thirdS);\nout->s = narrow(thirdS);"),
            QUAD.replace("out->s = narrow(thirdS);", "out->s = unknown(thirdS);"),
            QUAD.replace("out++;\n}\n}", "out++;\n}\nobserve(sharedS);\n}"),
            QUAD.replace("out++;\nout->s = narrow(thirdS);", "out->s = narrow(thirdS);"),
            QUAD.replace("s16 thirdS;", "volatile s16 thirdS;"),
        ] {
            assert!(later_s_variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn exchanges_the_two_initialized_texture_carriers() {
        let expected = SAMPLE
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "s = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "s = M2C_FIELD(texture, u8 *, 0)",
                "t_coord = M2C_FIELD(texture, u8 *, 0)",
            )
            .replace("+ 8) = s;", "+ 8) = t_coord;")
            .replace("out->t = t_coord;", "out->t = s;");
        assert_eq!(
            variants(&cs(SAMPLE), &cs("draw"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn exchanges_function_locals_only_within_the_overlay() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 s;")
            .replace(
                "if (flags != 0x60) {\ns16 s;",
                "s = 0;\nobserve(s);\nif (flags != 0x60) {",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "s = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "s = M2C_FIELD(texture, u8 *, 0)",
                "t_coord = M2C_FIELD(texture, u8 *, 0)",
            )
            .replace("+ 8) = s;", "+ 8) = t_coord;")
            .replace("out->t = t_coord;", "out->t = s;");
        assert_eq!(
            variants(&cs(&source), &cs("draw"), &cs(HEADER)),
            [(cs(SHARED), cs(&expected))]
        );

        for live_out in ["s", "t_coord"] {
            let later_read = source.replace(
                "out++;\n}\n}\nbreak;",
                &format!("out++;\n}}\nobserve({live_out});\n}}\nbreak;"),
            );
            assert!(variants(&cs(&later_read), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn exchanges_t_across_consecutive_vertices() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 next_t;")
            .replace(
                "s = M2C_FIELD",
                "next_t = M2C_FIELD(texture, u8 *, 3) * 0x10;\ns = M2C_FIELD",
            )
            .replace(
                "out->t = t_coord;\nout++;",
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;\nout++;",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "next_t = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "next_t = M2C_FIELD(texture, u8 *, 3)",
                "t_coord = M2C_FIELD(texture, u8 *, 3)",
            )
            .replace(
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;",
                "out->t = next_t;\nout++;\nout->z = 0;\nout->t = t_coord;",
            );
        let proposals = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(proposals.contains(&(cs(SHARED), cs(&expected))));
        let separated = source.replace("out++;\nout->z = 0;", "out++;\n    out++;\nout->z = 0;");
        assert!(variants(&cs(&separated), &cs("draw"), &cs(HEADER))
            .iter()
            .all(|(family, _)| *family != cs(SHARED)));
    }

    #[test]
    fn exchanges_consecutive_t_carriers_in_a_base_draw_block() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 next_t;")
            .replace("flags != 0x60", "face_visible")
            .replace(
                "out->t = t_coord;\nout++;",
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;\nout++;",
            )
            .replace(
                "s = M2C_FIELD",
                "next_t = M2C_FIELD(texture, u8 *, 3) * 0x10;\ns = M2C_FIELD",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "next_t = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "next_t = M2C_FIELD(texture, u8 *, 3)",
                "t_coord = M2C_FIELD(texture, u8 *, 3)",
            )
            .replace(
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;",
                "out->t = next_t;\nout++;\nout->z = 0;\nout->t = t_coord;",
            );
        assert_eq!(
            variants(&cs(&source), &cs("draw"), &cs(HEADER)),
            [(cs(SHARED), cs(&expected))]
        );
        for (original, replacement) in [
            ("out->z = 0;", "observe(&t_coord);\nout->z = 0;"),
            (
                "out++;\n}\n}\nbreak;",
                "out++;\n}\nobserve(next_t);\n}\nbreak;",
            ),
            ("out++;\nout->z = 0;", "out++;\nout++;\nout->z = 0;"),
        ] {
            assert!(variants(
                &cs(&source.replace(original, replacement)),
                &cs("draw"),
                &cs(HEADER)
            )
            .is_empty());
        }
    }

    #[test]
    fn only_swaps_a_complete_unescaped_pair() {
        for source in [
            SAMPLE.replace("t_coord = 16;", "observe(t_coord);\nt_coord = 16;"),
            SAMPLE.replace("out->z = 0;", "observe(s);"),
            SAMPLE.replace("out->z = 0;", "observe(&t_coord);"),
            SAMPLE
                .replace("out->z = 0;", "out->z = 0;\nready:")
                .replace("s16 s;", "s16 s;\ngoto ready;"),
            SAMPLE.replace("s16 s;", "volatile s16 s;"),
            SAMPLE.replace("texture, u8 *, 0", "otherTexture, u8 *, 0"),
            SAMPLE.replace("u8 *, 0", "u8 *, 1"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
