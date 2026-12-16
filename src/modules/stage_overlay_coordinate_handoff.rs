//! Reuse an earlier overlay coordinate binding after its final read.
use std::collections::{BTreeMap, BTreeSet};

use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stage_overlay_coordinate_handoff";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 147,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 7) * 0x10;") || !contains(source, "->t = ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let fields = re_m(r"^#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*").find_all(&context);
    let arch = cs("mips");
    if fields.len() != 1
        || group(&context, &fields[0], 0) != cs(FIELD)
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || [
            ("s8", 8, true, r"signed\s+char"),
            ("u8", 8, false, r"unsigned\s+char"),
            ("s16", 16, true, r"(?:signed\s+)?short(?:\s+int)?"),
            ("u16", 16, false, r"unsigned\s+short(?:\s+int)?"),
        ]
        .into_iter()
        .any(|(ty, width, signed, primitive)| {
            re(&format!(r"\btypedef\s+{primitive}\s+{ty}\s*;"))
                .find_all(&context)
                .len()
                != 1
                || re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{ty}\b"))
                    .search(&context, 0)
                    .is_some()
                || scalar(&cs(ty), &context, Some(&arch), &[]) != Some((width, signed))
        })
    {
        return vec![];
    }

    let defines = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*").find_all(&context);
    let control = re(r"\b(?:goto|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if defines
        .iter()
        .any(|hit| control.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let last_load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, 7\) \* 0x10;\r?$"
    ));
    let mut groups: BTreeMap<(Text, Text), Vec<Vec<Edit>>> = BTreeMap::new();

    for gate in finditer(&gate, clean, part.opening + 1, part.end) {
        let (opening, from) = span(&gate, 1);
        let Some(arm) = arm_at(&scopes, opening) else {
            continue;
        };
        let Some(end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
        else {
            continue;
        };
        let binding = |word: &[char], ty, sites: [(usize, usize); 2]| {
            let spelling = spelling(word);
            let token = re(&format!(r"\b{spelling}\b"));
            if address_taken(part.body(), word)
                || defines
                    .iter()
                    .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
                || !declared(&part, word, sites[0].0, &header)
                    .is_some_and(|(kind, stars)| kind == cs(ty) && stars.is_empty())
                || finditer(&token, clean, from, end)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .ne(sites)
            {
                return None;
            }
            let plain = re_m(&format!(r"^[ \t]*{ty}[ \t]+({spelling});\r?$"));
            let outer: Vec<_> = finditer(&plain, clean, part.opening + 1, arm.0)
                .iter()
                .map(|hit| span(hit, 1).0)
                .filter(|at| depth_at(clean, part.opening + 1, *at) == 0)
                .collect();
            let [binding] = outer.as_slice() else {
                return None;
            };
            let declarations = re_m(&format!(r"^[ \t]*(?:s16|u16)[ \t]+({spelling});"));
            let (flow, offset) = arm_flow(&clean[arm.0..arm.1], word)?;
            if declarations.search(&clean[arm.0..arm.1], 0).is_some()
                || !independent_arms(&part, &ranges, word, *binding, &token, &declarations)
                || !confines_live_range(
                    &flow,
                    word,
                    offset + sites[0].0 - arm.0,
                    offset + end - arm.0,
                )
            {
                return None;
            }
            initialized_region(clean, arm, sites[0].0, sites[1].0)
        };

        for load in finditer(&last_load, clean, from, end) {
            let source_slot = group(clean, &load, 1);
            let slot_name = spelling(source_slot);
            let texture = spelling(group(clean, &load, 2));
            let last_store = re_m(&format!(r"^([ \t]*)({IDENT})->t = ({slot_name});\r?$"));
            let stores = finditer(&last_store, clean, span(&load, 0).1, end);
            let [store] = stores.as_slice() else { continue };
            let use_site = span(store, 3);
            let Some(source_region) = binding(source_slot, "u16", [span(&load, 1), use_site])
            else {
                continue;
            };
            let (line, stop) = span(store, 0);
            let cursor_at = span(store, 2).0;
            let Some(copy_region) = initialized_region(clean, arm, cursor_at, use_site.0) else {
                continue;
            };
            if clean[line..stop] != source[line..stop] {
                continue;
            }

            let cursor = spelling(group(clean, store, 2));
            let first_load = re_m(&format!(
                r"^[ \t]*({IDENT}) = M2C_FIELD\({texture}, u8 \*, [03]\) \* 0x10;\r?$"
            ));
            let advance = re_m(&format!(r"^[ \t]*{cursor}\+\+;"));
            for previous in finditer(&first_load, clean, from, line) {
                let destination = group(clean, &previous, 1);
                let coordinate = spelling(destination);
                let first_store = re_m(&format!(
                    r"^[ \t]*(?:{cursor}->t|\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\)) = ({coordinate});\r?$"
                ));
                let earlier = finditer(&first_store, clean, span(&previous, 0).1, line);
                let [earlier] = earlier.as_slice() else {
                    continue;
                };
                let Some(destination_region) =
                    binding(destination, "s16", [span(&previous, 1), span(earlier, 1)])
                else {
                    continue;
                };
                if !matches!(
                    finditer(&advance, clean, span(earlier, 0).1, line).len(),
                    2 | 3
                ) || !jumps_stay_in_arm(
                    clean,
                    part.opening + 1,
                    part.end,
                    &scopes,
                    &BTreeSet::from([arm]),
                    arm,
                    &[source_region, destination_region, copy_region],
                ) {
                    continue;
                }

                // The earlier vertex has consumed its coordinate. The new one
                // is at most 4080, so assigning it to this signed short is exact.
                let indent = spelling(group(clean, store, 1));
                let copied = cs(&format!("{indent}{coordinate} = {slot_name};\n"));
                groups
                    .entry((source_slot.to_vec(), destination.to_vec()))
                    .or_default()
                    .push(vec![
                        (line, line, copied),
                        (use_site.0, use_site.1, destination.to_vec()),
                    ]);
            }
        }
    }

    let mut proposals = vec![];
    for changes in groups.into_values() {
        if changes.len() > 1 {
            let mut combined: Vec<_> = changes.iter().flatten().cloned().collect();
            combined.sort_by_key(|&(a, b, _)| (a, b));
            if combined
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 <= pair[1].0)
            {
                proposals.push((cs(FAMILY), edit(source, &combined)));
            }
        }
        proposals.extend(
            changes
                .into_iter()
                .map(|edits| (cs(FAMILY), edit(source, &edits))),
        );
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "stage_overlay_coordinate_handoff.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef unsigned short u16;";
    const ARM: &str = r#"case 0:
{
if (mode != 0x60) {
prior = M2C_FIELD(texture, u8 *, 0) * 0x10;
last = M2C_FIELD(texture, u8 *, 7) * 0x10;
*(s16 *)((u8 *)output + 8) = prior;
output++;
output++;
output++;
output->s = position;
output->t = last;
}
}
break;
"#;

    fn fixture(arms: &str) -> String {
        format!("{FIELD}\nvoid draw(int mode) {{\ns16 prior;\nu16 last;\nswitch (mode) {{\n{arms}}}\n}}\n")
    }

    fn propose(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("draw"), &cs(HEADER))
    }

    #[test]
    fn stages_each_independent_handoff_and_the_combined_candidate() {
        let second = ARM
            .replace("case 0:", "case 1:")
            .replace("u8 *, 0", "u8 *, 3")
            .replace("*(s16 *)((u8 *)output + 8) = prior;", "output->t = prior;")
            .replacen("output++;\n", "", 1);
        let source = fixture(&format!("{ARM}{second}"));
        let result = propose(&source);
        assert_eq!(result.len(), 3);
        let combined = spelling(&result[0].1);
        assert_eq!(
            combined
                .matches("prior = last;\noutput->t = prior;")
                .count(),
            2
        );
    }

    #[test]
    fn refuses_a_live_binding_an_escape_or_an_unbraced_store() {
        for arm in [
            ARM.replace("{\nif", "{\ns16 prior;\nif"),
            ARM.replace("output->t = last;", "output->t = last;\nread(prior);"),
            ARM.replace("output->t = last;", "save(&prior);\noutput->t = last;"),
            ARM.replace("output->t = last;", "if (mode)\noutput->t = last;"),
        ] {
            assert!(propose(&fixture(&arm)).is_empty());
        }
    }
}
