//! Commit a narrowed fixed-point shade once, after testing the separate quotient.
//! GCC can allocate the quotient and the destination differently when only one
//! branch's result reaches the destination.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::narrow_store_repairs::declared;
use super::outline_scaled_halfword_clamp::definition;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "split_scaled_halfword_commit";
const FULL_WIDTH: &str = "split_full_width_scaled_halfword_commit";
const EXPAND: &str = "expand_scaled_halfword_clamp";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, EXPAND, FULL_WIDTH],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "/ 4096;") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || [(cs("s16"), 16, true), (cs("u16"), 16, false), (cs("s32"), 32, true)]
            .into_iter().any(|(ty, bits, signed)|
                scalar(&ty, &context, Some(&cs("mips")), &[]) != Some((bits, signed)))
    {
        return vec![];
    }
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    let identifier = re(IDENT);
    let pattern = re_m(&format!(concat!(
        r"^([ \t]*)do \{{[ \t]*\r?\n",
        r"[ \t]*({id}) = \(s32\) \(\(s16\) {id} \* {id}\) / 4096;[ \t]*\r?\n",
        r"\1\}} while \(0\);[ \t]*(\r?\n)",
        r"(\1({id}) = \(u16\) \2;[ \t]*\r?\n)",
        r"(\1if \((?:\(s16\) )?\2 >= (?:0x100|256)\) \{{[ \t]*\r?\n",
        r"([ \t]*)\5 = (?:0xFF|255);[ \t]*\r?\n)",
        r"\1\}}(?=[ \t]*\r?\n)(?!\s*else\b)"
    ), id = IDENT));
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    let mut output = expand_helpers(source, &part, &header, &macros);
    let mut full_width = Vec::new();
    for hit in sites {
        let (begin, end) = span(&hit, 0);
        let (edit_start, _) = span(&hit, 4);
        let quotient = group(clean, &hit, 2);
        let destination = group(clean, &hit, 5);
        if source[begin..end] != clean[begin..end] || quotient == destination
            || identifier.find_all(&clean[begin..end]).iter()
                .any(|word| macros.contains(group(&clean[begin..end], word, 0)))
        {
            continue;
        }
        let ordinary = |name: &[char], ty: &str| {
            !address_taken(part.body(), name)
                && declared(&part, name, begin, &header) == Some((cs(ty), vec![]))
        };
        if !ordinary(quotient, "s32") || !ordinary(destination, "u16") {
            continue;
        }
        let indent = group(clean, &hit, 1);
        let newline = group(clean, &hit, 3);
        let assignment = &group(clean, &hit, 4)[indent.len()..];
        let clamp = group(clean, &hit, 6);
        let inner_indent = group(clean, &hit, 7);
        let replacement = [
            clamp, indent, &cs("} else {"), newline, inner_indent, assignment, indent, &['}'],
        ].concat();
        let child = edit(source, &[(edit_start, end, replacement)]);
        if contains(clamp, "if ((s16) ") {
            output.push((cs(FAMILY), child));
        } else {
            full_width.push((cs(FULL_WIDTH), child));
        }
    }
    output.extend(full_width);
    output
}

/// Expand only the pure helper emitted by the outlining repair. Keep the full
/// signed quotient for the test and write the local destination in either arm.
fn expand_helpers(
    source: &[char],
    part: &View,
    header: &[char],
    macros: &BTreeSet<Text>,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let signature = re_m(&format!(r"^static __inline__ u16 ({IDENT})\("));
    let directive = re_m(r"^[ \t]*#[ \t]*(if|ifdef|ifndef|endif)\b");
    let local = fresh(source, header, &cs("shadeQuotient"));
    let local: String = local.iter().collect();
    let mut output = Vec::new();
    for helper in finditer(&signature, clean, 0, part.opening) {
        let (start, _) = span(&helper, 0);
        let helper_name = group(clean, &helper, 1);
        let name: String = helper_name.iter().collect();
        let word = re(&format!(r"\b{name}\b"));
        let depth: i32 = directive.find_all(&clean[..start]).iter().map(|hit| {
            if group(&clean[..start], hit, 1) == cs("endif") { -1 } else { 1 }
        }).sum();
        if depth != 0 || directive.search(clean, start).is_some()
            || word.search(header, 0).is_some()
            || ["static", "__inline__", "u16", "s16", "s32", "component", "scale", "scaled"]
                .iter().any(|keyword| macros.contains(&cs(keyword)))
            || macros.contains(helper_name)
        {
            continue;
        }
        let newline = if contains(&clean[start..], "\r\n") { "\r\n" } else { "\n" };
        let expected = cs(&definition(&name, newline));
        if !source[start..].starts_with(&expected) {
            continue;
        }

        let call = re_m(&format!(
            r"^([ \t]*)({id}) = {name}\(\(s16\)\2, ({id})\);(?=[ \t]*\r?\n)",
            id = IDENT,
        ));
        let calls = finditer(&call, clean, part.opening + 1, part.end);
        // Reject other occurrences, including local declarations shadowing the helper.
        if word.find_all(clean).len() != calls.len() + 1 {
            continue;
        }
        for site in calls {
            let (begin, end) = span(&site, 0);
            let destination = group(clean, &site, 2);
            let scale = group(clean, &site, 3);
            if source[begin..end] != clean[begin..end]
                || [destination, scale].iter().any(|value| macros.contains(*value))
                || address_taken(part.body(), destination)
                || declared(part, destination, begin, header) != Some((cs("u16"), vec![]))
                || declared(part, scale, begin, header) != Some((cs("s32"), vec![]))
            {
                continue;
            }
            let indent: String = group(clean, &site, 1).iter().collect();
            let inner = if indent.is_empty() { "" } else { "    " };
            let destination: String = destination.iter().collect();
            let scale: String = scale.iter().collect();
            let replacement = format!(concat!(
                "{i}{{\n",
                "{i}{n}s32 {local} = (s32) ((s16) {destination} * {scale}) / 4096;\n",
                "{i}{n}if ({local} >= 0x100) {{\n",
                "{i}{n}{n}{destination} = 0xFF;\n",
                "{i}{n}}} else {{\n",
                "{i}{n}{n}{destination} = (u16) {local};\n",
                "{i}{n}}}\n",
                "{i}}}",
            ), i = indent, n = inner, local = local, destination = destination, scale = scale);
            output.push((cs(EXPAND), edit(source, &[(begin, end, cs(&replacement.replace('\n', newline)))])));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "split_scaled_halfword_commit.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = concat!(
        "void shade(u16 raw, s32 scale) {\n",
        "    s32 value;\n    u16 green;\n",
        "    do {\n        value = (s32) ((s16) raw * scale) / 4096;\n    } while (0);\n",
        "    green = (u16) value;\n    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    }\n",
        "    consume(green);\n}\n",
    );

    fn run(source: &str) -> Vec<(Text, Text)> {
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32;");
        variants(&cs(source), &cs("shade"), &header)
    }

    #[test]
    fn commits_the_same_halfword_in_both_clamp_paths() {
        let output = INPUT.replace(
            "    green = (u16) value;\n    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    }",
            "    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    } else {\n        green = (u16) value;\n    }",
        );
        assert_eq!(run(INPUT), vec![(cs(FAMILY), cs(&output))]);
    }

    #[test]
    fn preserves_the_full_width_quotient_in_the_branch() {
        let input = INPUT.replace("if ((s16) value", "if (value");
        let expected = input.replace(
            "    green = (u16) value;\n    if (value >= 0x100) {\n        green = 0xFF;\n    }",
            "    if (value >= 0x100) {\n        green = 0xFF;\n    } else {\n        green = (u16) value;\n    }",
        );
        assert_eq!(run(&input), [(cs(FULL_WIDTH), cs(&expected))]);
        assert!(run(&input.replace("u16 green;", "volatile u16 green;")).is_empty());
        assert!(run(&input.replace("consume(green)", "consume(&green)")).is_empty());
        assert!(run(&input.replace("s32 value;", "u16 value;")).is_empty());
    }

    fn helper_input() -> String {
        definition("scale_sample", "\n") + concat!(
            "void shade(u16 raw, s32 gain) {\n",
            "    u16 green = raw;\n",
            "    green = scale_sample((s16)green, gain);\n",
            "    consume(green);\n}\n",
        )
    }

    #[test]
    fn expands_a_pure_helper_with_a_full_width_comparison() {
        let input = helper_input();
        let expected = input.replace("    green = scale_sample((s16)green, gain);", concat!(
            "    {\n",
            "        s32 shadeQuotient = (s32) ((s16) green * gain) / 4096;\n",
            "        if (shadeQuotient >= 0x100) {\n",
            "            green = 0xFF;\n",
            "        } else {\n",
            "            green = (u16) shadeQuotient;\n",
            "        }\n",
            "    }",
        ));
        assert_eq!(run(&input), vec![(cs(EXPAND), cs(&expected))]);
        let conflicting = input.replace("consume(green)", "consume(shadeQuotient)");
        assert_eq!(run(&conflicting), vec![(cs(EXPAND),
            cs(&expected.replace("shadeQuotient", "shadeQuotient_")
                .replace("consume(green)", "consume(shadeQuotient)")))]);
    }

    #[test]
    fn leaves_other_helpers_and_observable_destinations_alone() {
        let input = helper_input();
        for (from, to) in [
            ("scaled >= 0x100", "(s16)scaled >= 0x100"),
            ("static __inline__", "static"),
            ("void shade", "#if MODE\nvoid shade"),
            ("u16 green", "volatile u16 green"),
            ("consume(green)", "consume(&green)"),
            ("consume(green)", "consume(&scale_sample)"),
            ("s32 gain", "u16 gain"),
        ] {
            assert!(run(&input.replace(from, to)).is_empty(), "{to}");
        }
        let macro_input = format!("#define scale_sample(a, b) other(a, b)\n{input}");
        assert!(run(&macro_input).is_empty());
    }

    #[test]
    fn resolves_same_name_locals_in_disjoint_blocks() {
        let source = INPUT.replace("    do {", "    { u16 green; consume(green); }\n    do {");
        assert_eq!(run(&source).len(), 1);
    }

    #[test]
    fn requires_an_ordinary_local_and_direct_quotient_test() {
        for (old, new) in [
            ("u16 green;", "volatile u16 green;"),
            ("consume(green);", "consume(&green);"),
            ("(s16) value >=", "(s16) green >="),
            ("    consume(green);", "    else { consume(green); }"),
            ("        green = 0xFF;", "        green = consume(value);"),
        ] {
            assert!(run(&INPUT.replace(old, new)).is_empty(), "{new}");
        }
    }
}
