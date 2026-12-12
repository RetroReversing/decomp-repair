//! Gather the blue decode beside red and green from the same packed RGB555 word.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "gather_rgb555_blue";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Red,
    Green,
    Blue,
}

struct Decode {
    channel: Channel,
    target: String,
    word: String,
    bounds: (usize, usize),
}

fn spell(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "0xF800") || !contains(source, "0x7E0") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..function.opening]);
    if re(r"##").search(&context, 0).is_some()
        || re_m(r"^[ \t]*#").search(function.body(), 0).is_some()
    {
        return vec![];
    }

    let first_texture = re_m(&format!(
        r"^[ \t]*M2C_FIELD\(({IDENT}), u16 \*, 0\) = [^;{{}}\r\n]+;\r?\n"
    ));
    let next_texture = re_m(&format!(
        r"^[ \t]*M2C_FIELD\(({IDENT}), u16 \*, 2\) = [^;{{}}\r\n]+;\r?\n"
    ));
    let red = re_m(&format!(
        r"^[ \t]*({IDENT}) = (?:\(u16\) )?\(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?\n"
    ));
    let green = re_m(&format!(
        r"^[ \t]*({IDENT}) = (?:\(u16\) )?\(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);\r?\n"
    ));
    let blue = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(({IDENT}) & 0x1F\) \* 8;\r?\n"
    ));
    let decodes = [
        (Channel::Red, red),
        (Channel::Green, green),
        (Channel::Blue, blue),
    ];

    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&directives, &context, 0, context.len());
    let macro_uses = |variable: &str| {
        let token = re(&format!(r"\b{variable}\b"));
        macros
            .iter()
            .any(|m| token.search(group(&context, m, 0), 0).is_some())
    };
    let locals = |variable: &str, before: usize| {
        let declaration = re_m(&format!(
            r"^[ \t]*[su](?:16|32)[ \t]+{variable}[ \t]*;[ \t]*\r?$"
        ));
        let bindings = re_m(&format!(
            r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\**\s*{variable}[ \t]*[=;\[,]"
        ));
        let decl = finditer(&declaration, clean, function.opening + 1, before);
        decl.len() == 1
            && enclosing_block(
                clean,
                span(&decl[0], 0).0 as isize,
                function.opening as isize,
            ) == Some(function.opening as isize)
            && finditer(&bindings, clean, function.opening + 1, function.end).len() == 1
            && !macro_uses(variable)
            && !address_taken(function.body(), &cs(variable))
    };
    for (kind, bits, signed) in [
        ("s16", 16, true),
        ("u16", 16, false),
        ("s32", 32, true),
        ("u32", 32, false),
    ] {
        if re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{kind}\b"))
            .search(&context, 0)
            .is_some()
            || scalar(&cs(kind), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            || re(&format!(
                r"\btypedef\b[^;{{}}]*\bvolatile\b[^;{{}}]*\b{kind}\s*;"
            ))
            .search(&context, 0)
            .is_some()
        {
            return vec![];
        }
    }

    let mut batches: BTreeMap<(bool, usize), Vec<Edit>> = BTreeMap::new();
    for start in finditer(&first_texture, clean, function.opening + 1, function.end) {
        let start_at = span(&start, 0).0;
        let mut at = span(&start, 0).1;
        let mut block = Vec::new();
        while block.len() < 16 {
            let Some((channel, line)) = decodes.iter().find_map(|(channel, pattern)| {
                pattern
                    .search(clean, at)
                    .filter(|hit| span(hit, 0).0 == at)
                    .map(|hit| (*channel, hit))
            }) else {
                break;
            };
            let bounds = span(&line, 0);
            if source[bounds.0..bounds.1] != clean[bounds.0..bounds.1] {
                break;
            }
            block.push(Decode {
                channel,
                target: spell(group(clean, &line, 1)),
                word: spell(group(clean, &line, 2)),
                bounds,
            });
            at = bounds.1;
        }
        let Some(end) = next_texture.search(clean, at) else {
            continue;
        };
        if span(&end, 0).0 != at || group(clean, &start, 1) != group(clean, &end, 1) {
            continue;
        }
        let targets: BTreeSet<&str> = block.iter().map(|line| line.target.as_str()).collect();
        let inputs: BTreeSet<&str> = block.iter().map(|line| line.word.as_str()).collect();
        if targets.len() != block.len()
            || !targets.is_disjoint(&inputs)
            || targets
                .union(&inputs)
                .any(|variable| !locals(variable, start_at))
        {
            continue;
        }

        let mut ordinal = 0;
        for (index, pair) in block.windows(2).enumerate() {
            let (red, green) = (&pair[0], &pair[1]);
            if red.channel != Channel::Red
                || green.channel != Channel::Green
                || green.word != red.word
            {
                continue;
            }
            ordinal += 1;
            let Some(blue) = block[index + 2..]
                .iter()
                .find(|line| line.channel == Channel::Blue && line.word == green.word)
            else {
                continue;
            };
            let (lo, hi) = blue.bounds;
            for (before_green, destination) in [(false, green.bounds.1), (true, green.bounds.0)] {
                if lo != destination {
                    batches.entry((before_green, ordinal)).or_default().extend([
                        (destination, destination, source[lo..hi].to_vec()),
                        (lo, hi, vec![]),
                    ]);
                }
            }
        }
    }
    batches
        .values()
        .map(|edits| (cs(FAMILY), edit(source, edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "gather_rgb555_blue.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPES: &str = "typedef signed short s16; typedef unsigned short u16; typedef signed int s32; typedef unsigned int u32;";

    const SEED: &str = concat!(
        "void draw(s32 variant) {\n",
        "u16 left;\nu16 right;\nu16 a;\nu16 b;\nu16 c;\nu16 d;\nu16 e;\nu16 f;\n",
        "if (variant) {\n",
        "left = texture[0];\nright = texture[1];\n",
        "M2C_FIELD(cache, u16 *, 0) = tex0;\n",
        "a = (u16) ((u32) (left & 0xF800) >> 8);\n",
        "b = (u16) ((u32) (left & 0x7E0) >> 3);\n",
        "d = (u16) ((u32) (right & 0xF800) >> 8);\n",
        "e = (u16) ((u32) (right & 0x7E0) >> 3);\n",
        "c = (left & 0x1F) * 8;\n",
        "f = (right & 0x1F) * 8;\n",
        "M2C_FIELD(cache, u16 *, 2) = tex1;\n",
        "emit(a, b, c, d, e, f);\n}\n}",
    );

    #[test]
    fn gathers_the_same_component_group_across_matching_blocks() {
        let branch = &SEED[SEED.find("if (variant)").unwrap()..SEED.len() - 1];
        let source = SEED.strip_suffix('}').unwrap().to_string() + branch + "}";
        let output = variants(&cs(&source), &cs("draw"), &cs(TYPES));
        assert_eq!(output.len(), 4);
        let second = spell(&output[1].1);
        assert_eq!(
            second
                .matches("e = (u16) ((u32) (right & 0x7E0) >> 3);\nf =")
                .count(),
            2
        );
        assert_eq!(
            second
                .matches("b = (u16) ((u32) (left & 0x7E0) >> 3);\nd =")
                .count(),
            2
        );
    }

    #[test]
    fn also_tests_blue_between_red_and_green_when_other_decodes_are_already_adjacent() {
        let after = "c = (left & 0x1F) * 8;\n";
        let green = "b = (u16) ((u32) (left & 0x7E0) >> 3);\n";
        let source = SEED
            .replace(after, "")
            .replace(green, &format!("{green}{after}"));
        let output = variants(&cs(&source), &cs("draw"), &cs(TYPES));
        assert!(output
            .iter()
            .any(|(_, candidate)| spell(candidate).contains(&format!("{after}{green}"))));
    }

    #[test]
    fn stops_at_unknown_stores_calls_or_exposed_values() {
        for changed in [
            SEED.replace("c = (left", "call();\nc = (left"),
            SEED.replace("c = (left", "left = changed;\nc = (left"),
            SEED.replace("c = (left", "entry:\nc = (left"),
            SEED.replace("u16 f;", "volatile u16 f;"),
            SEED.replace("emit(a, b, c, d, e, f)", "emit(a, b, c, d, e, &f)"),
        ] {
            assert!(
                variants(&cs(&changed), &cs("draw"), &cs(TYPES)).is_empty(),
                "{changed}"
            );
        }
        for macro_text in ["#define f alias", "#define escape() \\\n &f"] {
            assert!(variants(
                &cs(SEED),
                &cs("draw"),
                &cs(&format!("{TYPES}\n{macro_text}"))
            )
            .is_empty());
        }
    }
}
