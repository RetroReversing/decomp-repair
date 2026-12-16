//! Decode bounded RGB565 green directly into the halfword used by its clamp.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "fold_projected_green_seed_copy";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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
    if !contains(source, "& 0x7E0) >> 3);") || !contains(source, ") / 4096;") {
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
    let seed = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \(u16\) (\(\(u32\) \({IDENT} & 0x7E0\) >> 3\));\r?\n\1({IDENT}) = \2;\r?\n"
    ));
    let mut children = vec![];
    for found in finditer(&seed, clean, part.opening + 1, part.end) {
        let (start, end) = span(&found, 0);
        let raw = group(clean, &found, 2);
        let out = group(clean, &found, 4);
        let raw_name = spelling(raw);
        let out_name = spelling(out);
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        if raw == out
            || protected(raw)
            || protected(out)
            || [(raw, "u16"), (out, "s16")].into_iter().any(|(word, ty)| {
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
        // The mask and shift give at most 252, so either halfword captures
        // the same value. The earlier unsigned binding has no live-out use.
        let indent = spelling(group(clean, &found, 1));
        let decode = spelling(group(clean, &found, 3));
        let newline = if source[end - 2..end] == cs("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let direct = cs(&format!("{indent}{out_name} = (s16) {decode};{newline}"));
        children.push((
            cs(FAMILY),
            edit(
                source,
                &[(start, end, direct), (read.0, read.1, out.to_vec())],
            ),
        ));
    }
    children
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
}
