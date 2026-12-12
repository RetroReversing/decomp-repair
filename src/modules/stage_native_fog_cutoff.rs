//! Give the native palette gate a local cutoff while keeping the shading flag live.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;
const FAMILY: &str = "stage_native_fog_cutoff";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 127,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " - 0xA0) < ") || !contains(source, " != 0x60) != 0)") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    if contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs32\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let region = re_m(&format!(
        concat!(
            r"^([ \t]*)({id}) = (\(({id}) - 0xA0\)) < ({id});(\r?\n)",
            r"[ \t]*({id}) = ({id});\r?\n",
            r"[ \t]*if \(\(\2 \|\| ({id}) != 0x60\) != 0\) \{{\r?\n",
            r"[ \t]*\7 = \8 \+ ({id});\r?\n",
            r"([ \t]*\}}\r?\n)",
            r"[ \t]*if \(\2 != 0\) \{{\r?\n",
        ),
        id = IDENT,
    ));
    let cutoff = fresh(source, header, "faceFogCutoff");
    let text = |value: &[char]| value.iter().collect::<String>();
    let mut groups: BTreeMap<[String; 3], Vec<Edit>> = BTreeMap::new();
    for found in finditer(&region, clean, start, stop) {
        let [flag, limit, depth, bucket, palette, mode, blend] =
            [2, 4, 5, 7, 8, 9, 10].map(|n| text(group(clean, &found, n)));
        let (first, _) = span(&found, 0);
        if !matches!(
            clean[start..first]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace()),
            Some(';' | '{')
        ) || [
            flag.as_str(),
            depth.as_str(),
            &bucket,
            &palette,
            &mode,
            &blend,
            &limit,
            "s32",
        ]
        .into_iter()
        .any(|part| {
            re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{part}\b"))
                .search(&context, 0)
                .is_some()
        }) {
            continue;
        }
        let plain_limit = re_m(&format!(r"^[ \t]*extern s32 {limit};\r?$"));
        if plain_limit.search(&context, 0).is_none()
            || !declarators(function.body(), &cs(&limit)).is_empty()
            || complex_declarator(function.body(), &cs(&limit))
        {
            continue;
        }
        if [&flag, &depth, &mode].iter().any(|name| {
            let plain = re_m(&format!(r"^[ \t]*s32 {name};\r?$"));
            let declarations = finditer(&plain, clean, start, stop);
            let [local] = declarations.as_slice() else {
                return true;
            };
            let qualified = re_m(&format!(
                r"^[^\r\n;{{}}]*\bvolatile\b[^\r\n;{{}}]*\b{name}\b"
            ));
            declarators(function.body(), &cs(name)).len() != 1
                || complex_declarator(function.body(), &cs(name))
                || qualified.search(clean, 0).is_some()
                || enclosing_block(clean, span(local, 0).0 as isize, start as isize)
                    != Some(start as isize)
        }) {
            continue;
        }

        // The block ends before the existing shading branch, which still reads the flag.
        let indent = text(group(clean, &found, 1));
        let newline = text(group(clean, &found, 6));
        let (lo, hi) = span(&found, 3);
        let (_, end) = span(&found, 11);
        groups
            .entry([limit.clone(), mode, blend])
            .or_default()
            .extend([
                (
                    first,
                    first,
                    cs(&format!(
                        "{indent}{{{newline}{indent}s32 {cutoff} = {limit} - 0xA0;{newline}"
                    )),
                ),
                (lo, hi, cs(&cutoff)),
                (end, end, cs(&format!("{indent}}}{newline}"))),
            ]);
    }
    groups
        .into_values()
        .map(|edits| (cs(FAMILY), edit(source, &edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "stage_native_fog_cutoff.variants" {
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

    const ARM: &str = concat!(
        "flag = (fogLimit - 0xA0) < depth;\n",
        "bucket = palette;\n",
        "if ((flag || mode != 0x60) != 0) {\n",
        "bucket = palette + fogBank;\n}\n",
        "if (flag != 0) {\nshade();\n}\n",
    );

    fn propose(body: &str, declarations: &str, header: &str) -> Vec<(Text, Text)> {
        let source = format!("void f(void) {{\ns32 flag;\ns32 depth;\n{declarations}\n{body}}}");
        variants(&cs(&source), &cs("f"), &cs(header))
    }

    #[test]
    fn stages_the_cutoff_for_both_palette_gates() {
        let arms = format!(
            "switch (format) {{\ncase 0:\n{{\n{ARM}}} break;\ncase 1:\n{{\n{ARM}}} break;\n}}\n"
        );
        let result = propose(&arms, "s32 mode;", "extern s32 fogLimit;");
        assert_eq!(result.len(), 1);
        let child: String = result[0].1.iter().collect();
        assert_eq!(
            child
                .matches("s32 faceFogCutoff = fogLimit - 0xA0;")
                .count(),
            2
        );
        assert_eq!(child.matches("flag = faceFogCutoff < depth;").count(), 2);
        assert_eq!(child.matches("}\n}\nif (flag != 0) {").count(), 2);
    }

    #[test]
    fn declines_volatile_inputs_and_guarded_or_altered_statements() {
        assert!(propose(ARM, "s32 mode;", "extern volatile s32 fogLimit;").is_empty());
        assert!(propose(ARM, "volatile s32 mode;", "extern s32 fogLimit;").is_empty());
        let guarded = format!("if (visible)\n{ARM}");
        assert!(propose(&guarded, "s32 mode;", "extern s32 fogLimit;").is_empty());
        let modified = ARM.replace(
            "bucket = palette + fogBank;",
            "touch();\nbucket = palette + fogBank;",
        );
        assert!(propose(&modified, "s32 mode;", "extern s32 fogLimit;").is_empty());
    }
}
