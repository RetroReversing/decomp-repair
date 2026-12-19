//! Exchange two initialized shade carriers across adjacent overlay vertices.
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, locals_for, macro_argument_mentions, view, IDENT,
};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Edit = (usize, usize, Text);
const FAMILY: &str = "exchange_overlay_rgb_carriers";
const ROTATE: &str = "rotate_overlay_color_bindings";
const ROTATE_RG: &str = "rotate_overlay_rg_and_order_blue";
const REUSE_GREEN: &str = "reuse_first_overlay_green_carrier";
const EXCHANGE_GREEN: &str = "exchange_adjacent_overlay_green_carriers";
const REUSE_GREEN_BLUE: &str = "reuse_overlay_green_blue_carriers";

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Pair {
    RedGreen,
    BlueRed,
    GreenGreen,
}

struct FirstGreen {
    arm: (usize, usize, usize),
    lane: Text,
    write: (usize, usize),
    read: (usize, usize),
    live: (usize, usize),
}

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ROTATE, ROTATE_RG, REUSE_GREEN, EXCHANGE_GREEN, REUSE_GREEN_BLUE],
    needs: &["source", "name", "header"],
    order: 112,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->rg =")
        || (!contains(source, "0xF800") && !contains(source, "0x1F) * 8"))
        || !contains(source, "0x7E0")
    {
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
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
        || scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) != Some((16, false))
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
    let locals = locals_for(&part);
    let cursors = texture_cursors(source, clean, &prelude, part.opening, part.end);
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let pack = re_m(&format!(
        r"^[ \t]*({IDENT})->rg = \(s16\) \(({IDENT}) \+ \(\(s32\) \(({IDENT}) << 0x10\) >> 8\)\);"
    ));
    let blue_pack = re_m(&format!(
        r"^[ \t]*({IDENT})->ba = \(s16\) \({IDENT}(?:\.{IDENT})? \+ \(\(s32\) \(({IDENT}) << 0x10\) >> 8\)\);"
    ));
    let packed_rg = re_m(&format!(
        r"^[ \t]*({IDENT})->rg = \(s16\) \(({IDENT}|\(\(u16\){IDENT}\)) \+ \(\(s32\) \(({IDENT}) << 0x10\) >> 8\)\);"
    ));
    let separate_blue = re_m(&format!(
        concat!(
            r"^([ \t]*({i}) = \(u16\) \(\(u32\) \(({i}) & 0x7E0\) >> 3\);\r?\n)",
            r"([ \t]*({i}) = \(\(u32\) \(({i}) & 0xF800\) >> 8\);\r?\n)",
            r"([ \t]*({i}) = \(u16\) \(\(u32\) \(\6 & 0x7E0\) >> 3\);\r?\n)",
            r"([ \t]*({i}) = \(\3 & 0x1F\) \* 8;\r?\n)"
        ),
        i = IDENT,
    ));
    let narrow_colors = scalar(&cs("s16"), &context, Some(&cs("mips")), &[]) == Some((16, true))
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs16\s*;").search(&context, 0).is_none();
    let mut by_pair: BTreeMap<(Pair, Text, Text), Vec<Vec<Edit>>> = BTreeMap::new();
    let mut rotations = Vec::new();
    let mut paired_rotations = Vec::new();
    let mut first_greens = Vec::new();
    let green_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);[ \t]*\r?$"
    ));
    let siblings = finditer(&green_decode, clean, part.opening, part.end);
    let consecutive = re_m(&format!(
        concat!(r"^[ \t]*({i}) = \(u16\) \(\(u32\) \(({i}) & 0x7E0\) >> 3\);\r?\n",
                r"[ \t]*({i}) = \(\2 & 0x1F\) \* 8;[ \t]*\r?$"),
        i = IDENT,
    ));
    let mut green_blue_reuses = Vec::new();
    for opening in finditer(&gate, clean, part.opening, part.end) {
        let from = span(&opening, 1).0;
        let Some((arm, end)) = arm_at(&scopes, from).zip(close(clean, from, '{', '}')) else {
            continue;
        };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
        else {
            continue;
        };
        let stores = finditer(&pack, clean, from, end);
        let blue_stores = finditer(&blue_pack, clean, from, end);
        let prove = |lane: &[char], output, value: &str| {
            let decl = locals.iter().find(|local| local.name(&part) == lane)?;
            if decl.type_(&part) != cs("u16")
                || depth_at(clean, part.opening + 1, decl.start) != 0
                || decl.end >= arm.2
                || address_taken(part.body(), lane)
            {
                return None;
            }
            let spelling: String = lane.iter().collect();
            let word = re(&format!(r"\b{spelling}\b"));
            if definitions
                .iter()
                .any(|hit| word.search(group(&context, hit, 0), 0).is_some())
            {
                return None;
            }
            let assignment = re_m(&format!(r"^[ \t]*({spelling}) = {value};"));
            let writes = finditer(&assignment, clean, from, output);
            let [write] = writes.as_slice() else {
                return None;
            };
            let write_span = span(write, 1);
            let refs = finditer(&word, clean, from, end);
            if refs
                .iter()
                .map(|site| span(site, 0).0)
                .ne([write_span.0, output])
            {
                return None;
            }
            let declarations = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
            ));
            let run = initialized_region(clean, arm, write_span.0, output)?;
            let (flow, offset) = arm_flow(&clean[arm.0..arm.1], lane)?;
            if run.1 != end
                || declarations.search(&clean[arm.0..arm.1], 0).is_some()
                || !independent_arms(&part, &ranges, lane, decl.name_span.0, &word, &declarations)
                || !confines_live_range(&flow, lane, offset + from - arm.0, offset + end - arm.0)
            {
                return None;
            }
            Some((write_span, run))
        };
        let red_value = format!(r"(?:\(u16\) )?\(\(u32\) \({IDENT} & 0xF800\) >> 8\)");
        let green_value = format!(r"(?:\(u16\) )?\(\(u32\) \({IDENT} & 0x7E0\) >> 3\)");
        let blue_value = format!(r"\({IDENT} & 0x1F\) \* 8");
        if let Some(first) = stores.first() {
            let cursor: String = group(clean, first, 1).iter().collect();
            let lane = group(clean, first, 2);
            let read = span(first, 2);
            if cursors.contains(&cursor) {
                if let Some((write, live)) = prove(lane, read.0, &green_value) {
                    first_greens.push(FirstGreen { arm, lane: lane.to_vec(), write, read, live });
                }
            }
        }
        if narrow_colors && green_blue_reuses.len() < 8 {
            for pair in finditer(&consecutive, clean, from, end) {
                let green = group(clean, &pair, 1);
                let blue = group(clean, &pair, 3);
                let Some(pack) = stores.iter().find(|site| group(clean, site, 2) == green) else {
                    continue;
                };
                let cursor: String = group(clean, pack, 1).iter().collect();
                if !cursors.contains(&cursor) || green == blue {
                    continue;
                }
                let blue_name: String = blue.iter().collect();
                let capture = re_m(&format!(
                    r"^[ \t]*({IDENT}) = \(s32\) \(\(u32\) ({blue_name}) << 0x10\);[ \t]*\r?$"
                ));
                let captures = finditer(&capture, clean, span(pack, 0).1, end);
                let [capture] = captures.as_slice() else { continue };
                let packed: String = group(clean, capture, 1).iter().collect();
                let publication = re_m(&format!(
                    r"^[ \t]*{cursor}->ba = \(s16\) \(\({packed} >> 8\) \+ {IDENT}(?:\.{IDENT})?\);"
                ));
                let publications = finditer(&publication, clean, span(capture, 0).1, end);
                let [publication] = publications.as_slice() else { continue };
                let advance = re_m(&format!(r"^[ \t]*{cursor}\+\+;"));
                if !finditer(&advance, clean, span(pack, 0).1, span(publication, 0).0).is_empty() {
                    continue;
                }

                let green_read = span(pack, 2);
                let blue_read = span(capture, 2);
                let Some(((green_write, green_run), (blue_write, blue_run))) =
                    prove(green, green_read.0, &green_value).zip(prove(blue, blue_read.0, &blue_value))
                else {
                    continue;
                };
                if green_write != span(&pair, 1) || blue_write != span(&pair, 3) {
                    continue;
                }
                let mut used = BTreeSet::new();
                for sibling in &siblings {
                    let Some(peer) = arm_at(&scopes, span(sibling, 1).0) else { continue };
                    let donor = group(clean, sibling, 1);
                    if peer == arm || peer.2 != arm.2 || used.contains(donor) {
                        continue;
                    }
                    let Some(decl) = locals.iter().find(|decl| decl.name(&part) == donor) else {
                        continue;
                    };
                    if decl.type_(&part) != cs("s16")
                        || depth_at(clean, part.opening + 1, decl.start) != 0
                        || decl.end >= arm.2
                    {
                        continue;
                    }
                    let name: String = donor.iter().collect();
                    let word = re(&format!(r"\b{name}\b"));
                    let declarations = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
                    ));
                    if word.search(&clean[from..end], 0).is_some()
                        || definitions.iter().any(|hit| word.search(group(&context, hit, 0), 0).is_some())
                        || macro_argument_mentions(&context, part.body(), &word)
                        || !independent_arms(&part, &ranges, donor, decl.name_span.0, &word, &declarations)
                    {
                        continue;
                    }
                    let Some((flow, offset)) = arm_flow(&clean[arm.0..arm.1], donor) else { continue };
                    if !confines_live_range(&flow, donor, offset + from - arm.0, offset + end - arm.0)
                        || !jumps_stay_in_arm(
                            clean, part.opening, part.end, &scopes, &BTreeSet::from([peer]), arm,
                            &[green_run, blue_run],
                        )
                    {
                        continue;
                    }
                    // Both masked components are positive and fit either halfword.
                    // Move the green out before giving its former binding to blue.
                    used.insert(donor.to_vec());
                    green_blue_reuses.push((cs(REUSE_GREEN_BLUE), edit(source, &[
                        (green_write.0, green_write.1, donor.to_vec()),
                        (green_read.0, green_read.1, donor.to_vec()),
                        (blue_write.0, blue_write.1, green.to_vec()),
                        (blue_read.0, blue_read.1, green.to_vec()),
                    ])));
                    if green_blue_reuses.len() == 8 {
                        break;
                    }
                }
                if green_blue_reuses.len() == 8 {
                    break;
                }
            }
        }
        let red_green = stores
            .windows(2)
            .map(|adjacent| (Pair::RedGreen, &adjacent[0], &adjacent[1]));
        let blue_red = blue_stores.iter().flat_map(|blue| {
            stores
                .iter()
                .filter(move |red| span(blue, 0).1 <= span(red, 0).0)
                .map(move |red| (Pair::BlueRed, blue, red))
        });
        let green_green = stores
            .windows(2)
            .map(|adjacent| (Pair::GreenGreen, &adjacent[0], &adjacent[1]));
        for (kind, first, next) in red_green.chain(blue_red).chain(green_green) {
            let (first_component, next_component, first_value, next_value) = match kind {
                Pair::RedGreen => (3, 2, &red_value, &green_value),
                Pair::BlueRed => (2, 3, &blue_value, &red_value),
                Pair::GreenGreen => (2, 2, &green_value, &green_value),
            };
            let cursor = group(clean, first, 1);
            let first_lane = group(clean, first, first_component);
            let next_lane = group(clean, next, next_component);
            if cursor != group(clean, next, 1)
                || !cursors.contains(&cursor.iter().collect::<String>())
                || first_lane == next_lane
            {
                continue;
            }
            let increment = re_m(&format!(
                r"^[ \t]*{}\+\+;",
                cursor.iter().collect::<String>()
            ));
            if finditer(&increment, clean, span(first, 0).1, span(next, 0).0).len() != 1 {
                continue;
            }
            let first_use = span(first, first_component);
            let next_use = span(next, next_component);
            let Some(((first_write, first_run), (next_write, next_run))) =
                prove(first_lane, first_use.0, first_value)
                    .zip(prove(next_lane, next_use.0, next_value))
            else {
                continue;
            };
            if !jumps_stay_in_arm(
                clean,
                part.opening,
                part.end,
                &scopes,
                &BTreeSet::new(),
                arm,
                &[first_run, next_run],
            ) {
                continue;
            }
            by_pair
                .entry((kind, first_lane.to_vec(), next_lane.to_vec()))
                .or_default()
                .push(vec![
                    (first_write.0, first_write.1, next_lane.to_vec()),
                    (first_use.0, first_use.1, next_lane.to_vec()),
                    (next_write.0, next_write.1, first_lane.to_vec()),
                    (next_use.0, next_use.1, first_lane.to_vec()),
                ]);
        }
        if narrow_colors && paired_rotations.len() < 8 {
            let captures = finditer(&separate_blue, clean, from, end);
            let approved_rg = finditer(&packed_rg, clean, from, end);
            for pair in approved_rg.windows(3) {
                let rotate = || {
                    let [first, middle, last] = pair else { return None };
                    let cursor = group(clean, first, 1);
                    if !cursors.contains(&cursor.iter().collect::<String>())
                        || [middle, last].iter().any(|store| group(clean, store, 1) != cursor)
                    {
                        return None;
                    }
                    let advance = re_m(&format!(
                        r"^[ \t]*{}\+\+;",
                        cursor.iter().collect::<String>()
                    ));
                    if [(first, middle), (middle, last)].iter().any(|(before, after)| {
                        finditer(&advance, clean, span(before, 0).1, span(after, 0).0).len() != 1
                    }) {
                        return None;
                    }
                    let outputs = [span(first, 2), span(middle, 3), span(last, 2)];
                    let lanes = outputs.map(|(a, b)| &clean[a..b]);
                    let [green, red, tail] = lanes;
                    let [(green_write, green_run), (red_write, red_run), (tail_write, tail_run)] = [
                        prove(green, outputs[0].0, &green_value)?,
                        prove(red, outputs[1].0, &red_value)?,
                        prove(tail, outputs[2].0, &green_value)?,
                    ];
                    let capture = captures.iter().find(|hit| {
                        span(hit, 2) == green_write && span(hit, 5) == red_write
                    })?;
                    let other_names = [3, 6, 8, 10].map(|i| group(clean, capture, i));
                    if lanes.into_iter().chain(other_names).collect::<BTreeSet<_>>().len() != 7
                        || !jumps_stay_in_arm(clean, part.opening, part.end, &scopes, &BTreeSet::new(),
                            arm, &[green_run, red_run, tail_run])
                    {
                        return None;
                    }
                    for (i, name) in other_names.into_iter().enumerate() {
                        let mut declarations = locals.iter().filter(|local| local.name(&part) == name);
                        let decl = declarations.next()?;
                        let type_ = decl.type_(&part);
                        let word = re(&format!(r"\b{}\b", name.iter().collect::<String>()));
                        if declarations.next().is_some() || decl.end >= span(capture, 0).0
                            || (type_ != cs("u16") && (i != 2 || type_ != cs("s16")))
                            || address_taken(part.body(), name)
                            || definitions.iter().any(|hit| word.search(group(&context, hit, 0), 0).is_some())
                        {
                            return None;
                        }
                    }

                    // The second blue decode reads the same sampled color as the
                    // preceding green. Put them together before the third color.
                    let (start, stop) = span(capture, 0);
                    let (first_start, first_end) = span(capture, 1);
                    let (red_start, red_end) = span(capture, 4);
                    let (third_start, third_end) = span(capture, 7);
                    let (blue_start, blue_end) = span(capture, 9);
                    let reordered = [
                        &source[first_start..green_write.0], tail, &source[green_write.1..first_end],
                        &source[blue_start..blue_end],
                        &source[red_start..red_write.0], green, &source[red_write.1..red_end],
                        &source[third_start..third_end],
                    ].concat();
                    let mut changes = vec![
                        (start, stop, reordered),
                        (tail_write.0, tail_write.1, red.to_vec()),
                    ];
                    for ((start, stop), replacement) in outputs.into_iter().zip([tail, green, red]) {
                        changes.push((start, stop, replacement.to_vec()));
                    }
                    Some((cs(ROTATE_RG), edit(source, &changes)))
                };
                if let Some(proposal) = rotate() {
                    paired_rotations.push(proposal);
                    if paired_rotations.len() == 8 { break; }
                }
            }
        }
        for blue in &blue_stores {
            let cursor = group(clean, blue, 1);
            if !cursors.contains(&cursor.iter().collect::<String>()) {
                continue;
            }
            let advance = re_m(&format!(
                r"^[ \t]*{}\+\+;",
                cursor.iter().collect::<String>()
            ));
            let middle = span(blue, 0);
            let begins_here = |store| group(clean, store, 1) == cursor;
            let before = stores.iter().filter(|store| {
                let stop = span(store, 0).1;
                stop <= middle.0
                    && begins_here(store)
                    && finditer(&advance, clean, stop, middle.0).len() == 1
            });
            let after = stores.iter().filter(|store| {
                let start = span(store, 0).0;
                middle.1 <= start
                    && begins_here(store)
                    && finditer(&advance, clean, middle.1, start).len() == 2
            });
            for (first, last) in
                before.flat_map(|first| after.clone().map(move |last| (first, last)))
            {
                let outputs = [span(first, 2), span(blue, 2), span(last, 2)];
                let lanes = outputs.map(|(a, b)| &clean[a..b]);
                if lanes.iter().copied().collect::<BTreeSet<_>>().len() != lanes.len() {
                    continue;
                }
                let Some(handle) = prove(lanes[0], outputs[0].0, &green_value)
                    .zip(prove(lanes[1], outputs[1].0, &blue_value))
                    .zip(prove(lanes[2], outputs[2].0, &green_value))
                else {
                    continue;
                };
                let ((first, middle), last) = handle;
                let initialized = [first.1, middle.1, last.1];
                if !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &initialized,
                ) {
                    continue;
                }

                // Keep every decoded value and store at its original position.
                // Rotate only their nonescaping unsigned-halfword carriers.
                let writes = [first.0, middle.0, last.0];
                for destinations in [[2, 0, 1], [1, 2, 0]] {
                    let mut changes = Vec::with_capacity(6);
                    for (index, destination) in destinations.into_iter().enumerate() {
                        let replacement = lanes[destination];
                        for (a, b) in [writes[index], outputs[index]] {
                            changes.push((a, b, replacement.to_vec()));
                        }
                    }
                    rotations.push((cs(ROTATE), edit(source, &changes)));
                }
            }
        }
    }
    // The same two bindings may compete for registers in several independent arms.
    let mut proposals = Vec::new();
    let mut blue_proposals = Vec::new();
    let mut green_proposals = Vec::new();
    for ((kind, _, _), changes) in by_pair {
        let (proposals, family) = match kind {
            Pair::RedGreen => (&mut proposals, FAMILY),
            Pair::BlueRed => (&mut blue_proposals, FAMILY),
            Pair::GreenGreen => (&mut green_proposals, EXCHANGE_GREEN),
        };
        if changes.len() > 1 && kind != Pair::GreenGreen {
            let combined: Vec<_> = changes.iter().flatten().cloned().collect();
            proposals.push((cs(family), edit(source, &combined)));
        }
        for change in changes {
            proposals.push((cs(family), edit(source, &change)));
        }
    }
    proposals.truncate(8);
    blue_proposals.truncate(8);
    green_proposals.truncate(8);
    proposals.extend(blue_proposals);
    proposals.extend(green_proposals);
    rotations.truncate(8);
    proposals.extend(rotations);
    proposals.extend(paired_rotations);
    proposals.extend(green_blue_reuses);

    // The first vertex in a sibling arm can use the same green halfword
    // when the donor has no lifetime at all in this arm.
    let mut reused = BTreeSet::new();
    for site in &first_greens {
        for peer in &first_greens {
            if site.arm == peer.arm || site.arm.2 != peer.arm.2 || site.lane == peer.lane {
                continue;
            }
            let name: String = peer.lane.iter().collect();
            let word = re(&format!(r"\b{name}\b"));
            if word.search(&clean[site.arm.0..site.arm.1], 0).is_some()
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::from([peer.arm]),
                    site.arm,
                    &[site.live, peer.live],
                )
                || !reused.insert((site.write, peer.lane.clone()))
            {
                continue;
            }
            proposals.push((cs(REUSE_GREEN), edit(source, &[
                (site.write.0, site.write.1, peer.lane.clone()),
                (site.read.0, site.read.1, peer.lane.clone()),
            ])));
            if reused.len() == 8 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "exchange_overlay_rgb_carriers.variants" {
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

    const HEADER: &str = r#"typedef unsigned short u16;
typedef signed short s16;
typedef signed int s32;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;

    const RG_WITH_SPLIT_BLUE: &str = r#"void draw(void) {
u16 green;
u16 red;
u16 tail;
u16 second;
u16 third;
u16 secondBlue;
s16 thirdGreen;
switch (mode) {
case 0:
{
if (flags != 0x60) {
second = sample2;
third = sample3;
green = (u16) ((u32) (second & 0x7E0) >> 3);
red = ((u32) (third & 0xF800) >> 8);
thirdGreen = (u16) ((u32) (third & 0x7E0) >> 3);
secondBlue = (second & 0x1F) * 8;
tail = (u16) ((u32) (sample4 & 0x7E0) >> 3);
out->rg = (s16) (green + ((s32) (otherRed << 0x10) >> 8));
observe(secondBlue);
out++;
out->rg = (s16) (((u16)thirdGreen) + ((s32) (red << 0x10) >> 8));
out++;
out->rg = (s16) (tail + ((s32) (fourthRed << 0x10) >> 8));
out++;
}
}
break;
}
}
"#;

    #[test]
    fn rotates_rg_lanes_and_restores_the_split_blue_decode_order() {
        let before = concat!(
            "green = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "red = ((u32) (third & 0xF800) >> 8);\n",
            "thirdGreen = (u16) ((u32) (third & 0x7E0) >> 3);\n",
            "secondBlue = (second & 0x1F) * 8;\n"
        );
        let after = concat!(
            "tail = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "secondBlue = (second & 0x1F) * 8;\n",
            "green = ((u32) (third & 0xF800) >> 8);\n",
            "thirdGreen = (u16) ((u32) (third & 0x7E0) >> 3);\n"
        );
        let expected = RG_WITH_SPLIT_BLUE
            .replace(before, after)
            .replace("tail = (u16) ((u32) (sample4", "red = (u16) ((u32) (sample4")
            .replace("(green + ((s32) (otherRed", "(tail + ((s32) (otherRed")
            .replace("((s32) (red << 0x10)", "((s32) (green << 0x10)")
            .replace("(tail + ((s32) (fourthRed", "(red + ((s32) (fourthRed");
        let rotations: Vec<_> = variants(&cs(RG_WITH_SPLIT_BLUE), &cs("draw"), &cs(HEADER))
            .into_iter().filter(|(family, _)| *family == cs(ROTATE_RG)).collect();
        assert_eq!(rotations, [(cs(ROTATE_RG), cs(&expected))]);
    }

    #[test]
    fn rejects_unproven_color_moves() {
        for source in [
            RG_WITH_SPLIT_BLUE.replace("secondBlue = (second", "secondBlue = (third"),
            RG_WITH_SPLIT_BLUE.replace("secondBlue = (second", "thirdGreen = (second"),
            RG_WITH_SPLIT_BLUE.replace("red = ((u32)", "sample();\nred = ((u32)"),
            RG_WITH_SPLIT_BLUE.replace("observe(secondBlue);", "observe(secondBlue);\nobserve(tail);"),
            RG_WITH_SPLIT_BLUE.replace("second = sample2;", "escape(&second);\nsecond = sample2;"),
            RG_WITH_SPLIT_BLUE.replace("out++;\nout->rg", "out++;\nout++;\nout->rg"),
        ] {
            assert!(!variants(&cs(&source), &cs("draw"), &cs(HEADER)).iter()
                .any(|(family, _)| *family == cs(ROTATE_RG)));
        }
    }

    fn first_green_fixture() -> String {
        let arm = |case, name| format!(concat!(
            "case {0}:\n{{\nif (flags != 0x60) {{\n",
            "red = (u16) ((u32) (sample & 0xF800) >> 8);\n",
            "{1} = (u16) ((u32) (sample & 0x7E0) >> 3);\n",
            "out->rg = (s16) ({1} + ((s32) (red << 0x10) >> 8));\n",
            "out++;\n}}\n}}\nbreak;\n",
        ), case, name);
        format!("void draw(void) {{\nu16 green;\nu16 peer;\nu16 red;\nswitch (mode) {{\n{}{}}}\n}}\n",
                arm(0, "green"), arm(1, "peer"))
    }

    #[test]
    fn reuses_the_first_green_carrier_from_a_sibling_overlay() {
        let source = first_green_fixture();
        let expected = source.replacen("green = (u16)", "peer = (u16)", 1)
            .replacen("(green +", "(peer +", 1);
        let proposals = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(proposals.contains(&(cs(REUSE_GREEN), cs(&expected))));
    }

    #[test]
    fn keeps_the_donor_when_its_old_value_is_observed() {
        let source = first_green_fixture();
        let outside = source.replace("break;\n}\n}", "break;\n}\nconsume(peer);\n}");
        let shadow = source.replace("case 0:\n{\n", "case 0:\n{\nu16 peer;\n");
        let bypass = source.replace("case 0:\n{\n", "case 0:\n{\nif (skip) goto publish;\n")
            .replacen("out->rg =", "publish:\nout->rg =", 1);
        for rejected in [outside, shadow, bypass] {
            let expected = rejected.replacen("green = (u16)", "peer = (u16)", 1)
                .replacen("(green +", "(peer +", 1);
            assert!(!variants(&cs(&rejected), &cs("draw"), &cs(HEADER))
                .contains(&(cs(REUSE_GREEN), cs(&expected))));
        }
    }

    #[test]
    fn exchanges_two_green_halfwords_without_moving_either_store() {
        let source = first_green_fixture().replacen(
            "red = (u16)",
            "peer = (u16) ((u32) (nextSample & 0x7E0) >> 3);\nred = (u16)",
            1,
        ).replacen("out++;", concat!(
            "out++;\n",
            "out->rg = (s16) (peer + ((s32) (nextRed << 0x10) >> 8));\n",
            "out++;",
        ), 1);
        let (first, rest) = source.split_once("case 1:").unwrap();
        let (preamble, arm) = first.split_once("case 0:").unwrap();
        let replacement = arm.replace("peer", "placeholder")
            .replace("green", "peer").replace("placeholder", "green");
        let expected = format!("{preamble}case 0:{replacement}case 1:{rest}");
        let proposals = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(proposals.contains(&(cs(EXCHANGE_GREEN), cs(&expected))));

        for guarded in [
            source.replacen("out++;", "observe(peer);\nout++;", 1),
            source.replacen("out++;", "out++;\nout++;", 1),
        ] {
            assert!(variants(&cs(&guarded), &cs("draw"), &cs(HEADER))
                .iter().all(|(family, _)| *family != cs(EXCHANGE_GREEN)));
        }
    }

    #[test]
    fn reuses_a_signed_green_halfword_and_passes_the_old_binding_to_blue() {
        let source = first_green_fixture()
            .replace("u16 peer;", "s16 peer;")
            .replacen("green = (u16) ((u32) (sample & 0x7E0) >> 3);\n", concat!(
                "green = (u16) ((u32) (sample & 0x7E0) >> 3);\n",
                "blue = (sample & 0x1F) * 8;\n",
            ), 1)
            .replace("u16 red;", "u16 red;\nu16 blue;\ns32 packed;")
            .replacen("out++;", concat!(
                "packed = (s32) ((u32) blue << 0x10);\n",
                "out->ba = (s16) ((packed >> 8) + alpha.value);\n",
                "out++;",
            ), 1);
        let expected = source.replacen("green = (u16)", "peer = (u16)", 1)
            .replacen("(green +", "(peer +", 1)
            .replacen("blue = (sample", "green = (sample", 1)
            .replacen("(u32) blue <<", "(u32) green <<", 1);
        let proposals = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(proposals.contains(&(cs(REUSE_GREEN_BLUE), cs(&expected))));

        let observed = source.replacen("out->rg =", "observe(peer);\nout->rg =", 1);
        assert!(variants(&cs(&observed), &cs("draw"), &cs(HEADER)).iter()
            .all(|(family, _)| *family != cs(REUSE_GREEN_BLUE)));
    }

    fn arm(index: usize) -> String {
        format!(
            r#"case {index}:
{{
if (flags != 0x60) {{
red = ((u32) (first & 0xF800) >> 8);
green = (u16) ((u32) (second & 0x7E0) >> 3);
out->rg = (s16) (otherGreen + ((s32) (red << 0x10) >> 8));
out++;
out->rg = (s16) (green + ((s32) (otherRed << 0x10) >> 8));
out++;
}}
}}
break;
"#
        )
    }

    fn fixture() -> String {
        format!(
            "void draw(void) {{\nu16 red;\nu16 green;\nswitch (mode) {{\n{}{}\n}}\n}}\n",
            arm(0),
            arm(1)
        )
    }

    fn swizzle(part: &str) -> String {
        part.replace("red = ((", "green = ((")
            .replace("green = (u16)", "red = (u16)")
            .replace("red <<", "green <<")
            .replace("(green +", "(red +")
    }

    #[test]
    fn rotates_independent_green_blue_green_bindings() {
        let input = r#"void draw(void) {
u16 firstGreen;
u16 laterBlue;
u16 lastGreen;
switch (mode) {
case 0:
{
if (flags != 0x60) {
firstGreen = (u16) ((u32) (first & 0x7E0) >> 3);
laterBlue = (second & 0x1F) * 8;
lastGreen = (u16) ((u32) (last & 0x7E0) >> 3);
out->rg = (s16) (firstGreen + ((s32) (red << 0x10) >> 8));
out++;
out->ba = (s16) (alpha.value + ((s32) (laterBlue << 0x10) >> 8));
out++;
out++;
out->rg = (s16) (lastGreen + ((s32) (red << 0x10) >> 8));
}
}
break;
}
}
"#;
        let children = variants(&cs(input), &cs("draw"), &cs(HEADER));
        let rotated: Vec<_> = children
            .iter()
            .filter(|(family, _)| *family == cs(ROTATE))
            .collect();
        assert_eq!(rotated.len(), 2);
        let candidate: String = rotated[0].1.iter().collect();
        assert!(candidate.contains("lastGreen = (u16) ((u32) (first &"));
        assert!(candidate.contains("firstGreen = (second &"));
        assert!(candidate.contains("laterBlue = (u16) ((u32) (last &"));
        assert!(candidate.contains("->rg = (s16) (lastGreen +"));
        assert!(candidate.contains("(firstGreen << 0x10)"));
        assert!(candidate.contains("->rg = (s16) (laterBlue +"));
        let extra_use = input.replace("out++;\nout++;", "check(lastGreen);\nout++;\nout++;");
        assert!(variants(&cs(&extra_use), &cs("draw"), &cs(HEADER))
            .iter()
            .all(|(family, _)| *family != cs(ROTATE)));
    }

    #[test]
    fn exchanges_the_pair_in_each_independently_initialized_arm() {
        let input = fixture();
        let suggestions = variants(&cs(&input), &cs("draw"), &cs(HEADER));
        assert_eq!(suggestions.len(), 3);
        assert_eq!(suggestions[0], (cs(FAMILY), cs(&swizzle(&input))));
        assert_eq!(
            suggestions[1].1,
            cs(&input.replace(&arm(0), &swizzle(&arm(0))))
        );
        assert_eq!(
            suggestions[2].1,
            cs(&input.replace(&arm(1), &swizzle(&arm(1))))
        );
    }

    #[test]
    fn leaves_a_shadowed_binding_in_its_original_arm() {
        let first_arm = arm(0).replace("{\nif", "{\nShade red;\nif");
        let input = fixture().replace(&arm(0), &first_arm);
        let header = cs(&format!("{HEADER}typedef signed char Shade;\n"));
        let expected = input.replace(&arm(1), &swizzle(&arm(1)));
        assert_eq!(
            variants(&cs(&input), &cs("draw"), &header),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn exchanges_blue_high_and_the_next_red_high() {
        let first = r#"case 0:
{
if (flags != 0x60) {
red = ((u32) (first & 0xF800) >> 8);
blue = (second & 0x1F) * 8;
out->ba = (s16) (alpha.value + ((s32) (blue << 0x10) >> 8));
out->rg = (s16) (otherGreen + ((s32) (otherRed << 0x10) >> 8));
out++;
out->rg = (s16) (otherGreen + ((s32) (red << 0x10) >> 8));
out++;
}
}
break;
"#;
        let input = fixture()
            .replace("u16 green;", "u16 green;\nu16 blue;")
            .replace(&arm(0), first);
        let expected = first
            .replace("red = ((u32)", "blue = ((u32)")
            .replace("blue = (second", "red = (second")
            .replace("(blue <<", "(red <<")
            .replace(
                "out++;\nout->rg = (s16) (otherGreen + ((s32) (red <<",
                "out++;\nout->rg = (s16) (otherGreen + ((s32) (blue <<",
            );
        let suggestions = variants(&cs(&input), &cs("draw"), &cs(HEADER));
        assert_eq!(suggestions.len(), 2);
        assert_eq!(
            suggestions[0].1,
            cs(&input.replace(&arm(1), &swizzle(&arm(1))))
        );
        assert_eq!(suggestions[1].1, cs(&input.replace(first, &expected)));
        let no_advance = input.replace(
            first,
            &first.replace("out++;\nout->rg", "other++;\nout->rg"),
        );
        assert_eq!(
            variants(&cs(&no_advance), &cs("draw"), &cs(HEADER)).len(),
            1
        );
    }

    #[test]
    fn rejects_a_live_value_or_a_bypassed_capture() {
        for broken in [
            fixture().replace("out++;\n}", "out++;\nobserve(green);\n}"),
            fixture().replace("red = ((", "if (skip)\nred = (("),
            fixture().replace("u16 green;", "s16 green;"),
            fixture().replace("out++;\nout->rg", "other++;\nout->rg"),
        ] {
            assert!(variants(&cs(&broken), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
