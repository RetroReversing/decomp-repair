//! Exchange two initialized shade carriers across adjacent overlay vertices.
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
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

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ROTATE],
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
    let mut by_pair: BTreeMap<(bool, Text, Text), Vec<Vec<Edit>>> = BTreeMap::new();
    let mut rotations = Vec::new();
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
        let red_green = stores
            .windows(2)
            .map(|adjacent| (false, &adjacent[0], &adjacent[1]));
        let blue_red = blue_stores.iter().flat_map(|blue| {
            stores
                .iter()
                .filter(move |red| span(blue, 0).1 <= span(red, 0).0)
                .map(move |red| (true, blue, red))
        });
        for (blue, first, next) in red_green.chain(blue_red) {
            let next_component = if blue { 3 } else { 2 };
            let first_component = if blue { 2 } else { 3 };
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
            let first_value = if blue { &blue_value } else { &red_value };
            let next_value = if blue { &red_value } else { &green_value };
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
                .entry((blue, first_lane.to_vec(), next_lane.to_vec()))
                .or_default()
                .push(vec![
                    (first_write.0, first_write.1, next_lane.to_vec()),
                    (first_use.0, first_use.1, next_lane.to_vec()),
                    (next_write.0, next_write.1, first_lane.to_vec()),
                    (next_use.0, next_use.1, first_lane.to_vec()),
                ]);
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
    for ((blue, _, _), changes) in by_pair {
        let proposals = if blue {
            &mut blue_proposals
        } else {
            &mut proposals
        };
        if changes.len() > 1 {
            let combined: Vec<_> = changes.iter().flatten().cloned().collect();
            proposals.push((cs(FAMILY), edit(source, &combined)));
        }
        for change in changes {
            proposals.push((cs(FAMILY), edit(source, &change)));
        }
    }
    proposals.truncate(8);
    blue_proposals.truncate(8);
    proposals.extend(blue_proposals);
    rotations.truncate(8);
    proposals.extend(rotations);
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
