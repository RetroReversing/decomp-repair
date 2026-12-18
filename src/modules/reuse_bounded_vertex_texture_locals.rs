//! Reuse a signed halfword for transfers to the same vertex coordinate.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, macro_argument_mentions, view, View, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_bounded_vertex_texture_locals";
const SPLIT_FIRST_NATIVE_T: &str = "split_shared_first_native_texture_t";
const SCOPE_FIRST_NATIVE_S: &str = "scope_native_quad_first_s";
const ROTATE_NATIVE_TEXTURE_TRIPLET: &str = "rotate_native_texture_triplet";
const EXCHANGE_FIRST_S_THIRD_T: &str = "exchange_native_first_s_and_third_t";
const EXCHANGE_NATIVE_TAIL_UV: &str = "exchange_native_quad_tail_uv";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SPLIT_FIRST_NATIVE_T, SCOPE_FIRST_NATIVE_S, EXCHANGE_NATIVE_TAIL_UV, ROTATE_NATIVE_TEXTURE_TRIPLET, EXCHANGE_FIRST_S_THIRD_T],
    needs: &["source", "name", "header"],
    order: 133,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone)]
struct Transfer {
    role: Text,
    arm: Scope,
    writes: Span,
    reads: Span,
    region: Span,
}

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn native_texture_record_declaration(
    function: &View, object: &str, member: &str, owner: &[char],
) -> Option<usize> {
    let clean = &function.clean;
    let body = function.body();
    let (start, end) = (function.opening, function.end);
    let record = re_m(&format!(
        r"^[ \t]*struct\s*\{{\s*u16\s+{member};\s*\}}\s+({object});\r?$"
    ));
    let declarations = finditer(&record, clean, start, end);
    let [record] = declarations.as_slice() else {
        return None;
    };
    let object_at = span(record, 1).0;
    if enclosing_block(clean, object_at as isize, start as isize) != Some(start as isize)
        || !super::loaded_byte_repairs::declarators(body, owner).is_empty()
        || re(&format!(r"\}}\s*{object}\s*(?=[;=,)\[])"))
            .find_all(body)
            .len()
            != 1
        || super::loaded_byte_repairs::complex_declarator(body, owner)
    {
        return None;
    }
    Some(object_at)
}

fn record_uses_stay_in_native_arms(
    function: &View, arms: &[Scope], arm: Scope, cursor: &str,
    object: &str, member: &str, sites: [usize; 3], mut regions: Vec<Span>,
) -> bool {
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let word = re(&format!(r"\b{object}\b"));
    let other_record_write = re_m(&format!(
        r"^[ \t]*({object})\.{member} = \(\({IDENT} (?:>> 8|& 0xFF)\) \* 0x10\);\r?$"
    ));
    let other_record_read = re_m(&format!(
        r"^[ \t]*{cursor}->[st] = \(s16\) ({object})\.{member};\r?$"
    ));
    let mut used = BTreeSet::new();
    let mut covered = BTreeSet::from(sites);
    for &sibling in arms
        .iter()
        .filter(|&&scope| scope != arm && scope.2 == arm.2)
    {
        let writes = finditer(&other_record_write, clean, sibling.0, sibling.1);
        let reads = finditer(&other_record_read, clean, sibling.0, sibling.1);
        if let ([write], [read]) = (writes.as_slice(), reads.as_slice()) {
            let (write, read) = (span(write, 1).0, span(read, 1).0);
            if write < read {
                if let Some(region) = initialized_region(clean, sibling, write, read) {
                    covered.extend([write, read]);
                    used.insert(sibling);
                    regions.push(region);
                }
            }
        }
    }
    finditer(&word, clean, start, end).iter()
        .all(|hit| covered.contains(&span(hit, 0).0))
        && jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions)
}

// Two consecutive packed coordinates can use three captured halfwords
// with different storage. Rotate their complete private lifetimes.
fn rotate_native_texture_triplet(
    source: &[char],
    function: &View,
    context: &[char],
    arms: &[Scope],
    arm: Scope,
    cursor: &[char],
    vertex_positions: [usize; 4],
    scalar_decls: &BTreeMap<Text, Vec<Option<usize>>>,
    macro_mentions: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let body = function.body();
    let capture = re_m(&format!(
        concat!(
            r"^[ \t]*(({id})\.({id})) = \(\(({id}) & 0xFF\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(\6 & 0xFF\) \* 0x10\);\r?$",
        ),
        id = IDENT
    ));
    let Some(switch_ranges) = super::pattern_repairs::close(clean, arm.2, '{', '}')
        .and_then(|end| super::paired_case_shade_lifetimes::arms(clean, arm.2, end))
    else {
        return vec![];
    };
    let cursor = spelling(cursor);
    let [_, second, third, fourth] = vertex_positions;
    let mut result = Vec::new();
    for hit in finditer(&capture, clean, arm.0, vertex_positions[0]) {
        let owners = [2, 5, 7].map(|n| group(clean, &hit, n));
        let fields = [1, 5, 7].map(|n| group(clean, &hit, n));
        let labels = fields.map(spelling);
        let words = owners.map(|name| re(&format!(r"\b{}\b", spelling(name))));
        let inputs = [4, 6].map(|n| group(clean, &hit, n));
        if owners.iter().copied().collect::<BTreeSet<_>>().len() != 3
            || inputs.iter().any(|input| {
                !scalar_decls
                    .get(*input)
                    .is_some_and(|decl| group(clean, decl, 2) == cs("u16"))
                    || super::loaded_byte_repairs::declarators(body, input).len() != 1
                    || macro_mentions(input)
                    || owners.contains(input)
            })
            || owners.iter().zip(&words).any(|(role, word)| {
                address_taken(body, role)
                    || macro_mentions(role)
                    || macro_argument_mentions(context, body, word)
            })
        {
            continue;
        }
        let object = spelling(owners[0]);
        let member = spelling(group(clean, &hit, 3));
        let Some(object_at) = native_texture_record_declaration(function, &object, &member, owners[0]) else {
            continue;
        };

        let stores = [
            re_m(&format!(
                r"^[ \t]*{cursor}->t = \(s16\) ({});\r?$",
                spelling(&super::escape(fields[0]))
            )),
            re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = \(s16\) ({});\r?$",
                labels[1]
            )),
            re_m(&format!(
                r"^[ \t]*{cursor}->t = \(s16\) ({});\r?$",
                labels[2]
            )),
        ];
        let mut reads = Vec::new();
        let mut regions = Vec::new();
        let writes = [1, 5, 7].map(|n| span(&hit, n));
        let slots = [(second, third), (third, fourth), (third, fourth)];
        for i in 0..3 {
            let sites = finditer(&stores[i], clean, slots[i].0, slots[i].1);
            let [store] = sites.as_slice() else { break };
            let read = span(store, 1);
            let Some(region) = initialized_region(clean, arm, writes[i].0, read.0) else {
                break;
            };
            if !finditer(&words[i], clean, arm.0, arm.1)
                .iter()
                .map(|hit| span(hit, 0).0)
                .eq([writes[i].0, read.0])
            {
                break;
            }
            reads.push(read);
            regions.push(region);
        }
        if reads.len() != 3
            || reads[1].0 >= reads[2].0
            || !owners[1..].iter().zip(&words[1..]).all(|(role, word)| {
                let Some(decl) = scalar_decls.get(*role) else {
                    return false;
                };
                let name = spelling(role);
                let declaration = re(&format!(
                    r"\b{IDENT}(?:[ \t]+|\s*\*+\s*){name}\b[ \t]*(?=[,;=)\[])"
                ));
                group(clean, decl, 2) == cs("u16")
                    && super::loaded_byte_repairs::declarators(body, role).len() == 1
                    && super::narrow_projected_base_shade::independent_arms(
                        function,
                        &switch_ranges,
                        role,
                        span(decl, 3).0,
                        word,
                        &declaration,
                    )
            })
        {
            continue;
        }
        if !record_uses_stay_in_native_arms(
            function, arms, arm, &cursor, &object, &member,
            [object_at, writes[0].0, reads[0].0], regions,
        ) {
            continue;
        }
        let mut edits = Vec::with_capacity(6);
        for (i, role) in [fields[1], fields[2], fields[0]].into_iter().enumerate() {
            edits.push((writes[i].0, writes[i].1, role.to_vec()));
            edits.push((reads[i].0, reads[i].1, role.to_vec()));
        }
        result.push((cs(ROTATE_NATIVE_TEXTURE_TRIPLET), edit(source, &edits)));
    }
    result
}

// Preserve the independently captured first S and third T while
// exchanging the storage used by their complete capture/store pairs.
fn exchange_native_first_s_and_third_t(
    source: &[char], function: &View, context: &[char], arms: &[Scope],
    arm: Scope, cursor: &[char], vertices: [usize; 4],
    locals: &BTreeMap<Text, Vec<Option<usize>>>, macro_mentions: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &function.clean;
    let body = function.body();
    let cursor = spelling(cursor);
    let capture_s = re_m(&format!(
        r"^[ \t]*(({IDENT})\.({IDENT})) = \(\({IDENT} >> 8\) \* 0x10\);\r?$"
    ));
    let capture_t = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\({IDENT} & 0xFF\) \* 0x10\);\r?$"
    ));
    let store_t = re_m(&format!(r"^[ \t]*{cursor}->t = \(s16\) ({IDENT});\r?$"));
    let Some(switch_ranges) = super::pattern_repairs::close(clean, arm.2, '{', '}')
        .and_then(|end| super::paired_case_shade_lifetimes::arms(clean, arm.2, end))
    else {
        return vec![];
    };
    let captures_t = finditer(&capture_t, clean, arm.0, vertices[0]);
    let mut result = Vec::new();
    for first in finditer(&capture_s, clean, arm.0, vertices[0]).into_iter().take(8) {
        let record = group(clean, &first, 2);
        let member = spelling(group(clean, &first, 3));
        let object = spelling(record);
        let record_word = re(&format!(r"\b{object}\b"));
        let Some(object_at) = native_texture_record_declaration(function, &object, &member, record) else {
            continue;
        };
        if address_taken(body, record) || macro_mentions(record) || macro_mentions(&cs(&member))
            || macro_argument_mentions(context, body, &record_word)
        {
            continue;
        }
        let store_s = re_m(&format!(
            r"^[ \t]*{cursor}->s = \(s16\) ({object}\.{member});\r?$"
        ));
        let stores_s = finditer(&store_s, clean, vertices[0], vertices[1]);
        let [s_store] = stores_s.as_slice() else { continue };
        let s_write = span(&first, 1);
        let s_read = span(s_store, 1);
        let Some(s_region) = initialized_region(clean, arm, s_write.0, s_read.0) else {
            continue;
        };
        for t_store in finditer(&store_t, clean, vertices[2], vertices[3]) {
            let role = group(clean, &t_store, 1);
            let Some(decl) = locals.get(role) else { continue };
            let role_name = spelling(role);
            let word = re(&format!(r"\b{role_name}\b"));
            let decl_name = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*){role_name}\b[ \t]*(?=[,;=)\[])"
            ));
            if role == record
                || group(clean, decl, 2) != cs("u16")
                || super::loaded_byte_repairs::declarators(body, role).len() != 1
                || address_taken(body, role)
                || macro_mentions(role)
                || macro_argument_mentions(context, body, &word)
                || !super::narrow_projected_base_shade::independent_arms(
                    function, &switch_ranges, role, span(decl, 3).0, &word, &decl_name,
                )
            {
                continue;
            }
            let mut candidates = captures_t.iter().filter(|hit| group(clean, hit, 1) == role);
            let (Some(capture), None) = (candidates.next(), candidates.next()) else { continue };
            let t_write = span(capture, 1);
            let t_read = span(&t_store, 1);
            let Some(t_region) = initialized_region(clean, arm, t_write.0, t_read.0) else {
                continue;
            };
            if !finditer(&word, clean, arm.0, arm.1).iter()
                .map(|hit| span(hit, 0).0).eq([t_write.0, t_read.0])
                || !record_uses_stay_in_native_arms(
                    function, arms, arm, &cursor, &object, &member,
                    [object_at, s_write.0, s_read.0], vec![s_region, t_region],
                )
            {
                continue;
            }
            let field = group(clean, &first, 1);
            result.push((cs(EXCHANGE_FIRST_S_THIRD_T), edit(source, &[
                (s_write.0, s_write.1, role.to_vec()),
                (s_read.0, s_read.1, role.to_vec()),
                (t_write.0, t_write.1, field.to_vec()),
                (t_read.0, t_read.1, field.to_vec()),
            ])));
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->x;") || !contains(source, " * 0x10") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let Some(mut arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, start, end));
    let context = [header, &['\n'], &clean[..start]].concat();
    if contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|u16|s16|s32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let definitions = re_m(&format!(r"^([ \t]*)(s16|u16|s32) ({IDENT});(\r?\n)"));
    let locals: BTreeMap<_, _> = finditer(&definitions, clean, start, end)
        .into_iter()
        .filter(|hit| {
            enclosing_block(clean, span(hit, 3).0 as isize, start as isize) == Some(start as isize)
        })
        .map(|hit| (group(clean, &hit, 3).to_vec(), hit))
        .collect();

    let vertex = re_m(&format!(
        r"^[ \t]*\*\(s16 \*\)({IDENT}) = \(u16\) \(u16\) ({IDENT})->x;\r?$"
    ));
    let assign = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = (?:M2C_FIELD\({id}, u8 \*, ([0-7])\) \* 0x10",
            r"|\(\(({id}) (>> 8|& 0xFF)\) \* 0x10\));\r?$"
        ),
        id = IDENT,
    ));
    let default_macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:u8|u16|s16|s32)\b");
    if default_macros.search(&context, 0).is_some() {
        return vec![];
    }
    let field_macro = re_m(
        r"^#define M2C_FIELD\(expr, type_ptr, offset\) \(\*\(type_ptr\)\(\(s8 \*\)\(expr\) \+ \(offset\)\)\)\r?$",
    );
    let projected_is_bounded = field_macro.find_all(&context).len() == 1
        && re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b")
            .find_all(&context)
            .len()
            == 1;
    let macro_mentions = |id: &[char]| {
        re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{}\b",
            spelling(id)
        ))
        .search(&context, 0)
        .is_some()
    };
    let copy = re_m(&format!(r"^[ \t]*({IDENT}) = ({IDENT});\r?$"));
    let native_capture = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = (?:\(\(({id}) & 0xFF\) \* 0x10\)",
            r"|\(({id}) >> 8\) \* 0x10);\r?$"
        ),
        id = IDENT,
    ));
    let arch = cs("mips");
    let control_macro = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*")
        .find_all(&context)
        .iter()
        .any(|definition| {
            re(r"\b(?:goto|case|default|break|continue|setjmp|longjmp|asm|__asm__?)\b")
                .search(group(&context, definition, 0), 0).is_some()
        });
    let native_cursors = if !control_macro && !re_m(r"^[ \t]*#|\btypedef\b")
        .search(function.body(), 0).is_some()
        && !re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        && [("s16", (16, true)), ("u16", (16, false))].iter().all(|(ty, layout)| {
            super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
        })
    {
        super::vertex_texture_scalar_stores::texture_cursors(source, clean, header, start, end)
    } else {
        Vec::new()
    };
    let mut native_tail_edits = Vec::new();
    let mut native_triplets = Vec::new();
    let mut first_native_t = BTreeMap::<Text, Vec<Transfer>>::new();
    let mut first_native_s = BTreeMap::<Text, Vec<(Transfer, bool)>>::new();
    let mut transfers: [Vec<Transfer>; 4] = std::array::from_fn(|_| Vec::new());
    for &arm in &arms {
        let vertices = finditer(&vertex, clean, arm.0, arm.1);
        if vertices.is_empty() {
            continue;
        }
        let definitions = finditer(&assign, clean, arm.0, arm.1);
        let copies = finditer(&copy, clean, arm.0, arm.1);
        let mut vertices_seen = Vec::new();
        let mut tail: [Vec<Transfer>; 2] = Default::default();
        let native_quad = clean[arm.0] == '{'
            && vertices.len() == 4
            && vertices.iter().map(|site| group(clean, site, 2)).collect::<BTreeSet<_>>().len() == 4
            && native_cursors.iter().any(|cursor| {
                let cursor = cs(cursor);
                vertices.iter().all(|site| group(clean, site, 1) == cursor)
            });
        if native_quad {
            let positions = std::array::from_fn(|i| span(&vertices[i], 0).0);
            native_triplets.extend(rotate_native_texture_triplet(
                source, &function, &context, &arms, arm, group(clean, &vertices[0], 1), positions, &locals,
                &macro_mentions,
            ));
            native_triplets.extend(exchange_native_first_s_and_third_t(
                source, &function, &context, &arms, arm, group(clean, &vertices[0], 1), positions, &locals,
                &macro_mentions,
            ));
        }
        let native_inputs = if native_quad {
            finditer(&native_capture, clean, arm.0, arm.1)
        } else {
            Vec::new()
        };
        for (index, write_x) in vertices.iter().enumerate() {
            let cursor = spelling(group(clean, write_x, 1));
            let coordinate_source = group(clean, write_x, 2);
            let vertex_number = match vertices_seen
                .iter()
                .position(|site| *site == coordinate_source)
            {
                Some(position) => position,
                None => {
                    vertices_seen.push(coordinate_source);
                    vertices_seen.len() - 1
                }
            };
            if vertex_number > 2 && !native_quad {
                continue;
            }
            let from = span(write_x, 0).1;
            let next = vertices.get(index + 1).map_or(arm.1, |hit| span(hit, 0).0);
            let advance = re_m(&format!(r"^[ \t]*{cursor}\+\+;"));
            let Some(advance) = finditer(&advance, clean, from, next).into_iter().next() else {
                continue;
            };
            let limit = span(&advance, 0).0;
            let coordinate = re_m(&format!(
                concat!(
                    r"^[ \t]*(?:{cursor}->([st])|\*\(s16 \*\)\(\(u8 \*\){cursor} \+ (8|10)\)) = ",
                    r"(?:\(s16\)[ \t]*)?(?:({id})\(({id})\)|({id}));\r?$"
                ),
                cursor = cursor,
                id = IDENT,
            ));
            for read in finditer(&coordinate, clean, from, limit) {
                let component = if (read[2].is_some() && group(clean, &read, 1) == cs("s"))
                    || (read[4].is_some() && group(clean, &read, 2) == cs("8"))
                {
                    0
                } else {
                    1
                };
                let has_helper = read[6].is_some();
                let tail_half = match (vertex_number, component, has_helper) {
                    (2, 1, false) if native_quad => Some(0),
                    (3, 0, false) if native_quad => Some(1),
                    _ => None,
                };
                if let Some(half) = tail_half {
                    let reads = span(&read, 5);
                    let role = &clean[reads.0..reads.1];
                    for capture in &native_inputs {
                        let writes = span(capture, 1);
                        if capture[(2 + half) * 2].is_none() {
                            continue;
                        }
                        let raw = group(clean, capture, 2 + half);
                        if writes.0 >= reads.0 || role != group(clean, capture, 1)
                            || raw.is_empty() || raw == role || macro_mentions(raw)
                            || !locals.get(raw).is_some_and(|decl| {
                                group(clean, decl, 2) == cs("u16")
                                    && super::loaded_byte_repairs::declarators(function.body(), raw).len() == 1
                            })
                        {
                            continue;
                        }
                        if let Some(region) = initialized_region(clean, arm, writes.0, reads.0) {
                            tail[half].push(Transfer { role: role.to_vec(), arm, writes, reads, region });
                        }
                    }
                }
                if vertex_number > 2 {
                    continue;
                }
                if vertex_number == 0 && has_helper {
                    continue;
                }
                if has_helper && macro_mentions(group(clean, &read, 3)) {
                    continue;
                }
                let mut reads = span(&read, if has_helper { 4 } else { 5 });
                let mut role = &clean[reads.0..reads.1];
                if !locals.contains_key(role) {
                    let Some(copy) = copies
                        .iter()
                        .rev()
                        .find(|hit| span(hit, 1).0 < reads.0 && group(clean, hit, 1) == role)
                    else {
                        continue;
                    };
                    let alias_at = span(copy, 1).0;
                    let alias = re(&format!(r"\b{}\b", spelling(role)));
                    let references = finditer(&alias, clean, alias_at, reads.1);
                    if references.len() != 2
                        || initialized_region(clean, arm, alias_at, reads.0).is_none()
                    {
                        continue;
                    }
                    reads = span(copy, 2);
                    role = &clean[reads.0..reads.1];
                }
                if !locals.contains_key(role) || macro_mentions(role) {
                    continue;
                }
                let Some(capture) = definitions
                    .iter()
                    .rev()
                    .find(|hit| span(hit, 1).0 < reads.0 && group(clean, hit, 1) == role)
                else {
                    continue;
                };
                let writes = span(capture, 1);
                if capture[4].is_none() {
                    let native = group(clean, capture, 3);
                    let operation = group(clean, capture, 4);
                    if (component == 0) != (operation == cs(">> 8"))
                        || (component == 0
                            && !locals
                                .get(native)
                                .is_some_and(|decl| group(clean, decl, 2) == cs("u16")))
                        || macro_mentions(native)
                    {
                        continue;
                    }
                } else if !projected_is_bounded
                    || group(clean, capture, 2)[0].to_digit(10)
                        != Some((vertex_number * 2 + component) as u32)
                {
                    continue;
                }
                let Some(region) = initialized_region(clean, arm, writes.0, reads.0) else {
                    continue;
                };
                let transfer = Transfer {
                    role: role.to_vec(),
                    arm,
                    writes,
                    reads,
                    region,
                };
                if vertex_number == 0 {
                    if capture[4].is_none() {
                        if component == 0 {
                            let quad = clean[arm.0] == '{' && vertices.len() == 4
                                && vertices.iter().map(|site| group(clean, site, 2)).collect::<BTreeSet<_>>().len() == 4;
                            first_native_s.entry(transfer.role.clone()).or_default().push((transfer, quad));
                        } else {
                            first_native_t.entry(transfer.role.clone()).or_default().push(transfer);
                        }
                    }
                } else {
                    transfers[(vertex_number - 1) * 2 + component].push(transfer);
                }
            }
        }
        if let ([third_t], [fourth_s]) = (tail[0].as_slice(), tail[1].as_slice()) {
            let pair = [third_t, fourth_s];
            let switch_ranges = super::pattern_repairs::close(clean, arm.2, '{', '}')
                .and_then(|stop| super::paired_case_shade_lifetimes::arms(clean, arm.2, stop));
            if third_t.role != fourth_s.role
                && third_t.writes.0 < fourth_s.writes.0
                && third_t.reads.0 < fourth_s.reads.0
                && third_t.region.1 == fourth_s.region.1
                && jumps_stay_in_arm(clean, start, end, &arms, &BTreeSet::new(), arm,
                    &[third_t.region, fourth_s.region])
                && switch_ranges.is_some_and(|ranges| pair.into_iter().all(|site| {
                    let role = &site.role;
                    let name = spelling(role);
                    let Some(declaration) = locals.get(role) else {
                        return false;
                    };
                    let word = re(&format!(r"\b{name}\b"));
                    let declaration_pattern = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
                    ));
                    matches!(spelling(group(clean, declaration, 2)).as_str(), "s16" | "u16")
                        && !macro_mentions(role)
                        && !address_taken(function.body(), role)
                        && super::loaded_byte_repairs::declarators(function.body(), role).len() == 1
                        && finditer(&word, clean, arm.0, arm.1).iter()
                            .map(|hit| span(hit, 0)).eq([site.writes, site.reads])
                        && super::narrow_projected_base_shade::independent_arms(
                            &function, &ranges, role, span(declaration, 3).0, &word, &declaration_pattern,
                        )
                }))
            {
                // Both captures are bounded by 4080. Exchange only the two definitions
                // and their paired consumers, preserving the original stores and reads.
                native_tail_edits.push([
                    (third_t.writes.0, third_t.writes.1, fourth_s.role.clone()),
                    (third_t.reads.0, third_t.reads.1, fourth_s.role.clone()),
                    (fourth_s.writes.0, fourth_s.writes.1, third_t.role.clone()),
                    (fourth_s.reads.0, fourth_s.reads.1, third_t.role.clone()),
                ]);
            }
        }
    }

    let slot_names = [
        "secondVertexS",
        "secondVertexT",
        "thirdVertexS",
        "thirdVertexT",
    ];
    let mut eligible = Vec::new();
    for (new_name, input_sites) in slot_names.into_iter().zip(transfers.iter()) {
        let mut frequency = BTreeMap::new();
        for site in input_sites {
            *frequency.entry(site.role.clone()).or_insert(0usize) += 1;
        }
        let mut common: Vec<_> = frequency.iter().collect();
        common.sort_by_key(|(name, count)| (std::cmp::Reverse(**count), *name));
        let repeated = common
            .iter()
            .filter(|(_, count)| **count >= 3)
            .count()
            .max(2);
        let trial_sizes: BTreeSet<_> = [2, repeated].into_iter().collect();
        let mut slot_edits = Vec::new();
        for width in trial_sizes {
            let selected: BTreeSet<_> = common.iter().take(width).map(|(name, _)| *name).collect();
            let mut sites: Vec<_> = input_sites
                .iter()
                .filter(|site| selected.contains(&site.role))
                .collect();
            sites.sort_by_key(|site| site.writes.0);
            let roles: BTreeSet<&[char]> = sites.iter().map(|site| site.role.as_slice()).collect();
            let arms_used: BTreeSet<_> = sites.iter().map(|site| site.arm).collect();
            if roles.len() < 2
                || arms_used
                    .iter()
                    .map(|arm| arm.2)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != 1
                || re(&format!(r"\b{new_name}\b")).search(clean, 0).is_some()
                || re(&format!(r"\b{new_name}\b")).search(header, 0).is_some()
                || sites
                    .windows(2)
                    .any(|pair| pair[0].reads.1 > pair[1].writes.0)
            {
                continue;
            }
            let mut changes: Vec<Edit> = Vec::new();
            let mut anchor = None;
            let mut safe = true;
            for role in roles {
                let declaration = &locals[role];
                let declaration_span = span(declaration, 0);
                let uses: Vec<_> = sites.iter().filter(|site| site.role == role).collect();
                let chosen: BTreeSet<_> = uses
                    .iter()
                    .flat_map(|site| [site.writes, site.reads])
                    .collect();
                let touched: BTreeSet<_> = uses.iter().map(|site| site.arm).collect();
                let name = spelling(role);
                let token = re(&format!(r"\b{name}\b"));
                let mentions = finditer(&token, clean, start, end);
                if super::loaded_byte_repairs::declarators(function.body(), role).len() != 1
                    || address_taken(function.body(), role)
                    || mentions.iter().any(|hit| {
                        let at = span(hit, 0);
                        !chosen.contains(&at)
                            && arm_at(&arms, at.0).is_some_and(|arm| touched.contains(&arm))
                    })
                {
                    safe = false;
                    break;
                }
                if mentions.len() == chosen.len() + 1 {
                    changes.push((declaration_span.0, declaration_span.1, vec![]));
                }
                for (a, b) in chosen {
                    changes.push((a, b, cs(new_name)));
                }
                if anchor.as_ref().is_none_or(|previous: &Vec<Option<usize>>| {
                    span(previous, 0).1 < declaration_span.1
                }) {
                    anchor = Some(declaration.clone());
                }
            }
            let Some(anchor) = anchor.filter(|_| safe) else {
                continue;
            };
            let regions: Vec<_> = sites.iter().map(|site| site.region).collect();
            if !jumps_stay_in_arm(clean, start, end, &arms, &arms_used, sites[0].arm, &regions) {
                continue;
            }
            let at = span(&anchor, 0).1;
            let declaration = [
                group(clean, &anchor, 1),
                &cs(&format!("s16 {new_name};")),
                group(clean, &anchor, 4),
            ]
            .concat();
            changes.push((at, at, declaration));
            slot_edits.push(changes);
        }
        if !slot_edits.is_empty() {
            eligible.push(slot_edits);
        }
    }

    let mut children = Vec::new();
    let mut combinations = vec![Vec::new()];
    if eligible.len() > 1 {
        for slot in &eligible {
            combinations = combinations
                .into_iter()
                .flat_map(|prior| {
                    slot.iter()
                        .map(move |edits| [prior.as_slice(), edits].concat())
                })
                .collect();
        }
        for edits in combinations {
            let positions: Vec<_> = edits.iter().filter(|(a, b, _)| a != b).collect();
            let distinct: BTreeSet<_> = positions.iter().map(|(a, b, _)| (a, b)).collect();
            if distinct.len() == positions.len() {
                children.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    children.extend(
        eligible
            .iter()
            .flatten()
            .map(|edits| (cs(FAMILY), edit(source, edits))),
    );
    let new = "sharedFirstNativeT";
    let name_taken = re(&format!(r"\b{new}\b"));
    let arch = cs("mips");
    if !contains(&context, "__LINE__")
        && !contains(&context, "__COUNTER__")
        && !name_taken.search(clean, 0).is_some()
        && !name_taken.search(header, 0).is_some()
        && re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_none()
        && !re_m(r"^[ \t]*#|\btypedef\b").search(function.body(), 0).is_some()
        && [("s16", (16, true)), ("u16", (16, false))].iter().all(|(ty, layout)| {
            super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
        })
    {
        for (role, sites) in first_native_t.iter_mut().take(8) {
            let declaration = &locals[role];
            if sites.len() < 3 || group(clean, declaration, 2) != cs("s16")
                || address_taken(function.body(), role)
                || super::loaded_byte_repairs::declarators(function.body(), role).len() != 1
                || super::loaded_byte_repairs::complex_declarator(function.body(), role)
            {
                continue;
            }
            let regions: Vec<_> = sites.iter().map(|site| site.region).collect();
            let arm_set: BTreeSet<_> = sites.iter().map(|site| site.arm).collect();
            let mentions: BTreeSet<_> = finditer(&re(&format!(r"\b{}\b", spelling(role))), clean, start, end)
                .iter().map(|hit| span(hit, 0)).collect();
            let bound: BTreeSet<_> = sites.iter().flat_map(|site| [site.writes, site.reads])
                .chain([span(declaration, 3)]).collect();
            if mentions != bound || arm_set.len() != sites.len()
                || arm_set.iter().any(|arm| arm.2 != sites[0].arm.2)
                || !jumps_stay_in_arm(clean, start, end, &arms, &arm_set, sites[0].arm, &regions)
            {
                continue;
            }
            sites.sort_by_key(|site| site.writes.0);
            let at = span(declaration, 0).1;
            let line = [group(clean, declaration, 1), &cs(&format!("u16 {new};")), group(clean, declaration, 4)].concat();
            // The low byte scales to at most 4080. Both halfword types
            // carry the same promoted value to the two texture stores.
            for pair in sites.windows(2).take(3) {
                let mut changes: Vec<_> = pair.iter()
                    .flat_map(|site| [site.writes, site.reads])
                    .map(|(a, b)| (a, b, cs(new))).collect();
                changes.push((at, at, line.clone()));
                children.push((cs(SPLIT_FIRST_NATIVE_T), edit(source, &changes)));
            }
        }
    }
    let new_s = cs("firstNativeS");
    let safe_macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*")
        .find_all(&context).iter().all(|definition| {
            re(r"\b(?:goto|case|default|switch|setjmp|longjmp|asm|__asm__?)\b")
                .search(group(&context, definition, 0), 0).is_none()
        });
    if safe_macros
        && !contains(&context, "__LINE__")
        && !contains(&context, "__COUNTER__")
        && !contains(clean, "firstNativeS")
        && !contains(header, "firstNativeS")
        && re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_none()
        && !re(r"\b(?:typedef|longjmp)\b").search(function.body(), 0).is_some()
        && [("s16", (16, true)), ("u16", (16, false))].iter().all(|(ty, layout)| {
            super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) == Some(*layout)
        })
    {
        for (role, sites) in first_native_s.into_iter().take(8) {
            let declaration = &locals[&role];
            if group(clean, declaration, 2) != cs("s16")
                || address_taken(function.body(), &role)
                || super::loaded_byte_repairs::declarators(function.body(), &role).len() != 1
                || super::loaded_byte_repairs::complex_declarator(function.body(), &role)
            {
                continue;
            }
            let quad_sites: Vec<_> = sites.iter().filter_map(|(site, quad)| quad.then_some(site)).collect();
            let quad_arms: BTreeSet<_> = quad_sites.iter().map(|site| site.arm).collect();
            if quad_sites.len() < 3 || quad_arms.len() != quad_sites.len()
                || quad_arms.iter().any(|arm| arm.2 != quad_sites[0].arm.2)
            {
                continue;
            }
            let arm_set: BTreeSet<_> = sites.iter().map(|(site, _)| site.arm).collect();
            let bound: BTreeSet<_> = sites.iter().flat_map(|(site, _)| [site.writes, site.reads])
                .chain([span(declaration, 3)]).collect();
            let mentions: BTreeSet<_> = finditer(
                &re(&format!(r"\b{}\b", spelling(&role))), clean, start, end,
            ).iter().map(|hit| span(hit, 0)).collect();
            let regions: Vec<_> = sites.iter().map(|(site, _)| site.region).collect();
            if mentions != bound || arm_set.len() != sites.len()
                || arm_set.iter().any(|arm| arm.2 != quad_sites[0].arm.2)
                || !jumps_stay_in_arm(clean, start, end, &arms, &arm_set, quad_sites[0].arm, &regions)
            {
                continue;
            }
            let mut changes = Vec::new();
            for site in quad_sites {
                let Some(newline) = re(r"^[ \t]*(\r?\n)").match_at(&clean[site.arm.0+1..site.arm.1], 0) else {
                    break;
                };
                let at = site.arm.0 + 1 + span(&newline, 0).1;
                let eol = if clean[at-2] == '\r' { "\r\n" } else { "\n" };
                let indent: Vec<_> = clean[at..site.arm.1].iter().copied().take_while(|c| matches!(c, ' ' | '\t')).collect();
                changes.push((at, at, [&indent[..], &cs(&format!("s16 firstNativeS;{eol}"))].concat()));
                changes.extend([site.writes, site.reads].into_iter().map(|(a,b)| (a,b,new_s.clone())));
            }
            if changes.len() == quad_arms.len() * 3 {
                children.push((cs(SCOPE_FIRST_NATIVE_S), edit(source, &changes)));
            }
        }
    }
    children.extend(native_triplets.into_iter().take(6));
    children.extend(native_tail_edits.into_iter().take(6)
        .map(|edits| (cs(EXCHANGE_NATIVE_TAIL_UV), edit(source, &edits))));
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_bounded_vertex_texture_locals.variants" {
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

    const EXAMPLE: &str = "\
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(s32 mode) {
    u16 packed;
    s16 nativeS;
    s16 nativeT;
    s16 projectedS;
    s32 projectedT;
    switch (mode) {
    case 0:
    {
        packed = *source;
        *(s16 *)out = (u16) (u16) first->x;
        out++;
        nativeS = ((packed >> 8) * 0x10);
        nativeT = ((packed & 0xFF) * 0x10);
        *(s16 *)out = (u16) (u16) next->x;
        out->s = (s16) nativeS;
        out->t = (s16) nativeT;
        out++;
    }
    break;
    case 1:
        *(s16 *)out = (u16) (u16) first->x;
        out++;
        if (visible) {
            s16 alias;
            projectedS = M2C_FIELD(coords, u8 *, 2) * 0x10;
            projectedT = M2C_FIELD(coords, u8 *, 3) * 0x10;
            *(s16 *)out = (u16) (u16) next->x;
            alias = projectedS;
            out->s = narrow(alias);
            out->t = projectedT;
            out++;
        }
        break;
    case 2:
        break;
    }
}
";

    fn propose(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .map(|(_, child)| child.iter().collect())
            .collect()
    }

    const TAIL_HEADER: &str = r#"typedef short s16;
typedef unsigned short u16;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;
    const TAIL: &str = r#"void draw(s32 mode) {
s16 third_t;
u16 fourth_s;
u16 third;
u16 fourth;
switch (mode) {
case 2:
case 6:
{
third = source[2];
third_t = ((third & 0xFF) * 0x10);
fourth = source[3];
fourth_s = (fourth >> 8) * 0x10;
*(s16 *)out = (u16) (u16) first->x;
out++;
*(s16 *)out = (u16) (u16) second->x;
out++;
*(s16 *)out = (u16) (u16) next->x;
out->t = (s16) third_t;
out++;
*(s16 *)out = (u16) (u16) last->x;
out->s = (s16) fourth_s;
out++;
}
break;
}
}
"#;

    #[test]
    fn rotates_the_second_t_and_the_following_native_pair() {
        let source = concat!(
            "void draw(s32 mode) {\n",
            "struct { u16 value; } captured;\nu16 high;\nu16 low;\nu16 second;\nu16 third;\n",
            "switch (mode) {\ncase 1:\n{\n",
            "second = source[1];\nthird = source[2];\n",
            "captured.value = ((second & 0xFF) * 0x10);\n",
            "high = ((third >> 8) * 0x10);\nlow = ((third & 0xFF) * 0x10);\n",
            "*(s16 *)out = (u16) (u16) first->x;\nout++;\n",
            "*(s16 *)out = (u16) (u16) next->x;\nout->t = (s16) captured.value;\nout++;\n",
            "*(s16 *)out = (u16) (u16) following->x;\n",
            "*(s16 *)((u8 *)out + 8) = (s16) high;\nout->t = (s16) low;\nout++;\n",
            "*(s16 *)out = (u16) (u16) last->x;\nout++;\n}\nbreak;\n",
            "case 2:\n{\ncaptured.value = ((second >> 8) * 0x10);\n",
            "out->s = (s16) captured.value;\n}\nbreak;\n}\n}\n",
        );
        let expected = source
            .replace("captured.value = ((second &", "high = ((second &")
            .replace("high = ((third >>", "low = ((third >>")
            .replace("low = ((third &", "captured.value = ((third &")
            .replace("out->t = (s16) captured.value;", "out->t = (s16) high;")
            .replace("out + 8) = (s16) high;", "out + 8) = (s16) low;")
            .replace("out->t = (s16) low;", "out->t = (s16) captured.value;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &cs(TAIL_HEADER))
            .into_iter().filter_map(|(family, child)| {
                (family == cs(ROTATE_NATIVE_TEXTURE_TRIPLET)).then_some(child)
            }).collect::<Vec<_>>();
        assert_eq!(propose(source), [cs(&expected)]);
        for (before, after) in [
            ("third = source[2];", "third = source[2];\nescape(&captured);"),
            ("u16 third;", "s16 third;"),
            ("out->t = (s16) low;", "observe(high);\nout->t = (s16) low;"),
            ("captured.value = ((second >> 8) * 0x10);", "observe(captured.value);"),
            ("out->t = (s16) low;", "arrived:\nout->t = (s16) low;"),
        ] {
            let rejected = source.replace(before, after);
            let rejected = if after.starts_with("arrived:") {
                rejected.replace("second = source[1];", "goto arrived;\nsecond = source[1];")
            } else {
                rejected
            };
            assert!(propose(&rejected).is_empty(), "{after}");
        }
    }

    #[test]
    fn exchanges_private_first_s_and_third_t_in_the_same_native_quad() {
        let source = concat!(
            "void draw(s32 mode) {\nstruct { u16 value; } captured;\nu16 low;\nu16 firstWord;\n",
            "switch (mode) {\ncase 1:\n{\nu16 thirdWord;\n",
            "firstWord = source[1];\nthirdWord = source[2];\n",
            "captured.value = ((firstWord >> 8) * 0x10);\n",
            "shade = 16;\nlow = ((thirdWord & 0xFF) * 0x10);\n",
            "*(s16 *)out = (u16) (u16) first->x;\nout->s = (s16) captured.value;\nout++;\n",
            "*(s16 *)out = (u16) (u16) second->x;\nout++;\n",
            "*(s16 *)out = (u16) (u16) third->x;\nout->t = (s16) low;\nout++;\n",
            "*(s16 *)out = (u16) (u16) fourth->x;\nout++;\n}\nbreak;\n",
            "case 2:\n{\ncaptured.value = ((firstWord & 0xFF) * 0x10);\n",
            "out->t = (s16) captured.value;\n}\nbreak;\n}\n}\n",
        );
        let expected = source.replace("captured.value = ((firstWord >>", "low = ((firstWord >>")
            .replace("low = ((thirdWord &", "captured.value = ((thirdWord &")
            .replace("out->s = (s16) captured.value;", "out->s = (s16) low;")
            .replace("out->t = (s16) low;", "out->t = (s16) captured.value;");
        let propose = |input: &str, header: &str| variants(&cs(input), &cs("draw"), &cs(header))
            .into_iter().filter_map(|(family, child)| {
                (family == cs(EXCHANGE_FIRST_S_THIRD_T)).then_some(child)
            }).collect::<Vec<_>>();
        assert_eq!(propose(source, TAIL_HEADER), [cs(&expected)]);
        for changed in [
            source.replace("shade = 16;", "shade = low;"),
            source.replace("shade = 16;", "observe(&captured);"),
            source.replace("u16 low;", "s16 low;"),
            source.replace("case 2:\n{", "case 2:\n{\nobserve(low);"),
            source.replace("shade = 16;", "goto entered;")
                .replace("out->t = (s16) low;", "entered:\nout->t = (s16) low;"),
        ] {
            assert!(propose(&changed, TAIL_HEADER).is_empty(), "{changed}");
        }
        assert!(propose(source, &format!("{TAIL_HEADER}\n#define value field")).is_empty());
    }

    #[test]
    fn exchanges_the_two_bounded_native_quad_tail_coordinates() {
        let expected = TAIL
            .replace("third_t = ((third", "fourth_s = ((third")
            .replace("fourth_s = (fourth", "third_t = (fourth")
            .replace("out->t = (s16) third_t;", "out->t = (s16) fourth_s;")
            .replace("out->s = (s16) fourth_s;", "out->s = (s16) third_t;");
        assert_eq!(
            variants(&cs(TAIL), &cs("draw"), &cs(TAIL_HEADER)),
            [(cs(EXCHANGE_NATIVE_TAIL_UV), cs(&expected))]
        );
        for changed in [
            TAIL.replace("out->t = (s16) third_t;", "observe(&third_t);\nout->t = (s16) third_t;"),
            TAIL.replace("u16 fourth;", "s16 fourth;"),
            TAIL.replace("fourth_s = (fourth >> 8) * 0x10;", "if (ready)\nfourth_s = (fourth >> 8) * 0x10;"),
            TAIL.replace("out->s = (s16) fourth_s;", "label:\nout->s = (s16) fourth_s;")
                .replace("third = source[2];", "goto label;\nthird = source[2];"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &cs(TAIL_HEADER))
                .iter().all(|(family, _)| *family != cs(EXCHANGE_NATIVE_TAIL_UV)));
        }
    }

    #[test]
    fn shares_bounded_texture_coordinates_across_render_paths() {
        let children = propose(EXAMPLE, "");
        let all = &children[0];
        assert!(all.contains("s16 secondVertexS;\n    s16 secondVertexT;"));
        assert!(all.contains("secondVertexS = ((packed >> 8) * 0x10);"));
        assert!(all.contains("alias = secondVertexS;\n            out->s = narrow(alias);"));
        assert!(all.contains("out->t = secondVertexT;"));
        assert!(!all.contains("nativeS") && !all.contains("projectedT"));
    }

    #[test]
    fn keeps_a_role_with_an_extra_use_out_of_the_shared_storage() {
        let extra_use = EXAMPLE.replace(
            "out->s = (s16) nativeS;",
            "observe(nativeS);\n        out->s = (s16) nativeS;",
        );
        let children = propose(&extra_use, "");
        assert!(!children.is_empty());
        assert!(
            children
                .iter()
                .all(|source| source.contains("observe(nativeS)")
                    && !source.contains("secondVertexS"))
        );
    }

    #[test]
    fn checks_field_width_macro_bindings_and_incoming_jumps() {
        let unknown = EXAMPLE.replace("u16 packed;", "s32 packed;");
        assert!(propose(&unknown, "")
            .iter()
            .all(|source| !source.contains("secondVertexS")));
        assert!(propose(EXAMPLE, "#define projectedS other")
            .iter()
            .all(|source| !source.contains("secondVertexS")));
        let jump = EXAMPLE
            .replace(
                "packed = *source;",
                "goto enter;\n        packed = *source;",
            )
            .replace(
                "out->s = narrow(alias);",
                "enter:\n            out->s = narrow(alias);",
            );
        assert!(propose(&jump, "").is_empty());
    }
    #[test]
    fn splits_adjacent_first_texture_t_arms_and_keeps_the_third_carrier() {
        let arm = concat!(
            "        firstT = ((word & 0xFF) * 0x10);\n",
            "        *(s16 *)out = (u16) (u16) first->x;\n",
            "        out->t = (s16) firstT;\n        out++;\n",
        );
        let source = format!(
            "void draw(s32 mode) {{\n    u16 word;\n    s16 firstT;\n    switch (mode) {{\n    case 1:\n    {{\n{arm}    }}\n    break;\n    case 2:\n    {{\n{arm}    }}\n    break;\n    case 3:\n    {{\n{arm}    }}\n    break;\n    }}\n}}\n"
        );
        let header = "typedef signed short s16; typedef unsigned short u16;";
        let proposals = |input: &str| variants(&cs(input), &cs("draw"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(SPLIT_FIRST_NATIVE_T))
            .map(|(_, child)| child.iter().collect::<String>())
            .collect::<Vec<_>>();
        let both = arm.replace("firstT", "sharedFirstNativeT");
        let expected = source.replacen(arm, &both, 2)
            .replace("    s16 firstT;\n", "    s16 firstT;\n    u16 sharedFirstNativeT;\n");
        let children = proposals(&source);
        assert_eq!(children.len(), 2);
        assert_eq!(children[0], expected);
        assert!(proposals(&source.replace("    }\n}\n", "    }\n    observe(firstT);\n}\n")).is_empty());
        assert!(proposals(&source.replace("s16 firstT;", "volatile s16 firstT;")).is_empty());
        assert!(proposals(&source.replacen("out++;", "observe(&firstT); out++;", 1)).is_empty());
    }

    #[test]
    fn scopes_the_first_s_coordinate_in_sibling_quads() {
        let arm = concat!(
            "        firstS = ((word >> 8) * 0x10);\n",
            "        *(s16 *)out = (u16) (u16) first->x;\n",
            "        out->s = (s16) firstS;\n        out++;\n",
            "        *(s16 *)out = (u16) (u16) second->x;\n        out++;\n",
            "        *(s16 *)out = (u16) (u16) third->x;\n        out++;\n",
            "        *(s16 *)out = (u16) (u16) fourth->x;\n        out++;\n",
        );
        let triangle = arm.replace("        *(s16 *)out = (u16) (u16) fourth->x;\n        out++;\n", "");
        let source = format!(
            "void draw(s32 mode) {{\n    u16 word;\n    s16 firstS;\n    switch (mode) {{\n    case 1:\n    {{\n{arm}    }}\n    break;\n    case 2:\n    {{\n{arm}    }}\n    break;\n    case 3:\n    {{\n{arm}    }}\n    break;\n    case 4:\n    {{\n{triangle}    }}\n    break;\n    }}\n}}\n"
        );
        let header = "typedef signed short s16; typedef unsigned short u16;";
        let proposals = |input: &str| variants(&cs(input), &cs("draw"), &cs(header))
            .into_iter().filter(|(family, _)| family == &cs(SCOPE_FIRST_NATIVE_S))
            .map(|(_, child)| child.iter().collect::<String>()).collect::<Vec<_>>();
        let local = format!("        s16 firstNativeS;\n{}", arm.replace("firstS", "firstNativeS"));
        assert_eq!(proposals(&source), vec![source.replace(arm, &local)]);
        for unsafe_source in [
            source.replace("    }\n}\n", "    }\n    observe(firstS);\n}\n"),
            source.replace("s16 firstS;", "volatile s16 firstS;"),
            source.replacen("out++;", "escape(&firstS);\n        out++;", 1),
            source.replacen("firstS = ", "if (mode)\n        firstS = ", 1),
            source.replacen(&format!("    {{\n{arm}    }}\n"), &format!("\n{arm}"), 1),
        ] {
            assert!(proposals(&unsafe_source).is_empty());
        }
    }

}
