//! Stage projected blue in the signed halfword whose coordinate can reuse the raw carrier.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, View, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const STAGE_SCALED_HALFWORD: &str = "stage_scaled_halfword_before_clamp";
const SPLIT_TRIANGLE_BLUE: &str = "split_projected_triangle_blue_scaling_home";
const FAMILY: &str = "stage_projected_blue_in_coordinate";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SPLIT_TRIANGLE_BLUE, STAGE_SCALED_HALFWORD],
    needs: &["source", "name", "header"],
    order: 145,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

fn split_triangle_blue(
    part: &View,
    source: &[char],
    header: &[char],
    context: &[char],
    ordinary: impl Fn(&[char], &str, usize) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let start = part.opening + 1;
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else { return vec![]; };
    let seed = re_m(&format!(
        r"^[ \t]*({IDENT}) = {IDENT} & 0x1F;\r?\n[ \t]*({IDENT}) = \1 \* 8;\r?\n"
    ));
    let capture = re_m(&format!(r"^([ \t]*)({IDENT}) = \({IDENT} & 0x1F\) \* 8;(\r?\n)"));
    let texture = re_m(&format!(r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* 0x10;\r?$"));
    let spare_decl = re_m(&format!(r"^[ \t]*s16[ \t]+(uv_{IDENT});\r?$"));
    let spare: Vec<_> = finditer(&spare_decl, clean, start, part.end).into_iter().filter_map(|decl| {
        let value = group(clean, &decl, 1);
        let (lo, _) = span(&decl, 1);
        let word = re(&format!(r"\b{}\b", spelling(value)));
        (word.find_all(part.body()).len() == 1 && ordinary(value, "s16", lo + value.len() + 1))
            .then_some(value.to_vec())
    }).collect();
    let mut children = vec![];
    for first_seed in finditer(&seed, clean, start, part.end) {
        let first = group(clean, &first_seed, 2);
        let first_name = spelling(first);
        let first_at = span(&first_seed, 2);
        let Some(arm) = arm_at(&scopes, first_at.0) else { continue; };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|end| arms(clean, arm.2, end))
            else { continue; };
        let first_scale = re_m(&format!(
            concat!(
                r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({first}) \* ({id})\) / 4096;\r?\n",
                r"[ \t]*({first}) = \((u16)\) \1;\r?\n",
                r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n[ \t]*({first}) = 0xFF;\r?\n[ \t]*\}}"
            ),
            id = IDENT, first = first_name,
        ));
        let [scale_first] = &finditer(&first_scale, clean, first_at.1, arm.1)[..] else { continue; };
        let scale = spelling(group(clean, scale_first, 3));
        let first_scale_start = span(scale_first, 0).0;
        let first_scale_end = span(scale_first, 0).1;
        for second_seed in finditer(&capture, clean, first_at.1, first_scale_start) {
            let second = group(clean, &second_seed, 2);
            let second_name = spelling(second);
            let second_at = span(&second_seed, 2);
            let copy_at = span(&second_seed, 0).1;
            let second_scale = re_m(&format!(
                concat!(
                    r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({second}) \* {scale}\) / 4096;\r?\n",
                    r"[ \t]*({second}) = \(\(s16\) \1 >= 0x100\) \? 0xFF : \(u16\) \1;"
                ),
                id = IDENT, second = second_name, scale = scale,
            ));
            let [scale_second] = &finditer(&second_scale, clean, first_scale_end, arm.1)[..] else { continue; };
            let pack = |value: &str| re_m(&format!(
                r"^[ \t]*s32 ({IDENT}) = \(\(s32\) \(({value}) << 0x10\) >> 8\);\r?\n[ \t]*({IDENT})->ba = \(s16\) \({IDENT}\.{IDENT} \+ \1\);"
            ));
            let [first_pack] = &finditer(&pack(&first_name), clean, span(scale_second, 0).1, arm.1)[..] else { continue; };
            let [second_pack] = &finditer(&pack(&second_name), clean, span(first_pack, 0).1, arm.1)[..] else { continue; };
            let cursor = spelling(group(clean, first_pack, 3));
            if group(clean, first_pack, 3) != group(clean, second_pack, 3) { continue; }
            let [texture_seed] = &finditer(&texture, clean, span(scale_second, 0).1, span(first_pack, 0).0)[..] else { continue; };
            let coord = group(clean, texture_seed, 1);
            let coord_name = spelling(coord);
            let coordinate_store = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\) = ({coord_name});\r?$"
            ));
            let [tex_store] = &finditer(&coordinate_store, clean, span(second_pack, 0).1, arm.1)[..] else { continue; };
            let first_sites = [first_at, span(scale_first, 2), span(scale_first, 4), span(scale_first, 6), span(first_pack, 2)];
            let second_sites = [second_at, span(scale_second, 2), span(scale_second, 3), span(second_pack, 2)];
            let coord_sites = [span(texture_seed, 1), span(tex_store, 1)];
            let names = [first, second, coord];
            let scope = |at| super::c_scan::enclosing_block(clean, at as isize, part.opening as isize);
            if names.into_iter().collect::<BTreeSet<_>>().len() != names.len()
                || scope(first_scale_start) != scope(span(scale_second, 0).0)
            {
                continue;
            }
            let mut regions = Vec::new();
            for (name, ty, sites) in [
                (first, "u16", first_sites.as_slice()), (second, "u16", second_sites.as_slice()),
                (coord, "s16", coord_sites.as_slice()),
            ] {
                let text = spelling(name);
                let binding = re_m(&format!(r"^[ \t]*{ty}[ \t]+({text});\r?$"));
                let declarations = finditer(&binding, clean, start, arm.0);
                let [decl] = declarations.as_slice() else { break; };
                let word = re(&format!(r"\b{text}\b"));
                if !ordinary(name, ty, sites[0].0)
                    || declarators(part.body(), name).len() != 1
                    || super::integer_repair_support::macro_argument_mentions(context, part.body(), &word)
                    || finditer(&word, clean, arm.0, arm.1).iter().map(|hit| span(hit, 0)).ne(sites.iter().copied())
                    || !independent_arms(part, &ranges, name, span(decl, 1).0, &word, &binding)
                    || !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                        confines_live_range(&flow, name, offset + sites[0].0 - arm.0, offset + sites.last().unwrap().1 - arm.0)
                    })
                {
                    break;
                }
                let Some(region) = initialized_region(clean, arm, sites[0].0, sites.last().unwrap().0) else { break; };
                regions.push(region);
            }
            if regions.len() != 3 || !jumps_stay_in_arm(clean, start, part.end, &scopes, &BTreeSet::from([arm]), arm, &regions) {
                continue;
            }
            let eol = spelling(group(clean, &second_seed, 3));
            let indent = spelling(group(clean, &second_seed, 1));
            let (from, to) = span(scale_first, 5);
            // Keep the second raw blue until scaling, but publish its result
            // through the first color's old home. Preserve the unscaled case
            // by copying the raw value before the conditional.
            let mut edits: Vec<Edit> = first_sites[..4].iter().map(|&(lo, hi)| (lo, hi, coord.to_vec())).collect();
            edits.extend([
                (from, to, cs("s16")),
                (first_sites[4].0, first_sites[4].1, cs(&format!("((u16){coord_name})"))),
                (copy_at, copy_at, cs(&format!("{indent}{first_name} = {second_name};{eol}"))),
                (second_sites[2].0, second_sites[2].1, first.to_vec()),
                (second_sites[3].0, second_sites[3].1, first.to_vec()),
            ]);
            if edits.iter().any(|&(lo, hi, _)| source[lo..hi] != clean[lo..hi]) { continue; }
            for spare in spare.iter().take(8) {
                if declared(part, spare, coord_sites[0].0, header).is_none() { continue; }
                let mut trial = edits.clone();
                trial.extend(coord_sites.into_iter().map(|(lo, hi)| (lo, hi, spare.clone())));
                children.push((cs(SPLIT_TRIANGLE_BLUE), edit(source, &trial)));
                if children.len() == 16 {
                    return children;
                }
            }
        }
    }
    children
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x1F) * 8;") || !contains(source, ">= 0x100) ? 0xFF : (u16)") {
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
    let protected = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        address_taken(part.body(), word)
            || definitions
                .iter()
                .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
    };
    let ordinary = |value: &[char], ty: &str, at: usize| {
        !protected(value)
            && declared(&part, value, at, &header)
                .is_some_and(|(kind, stars)| kind == cs(ty) && stars.is_empty())
    };
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let blue = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \({IDENT} & 0x1F\) \* 8;(\r?\n)"
    ));
    let load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* 0x10;\r?$"
    ));
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{\r?$"));
    let mut children = vec![];
    for seed in finditer(&blue, clean, part.opening + 1, part.end) {
        let (start, seed_end) = span(&seed, 0);
        let raw = group(clean, &seed, 2);
        let raw_name = spelling(raw);
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        if !ordinary(raw, "u16", start) || declarators(part.body(), raw).len() != 1 {
            continue;
        }
        let clamp = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n[ \t]*({id}) = \(s32\) \(\(s16\) ({raw}) \* ({id})\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n",
                r"([ \t]*)({raw}) = \(\(s16\) \1 >= 0x100\) \? 0xFF : \(u16\) \1;"
            ),
            id = IDENT,
            raw = raw_name
        ));
        let clamps = finditer(&clamp, clean, seed_end, arm.1);
        let [clip] = clamps.as_slice() else { continue };
        let temp = group(clean, clip, 1);
        let scale = group(clean, clip, 3);
        let scale_name = spelling(scale);
        let scale_seed = re_m(&format!(r"^[ \t]*{scale_name} = \*({IDENT});\r?$"));
        let reads = finditer(&scale_seed, clean, part.opening + 1, arm.0);
        let [read] = reads.as_slice() else { continue };
        let alters_scale = re(&format!(
            r"\b{scale_name}\s*(?:(?:[+*/&|^%-]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{scale_name}\b"
        ));
        if !ordinary(temp, "s32", span(clip, 0).0)
            || !ordinary(scale, "s32", span(clip, 0).0)
            || !declared(&part, group(clean, read, 1), span(read, 0).0, &header)
                .is_some_and(|(kind, stars)| kind == cs("s16") && stars == cs("*"))
            || locals
                .iter()
                .filter(|local| local.name(&part) == scale)
                .count()
                != 1
            || alters_scale.find_all(part.body()).len() != 1
        {
            continue;
        }
        let pack = re_m(&format!(
            r"^[ \t]*({IDENT})->ba = \(s16\) \({IDENT}(?:\.{IDENT})? \+ \(\(s32\) \(({raw_name}) << 0x10\) >> 8\)\);\r?$"
        ));
        let stores = finditer(&pack, clean, span(clip, 0).1, arm.1);
        let Some(store) = stores.first() else {
            continue;
        };
        let blue_use = span(store, 2);
        let cursor = spelling(group(clean, store, 1));
        let gates = finditer(&gate, clean, blue_use.1, arm.1);
        let Some(next) = gates.first() else { continue };
        let base_end = span(next, 0).0;
        let raw_token = re(&format!(r"\b{raw_name}\b"));
        let raw_uses = [span(&seed, 2), span(clip, 2), span(clip, 5), blue_use];
        if finditer(&raw_token, clean, arm.0, base_end)
            .iter()
            .map(|hit| span(hit, 0))
            .ne(raw_uses)
        {
            continue;
        }
        let Some(raw_region) = initialized_region(clean, arm, raw_uses[0].0, blue_use.0) else {
            continue;
        };
        for uv_load in finditer(&load, clean, span(clip, 0).1, blue_use.0) {
            let uv = group(clean, &uv_load, 1);
            let uv_name = spelling(uv);
            let coord_store = re_m(&format!(
                r"^[ \t]*(?:\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\)|{cursor}->t) = ({uv_name});\r?$"
            ));
            let writes = finditer(&coord_store, clean, blue_use.1, base_end);
            let [write] = writes.as_slice() else { continue };
            let uv_uses = [span(&uv_load, 1), span(write, 1)];
            let token = re(&format!(r"\b{uv_name}\b"));
            let declaration = re_m(&format!(r"^[ \t]*s16[ \t]+({uv_name});\r?\n"));
            let declarations = finditer(&declaration, clean, part.opening + 1, start);
            let [binding] = declarations.as_slice() else {
                continue;
            };
            let (bind_start, bind_end) = span(binding, 0);
            if raw == uv
                || !ordinary(uv, "s16", start)
                || declarators(part.body(), uv) != [span(binding, 1).0 - part.opening - 1]
                || finditer(&token, clean, bind_end.max(arm.0), base_end)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .ne(uv_uses)
            {
                continue;
            }
            let Some(uv_region) = initialized_region(clean, arm, uv_uses[0].0, uv_uses[1].0) else {
                continue;
            };
            let Some(ranges) =
                close(clean, arm.2, '{', '}').and_then(|end| arms(clean, arm.2, end))
            else {
                continue;
            };
            if bind_start < arm.0
                && !independent_arms(&part, &ranges, uv, span(binding, 1).0, &token, &declaration)
            {
                continue;
            }
            let Some(raw_local) = locals.iter().find(|local| local.name(&part) == raw) else {
                continue;
            };
            let raw_declaration = re_m(&format!(r"^[ \t]*u16[ \t]+({raw_name});"));
            if raw_local.start < arm.0
                && !independent_arms(
                    &part,
                    &ranges,
                    raw,
                    raw_local.name_span.0,
                    &raw_token,
                    &raw_declaration,
                )
            {
                continue;
            }
            let mut arm_text = clean[arm.0..arm.1].to_vec();
            // Represent the coordinate as the flow pass's sole tracked binding
            // while retaining all original statement offsets.
            if bind_start >= arm.0 {
                arm_text[bind_start - arm.0..bind_end - arm.0].fill(' ');
            }
            let live_range = |word: &[char], begin: usize| {
                arm_flow(&arm_text, word).is_some_and(|(flow, offset)| {
                    confines_live_range(
                        &flow,
                        word,
                        offset + begin - arm.0,
                        offset + base_end - arm.0,
                    )
                })
            };
            if !live_range(raw, raw_uses[0].0)
                || !live_range(uv, uv_uses[0].0)
                || !jumps_stay_in_arm(
                    clean,
                    part.opening + 1,
                    part.end,
                    &scopes,
                    &BTreeSet::from([arm]),
                    arm,
                    &[raw_region, uv_region],
                )
            {
                continue;
            }
            let eol = spelling(group(clean, &seed, 3));
            let seed_indent = spelling(group(clean, &seed, 1));
            let clip_indent = spelling(group(clean, clip, 4));
            let scaled = spelling(temp);
            let scaled_statement = format!(
                "{uv_name} = (s16) {scaled};{eol}{clip_indent}if ((s16) {scaled} >= 0x100) {{{eol}{clip_indent}{uv_name} = 0xFF;{eol}{clip_indent}}}"
            );
            let edits = [
                (
                    seed_end,
                    seed_end,
                    cs(&format!("{seed_indent}{uv_name} = (s16){raw_name};{eol}")),
                ),
                (raw_uses[2].0, span(clip, 0).1, cs(&scaled_statement)),
                (uv_uses[0].0, uv_uses[0].1, raw.to_vec()),
                (blue_use.0, blue_use.1, cs(&format!("((u16){uv_name})"))),
                (uv_uses[1].0, uv_uses[1].1, raw.to_vec()),
            ];
            if source[start..seed_end] == clean[start..seed_end]
                && edits
                    .iter()
                    .all(|(a, b, _)| source[*a..*b] == clean[*a..*b])
            {
                children.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    children.extend(split_triangle_blue(&part, source, &header, &context, ordinary));
    // Publish the narrowed quotient before testing its signed interpretation.
    // The private destination cannot alias the quotient or be observed between
    // the two writes. Keep the original quotient as the comparison operand.
    let scaled_clamp = re_m(&format!(
        concat!(
            r"^[ \t]*({IDENT}) = \(s32\) \(\(s16\) {IDENT} \* {IDENT}\) / 4096;\r?\n",
            r"([ \t]*)({IDENT}) = \(\(s16\) \1 >= 0x100\) \? 0xFF : \(u16\) \1;(\r?\n)"
        ),
        IDENT = IDENT,
    ));
    for hit in finditer(&scaled_clamp, clean, part.opening + 1, part.end)
        .into_iter().filter(|hit| {
            let (a, b) = span(hit, 0);
            source[a..b] == clean[a..b]
                && ordinary(group(clean, hit, 1), "s32", a)
                && ordinary(group(clean, hit, 3), "u16", a)
        }).take(6)
    {
        let (_, stop) = span(&hit, 0);
        let start = span(&hit, 2).0;
        let quotient = spelling(group(clean, &hit, 1));
        let indent = spelling(group(clean, &hit, 2));
        let dest = spelling(group(clean, &hit, 3));
        let eol = spelling(group(clean, &hit, 4));
        let replacement = format!(
            "{indent}{dest} = (u16) {quotient};{eol}{indent}if (((s16) {quotient}) >= 0x100) {{{eol}\
             {indent}{dest} = 0xFF;{eol}{indent}}}{eol}"
        );
        children.push((cs(STAGE_SCALED_HALFWORD), edit(source, &[(start, stop, cs(&replacement))])));
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "stage_projected_blue_in_coordinate.variants" {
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

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef int s32; typedef unsigned short u16;";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(s16 *material, int mode) {
s32 scale;
s32 scaled;
u16 packed;
u16 raw;
scale = *material;
switch (mode) {
case 1:
{
s16 coordinate;
packed = 0x1234;
raw = (packed & 0x1F) * 8;
if (scale != 0x1000) {
do {
scaled = (s32) ((s16) raw * scale) / 4096;
} while (0);
raw = ((s16) scaled >= 0x100) ? 0xFF : (u16) scaled;
}
output->z = 0;
coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;
output->ba = (s16) (alpha + ((s32) (raw << 0x10) >> 8));
*(s16 *)((u8 *)output + 10) = coordinate;
if (mode != 0x60) {
raw = (packed & 0x1F) * 8;
coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;
output->ba = (s16) (alpha + ((s32) (raw << 0x10) >> 8));
output->t = coordinate;
}
}
break;
default:
break;
}
}
"#;

    fn propose(code: &str) -> Vec<(Text, Text)> {
        variants(&cs(code), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn keeps_the_input_and_stages_the_signed_result_in_the_coordinate() {
        let candidates = propose(SOURCE);
        assert_eq!(candidates.len(), 1);
        let code = spelling(&candidates[0].1);
        assert!(code.contains("coordinate = (s16)raw;"));
        assert!(code.contains("coordinate = (s16) scaled;\nif ((s16) scaled >= 0x100)"));
        assert!(code.contains("raw = M2C_FIELD(texture, u8 *, 5) * 0x10;"));
        assert!(code.contains("(((u16)coordinate) << 0x10)"));
        assert!(code.contains("*(s16 *)((u8 *)output + 10) = raw;"));
        assert!(code.contains("output->t = coordinate;"));
    }

    #[test]
    fn requires_bounded_scale_and_distinct_lifetimes() {
        for (old, new) in [
            ("scale = *material;", "scale = *material;\nscale *= mode;"),
            (
                "if (mode != 0x60) {\nraw =",
                "if (mode != 0x60) {\nif (mode & 1)\nraw =",
            ),
            ("s16 coordinate;", "volatile s16 coordinate;"),
            ("output->z = 0;", "output->z = raw;"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
    #[test]
    fn preserves_raw_blue_and_rehomes_only_the_second_scaled_result() {
        let source = format!("{FIELD}\n") + concat!(
            "void f(int mode) {\n",
            "u16 first;\nu16 second;\ns16 thirdT;\ns16 uv_spare;\n",
            "s32 scale;\ns32 firstScaled;\ns32 secondScaled;\n",
            "switch (mode) {\ncase 1:\n{\n",
            "lowBits = packedA & 0x1F;\nfirst = lowBits * 8;\n",
            "second = (packedB & 0x1F) * 8;\n",
            "if (scale != 0x1000) {\n",
            "firstScaled = (s32) ((s16) first * scale) / 4096;\n",
            "first = (u16) firstScaled;\nif ((s16) firstScaled >= 0x100) {\nfirst = 0xFF;\n}\n",
            "secondScaled = (s32) ((s16) second * scale) / 4096;\n",
            "second = ((s16) secondScaled >= 0x100) ? 0xFF : (u16) secondScaled;\n}\n",
            "thirdS = M2C_FIELD(texture, u8 *, 4) * 0x10;\n",
            "thirdT = M2C_FIELD(texture, u8 *, 5) * 0x10;\n",
            "{\ns32 highByte = ((s32) (first << 0x10) >> 8);\n",
            "out->ba = (s16) (a0.low + highByte);\n}\nout++;\n",
            "{\ns32 highByte = ((s32) (second << 0x10) >> 8);\n",
            "out->ba = (s16) (a1.low + highByte);\n}\nout++;\n",
            "*(s16 *)((u8 *)out + 10) = thirdT;\n}\nbreak;\ndefault:\nbreak;\n}\n}\n",
        );
        let expected = source.replace("first = lowBits * 8;", "thirdT = lowBits * 8;")
            .replace("second = (packedB & 0x1F) * 8;", "second = (packedB & 0x1F) * 8;\nfirst = second;")
            .replace("(s16) first * scale", "(s16) thirdT * scale")
            .replace("first = (u16) firstScaled;", "thirdT = (s16) firstScaled;")
            .replace("first = 0xFF;", "thirdT = 0xFF;")
            .replace("second = ((s16) secondScaled", "first = ((s16) secondScaled")
            .replace("thirdT = M2C_FIELD", "uv_spare = M2C_FIELD")
            .replace("(first << 0x10)", "(((u16)thirdT) << 0x10)")
            .replace("(second << 0x10)", "(first << 0x10)")
            .replace("+ 10) = thirdT;", "+ 10) = uv_spare;");
        let children = |source: &str| {
            propose(source).into_iter().filter(|(family, _)| *family == cs(SPLIT_TRIANGLE_BLUE))
                .collect::<Vec<_>>()
        };
        assert_eq!(children(&source), vec![(cs(SPLIT_TRIANGLE_BLUE), cs(&expected))]);
        for changed in [
            source.replace("thirdT = M2C_FIELD", "read(&thirdT);\nthirdT = M2C_FIELD"),
            source.replace("first = lowBits", "if (mode) first = lowBits"),
            source.replace("u16 second;", "volatile u16 second;"),
            source.replace("out++;\n*(s16", "out++;\nread(uv_spare);\n*(s16"),
        ] {
            assert!(children(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn stages_a_scaled_halfword_before_the_original_signed_compare() {
        let source = format!("{FIELD}\n") + concat!(
            "void f(int mode) {\nu16 raw;\nu16 result;\ns32 quotient;\ns32 scale;\n",
            "switch (mode) {\ncase 1:\n{\n",
            "raw = (packed & 0x1F) * 8;\nresult = raw;\n",
            "if (scale != 0x1000) {\n",
            "quotient = (s32) ((s16) raw * scale) / 4096;\n",
            "result = ((s16) quotient >= 0x100) ? 0xFF : (u16) quotient;\n",
            "}\nconsume(result);\n}\nbreak;\ndefault:\nbreak;\n}\n}\n",
        );
        let children = |code: &str| {
            propose(code).into_iter().filter(|(family, _)| *family == cs(STAGE_SCALED_HALFWORD))
                .collect::<Vec<_>>()
        };
        let expected = source.replace(
            "result = ((s16) quotient >= 0x100) ? 0xFF : (u16) quotient;",
            "result = (u16) quotient;\nif (((s16) quotient) >= 0x100) {\nresult = 0xFF;\n}",
        );
        assert_eq!(children(&source), vec![(cs(STAGE_SCALED_HALFWORD), cs(&expected))]);
        for code in [
            source.replace("u16 result;", "volatile u16 result;"),
            source.replace("consume(result);", "consume(&result);"),
            source.replace("s32 quotient;", "volatile s32 quotient;"),
            source.replace(": (u16) quotient;", ": (u16) raw;"),
        ] {
            assert!(children(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn allows_a_coordinate_shared_by_independent_switch_arms() {
        let source = SOURCE
            .replace("s16 coordinate;\n", "")
            .replace("u16 raw;\n", "u16 raw;\ns16 coordinate;\n")
            .replace(
                "*(s16 *)((u8 *)output + 10) = coordinate;",
                "output->t = coordinate;",
            )
            .replace(
                "default:\nbreak;",
                "case 2:\ncoordinate = 4;\noutput->t = coordinate;\nbreak;\ndefault:\nbreak;",
            );
        let candidates = propose(&source);
        assert_eq!(candidates.len(), 1);
        assert!(spelling(&candidates[0].1).contains("output->t = raw;"));
        assert!(propose(&source.replace("coordinate = 4;\n", "")).is_empty());
        assert!(propose(&source.replace(
            "default:\nbreak;\n}",
            "default:\nbreak;\n}\noutput->s = raw;"
        ))
        .is_empty());
    }
}
