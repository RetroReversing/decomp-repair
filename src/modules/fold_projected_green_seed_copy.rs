//! Decode bounded RGB565 green or blue directly into the halfword used by its clamp.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "fold_projected_green_seed_copy";
const BLUE: &str = "fold_projected_blue_seed_copy";
const DEFER_GREEN: &str = "defer_projected_green_copy_to_clamp";
const DEFER_BLUE_PAIR: &str = "defer_paired_projected_blue_copies";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, BLUE, DEFER_GREEN, DEFER_BLUE_PAIR],
    needs: &["source", "name", "header"],
    order: 144,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, ") / 4096;")
        || (!contains(source, "& 0x7E0) >> 3);") && !contains(source, "& 0x1F) * 8;"))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || [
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
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let defines = macros.find_all(&context);
    let control = re(r"\b(?:goto|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if defines
        .iter()
        .any(|def| control.search(group(&context, def, 0), 0).is_some())
    {
        return vec![];
    }
    let protected = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        address_taken(part.body(), word)
            || defines
                .iter()
                .any(|def| token.search(group(&context, def, 0), 0).is_some())
    };
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let green_seed = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \(u16\) (\(\(u32\) \({IDENT} & 0x7E0\) >> 3\));\r?\n\1({IDENT}) = \2;\r?\n"
    ));
    let blue_seed = re_m(&format!(
        r"^([ \t]*)({IDENT}) = (\({IDENT} & 0x1F\) \* 8);\r?\n\1({IDENT}) = \(s16\)\2;\r?\n"
    ));
    let locals = locals_for(&part);
    let seeds = [(FAMILY, "(s16) ", green_seed), (BLUE, "", blue_seed)];
    let found = seeds.iter().flat_map(|(family, cast, regex)| {
        finditer(regex, clean, part.opening + 1, part.end)
            .into_iter()
            .map(move |hit| (*family, *cast, hit))
    });
    let mut children = vec![];
    let mut deferred = vec![];
    for (family, cast, found) in found {
        let (start, end) = span(&found, 0);
        let raw = group(clean, &found, 2);
        let out = group(clean, &found, 4);
        let raw_name = spelling(raw);
        let out_name = spelling(out);
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        if raw == out || protected(raw) || protected(out) {
            continue;
        }
        if family == FAMILY {
            if let Some(child) = defer_green_copy(source, &part, &header, &scopes, arm, &found) {
                deferred.push((cs(DEFER_GREEN), child));
            }
        }
        if [(raw, "u16"), (out, "s16")].into_iter().any(|(word, ty)| {
                !declared(&part, word, start, &header)
                    .is_some_and(|(kind, stars)| kind == cs(ty) && stars.is_empty())
                    || declarators(part.body(), word).len() != 1
                    || complex_declarator(&clean[arm.0..arm.1], word)
            })
        {
            continue;
        }
        let clamp = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n[ \t]*({id}) = \(s32\) \(\(s16\) ({raw}) \* {id}\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n[ \t]*{out} = \(s16\) \1;\r?\n",
                r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n[ \t]*{out} = 0xFF;\r?\n[ \t]*\}}"
            ),
            id = IDENT,
            raw = raw_name,
            out = out_name
        ));
        let hits = finditer(&clamp, clean, end, arm.1);
        let [use_] = hits.as_slice() else { continue };
        let (use_start, use_end) = span(use_, 0);
        let read = span(use_, 2);
        let mentioned = re(&format!(r"\b(?:{raw_name}|{out_name})\b"));
        if mentioned.search(&clean[end..use_start], 0).is_some()
            || source[start..end] != clean[start..end]
            || source[read.0..read.1] != clean[read.0..read.1]
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, span(&found, 2).0, read.0) else {
            continue;
        };
        let Some((flow, offset)) = arm_flow(&clean[arm.0..arm.1], raw) else {
            continue;
        };
        if !confines_live_range(&flow, raw, offset + start - arm.0, offset + use_end - arm.0)
            || !jumps_stay_in_arm(
                clean,
                part.opening + 1,
                part.end,
                &scopes,
                &BTreeSet::from([arm]),
                arm,
                &[region],
            )
        {
            continue;
        }
        let Some(raw_local) = locals.iter().find(|local| local.name(&part) == raw) else {
            continue;
        };
        if raw_local.start < arm.0 {
            let token = re(&format!(r"\b{raw_name}\b"));
            let declaration = re_m(&format!(r"^[ \t]*u16[ \t]+({raw_name});"));
            let Some(ranges) =
                close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
            else {
                continue;
            };
            if !independent_arms(
                &part,
                &ranges,
                raw,
                raw_local.name_span.0,
                &token,
                &declaration,
            ) {
                continue;
            }
        }
        // Both RGB565 expressions are bounded by 252, so either halfword
        // captures the same value. The raw binding has no live-out use.
        let indent = spelling(group(clean, &found, 1));
        let decode = spelling(group(clean, &found, 3));
        let newline = if source[end - 2..end] == cs("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let direct = cs(&format!("{indent}{out_name} = {cast}{decode};{newline}"));
        children.push((
            cs(family),
            edit(
                source,
                &[(start, end, direct), (read.0, read.1, out.to_vec())],
            ),
        ));
    }
    children.extend(deferred);
    if let Some(child) = defer_blue_pair(source, &part, &header, &scopes, &protected) {
        children.push((cs(DEFER_BLUE_PAIR), child));
    }
    children
}

fn defer_green_copy(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    scopes: &[super::reuse_disjoint_color_scalar::Scope],
    arm: super::reuse_disjoint_color_scalar::Scope,
    seed: &[Option<usize>],
) -> Option<Text> {
    let clean = &part.clean;
    let (start, end) = span(seed, 0);
    let raw = group(clean, seed, 2);
    let out = group(clean, seed, 4);
    let raw_name = spelling(raw);
    let out_name = spelling(out);
    let clamp = re_m(&format!(
        concat!(
            r"^[ \t]*do \{{\r?\n([ \t]*)({id}) = \(s32\) \(\(s16\) ({raw}) \* {id}\) / 4096;\r?\n",
            r"[ \t]*\}} while \(0\);\r?\n[ \t]*if \(\(s16\) \2 >= 0x100\) \{{\r?\n",
            r"[ \t]*{out} = 0xFF;\r?\n[ \t]*\}} else \{{\r?\n",
            r"[ \t]*{out} = \(u16\) \2;\r?\n[ \t]*\}}",
        ),
        id = IDENT, raw = raw_name, out = out_name
    ));
    let hits = finditer(&clamp, clean, end, arm.1);
    let [site] = hits.as_slice() else { return None };
    let (clamp_start, clamp_end) = span(site, 0);
    let read = span(site, 3).0;
    let region = initialized_region(clean, arm, span(seed, 2).0, read)?;
    let names = re(&format!(r"\b(?:{raw_name}|{out_name})\b"));
    if source[start..end] != clean[start..end]
        || source[clamp_start..clamp_end] != clean[clamp_start..clamp_end]
        || names.search(&clean[end..clamp_start], 0).is_some()
        || [raw, out].into_iter().any(|word| {
            [start, read].into_iter().any(|at| {
                !declared(part, word, at, header)
                    .is_some_and(|(kind, stars)| kind == cs("u16") && stars.is_empty())
            }) || complex_declarator(&clean[arm.0..clamp_end], word)
        })
        || declarators(&clean[arm.0..clamp_end], out).len() != 1
    {
        return None;
    }
    let raw_decl = locals_for(part).into_iter().find(|local| local.name(part) == raw)?;
    let word = re(&format!(r"\b{raw_name}\b"));
    let declaration = re_m(&format!(r"^[ \t]*u16[ \t]+({raw_name});"));
    let ranges = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))?;
    let (flow, offset) = arm_flow(&clean[arm.0..arm.1], raw)?;
    if !independent_arms(part, &ranges, raw, raw_decl.name_span.0, &word, &declaration)
        || !confines_live_range(&flow, raw, offset + start - arm.0, offset + clamp_end - arm.0)
        || !jumps_stay_in_arm(
            clean, part.opening + 1, part.end, scopes, &BTreeSet::from([arm]), arm, &[region],
        )
    {
        return None;
    }
    let indent = spelling(group(clean, seed, 1));
    let clamp_indent = spelling(group(clean, site, 1));
    let decode = spelling(group(clean, seed, 3));
    let newline = if source[end - 2..end] == cs("\r\n") { "\r\n" } else { "\n" };
    let direct = cs(&format!("{indent}{out_name} = (u16) {decode};{newline}"));
    let copy = cs(&format!("{clamp_indent}{raw_name} = (u16) {out_name};{newline}"));
    let insert = span(site, 1).0;
    Some(edit(source, &[(start, end, direct), (insert, insert, copy)]))
}

fn defer_blue_pair(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    scopes: &[super::reuse_disjoint_color_scalar::Scope],
    protected: &impl Fn(&[char]) -> bool,
) -> Option<Text> {
    let clean = &part.clean;
    let seed = re_m(&format!(
        r"^([ \t]*)({IDENT}) = (\({IDENT} & 0x1F\) \* 8);\r?\n\1({IDENT}) = (?:\(s16\)[ \t]*)?\2;\r?\n"
    ));
    let mut sites = vec![];
    for found in finditer(&seed, clean, part.opening + 1, part.end) {
        let (start, end) = span(&found, 0);
        let raw = group(clean, &found, 2);
        let out = group(clean, &found, 4);
        if raw == out
            || [raw, out].into_iter().any(|word| {
                protected(word)
                    || declarators(part.body(), word).len() != 1
                    || complex_declarator(part.body(), word)
                    || !declared(part, word, start, header)
                        .is_some_and(|(kind, stars)| kind == cs("u16") && stars.is_empty())
            })
        {
            continue;
        }
        let Some(arm) = arm_at(scopes, start) else { continue };
        let raw_name = spelling(raw);
        let out_name = spelling(out);
        let direct = re_m(&format!(
            concat!(
                r"^([ \t]*){out} = \(u16\) \(\(\(s32\) \(\(s16\) ({raw}) \* {id}\)\) / 4096\);\r?\n",
                r"[ \t]*if \(\(s16\) {out} >= 0x100\) \{{\r?\n[ \t]*{out} = 0xFF;\r?\n[ \t]*\}}",
            ),
            raw = raw_name, out = out_name, id = IDENT,
        ));
        let staged = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n([ \t]*)({id}) = \(s32\) \(\(s16\) ({raw}) \* {id}\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n[ \t]*{out} = \(u16\) \2;\r?\n",
                r"[ \t]*if \(\(s16\) \2 >= 0x100\) \{{\r?\n[ \t]*{out} = 0xFF;\r?\n[ \t]*\}}",
            ),
            raw = raw_name, out = out_name, id = IDENT,
        ));
        let direct_hits = finditer(&direct, clean, end, arm.1);
        let staged_hits = finditer(&staged, clean, end, arm.1);
        let (site, read_group, is_staged) = match (direct_hits.as_slice(), staged_hits.as_slice()) {
            ([hit], []) => (hit, 2, false),
            ([], [hit]) => (hit, 3, true),
            _ => continue,
        };
        let (clamp_start, clamp_end) = span(site, 0);
        let read = span(site, read_group).0;
        let Some(region) = initialized_region(clean, arm, span(&found, 2).0, read) else {
            continue;
        };
        let names = re(&format!(r"\b(?:{raw_name}|{out_name})\b"));
        if source[start..end] != clean[start..end]
            || source[clamp_start..clamp_end] != clean[clamp_start..clamp_end]
            || names.search(&clean[end..clamp_start], 0).is_some()
            || !jumps_stay_in_arm(
                clean, part.opening + 1, part.end, scopes, &BTreeSet::from([arm]), arm, &[region],
            )
        {
            continue;
        }
        let Some((flow, offset)) = arm_flow(&clean[arm.0..arm.1], raw) else { continue };
        if !confines_live_range(&flow, raw, offset + start - arm.0, offset + clamp_end - arm.0) {
            continue;
        }
        let indent = spelling(group(clean, &found, 1));
        let clamp_indent = spelling(group(clean, site, 1));
        let decode = spelling(group(clean, &found, 3));
        let newline = if source[end - 2..end] == cs("\r\n") { "\r\n" } else { "\n" };
        let insert = span(site, 1).0;
        let changes = [
            (start, end, cs(&format!("{indent}{out_name} = {decode};{newline}"))),
            (insert, insert, cs(&format!("{clamp_indent}{raw_name} = (u16) {out_name};{newline}"))),
        ];
        sites.push((arm, raw, out, is_staged, changes));
    }

    // The direct and staged forms select different compiler allocation paths.
    // Offer the coherent change across the two arms as one candidate.
    let [(left, raw, out, staged, left_edits), (right, other_raw, other_out, other_staged, right_edits)] =
        sites.as_slice()
    else {
        return None;
    };
    if left == right || left.2 != right.2 || raw != other_raw || out != other_out || staged == other_staged {
        return None;
    }
    let local = locals_for(part).into_iter().find(|local| local.name(part) == *raw)?;
    let raw_name = spelling(raw);
    let word = re(&format!(r"\b{raw_name}\b"));
    let declaration = re_m(&format!(r"^[ \t]*u16[ \t]+({raw_name});"));
    let ranges = close(clean, left.2, '{', '}').and_then(|stop| arms(clean, left.2, stop))?;
    if !independent_arms(part, &ranges, raw, local.name_span.0, &word, &declaration) {
        return None;
    }
    let edits = [left_edits.as_slice(), right_edits.as_slice()].concat();
    Some(edit(source, &edits))
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "fold_projected_green_seed_copy.variants" {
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
    const HEADER: &str =
        "typedef short s16; typedef int s32; typedef unsigned short u16; typedef unsigned int u32;";
    const SOURCE: &str = r#"void f(int mode) {
u16 packed;
u16 raw;
s16 green;
s32 scale;
s32 calc;
switch (mode) {
case 1:
{
packed = 0x7FFF;
scale = 345;
raw = (u16) ((u32) (packed & 0x7E0) >> 3);
green = raw;
if (scale != 0x1000) {
do {
calc = (s32) ((s16) raw * scale) / 4096;
} while (0);
green = (s16) calc;
if ((s16) calc >= 0x100) {
green = 0xFF;
}
}
output->rg = (u16)green;
raw = 8;
output->s = raw;
}
break;
default:
break;
}
}
"#;

    fn propose(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn folds_bounded_green_and_scales_it_in_place() {
        let result = propose(SOURCE);
        assert_eq!(result.len(), 1);
        let text = spelling(&result[0].1);
        assert!(text.contains("green = (s16) ((u32) (packed & 0x7E0) >> 3);"));
        assert!(text.contains("((s16) green * scale) / 4096"));
        assert!(!text.contains("green = raw;"));
        assert!(text.contains("raw = 8;"));
    }

    #[test]
    fn leaves_a_live_seed_or_changed_carrier_alone() {
        for (old, new) in [
            ("raw = 8;\n", ""),
            ("if (scale !=", "green = 123;\nif (scale !="),
            ("u16 raw;", "volatile u16 raw;"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
    #[test]
    fn delays_the_raw_copy_to_the_unsigned_green_scale() {
        let source = SOURCE.replace("s16 green;\n", "")
            .replace("case 1:\n{\n", "case 1:\n{\nu16 green;\n")
            .replace("green = (s16) calc;\n", "")
            .replace("green = 0xFF;\n}", "green = 0xFF;\n} else {\ngreen = (u16) calc;\n}")
            .replace("default:\nbreak;", "default:\n{\nu16 green;\ngreen = 3;\noutput->s = green;\n}\nbreak;");
        let expected = source
            .replace("raw = (u16) ((u32) (packed & 0x7E0) >> 3);\ngreen = raw;",
                     "green = (u16) ((u32) (packed & 0x7E0) >> 3);")
            .replace("do {\ncalc", "do {\nraw = (u16) green;\ncalc");
        assert!(propose(&source).contains(&(cs(DEFER_GREEN), cs(&expected))));
        let reads_raw = source.replace("if (scale !=", "output->s = raw;\nif (scale !=");
        assert!(propose(&reads_raw).iter().all(|(family, _)| *family != cs(DEFER_GREEN)));
    }

    #[test]
    fn defers_the_unsigned_blue_pair_across_distinct_clamp_shapes() {
        let source = r#"void f(int mode, Uv *output) {
u16 raw;
u16 blue;
u16 packed;
s32 calc;
s32 scale;
switch (mode) {
case 1:
{
packed = 0x7FFF;
scale = 345;
raw = (packed & 0x1F) * 8;
blue = (s16)raw;
if (scale != 0x1000) {
blue = (u16) (((s32) ((s16) raw * scale)) / 4096);
if ((s16) blue >= 0x100) {
blue = 0xFF;
}
}
output->rg = blue;
raw = 8;
output->s = raw;
}
break;
case 2:
{
packed = 0x7FFE;
scale = 346;
raw = (packed & 0x1F) * 8;
blue = raw;
if (scale != 0x1000) {
do {
calc = (s32) ((s16) raw * scale) / 4096;
} while (0);
blue = (u16) calc;
if ((s16) calc >= 0x100) {
blue = 0xFF;
}
}
output->rg = blue;
}
break;
default:
break;
}
}
"#;
        let expected = source
            .replace("raw = (packed & 0x1F) * 8;\nblue = (s16)raw;", "blue = (packed & 0x1F) * 8;")
            .replace("raw = (packed & 0x1F) * 8;\nblue = raw;", "blue = (packed & 0x1F) * 8;")
            .replace("blue = (u16) (((s32)", "raw = (u16) blue;\nblue = (u16) (((s32)")
            .replace("do {\ncalc", "do {\nraw = (u16) blue;\ncalc");
        assert!(propose(source).contains(&(cs(DEFER_BLUE_PAIR), cs(&expected))));
        let live_raw = source.replace("raw = 8;\n", "");
        let observes_blue = source.replace("do {", "output->s = blue;\ndo {");
        for invalid in [&live_raw, &observes_blue] {
            assert!(propose(invalid).iter().all(|(family, _)| *family != cs(DEFER_BLUE_PAIR)));
        }
    }

    #[test]
    fn directs_blue_decode_and_rejects_a_live_value_after_the_switch() {
        let source = SOURCE
            .replace("(u16) ((u32) (packed & 0x7E0) >> 3)", "(packed & 0x1F) * 8")
            .replace("green = raw;", "green = (s16)raw;");
        let result = propose(&source);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].0, cs(BLUE));
        assert!(spelling(&result[0].1).contains("green = (packed & 0x1F) * 8;"));
        assert!(propose(&source.replace(
            "default:\nbreak;\n}",
            "default:\nbreak;\n}\noutput->s = raw;"
        ))
        .is_empty());
    }
}
