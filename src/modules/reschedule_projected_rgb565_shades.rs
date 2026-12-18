//! Match a coupled projection-pointer and RGB565 shade lifetime arrangement.
//! The individual edits can all score worse while their combination fixes register allocation.
use super::case_temporary_repairs::{depth_at, mentions, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, refs, view, Decl, View, IDENT};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::{arms, independent};
use super::pattern_repairs::{close, contains, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use crate::pyre::Regex;

type Text = Vec<char>;
type Span = (usize, usize);
const FAMILY: &str = "reschedule_projected_rgb565_shades";
const RED_GREEN: &str = "reorder_interleaved_rgb565_red_green";
const ADVANCE_RED: &str = "advance_interleaved_rgb565_red";
const GROUP_CHANNELS: &str = "group_interleaved_rgb565_channels";
const GREEN_FIRST: &str = "decode_rgb565_green_before_red";
const RED_FIRST: &str = "decode_rgb565_red_before_green";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, RED_GREEN, ADVANCE_RED, GROUP_CHANNELS, GREEN_FIRST, RED_FIRST],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Pair<'a> {
    red_raw: &'a [char],
    red: &'a [char],
    green_raw: &'a [char],
    green: &'a [char],
    store: Span,
    red_uses: [Span; 2],
    green_store: Span,
    end: usize,
}

fn string(name: &[char]) -> String {
    name.iter().collect()
}

fn absolute(hit: &[Option<usize>], group: usize, base: usize) -> Span {
    let (a, b) = span(hit, group);
    (a + base, b + base)
}

fn pairs<'a>(clean: &'a [char], (start, end): Span, staged: &Regex) -> Vec<Pair<'a>> {
    let body = &clean[start..end];
    staged.find_all(body).into_iter().map(|hit| Pair {
        red_raw: group(body, &hit, 1),
        red: group(body, &hit, 4),
        green_raw: group(body, &hit, 6),
        green: group(body, &hit, 7),
        store: absolute(&hit, 3, start),
        red_uses: [absolute(&hit, 1, start), absolute(&hit, 5, start)],
        green_store: absolute(&hit, 7, start),
        end: start + hit[1].unwrap(),
    }).collect()
}

fn declaration<'a>(
    part: &View,
    decls: &'a [Decl],
    name: &[char],
    ty: &str,
    scope: Span,
) -> Option<&'a Decl> {
    decls.iter().find(|decl| {
        (scope.0..scope.1).contains(&decl.start)
            && (scope.0 != part.opening + 1 || depth_at(&part.clean, scope.0, decl.start) == 0)
            && decl.name(part) == name
            && super::csource::strip(decl.type_(part)) == cs(ty)
    })
}

fn remove_declaration(source: &[char], decl: &Decl) -> Edit {
    let begin = source[..decl.start].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
    let end = source[decl.end..].iter().position(|&c| c == '\n').map_or(source.len(), |n| n + decl.end);
    if source[begin..decl.start].iter().all(|c| c.is_whitespace())
        && source[decl.end..end].iter().all(|c| c.is_whitespace())
    {
        (begin, (end + 1).min(source.len()), vec![])
    } else {
        (decl.start, decl.end, vec![])
    }
}

fn permits_macros(context: &[char], region: &[char], locals: &[&[char]]) -> bool {
    let defines = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"));
    for definition in defines.find_all(context) {
        let text = group(context, &definition, 0);
        if locals.iter().any(|name| mentions(name).search(text, 0).is_some()) {
            return false;
        }
        let name = string(group(context, &definition, 1));
        let call = re(&format!(r"\b{name}\b[ \t]*\("));
        for hit in call.find_all(region) {
            let Some(start) = hit[1].map(|end| end - 1) else { return false };
            let Some(end) = close(region, start, '(', ')') else { return false };
            if locals.iter().any(|name| mentions(name).search(&region[start..end], 0).is_some()) {
                return false;
            }
        }
    }
    true
}

fn pointer_edits(part: &View, source: &[char], context: &[char], arm: Span) -> Option<Vec<Edit>> {
    let clean = &part.clean;
    let body = &clean[arm.0..arm.1];
    let initialization = re_m(&format!(concat!(
        r"^[ \t]*\{{[ \t]*\r?\n",
        r"[ \t]*struct[ \t]+({id})[ \t]*\*[ \t]*({id})[ \t]*=[ \t]*&({id});[ \t]*\r?\n",
        r"([ \t]*const[ \t]+struct[ \t]+\1[ \t]*\*[ \t]*{id};[ \t]*\r?\n)"
    ), id=IDENT));
    let sites = initialization.find_all(body);
    if sites.len() != 4 {
        return None;
    }
    let record = group(body, &sites[0], 1);
    let object = group(body, &sites[0], 3);
    if contains(part.body(), "projectionVector") {
        return None;
    }
    let top = &clean[part.opening + 1..arm.0];
    let storage = re_m(&format!(r"^[ \t]*struct[ \t]+{}[ \t]+{};[ \t]*\r?\n",
        string(record), string(object))).find_all(top);
    let [declaration] = &storage[..] else { return None };
    if depth_at(top, 0, declaration[0]?) != 0 {
        return None;
    }
    let insertion = part.opening + 1 + declaration[1]?;
    let mut changes = vec![(insertion, insertion, cs(&format!("struct {} *projectionVector;\n", string(record))))];
    let mut last_end = arm.0;
    for hit in &sites[..2] {
        if group(body, hit, 1) != record || group(body, hit, 3) != object {
            return None;
        }
        let pointer = group(body, hit, 2);
        let declaration_end = arm.0 + hit[1]?;
        let opening = arm.0 + hit[0]? + body[hit[0]?..].iter().position(|&c| c == '{')?;
        let end = close(clean, opening, '{', '}')?;
        if opening < last_end || end >= arm.1 || declaration_end >= end {
            return None;
        }
        last_end = end;
        let region = &clean[declaration_end..end];
        let name = string(pointer);
        if !permits_macros(context, region, &[pointer])
            || re_m(r"\b(?:goto|case|default)\b|^[ \t]*[A-Za-z_]\w*[ \t]*:")
            .search(region, 0).is_some()
            || re(&format!(r"\b{name}\b\s*(?:=(?!=)|\+\+|--)|(?&)\s*{name}\b(?![ \t]*->)"))
                .search(region, 0).is_some()
        {
            return None;
        }
        for field in ["x", "y", "z"] {
            if re(&format!(r"\b{name}\s*->\s*{field}\s*=(?!=)")).search(region, 0).is_none() {
                return None;
            }
        }
        let previous_start = opening + source[opening..].iter().position(|&c| c == '\n')? + 1;
        let camera_start = arm.0 + hit[8]?;
        let mut replacement = source[camera_start..declaration_end].to_vec();
        replacement.extend(cs(&format!("projectionVector = &{};\n", string(object))));
        changes.push((previous_start, declaration_end, replacement));
        for token in mentions(pointer).find_all(region) {
            changes.push((declaration_end + token[0]?, declaration_end + token[1]?, cs("projectionVector")));
        }
    }
    Some(changes)
}

fn scale_block(clean: &[char], arm: Span, after: usize) -> Option<Span> {
    let pattern = re_m(&format!(r"^[ \t]*if[ \t]*\([ \t]*{IDENT}[ \t]*!=[ \t]*0x1000[ \t]*\)[ \t]*\{{"));
    let hit = pattern.search(&clean[after..arm.1], 0)?;
    Some(absolute(&hit, 0, after))
}

fn postpone_red(part: &View, source: &[char], arm: Span, pair: &Pair<'_>, delay_to_scale: bool) -> Option<Vec<Edit>> {
    let end = if delay_to_scale { scale_block(&part.clean, arm, pair.end)?.0 } else { pair.end };
    let intervening = &part.clean[pair.store.1..end];
    if mentions(pair.red).search(intervening, 0).is_some()
        || mentions(pair.red_raw).search(intervening, 0).is_some()
        || re(&format!(r"\A(?:[ \t]*{IDENT}[ \t]*=[^;\r\n{{}}]*;[ \t]*\r?\n)+[ \t]*\Z"))
            .search(intervening, 0).is_none()
    {
        return None;
    }
    Some(vec![
        (pair.store.0, pair.store.1, vec![]),
        (end, end, source[pair.store.0..pair.store.1].to_vec()),
    ])
}

fn clamp_edit(part: &View, decls: &[Decl], arm: Span, red: &[char]) -> Option<Edit> {
    let body = &part.clean[arm.0..arm.1];
    let carrier = string(red);
    let shape = re_m(&format!(concat!(
        r"^[ \t]*({id})[ \t]*=[^;\r\n]+[ \t]*/[ \t]*4096;[ \t]*\r?\n",
        r"([ \t]*{carrier}[ \t]*=[ \t]*\(u16\)[ \t]*\1;[ \t]*\r?\n)",
        r"([ \t]*if[ \t]*\([ \t]*\1[ \t]*>=[ \t]*0x100[ \t]*\)[ \t]*\{{[ \t]*\r?\n",
        r"([ \t]*){carrier}([ \t]*=[ \t]*0xFF;[ \t]*\r?\n[ \t]*\}}))"
    ), id=IDENT, carrier=carrier));
    let hits = shape.find_all(body);
    let [hit] = &hits[..] else { return None };
    let temporary = group(body, hit, 1);
    let operand = declaration(part, decls, temporary, "s32", (part.opening + 1, arm.0))?;
    if refs(part, operand).len() != 3 {
        return None;
    }
    let store = group(body, hit, 2);
    let prefix = group(body, hit, 3);
    let indent = group(body, hit, 4);
    let suffix = group(body, hit, 5);
    let mut replacement = prefix[..prefix.len() - indent.len() - red.len() - suffix.len()].to_vec();
    replacement.extend_from_slice(indent);
    replacement.extend_from_slice(temporary);
    replacement.extend_from_slice(suffix);
    replacement.push('\n');
    let (begin, end) = (arm.0 + hit[4]?, arm.0 + hit[7]?);
    // Leave the source's newline after the closing brace in place.
    replacement.extend_from_slice(&store[..store.iter().rposition(|&c| c == '\n')?]);
    Some((begin, end, replacement))
}

fn split_later_red(
    part: &View,
    decls: &[Decl],
    stages: &[Vec<Pair<'_>>],
    early: &Pair<'_>,
    switch: Span,
) -> Option<Vec<Edit>> {
    let mut matches = Vec::new();
    for pairs in stages {
        for (n, pair) in pairs.iter().enumerate() {
            if pair.red_raw == early.red_raw {
                if n != 1 || pair.red != early.red {
                    return None;
                }
                matches.push((&pairs[0], pair));
            }
        }
    }
    let root_decls = (part.opening + 1, switch.0);
    let d = declaration(part, decls, early.red_raw, "u32", root_decls)?;
    if refs(part, d) != matches.iter().flat_map(|(_, p)| p.red_uses).collect::<Vec<_>>()
        || !(1..=3).contains(&matches.len()) || matches[0].1.store != early.store
    {
        return None;
    }
    let mut edits = Vec::new();
    for (i, (first, pair)) in matches.into_iter().skip(1).enumerate() {
        let selected = format!("projectionRedStage{i}");
        if mentions(&cs(&selected)).search(part.body(), 0).is_some() {
            return None;
        }
        let declaration = declaration(part, decls, first.green_raw, "u32", root_decls)?;
        edits.push((declaration.end, declaration.end, cs(&format!("\nu32 {selected};"))));
        for (a, b) in pair.red_uses {
            edits.push((a, b, cs(&selected)));
        }
    }
    Some(edits)
}

fn candidate(
    part: &View, source: &[char], context: &[char], decls: &[Decl], switch: Span, sections: &[Span], stages: &[Vec<Pair<'_>>], index: usize,
) -> Option<Text> {
    let [initial, second] = &stages[index][..] else { return None };
    let arm = sections[index];
    let mut edits = pointer_edits(part, source, context, arm)?;
    let parent = string(initial.green);
    let outer = cs(parent.strip_suffix("_arm")?);
    let d = declaration(part, decls, initial.green, "u16", arm)?;
    let upper = declaration(part, decls, &outer, "u16", (part.opening + 1, switch.0))?;
    let escaped = string(&escape(&outer));
    if mentions(&outer).search(&part.clean[arm.0..arm.1], 0).is_some()
        || refs(part, upper).iter().any(|&(a, _)| !(switch.0..switch.1).contains(&a))
        || !sections.iter().filter(|&&(a, b)| {
            a != arm.0 && re(&format!(r"\b{escaped}\b")).search(&part.clean[a..b], 0).is_some()
        }).all(|&section| independent(part, section, &[&outer]))
    {
        return None;
    }
    let uses = refs(part, d);
    if uses.first() != Some(&initial.green_store)
        || uses.iter().any(|&(a, _)| !(arm.0..arm.1).contains(&a))
        || !permits_macros(context, part.body(), &[&outer, initial.green, second.red])
    {
        return None;
    }
    edits.push(remove_declaration(source, d));
    edits.extend(uses.into_iter().map(|(a, b)| (a, b, outer.clone())));
    edits.push(clamp_edit(part, decls, arm, second.red)?);

    let eligible: Vec<_> = stages[..index].iter().enumerate().filter_map(|(i, pairs)| {
        let [first, second] = &pairs[..] else { return None };
        (first.green == outer && second.green != outer).then_some((sections[i], second))
    }).collect();
    let [(first_arm, first), (second_arm, next)] = &eligible[..] else { return None };
    if first.red != next.red || first.green != next.green || first.red_raw == next.red_raw
        || declaration(part, decls, first.red, "u16", (part.opening + 1, switch.0)).is_none()
        || declaration(part, decls, next.red_raw, "u32", (part.opening + 1, switch.0)).is_none()
        || !permits_macros(context, part.body(), &[first.red, first.red_raw, next.red_raw])
    {
        return None;
    }
    edits.extend(postpone_red(part, source, *first_arm, first, false)?);
    edits.extend(postpone_red(part, source, *second_arm, next, true)?);
    edits.extend(split_later_red(part, decls, stages, first, switch)?);
    edits.sort_by_key(|&(start, stop, _)| (start, stop));
    if edits.windows(2).any(|p| p[0].0 == p[1].0 || p[0].1 > p[1].0) {
        return None;
    }
    Some(edit(source, &edits))
}

fn coupled_variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !["0xF800", "0x7E0", "0x1000", "0x100", "_arm"].iter().all(|x| contains(source, x)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &super::csource::blank(header)].concat();
    if contains(&context, "##")
        || contains(&context, "projectionVector") || contains(&context, "projectionRedStage")
        || re(r"\bgoto\s*\*|&&\s*[A-Za-z_]\w*\s*[,;]").search(part.body(), 0).is_some()
        || [("u16", (16, false)), ("u32", (32, false)), ("s32", (32, true))]
        .into_iter().any(|(name, ty)| scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some(ty)
            || re(&format!(r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{name}\s*;")).search(&context, 0).is_some())
    {
        return vec![];
    }
    let staged = re_m(&format!(concat!(
        r"^[ \t]*({id})[ \t]*=[ \t]*\(u32\)[ \t]*\(({id})[ \t]*&[ \t]*0xF800\)[ \t]*>>[ \t]*8;[ \t]*\r?\n",
        r"([ \t]*({id})[ \t]*=[ \t]*\(u16\)[ \t]*(\1);[ \t]*\r?\n)",
        r"[ \t]*({id})[ \t]*=[ \t]*\(u32\)[ \t]*\(\2[ \t]*&[ \t]*0x7E0\)[ \t]*>>[ \t]*3;[ \t]*\r?\n",
        r"[ \t]*({id})[ \t]*=[ \t]*\(u16\)[ \t]*\6;[ \t]*\r?\n"
    ), id=IDENT));
    let decls = locals_for(&part);
    for switch in switches(clean, part.opening, part.end) {
        let Some(sections) = arms(clean, switch.0, switch.1) else { continue };
        let stages: Vec<_> = sections.iter().map(|&arm| pairs(clean, arm, &staged)).collect();
        for index in 2..stages.len() {
            if let Some(child) = candidate(&part, source, &context, &decls, switch, &sections, &stages, index) {
                return vec![(cs(FAMILY), child)];
            }
        }
    }
    vec![]
}

fn interleaved_red_green(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0xF800") || !contains(source, "0x7E0") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|u32)\s*;")
            .search(&context, 0).is_some()
        || scalar(&cs("u16"), &context, Some(&arch), &[]) != Some((16, false))
        || scalar(&cs("u32"), &context, Some(&arch), &[]) != Some((32, false))
    {
        return vec![];
    }
    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros = macro_name.find_all(&context);
    let plain_names = |names: &[&[char]]| names.iter().all(|value| {
        !macros.iter().any(|definition| group(&context, definition, 1) == *value)
    });
    if !plain_names(&[&cs("u16"), &cs("u32")]) {
        return vec![];
    }

    let mut out = Vec::new();
    let body = part.body();
    let base = part.opening + 1;
    let ordinary_halfword = |value: &[char], position| {
        !address_taken(body, value)
            && declared(&part, value, position, header) == Some((cs("u16"), vec![]))
    };
    let complete_statements = |start, end| {
        matches!(super::pattern_repairs::rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            && clean[start..end] == source[start..end]
    };
    let mut adjacent_orders = Vec::new();
    // The outer scalar checks resolve typedef chains. A local typedef can shadow them.
    if !body.contains(&'#') && re(r"\btypedef\b").search(body, 0).is_none() {
        let signed_halfword = plain_names(&[&cs("s16")])
            && !re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs16\s*;")
                .search(&context, 0).is_some()
            && scalar(&cs("s16"), &context, Some(&arch), &[]) == Some((16, true));
        let next_blue = format!(r"(?=[ \t]*{IDENT} = \(\3 & 0x1F\) \* 8;)");
        for (family, first_mask, first_shift, second_mask, second_shift, tail) in [
            (GREEN_FIRST, "0xF800", 8, "0x7E0", 3, ""),
            (RED_FIRST, "0x7E0", 3, "0xF800", 8, next_blue.as_str()),
        ] {
            let adjacent = re_m(&format!(concat!(
                r"^([ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & {fm}\) >> {fs}\);\r?\n)",
                r"([ \t]*({id}) = \(u16\) \(\(u32\) \(\3 & {sm}\) >> {ss}\);\r?\n){tail}"
            ), id = IDENT, fm = first_mask, fs = first_shift, sm = second_mask, ss = second_shift, tail = tail));
            let children = adjacent.find_all(body).into_iter().filter_map(|hit| {
                let (start, end) = absolute(&hit, 0, base);
                let names = [2, 3, 5].map(|n| group(body, &hit, n));
                if !complete_statements(start, end)
                    || !plain_names(&names)
                    || names.iter().enumerate().any(|(i, &value)| {
                        if names[..i].contains(&value) {
                            return true;
                        }
                        // The red and green extracts fit in either halfword type.
                        // Keep the packed input unsigned and the signed destinations unaliased.
                        let signed_destination = family == RED_FIRST && i != 1 && signed_halfword
                            && !address_taken(body, value)
                            && declared(&part, value, start, header) == Some((cs("s16"), vec![]));
                        !signed_destination && !ordinary_halfword(value, start)
                    })
                    || !permits_macros(&context, body, &names)
                {
                    return None;
                }
                let (_, middle) = absolute(&hit, 1, base);
                let replacement = [&source[middle..end], &source[start..middle]].concat();
                Some((cs(family), edit(source, &[(start, end, replacement)])))
            });
            adjacent_orders.extend(children.take(16));
        }
    }
    let grouped = re_m(&format!(concat!(
        r"^([ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0x7E0\) >> 3\);\r?\n)",
        r"([ \t]*({id}) = \(\(u32\) \(\3 & 0xF800\) >> 8\);\r?\n)",
        r"([ \t]*({id}) = \(({id}) & 0x1F\) \* 8;\r?\n)"
    ), id = IDENT));
    let grouped: Vec<_> = grouped.find_all(body).into_iter().filter_map(|hit| {
        let (start, end) = absolute(&hit, 0, base);
        let names = [2, 3, 5, 7, 8].map(|n| group(body, &hit, n));
        if !complete_statements(start, end)
            || body.contains(&'#')
            || !plain_names(&names)
            || names.iter().enumerate().any(|(i, &value)| {
                names[..i].contains(&value) || !ordinary_halfword(value, start)
            })
        {
            return None;
        }
        // Complete the earlier packed input's blue capture before
        // starting the independent red and green captures.
        let replacement = [6, 4, 1].into_iter().flat_map(|n| {
            let (lo, hi) = absolute(&hit, n, base);
            source[lo..hi].iter().copied()
        }).collect();
        Some((cs(GROUP_CHANNELS), edit(source, &[(start, end, replacement)])))
    }).take(8).collect();
    let finish = |mut out: Vec<(Text, Text)>| {
        out.extend(grouped);
        adjacent_orders.retain(|(_, child)| !out.iter().any(|(_, existing)| existing == child));
        out.extend(adjacent_orders);
        out
    };
    for (first_mask, first_shift, second_mask, second_shift, advance) in [
        ("0xF800", 8, "0x7E0", 3, false),
        ("0x7E0", 3, "0xF800", 8, true),
    ] {
        let shape = re_m(&format!(concat!(
            r"^[ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0x7E0\) >> 3\);\r?\n",
            r"([ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & {fm}\) >> {fs}\);\r?\n)",
            r"([ \t]*({id}) = \(u16\) \(\(u32\) \(\5 & {sm}\) >> {ss}\);\r?\n)",
            r"([ \t]*({id}) = \(\(u32\) \(\2 & 0xF800\) >> 8\);[ \t]*\r?\n)"
        ), id = IDENT, fm = first_mask, fs = first_shift, sm = second_mask, ss = second_shift));
        for hit in shape.find_all(body) {
            let (start, end) = absolute(&hit, 0, base);
            if !complete_statements(start, end) {
                continue;
            }
            let groups: &[usize] = if advance { &[1, 2, 4, 5, 7, 9] } else { &[2, 4, 5, 7] };
            let names: Vec<_> = groups.iter().map(|&n| group(body, &hit, n)).collect();
            if !plain_names(&names)
                || names.iter().enumerate().any(|(i, &value)| {
                    names[..i].contains(&value)
                        || address_taken(body, value)
                        || !declared(&part, value, start, header).is_some_and(|(ty, stars)| {
                            stars.is_empty()
                                && (ty == cs("u16")
                                    || (advance && groups[i] == 9 && ty == cs("u32")))
                        })
                })
            {
                continue;
            }
            let (first_start, first_end) = absolute(&hit, 3, base);
            let (second_start, second_end) = absolute(&hit, 6, base);
            let (family, change) = if advance {
                let (red_start, red_end) = absolute(&hit, 8, base);
                let replacement = [&source[red_start..red_end], &source[start..red_start]].concat();
                (ADVANCE_RED, (start, red_end, replacement))
            } else {
                let replacement = [&source[second_start..second_end], &source[first_start..first_end]].concat();
                (RED_GREEN, (first_start, second_end, replacement))
            };
            out.push((cs(family), edit(source, &[change])));
            if !advance {
                let other_green = group(body, &hit, 1);
                if !names.contains(&other_green)
                    && plain_names(&[other_green])
                    && ordinary_halfword(other_green, start)
                {
                    // Offer the red assignment before the preceding green from the other packed input.
                    let replacement = [&source[first_start..first_end], &source[start..first_start]].concat();
                    out.push((cs(RED_GREEN), edit(source, &[(start, first_end, replacement)])));
                }
            }
            if out.len() >= 8 {
                out.truncate(8);
                return finish(out);
            }
        }
    }
    let separated_pair = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
        r"([ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0x7E0\) >> 3\);\r?\n)",
        r"([ \t]*({id}) = \(u16\) \(\(u32\) \(\2 & 0x7E0\) >> 3\);\r?\n)",
        r"[ \t]*{id} = \(\(u32\) \(\5 & 0xF800\) >> 8\);[ \t]*\r?\n"
    ), id = IDENT));
    for hit in separated_pair.find_all(body) {
        let (start, end) = absolute(&hit, 0, base);
        let names = [1, 2, 4, 5, 7].map(|n| group(body, &hit, n));
        if !complete_statements(start, end)
            || !plain_names(&names)
            || names.iter().enumerate().any(|(index, &value)| {
                names[..index].contains(&value) || !ordinary_halfword(value, start)
            })
        {
            continue;
        }
        let (other_start, other_end) = absolute(&hit, 3, base);
        let (green_start, green_end) = absolute(&hit, 6, base);
        let replacement = [&source[green_start..green_end], &source[other_start..other_end]].concat();
        out.push((cs(RED_GREEN), edit(source, &[(other_start, green_end, replacement)])));
        if out.len() == 8 {
            break;
        }
    }
    finish(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = coupled_variants(source, name, header);
    out.extend(interleaved_red_green(source, name, header));
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else { return None };
    if method != "reschedule_projected_rgb565_shades.variants" { return None }
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned short u16; typedef short s16; typedef unsigned int u32; typedef int s32;";

    fn emit_pair(raw: &str, dest: &str, gr: &str, gv: &str) -> String {
        format!("{raw} = (u32) (packed & 0xF800) >> 8;\n{dest} = (u16) {raw};\n                 {gr} = (u32) (packed & 0x7E0) >> 3;\n{gv} = (u16) {gr};\n")
    }

    fn sample(reused: bool) -> String {
        let mut code = String::from("struct Vector { s32 x, y, z; };\nvoid f(s32 mode, u16 packed, s32 scale) {\n            struct Vector relative;\nu16 green;\nu16 red;\nu16 otherGreen;\n            u16 primary;\nu16 blue;\ns32 scaled;\n");
        for i in 0..4 {
            code.push_str(&format!("u32 red{i};\nu32 green{i};\nu32 otherGreen{i};\n"));
            if i!=3 || !reused {
                code.push_str(&format!("u32 otherRed{i};\n"));
            }
        }
        code.push_str("switch (mode) {\n");
        for i in 0..4 {
            code.push_str(&format!("case {i}:\n{{\n"));
            let (first_green, second_red, second_green) = if i == 2 {
                code.push_str("u16 green_arm;\nu16 red_arm;\nu16 otherGreen_arm;\n");
                for _ in 0..4 {
                    code.push_str("{\nstruct Vector *work = &relative;\nconst struct Vector *camera;\n                        work->x = packed;\nwork->y = mode;\nwork->z = scale;\nread(work, camera);\n}\n");
                }
                ("green_arm", "red_arm", "otherGreen_arm")
            } else {
                ("green", "red", "otherGreen")
            };
            let second_raw = if reused && i == 3 { 0 } else { i };
            code.push_str(&emit_pair(&format!("red{i}"), "primary", &format!("green{i}"), first_green));
            code.push_str(&emit_pair(&format!("otherRed{second_raw}"), second_red,
                &format!("otherGreen{i}"), second_green));
            code.push_str("blue = (packed & 0x1F) * 8;\n");
            if i == 2 {
                code.push_str("if (scale != 0x1000) {\nscaled = ((s16) red_arm * scale) / 4096;\n                    red_arm = (u16) scaled;\nif (scaled >= 0x100) {\nred_arm = 0xFF;\n}\n}\n");
            } else {
                code.push_str("if (scale != 0x1000) {\nread(red);\n}\n");
            }
            code.push_str(&format!("read({first_green}, {second_red}, {second_green});\n}}\nbreak;\n"));
        }
        code.push_str("}\n}\n");
        code
    }

    const INTERLEAVED: &str = concat!(
        "void f(u16 packed, u16 other) {\n",
        "u16 red; u16 green; u16 otherGreen; u32 otherRed;\n",
        "otherGreen = (u16) ((u32) (other & 0x7E0) >> 3);\n",
        "red = (u16) ((u32) (packed & 0xF800) >> 8);\n",
        "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n",
        "otherRed = ((u32) (other & 0xF800) >> 8);\n",
        "}\n",
    );

    #[test]
    fn finishes_blue_before_extracting_the_next_inputs_red_and_green() {
        let green = "green = (u16) ((u32) (other & 0x7E0) >> 3);\n";
        let red = "red = ((u32) (other & 0xF800) >> 8);\n";
        let blue = "blue = (packed & 0x1F) * 8;\n";
        let head = "void f(u16 packed, u16 other) {\nu16 red;\nu16 green;\nu16 blue;\n";
        let code = format!("{head}{green}{red}{blue}}}");
        let expected = format!("{head}{blue}{red}{green}}}");
        let grouped = |source: &str| {
            variants(&cs(source), &cs("f"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(GROUP_CHANNELS))
                .map(|(_, source)| source)
                .collect::<Vec<_>>()
        };
        assert_eq!(grouped(&code), vec![cs(&expected)]);
        assert!(grouped(&code.replace("packed & 0x1F", "green & 0x1F")).is_empty());
        assert!(grouped(&code.replace(green, &format!("if (packed)\n{green}"))).is_empty());
        assert!(grouped(&code.replace("u16 red;", "volatile u16 red;")).is_empty());
    }

    #[test]
    fn reorders_only_the_interleaved_pair() {
        let proposals = variants(&cs(INTERLEAVED), &cs("f"), &cs(HEADER));
        let [(first_family, first), (second_family, second)] = &proposals[..]
            else { panic!("expected both interleaved schedules") };
        assert_eq!(first_family, &cs(RED_GREEN));
        assert_eq!(second_family, &cs(RED_GREEN));
        let lines: Vec<_> = INTERLEAVED.lines().collect();
        let mut expected = lines.clone();
        expected.swap(3, 4);
        assert_eq!(string(first), expected.join("\n") + "\n");
        let mut expected = lines;
        expected.swap(2, 3);
        assert_eq!(string(second), expected.join("\n") + "\n");
    }

    #[test]
    fn only_swaps_the_inner_pair_when_the_preceding_store_is_observable() {
        let source = INTERLEAVED.replace("u16 otherGreen;", "volatile u16 otherGreen;");
        let proposals = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(proposals.len(), 1);
        assert!(string(&proposals[0].1).contains("other & 0x7E0) >> 3);\ngreen = "));
    }

    #[test]
    fn finishes_a_red_green_pair_before_the_other_green() {
        let mut lines: Vec<_> = INTERLEAVED.lines().collect();
        lines.swap(2, 3);
        let current = lines.join("\n") + "\n";
        let proposals = variants(&cs(&current), &cs("f"), &cs(HEADER));
        let [(family, child)] = &proposals[..] else { panic!("expected the separated pair repair") };
        assert_eq!(family, &cs(RED_GREEN));
        lines.swap(3, 4);
        assert_eq!(string(child), lines.join("\n") + "\n");
        let dependent = current.replace("green = (u16)", "other = (u16)");
        assert!(variants(&cs(&dependent), &cs("f"), &cs(HEADER)).is_empty());
        let volatile = current.replace("u16 otherGreen;", "volatile u16 otherGreen;");
        assert!(variants(&cs(&volatile), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn advances_the_other_red_after_the_pair_has_been_reordered() {
        let mut lines: Vec<_> = INTERLEAVED.lines().collect();
        lines.swap(3, 4);
        let reordered = lines.join("\n") + "\n";
        let proposals = variants(&cs(&reordered), &cs("f"), &cs(HEADER));
        let [(family, child)] = &proposals[..] else { panic!("expected one advanced channel") };
        assert_eq!(family, &cs(ADVANCE_RED));
        let other_red = lines.remove(5);
        lines.insert(2, other_red);
        assert_eq!(string(child), lines.join("\n") + "\n");
        let dependent = reordered.replace("otherRed = ", "other = ");
        assert!(variants(&cs(&dependent), &cs("f"), &cs(HEADER)).is_empty());
        let escaping = reordered.replace("\n}\n", "\nuse(&otherRed);\n}\n");
        assert!(variants(&cs(&escaping), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn extracts_green_before_red_from_the_same_local_halfword() {
        let red = "red = (u16) ((u32) (packed & 0xF800) >> 8);\n";
        let green = "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n";
        let body = format!("void f(u16 packed) {{\nu16 red; u16 green;\n{red}{green}}}\n");
        let children = |source: &str, header: &str| {
            variants(&cs(source), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(GREEN_FIRST))
                .map(|(_, child)| string(&child))
                .collect::<Vec<_>>()
        };
        assert_eq!(children(&body, HEADER), [body.replace(
            &format!("{red}{green}"), &format!("{green}{red}")
        )]);
        for unsafe_source in [
            body.replace("u16 packed", "volatile u16 packed"),
            body.replace("u16 red", "volatile u16 red"),
            body.replace("green =", "packed ="),
            body.replace("packed & 0x7E0", "red & 0x7E0"),
            body.replace("u16 green;", "u16 green; use(&green);"),
            body.replace(red, &format!("if (packed)\n{red}")),
        ] {
            assert!(children(&unsafe_source, HEADER).is_empty(), "{unsafe_source}");
        }
        let alias = HEADER.replace("typedef unsigned short u16;",
            "typedef volatile unsigned short Half; typedef Half u16;");
        assert!(children(&body, &alias).is_empty());
        assert!(children(&body, &format!("{HEADER}\n#define packed other")).is_empty());
    }

    #[test]
    fn allows_signed_red_first_destinations_without_moving_volatile_stores() {
        let header = format!("{HEADER}\ntypedef short s16;");
        let green = "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n";
        let red = "red = (u16) ((u32) (packed & 0xF800) >> 8);\n";
        let code = format!(
            "void f(u16 packed) {{\ns16 green; u16 red; u16 blue;\n{green}{red}blue = (packed & 0x1F) * 8;\n}}\n"
        );
        let children = |source: &str, header: &str| {
            variants(&cs(source), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(RED_FIRST))
                .map(|(_, child)| string(&child))
                .collect::<Vec<_>>()
        };
        assert_eq!(children(&code, &header), [code.replace(
            &format!("{green}{red}"), &format!("{red}{green}")
        )]);
        for unsafe_source in [
            code.replace("s16 green", "volatile s16 green"),
            code.replace("s16 green;", "s16 green; use(&green);"),
            code.replace("u16 packed", "s16 packed"),
        ] {
            assert!(children(&unsafe_source, &header).is_empty(), "{unsafe_source}");
        }
        for unsafe_header in [
            header.replace("typedef short s16;", "typedef volatile short s16;"),
            header.replace("typedef short s16;", "typedef volatile short Half; typedef Half s16;"),
            format!("{header}\n#define s16 u16"),
        ] {
            assert!(children(&code, &unsafe_header).is_empty(), "{unsafe_header}");
        }
    }

    #[test]
    fn extracts_red_before_green_when_the_blue_capture_follows() {
        let green = "green = (u16) ((u32) (packed & 0x7E0) >> 3);\n";
        let red = "red = (u16) ((u32) (packed & 0xF800) >> 8);\n";
        let blue = "blue = (packed & 0x1F) * 8;\n";
        let code = format!(
            "void f(u16 packed, u16 other) {{\nu16 red; u16 green; u16 blue;\n{green}{red}{blue}}}\n"
        );
        let children = |source: &str| {
            variants(&cs(source), &cs("f"), &cs(HEADER)).into_iter()
                .filter(|(family, _)| *family == cs(RED_FIRST))
                .map(|(_, child)| string(&child))
                .collect::<Vec<_>>()
        };
        assert_eq!(children(&code), [code.replace(
            &format!("{green}{red}"), &format!("{red}{green}")
        )]);
        for unsafe_source in [
            code.replace("u16 packed", "volatile u16 packed"),
            code.replace("red =", "green ="),
            code.replace(red, &format!("use(&red);\n{red}")),
            code.replace(blue, ""),
            code.replace("packed & 0x1F", "other & 0x1F"),
        ] {
            assert!(children(&unsafe_source).is_empty(), "{unsafe_source}");
        }
    }

    #[test]
    fn rejects_a_pair_with_dependent_stores_or_observable_access() {
        for source in [
            INTERLEAVED.replace("green = (u16)", "red = (u16)"),
            INTERLEAVED.replace("u16 red;", "volatile u16 red;"),
            INTERLEAVED.replace("otherRed = ", "use(&red);\notherRed = "),
            INTERLEAVED.replace("packed & 0x7E0", "red & 0x7E0"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty(), "{source}");
        }
    }

    #[test]
    fn rewrites_the_coupled_arrangement() {
        for reused in [false, true] {
            let proposals = variants(&cs(&sample(reused)), &cs("f"), &cs(HEADER));
            assert_eq!(proposals.len(), 1);
            let c = string(&proposals[0].1);
            assert_eq!(c.matches("projectionVector = &relative;").count(), 2);
            assert_eq!(c.matches("struct Vector *work = &relative;").count(), 2);
            assert!(!c.contains("green_arm"));
            assert!(c.contains("otherGreen = (u16) otherGreen0;\nred = (u16) otherRed0;"));
            assert!(c.contains("blue = (packed & 0x1F) * 8;\nred = (u16) otherRed1;\nif (scale"));
            let code = c.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(code.contains("if (scaled >= 0x100) { scaled = 0xFF; } red_arm = (u16) scaled;"));
            assert_eq!(c.contains("projectionRedStage0"), reused);
        }
    }

    #[test]
    fn rejects_a_work_pointer_whose_address_escapes() {
        let source = sample(false).replace("read(work, camera);", "read(&work, camera);");
        assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn rejects_a_macro_that_can_capture_the_pointer_slot() {
        let source = sample(false).replace("read(work, camera);", "CAPTURE(work);");
        let header = format!("{HEADER}\n#define CAPTURE(p) read(&(p))\n");
        assert!(variants(&cs(&source), &cs("f"), &cs(&header)).is_empty());
    }

    #[test]
    fn rejects_a_red_stage_shared_by_both_delay_sites() {
        let source = sample(false)
            .replace("u32 otherRed1;\n", "")
            .replace("otherRed1", "otherRed0");
        assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn rejects_an_extra_use_of_the_shared_red_stage() {
        let source = sample(true).replace("red = (u16) otherRed0;", "red = (u16) otherRed0;\nread(otherRed0);");
        assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
    }
}
