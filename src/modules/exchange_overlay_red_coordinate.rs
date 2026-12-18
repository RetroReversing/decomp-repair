//! Exchange bounded overlay color and texture-coordinate bindings.
use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::enclosing_block;
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
type Edit = (usize, usize, Text);
type Site = (usize, usize);
const FAMILY: &str = "exchange_overlay_red_coordinate";
const BLUE: &str = "exchange_overlay_blue_coordinate";
const GREEN: &str = "exchange_overlay_green_coordinate";
const COUPLED: &str = "rotate_overlay_green_blue_coordinate";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GREEN, BLUE, COUPLED],
    needs: &["source", "name", "header"],
    order: 146,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let has_red_or_green = (contains(source, "& 0xF800) >> 8);")
        || contains(source, "& 0x7E0) >> 3);"))
        && contains(source, "->rg = (s16)");
    let has_blue = contains(source, "& 0x1F) * 8;")
        && (contains(source, "->ba = (s16)") || contains(source, "->ba,"));
    if !has_red_or_green && !has_blue {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let field = re_m(r"^#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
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
            ("s8", (8, true), r"signed\s+char"),
            ("u8", (8, false), r"unsigned\s+char"),
            ("s16", (16, true), r"(?:signed\s+)?short(?:\s+int)?"),
            ("u16", (16, false), r"unsigned\s+short(?:\s+int)?"),
            ("s32", (32, true), r"(?:signed\s+int|int|signed)"),
            ("u32", (32, false), r"unsigned(?:\s+int)?"),
        ]
        .into_iter()
        .any(|(kind, width, primitive)| {
            re(&format!(r"\btypedef\s+{primitive}\s+{kind}\s*;"))
                .find_all(&context)
                .len()
                != 1
                || re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{kind}\b"))
                    .search(&context, 0)
                    .is_some()
                || scalar(&cs(kind), &context, Some(&arch), &[]) != Some(width)
        })
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*").find_all(&context);
    let control = re(r"\b(?:goto|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if definitions
        .iter()
        .any(|hit| control.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let outer = |value: &[char], kind: &str, at: usize, arm_start: usize| {
        let token = re(&format!(r"\b{}\b", spelling(value)));
        if address_taken(part.body(), value)
            || definitions
                .iter()
                .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
            || !declared(&part, value, at, &header)
                .is_some_and(|(ty, stars)| ty == cs(kind) && stars.is_empty())
        {
            return None;
        }
        let declaration = re_m(&format!(r"^[ \t]*{kind}[ \t]+({});\r?$", spelling(value)));
        let declarations: Vec<_> = finditer(&declaration, clean, part.opening + 1, arm_start)
            .iter()
            .map(|hit| span(hit, 1).0)
            .filter(|&at| depth_at(clean, part.opening + 1, at) == 0)
            .collect();
        let [binding] = declarations.as_slice() else {
            return None;
        };
        Some(*binding)
    };
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let normalization = re(
        r"\bstatic\s+__inline__\s+s16\s+normalizeVertexHalfword\(s32 value\)\s*\{\s*value = \(s32\)\(\(u32\)value << 16\);\s*value >>= 16;\s*return value;\s*\}",
    );
    let helper = re(r"\bnormalizeVertexHalfword\b");
    let calls = re(r"->s\s*=\s*normalizeVertexHalfword\(");
    // Every use in the candidate must refer to the ordinary s32-argument
    // helper. Exclude macro expansion and any declaration that could shadow it.
    let cast_normalization = re(
        r"\bstatic\s+__inline__\s+s16\s+normalizeVertexHalfword\(s32 value\)\s*\{\s*return\s+\(s16\)\s*\(u16\)\s*value;\s*\}",
    );
    let helper_is_direct = helper.find_all(&context).len() == 1
        && helper.find_all(part.body()).len() == calls.find_all(part.body()).len();
    let green_enabled = helper_is_direct && normalization.find_all(&context).len() == 1;
    let fourth_green_enabled = helper_is_direct
        && (green_enabled || cast_normalization.find_all(&context).len() == 1);
    let payload_definition = re(&format!(
        concat!(
            r"\bstatic\s+__inline__\s+void\s+({id})\(",
            r"s16 \*({id}), s16 \*({id}), u16 ({id}), u8 ({id}), u16 ({id}), u16 ({id})\)\s*\{{",
            r"\s*\*\3 = \(s16\) \(\(\(s32\) \(\6 << 0x10\) >> 8\) \+ \7\);",
            r"\s*\*\2 = \(s16\) \(\(\(s32\) \(\4 << 0x10\) >> 8\) \+ \5\);\s*\}}"
        ),
        id = IDENT,
    ));
    let payloads: Vec<_> = finditer(&payload_definition, &context, 0, context.len()).iter()
        .map(|hit| spelling(group(&context, hit, 1)))
        .filter(|name| {
            let word = re(&format!(r"\b{name}\b"));
            let call = re(&format!(r"\b{name}\s*\("));
            word.find_all(&context).len() == 1
                && word.find_all(part.body()).len() == call.find_all(part.body()).len()
        })
        .collect();
    let mut idle_coordinates = Vec::new();
    if fourth_green_enabled && contains(part.body(), " >>= 8;") {
        let body = part.body();
        let mut counts = BTreeMap::new();
        for matched in re(&format!(r"\b{IDENT}\b")).find_all(body) {
            *counts.entry(group(body, &matched, 0)).or_insert(0) += 1;
        }
        idle_coordinates = locals_for(&part)
            .iter()
            .filter(|decl| {
                decl.type_(&part) == cs("s16") && counts.get(decl.name(&part)) == Some(&1)
            })
            .map(|decl| decl.name(&part).to_vec())
            .collect();
        // Prefer unused halfwords whose names end in the coordinate byte index.
        idle_coordinates.sort_by_key(|name| name.last() != Some(&'6'));
    }
    let mut coupled = Vec::new();
    let mut result = vec![];
    let mut blue_groups: BTreeMap<(Text, Text), Vec<Vec<Edit>>> = BTreeMap::new();
    let mut reusable: Vec<(Text, Scope, [Site; 2])> = Vec::new();
    for entry in finditer(&gate, clean, part.opening + 1, part.end) {
        let (opening, from) = span(&entry, 1);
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
        if !idle_coordinates.is_empty() && coupled.len() < 8 {
            let green_decode = re_m(&format!(
                r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\);\r?$"
            ));
            let blue_decode = re_m(&format!(
                r"^[ \t]*({IDENT}) = \({IDENT} & 0x1F\) \* 8;\r?$"
            ));
            let green_pack = re_m(&format!(
                r"^[ \t]*({IDENT})->rg = \(s16\) \(\(\(s32\) \(\(\(u16\)[ \t]*{IDENT}\) << 0x10\) >> 8\) \+ ({IDENT})\);\r?$"
            ));
            let split_blue = re_m(&format!(
                concat!(
                    r"^[ \t]*s32 ({i}) = \(s32\) \(\(u32\) ({i}) << 0x10\);\r?\n",
                    r"[ \t]*\1 >>= 8;\r?\n",
                    r"[ \t]*({i})->ba = \(s16\) \({i} \+ \1\);\r?$"
                ),
                i = IDENT,
            ));
            let s_load = re_m(&format!(
                r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 6\) \* 0x10;\r?$"
            ));
            let s_store = re_m(&format!(
                r"^[ \t]*({IDENT})->s = normalizeVertexHalfword\(({IDENT})\);\r?$"
            ));
            let words = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
            let sites = |name: &[char], start, end| {
                finditer(&words(name), clean, start, end)
                    .iter()
                    .map(|matched| span(matched, 0))
                    .collect::<Vec<_>>()
            };
            let lifetime = |name: &[char], bind, initial, final_use, kind| {
                let token = words(name);
                let declarations = re_m(&format!(
                    r"^[ \t]*{kind}[ \t]+({});", spelling(name)
                ));
                if sites(name, from, end) != [initial, final_use]
                    || !independent_arms(&part, &ranges, name, bind, &token, &declarations)
                {
                    return None;
                }
                let (flow, offset) = arm_flow(&clean[arm.0..arm.1], name)?;
                if !confines_live_range(
                    &flow, name, offset + from - arm.0, offset + end - arm.0,
                ) {
                    return None;
                }
                initialized_region(clean, arm, initial.0, final_use.0)
            };
            for green_store in finditer(&green_pack, clean, from, end) {
                let proposal = || {
                    let green_use = span(&green_store, 2);
                    let green = group(clean, &green_store, 2);
                    let cursor = group(clean, &green_store, 1);
                    let blue_stores: Vec<_> = finditer(&split_blue, clean, span(&green_store, 0).1, end)
                        .into_iter().filter(|hit| group(clean, hit, 3) == cursor).collect();
                    let [blue_store] = blue_stores.as_slice() else { return None };
                    let coordinates: Vec<_> = finditer(&s_store, clean, span(blue_store, 0).1, end)
                        .into_iter().filter(|hit| group(clean, hit, 1) == cursor).collect();
                    let [coordinate_store] = coordinates.as_slice() else { return None };
                    let increment = re_m(&format!(r"^[ \t]*{}\+\+;\r?$", spelling(cursor)));
                    if [(&green_store, blue_store), (blue_store, coordinate_store)]
                        .into_iter().any(|(before, after)| {
                            finditer(&increment, clean, span(before, 0).1, span(after, 0).0).len() != 1
                        })
                    {
                        return None;
                    }
                    let blue = group(clean, blue_store, 2);
                    let blue_use = span(blue_store, 2);
                    let coordinate = group(clean, coordinate_store, 2);
                    let coordinate_use = span(coordinate_store, 2);
                    if [green, blue, coordinate].into_iter().collect::<BTreeSet<_>>().len() != 3 {
                        return None;
                    }
                    let green_sites: Vec<_> = finditer(&green_decode, clean, from, green_use.0)
                        .into_iter().filter(|hit| group(clean, hit, 1) == green).collect();
                    let [green_def] = green_sites.as_slice() else { return None };
                    let green_write = span(green_def, 1);
                    let blue_sites: Vec<_> = finditer(&blue_decode, clean, green_write.1, green_use.0)
                        .into_iter().filter(|hit| group(clean, hit, 1) == blue).collect();
                    let [blue_def] = blue_sites.as_slice() else { return None };
                    let blue_write = span(blue_def, 1);
                    let coordinate_sites: Vec<_> = finditer(&s_load, clean, blue_write.1, green_use.0)
                        .into_iter().filter(|hit| group(clean, hit, 1) == coordinate).collect();
                    let [coordinate_def] = coordinate_sites.as_slice() else { return None };
                    let coordinate_write = span(coordinate_def, 1);
                    let declaration = re_m(&format!(
                        r"^[ \t]*s16[ \t]+({});[ \t]*\r?\n", spelling(blue)
                    ));
                    let blue_declarations = finditer(&declaration, clean, from, green_write.0);
                    let [blue_declaration] = blue_declarations.as_slice() else { return None };
                    let blue_binding = span(blue_declaration, 1);
                    if sites(blue, part.opening + 1, part.end) != [blue_binding, blue_write, blue_use]
                        || enclosing_block(clean, blue_binding.0 as isize, arm.0 as isize) != Some(opening as isize)
                        || address_taken(part.body(), blue)
                        || definitions.iter().any(|hit| words(blue).search(group(&context, hit, 0), 0).is_some())
                        || !declared(&part, blue, blue_write.0, &header)
                            .is_some_and(|(ty, stars)| ty == cs("s16") && stars.is_empty())
                    {
                        return None;
                    }
                    let green_binding = outer(green, "u16", green_write.0, arm.0)?;
                    let coordinate_binding = outer(coordinate, "s16", coordinate_write.0, arm.0)?;
                    let regions = [
                        lifetime(green, green_binding, green_write, green_use, "u16")?,
                        lifetime(coordinate, coordinate_binding, coordinate_write, coordinate_use, "s16")?,
                        initialized_region(clean, arm, blue_write.0, blue_use.0)?,
                    ];
                    if !jumps_stay_in_arm(
                        clean, part.opening + 1, part.end, &scopes, &BTreeSet::from([arm]), arm, &regions,
                    ) || [green, blue, coordinate].into_iter().any(|name| {
                        super::integer_repair_support::macro_argument_mentions(&context, part.body(), &words(name))
                    }) {
                        return None;
                    }
                    let blue_remove = span(blue_declaration, 0);
                    let changes = [
                        (green_write, coordinate), (green_use, coordinate),
                        (blue_write, green), (blue_use, green),
                    ];
                    let replaceable = [blue_remove, coordinate_write, coordinate_use]
                        .into_iter().chain(changes.iter().map(|(site, _)| *site))
                        .all(|(a, b)| source[a..b] == clean[a..b]);
                    replaceable.then(|| (blue_remove, coordinate_write, coordinate_use, changes))
                };
                let Some((blue_remove, coordinate_write, coordinate_use, changes)) = proposal() else {
                    continue;
                };
                for idle in &idle_coordinates {
                    if outer(idle, "s16", coordinate_write.0, arm.0).is_none()
                        || super::integer_repair_support::macro_argument_mentions(
                            &context, part.body(), &words(idle),
                        )
                    {
                        continue;
                    }
                    // A masked shade is at most 252. The unsigned byte
                    // coordinate times sixteen is at most 4080.
                    let mut edits: Vec<_> = changes.iter().map(|((a, b), value)| (*a, *b, value.to_vec())).collect();
                    edits.extend([
                        (blue_remove.0, blue_remove.1, Vec::new()),
                        (coordinate_write.0, coordinate_write.1, idle.clone()),
                        (coordinate_use.0, coordinate_use.1, idle.clone()),
                    ]);
                    coupled.push((cs(COUPLED), edit(source, &edits)));
                    if coupled.len() == 8 {
                        break;
                    }
                }
                if coupled.len() == 8 {
                    break;
                }
            }
        }
        for (family, channel, byte) in [
            (FAMILY, r"0xF800\) >> 8", 3),
            (FAMILY, r"0xF800\) >> 8", 0),
            (FAMILY, r"0xF800\) >> 8", 2),
            (GREEN, r"0x7E0\) >> 3", 4),
            (GREEN, r"0x7E0\) >> 3", 6),
            (BLUE, "", 5),
        ] {
            let green = family == GREEN;
            let fourth_green = green && byte == 6;
            if green && !(if fourth_green { fourth_green_enabled } else { green_enabled }) {
                continue;
            }
            let blue = family == BLUE;
            let decode = if blue {
                re_m(&format!(r"^[ \t]*({IDENT}) = \({IDENT} & 0x1F\) \* 8;\r?$"))
            } else {
                re_m(&format!(
                    r"^[ \t]*({IDENT}) = \((u16)\) \(\(u32\) \({IDENT} & {channel}\);\r?$"
                ))
            };
            let location = re_m(&format!(
                r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, {byte}\) \* 0x10;\r?$"
            ));
            for seed in finditer(&decode, clean, from, end) {
                let color = group(clean, &seed, 1);
                let color_name = spelling(color);
                let color_at = span(&seed, 1);

                let color_type = if blue || green || byte == 2 {
                    "u16"
                } else {
                    "s32"
                };
                let Some(color_binding) = outer(color, color_type, color_at.0, arm.0) else {
                    continue;
                };

                let pack = if blue {
                    re_m(&format!(
                        r"^[ \t]*({IDENT})->ba = \(s16\) \({IDENT}(?:\.{IDENT})? \+ \(\(s32\) \(({color_name}) << 0x10\) >> 8\)\);\r?$"
                    ))
                } else if green {
                    re_m(&format!(
                        r"^[ \t]*({IDENT})->rg = \(s16\) \(({color_name}) \+ \(\(s32\) \({IDENT} << 0x10\) >> 8\)\);\r?$"
                    ))
                } else {
                    re_m(&format!(
                        r"^[ \t]*({IDENT})->rg = \(s16\) \({IDENT} \+ \(\(s32\) \(({color_name}) << 0x10\) >> 8\)\);\r?$"
                    ))
                };
                let after_seed = span(&seed, 0).1;
                let mut packs = finditer(&pack, clean, after_seed, end);
                let through_helper = blue && packs.is_empty();
                if through_helper {
                    for callee in &payloads {
                        let call = re_m(&format!(
                            r"^[ \t]*{callee}\((?&)({IDENT})->ba, (?&)\1->rg, ({color_name}), {IDENT}(?:\.{IDENT})?, (?:\(u16\) )?{IDENT}, {IDENT}\);\r?$"
                        ));
                        packs.extend(finditer(&call, clean, after_seed, end));
                    }
                }
                let [read] = packs.as_slice() else { continue };
                let color_use = span(read, 2);
                let color_token = re(&format!(r"\b{color_name}\b"));
                let color_decls = re_m(&format!(r"^[ \t]*(?:s32|u16)[ \t]+({color_name});"));
                if finditer(&color_token, clean, from, end)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .ne([color_at, color_use])
                    || !independent_arms(
                        &part,
                        &ranges,
                        color,
                        color_binding,
                        &color_token,
                        &color_decls,
                    )
                {
                    continue;
                }

                let Some(color_region) = initialized_region(clean, arm, color_at.0, color_use.0)
                else {
                    continue;
                };
                let lifetime = |word: &[char], begin| {
                    arm_flow(&clean[arm.0..arm.1], word).is_some_and(|(flow, offset)| {
                        confines_live_range(
                            &flow,
                            word,
                            offset + begin - arm.0,
                            offset + end - arm.0,
                        )
                    })
                };
                if blue
                    && !through_helper
                    && lifetime(color, color_at.0)
                    && jumps_stay_in_arm(
                        clean,
                        part.opening + 1,
                        part.end,
                        &scopes,
                        &BTreeSet::from([arm]),
                        arm,
                        &[color_region],
                    )
                {
                    reusable.push((color.to_vec(), arm, [color_at, color_use]));
                }
                let cursor = spelling(group(clean, read, 1));
                for load in finditer(&location, clean, span(&seed, 0).1, color_use.0) {
                    let uv = group(clean, &load, 1);
                    let uv_name = spelling(uv);
                    let uv_at = span(&load, 1);

                    let word = re(&format!(r"\b{uv_name}\b"));
                    let (uv_binding, uv_type) = if fourth_green {
                        let declarations = re_m(&format!(r"^[ \t]*u16[ \t]+({uv_name});[ \t]*\r?$"));
                        let locals = finditer(&declarations, clean, from, uv_at.0);
                        let [declaration] = locals.as_slice() else { continue };
                        let local = span(declaration, 1).0;
                        if enclosing_block(clean, local as isize, arm.0 as isize) != Some(opening as isize)
                            || declarations.find_all(part.body()).len() != 1
                            || word.find_all(part.body()).len() != 3
                            || address_taken(part.body(), uv)
                            || definitions.iter().any(|hit| word.search(group(&context, hit, 0), 0).is_some())
                            || !declared(&part, uv, uv_at.0, &header)
                                .is_some_and(|(ty, stars)| ty == cs("u16") && stars.is_empty())
                        {
                            continue;
                        }
                        (local, "u16")
                    } else {
                        let mut kind = "s16";
                        let mut binding = outer(uv, kind, uv_at.0, arm.0);
                        if blue && binding.is_none() {
                            kind = "u16";
                            binding = outer(uv, kind, uv_at.0, arm.0);
                        }
                        let Some(binding) = binding else { continue };
                        (binding, kind)
                    };

                    let store = match byte {
                        0 => re_m(&format!(
                            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = ({uv_name});\r?$"
                        )),
                        2 => re_m(&format!(r"^[ \t]*{cursor}->s = \(s16\)\s*({uv_name});\r?$")),
                        5 if uv_type == "u16" && !through_helper => re_m(&format!(
                            r"^[ \t]*{cursor}->t = \(s16\)\s*({uv_name});\r?$"
                        )),
                        3 | 5 => re_m(&format!(r"^[ \t]*{cursor}->t = ({uv_name});\r?$")),
                        6 => re_m(&format!(
                            r"^[ \t]*{cursor}->s = normalizeVertexHalfword\(\(\(s16\)({uv_name})\)\);\r?$"
                        )),
                        _ => re_m(&format!(
                            r"^[ \t]*{cursor}->s = normalizeVertexHalfword\(({uv_name})\);\r?$"
                        )),
                    };
                    let (start, stop) = if byte == 3 || blue || fourth_green {
                        (color_use.1, end)
                    } else {
                        (span(&load, 0).1, color_use.0)
                    };
                    let stores = finditer(&store, clean, start, stop);
                    let [write] = stores.as_slice() else { continue };
                    let uv_use = span(write, 1);
                    let uv_decls = re_m(&format!(r"^[ \t]*{uv_type}[ \t]+({uv_name});"));
                    if through_helper && [&color_token, &word].into_iter().any(|local| {
                        super::integer_repair_support::macro_argument_mentions(&context, part.body(), local)
                    }) {
                        continue;
                    }
                    let local_decl = fourth_green.then_some((uv_binding, uv_binding + uv.len()));
                    if finditer(&word, clean, from, end)
                        .iter()
                        .map(|hit| span(hit, 0))
                        .ne(local_decl.into_iter().chain([uv_at, uv_use]))
                        || (!fourth_green
                            && !independent_arms(&part, &ranges, uv, uv_binding, &word, &uv_decls))
                    {
                        continue;
                    }

                    let Some(uv_region) = initialized_region(clean, arm, uv_at.0, uv_use.0) else {
                        continue;
                    };
                    if !lifetime(color, color_at.0)
                        || (!fourth_green && !lifetime(uv, uv_at.0))
                        || (fourth_green && uv_region.1 != end)
                        || !jumps_stay_in_arm(
                            clean,
                            part.opening + 1,
                            part.end,
                            &scopes,
                            &BTreeSet::from([arm]),
                            arm,
                            &[color_region, uv_region],
                        )
                    {
                        continue;
                    }
                    // Decoded color is at most 252 and the coordinate is at most 4080.
                    // Either binding represents both values exactly.

                    let mut changes = vec![
                        (color_at.0, color_at.1, uv.to_vec()),
                        (uv_at.0, uv_at.1, color.to_vec()),
                        (color_use.0, color_use.1, uv.to_vec()),
                        (uv_use.0, uv_use.1, color.to_vec()),
                    ];
                    if !blue && !fourth_green {
                        let (cast_start, cast_end) = span(&seed, 2);
                        changes.push((cast_start, cast_end, cs("s16")));
                    }
                    if changes
                        .iter()
                        .all(|(a, b, _)| source[*a..*b] == clean[*a..*b])
                    {
                        if blue && !through_helper {
                            blue_groups
                                .entry((color.to_vec(), uv.to_vec()))
                                .or_default()
                                .push(changes.clone());
                        }
                        result.push((cs(family), edit(source, &changes)));
                    }
                }
            }
        }
    }
    for ((color, uv), groups) in blue_groups {
        if groups.len() < 2 {
            continue;
        }
        let mut combined: Vec<_> = groups.into_iter().flatten().collect();
        let disjoint = |edits: &mut Vec<Edit>| {
            edits.sort_by_key(|(a, _, _)| *a);
            edits.windows(2).all(|pair| pair[0].1 <= pair[1].0)
        };
        if !disjoint(&mut combined) {
            continue;
        }
        result.push((cs(BLUE), edit(source, &combined)));
        let uv_word = re(&format!(r"\b{}\b", spelling(&uv)));
        // The same coordinate binding can carry blue in an arm that never
        // mentions the coordinate. Its first use is the new assignment.
        let shared: Vec<_> = reusable
            .iter()
            .filter(|(name, arm, sites)| {
                *name == color
                    && uv_word.search(&clean[arm.0..arm.1], 0).is_none()
                    && outer(&uv, "s16", sites[0].0, arm.0).is_some()
                    && sites.iter().all(|&(a, b)| source[a..b] == clean[a..b])
            })
            .flat_map(|(_, _, sites)| sites.iter().map(|&(a, b)| (a, b, uv.clone())))
            .collect();
        if !shared.is_empty() {
            combined.extend(shared);
            if disjoint(&mut combined) {
                result.push((cs(BLUE), edit(source, &combined)));
            }
        }
    }
    result.extend(coupled);
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "exchange_overlay_red_coordinate.variants" {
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

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(int mode) {
s16 coordinate;
s32 red;
u16 encoded;
switch (mode) {
case 1:
{
if (mode != 0x60) {
encoded = 0xF8;
red = (u16) ((u32) (encoded & 0xF800) >> 8);
coordinate = M2C_FIELD(texture, u8 *, 3) * 0x10;
output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
output++;
output->t = coordinate;
}
}
break;
case 2:
{
u16 red;
red = 0;
output->rg = red;
coordinate = 0;
output->t = coordinate;
}
break;
}
}
"#;

    #[test]
    fn rotates_overlay_green_blue_and_fourth_s_together() {
        let original = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
static __inline__ s16 normalizeVertexHalfword(s32 value) {
    return (s16)(u16)value;
}
void f(int mode) {
u16 green;
s16 fourth;
s16 idle6;
u16 wordA;
u16 wordB;
u16 red;
u8 alpha;
switch (mode) {
case 1:
{
if (mode != 0x60) {
s16 blue;
green = (u16) ((u32) (wordA & 0x7E0) >> 3);
blue = (wordB & 0x1F) * 8;
fourth = M2C_FIELD(texture, u8 *, 6) * 0x10;
cursor->rg = (s16) (((s32) (((u16) red) << 0x10) >> 8) + green);
cursor++;
{
s32 packed = (s32) ((u32) blue << 0x10);
packed >>= 8;
cursor->ba = (s16) (alpha + packed);
}
cursor++;
cursor->s = normalizeVertexHalfword(fourth);
}
}
break;
}
}
"#;
        let expected = original
            .replace("s16 blue;\n", "")
            .replace("green = (u16)", "fourth = (u16)")
            .replace("+ green);", "+ fourth);")
            .replace("blue = (wordB", "green = (wordB")
            .replace("(u32) blue <<", "(u32) green <<")
            .replace("fourth = M2C_FIELD", "idle6 = M2C_FIELD")
            .replace("normalizeVertexHalfword(fourth)", "normalizeVertexHalfword(idle6)");
        let rotation = |source: &str| {
            variants(&cs(source), &cs("f"), &cs(HEADER))
                .into_iter()
                .filter(|(family, _)| *family == cs(COUPLED))
                .collect::<Vec<_>>()
        };
        assert_eq!(rotation(original), [(cs(COUPLED), cs(&expected))]);
        for invalid in [
            original.replace("s16 idle6;", "volatile s16 idle6;"),
            original.replace("s16 blue;", "volatile s16 blue;"),
            original.replace("blue = (wordB", "use(&blue);\nblue = (wordB"),
            original.replace("fourth = M2C_FIELD", "use(blue);\nfourth = M2C_FIELD"),
            original.replace("cursor++;\ncursor->s", "cursor->s"),
            original.replace("if (mode != 0x60) {", "goto inside;\nif (mode != 0x60) {")
                .replace("cursor->rg =", "inside:\ncursor->rg"),
        ] {
            assert!(rotation(&invalid).is_empty(), "{invalid}");
        }
    }

    const FOURTH_S: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
static __inline__ s16 normalizeVertexHalfword(s32 value) {
    return (s16)(u16)value;
}
void f(int mode) {
u16 green;
switch (mode) {
case 1:
{
if (mode != 0x60) {
u16 localS;
green = (u16) ((u32) (sample & 0x7E0) >> 3);
localS = M2C_FIELD(texture, u8 *, 6) * 0x10;
output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
output++;
output->s = normalizeVertexHalfword(((s16)localS));
}
}
break;
case 2:
{
green = 16;
observe(green);
}
break;
}
}
"#;

    #[test]
    fn exchanges_local_fourth_s_with_green_without_changing_either_cast() {
        let expected = FOURTH_S
            .replace("green = (u16)", "localS = (u16)")
            .replace("localS = M2C_FIELD", "green = M2C_FIELD")
            .replace("(green +", "(localS +")
            .replace("((s16)localS)", "((s16)green)");
        assert_eq!(propose(FOURTH_S), [(cs(GREEN), cs(&expected))]);
    }

    #[test]
    fn rejects_fourth_s_when_the_binding_or_normalizer_differs() {
        for source in [
            FOURTH_S.replace("return (s16)(u16)value;", "return (s16)(u16)(value + 1);"),
            FOURTH_S.replace("u16 localS;", "volatile u16 localS;"),
            FOURTH_S.replace("output++;", "output++;\nescape(&localS);"),
            FOURTH_S.replace("output++;", "output++;\nobserve(green);"),
            FOURTH_S.replace("u16 localS;", "{\nu16 localS;")
                .replace("normalizeVertexHalfword(((s16)localS));", "normalizeVertexHalfword(((s16)localS));\n}"),
        ] {
            assert!(propose(&source).is_empty(), "{source}");
        }
    }

    fn propose(src: &str) -> Vec<(Text, Text)> {
        variants(&cs(src), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn exchanges_bounded_values_and_preserves_another_arms_shadow() {
        let result = propose(SOURCE);
        assert_eq!(result.len(), 1);
        let candidate = spelling(&result[0].1);
        assert!(candidate.contains("coordinate = (s16) ((u32) (encoded & 0xF800) >> 8);"));
        assert!(candidate.contains("red = M2C_FIELD(texture, u8 *, 3) * 0x10;"));
        assert!(candidate.contains("coordinate << 0x10"));
        assert!(candidate.contains("output->t = red;"));
        assert!(candidate.contains("u16 red;\nred = 0;\noutput->rg = red;"));
    }

    #[test]
    fn exchanges_green_and_a_normalized_coordinate() {
        let helper = "static __inline__ s16 normalizeVertexHalfword(s32 value) {value = (s32)((u32)value << 16); value >>= 16; return value;}";
        let source = SOURCE
            .replace("void f", &format!("{helper}\nvoid f"))
            .replace("s32 red;", "u16 red;")
            .replace("encoded & 0xF800) >> 8", "encoded & 0x7E0) >> 3")
            .replace("u8 *, 3", "u8 *, 4")
            .replace("output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\noutput++;\noutput->t = coordinate;",
                     "do {\noutput->s = normalizeVertexHalfword(coordinate);\n} while (0);\noutput->rg = (s16) (red + ((s32) (other << 0x10) >> 8));");
        let result = propose(&source);
        assert_eq!(result.len(), 1);
        assert_eq!(spelling(&result[0].0), GREEN);
        let candidate = spelling(&result[0].1);
        assert!(candidate.contains("coordinate = (s16) ((u32) (encoded & 0x7E0) >> 3);"));
        assert!(candidate.contains("normalizeVertexHalfword(red)"));
        assert!(candidate.contains("output->rg = (s16) (coordinate +"));
        assert!(propose(&source.replace(helper, "")).is_empty());
    }

    #[test]
    fn exchanges_red_with_earlier_halfword_stores() {
        let packed = "output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));";
        for (byte, store) in [
            ("0", "*(s16 *)((u8 *)output + 8) = coordinate;"),
            ("2", "output->s = (s16)coordinate;"),
        ] {
            let source = SOURCE.replace("u8 *, 3", &format!("u8 *, {byte}")).replace(
                &format!("{packed}\noutput++;\noutput->t = coordinate;"),
                &format!("{store}\n{packed}"),
            );
            let source = if byte == "2" {
                source.replace("s32 red;", "u16 red;")
            } else {
                source
            };
            let result = propose(&source);
            assert_eq!(result.len(), 1);
            let candidate = spelling(&result[0].1);
            assert!(candidate.contains(&store.replace("coordinate", "red")));
        }
    }

    #[test]
    fn exchanges_blue_and_uses_the_proven_binding_in_an_inactive_arm() {
        let blue_arm = r#"case 1:
{
if (mode != 0x60) {
blue = (encoded & 0x1F) * 8;
coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;
output->ba = (s16) (alpha.value + ((s32) (blue << 0x10) >> 8));
output++;
output->t = coordinate;
}
}
break;
"#;
        let inactive = blue_arm
            .replace("case 1:", "case 3:")
            .replace("coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;\n", "")
            .replace("output->t = coordinate;\n", "");
        let source = format!(
            "{FIELD}\nvoid f(int mode) {{\ns16 coordinate;\nu16 blue;\nu16 encoded;\nswitch (mode) {{\n{blue_arm}{}{inactive}}}\n}}",
            blue_arm.replace("case 1:", "case 2:"),
        );
        let children = propose(&source);
        assert_eq!(children.len(), 4);
        assert!(children.iter().all(|(family, _)| *family == cs(BLUE)));
        let combined = spelling(&children.last().unwrap().1);
        assert_eq!(
            combined
                .matches("coordinate = (encoded & 0x1F) * 8;")
                .count(),
            3
        );
        assert_eq!(combined.matches("output->t = blue;").count(), 2);
        let referenced = source.replace(
            &inactive,
            &inactive.replace("output++;", "output++;\ncoordinate = 0;"),
        );
        assert_eq!(propose(&referenced).len(), 3);
    }

    #[test]
    fn exchanges_blue_and_unsigned_texture_with_a_signed_publication() {
        let source = format!(concat!(
            "{}\nvoid f(int mode) {{\nu16 coordinate;\nu16 blue;\nu16 encoded;\n",
            "switch (mode) {{\ncase 1:\n{{\nif (mode != 0x60) {{\n",
            "blue = (encoded & 0x1F) * 8;\n",
            "coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;\n",
            "output->ba = (s16) (alpha.value + ((s32) (blue << 0x10) >> 8));\n",
            "output++;\noutput->t = (s16) coordinate;\n",
            "}}\n}}\nbreak;\n}}\n}}"
        ), FIELD);
        let children = propose(&source);
        let [(family, child)] = children.as_slice() else { panic!("expected one exchange") };
        assert_eq!(family, &cs(BLUE));
        let child = spelling(child);
        assert!(child.contains("coordinate = (encoded & 0x1F) * 8;"));
        assert!(child.contains("blue = M2C_FIELD(texture, u8 *, 5) * 0x10;"));
        assert!(child.contains("output->t = (s16) blue;"));
        assert!(propose(&source.replace("(s16) coordinate", "coordinate")).is_empty());
        assert!(propose(&source.replace("output++;", "escape(&coordinate);\noutput++;")).is_empty());
    }

    #[test]
    fn exchanges_blue_and_unsigned_texture_through_an_inline_payload_helper() {
        let helper = concat!(
            "static __inline__ void colors(s16 *ba, s16 *rg, u16 b, u8 a, u16 r, u16 g) {\n",
            "*rg = (s16) (((s32) (r << 0x10) >> 8) + g);\n",
            "*ba = (s16) (((s32) (b << 0x10) >> 8) + a);\n}\n",
        );
        let source = format!(
            "{FIELD}\n{helper}void f(int mode) {{\n",
        ) + concat!(
            "u16 color;\nu16 coordinate;\nu16 encoded;\nswitch (mode) {\n",
            "case 1:\n{\nif (mode != 0x60) {\n",
            "color = (encoded & 0x1F) * 8;\n",
            "coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;\n",
            "colors(&out->ba, &out->rg, color, alpha.value, (u16) red, green);\n",
            "out++;\nout->t = coordinate;\n}\n}\nbreak;\n}\n}\n",
        );
        let variants = propose(&source);
        assert!(variants.iter().any(|(family, text)| {
            let text = spelling(text);
            *family == cs(BLUE)
                && text.contains("coordinate = (encoded & 0x1F) * 8;")
                && text.contains("colors(&out->ba, &out->rg, coordinate,")
                && text.contains("out->t = color;")
        }));
        for rejected in [
            source.replace(">> 8) + a", ">> 8) - a"),
            source.replace("&out->rg", "&next->rg"),
            source.replace("out->t = coordinate;", "copy(&coordinate);\nout->t = coordinate;"),
        ] {
            assert!(propose(&rejected).is_empty());
        }
    }

    #[test]
    fn refuses_an_escaping_address_or_live_read_before_initialization() {
        for (old, new) in [
            ("output++;", "save(&red);\noutput++;"),
            ("coordinate = 0;\noutput->t", "output->t"),
            ("red = (u16)", "if (mode & 1)\nred = (u16)"),
            ("encoded & 0xF800", "encoded & 0xFF00"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
}
