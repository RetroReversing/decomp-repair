//! Read the final packed face index together with the color that uses it.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "delay_overlay_palette_index";
const MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 125,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->indices[1];") || !contains(source, ">> 0xC;") {
        return vec![];
    }
    let Some(view) = view(source, name) else {
        return vec![];
    };
    let clean = &view.clean;
    let start = view.opening;
    let stop = view.end;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..start]);
    let macro_directive = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*");
    let definitions = finditer(&macro_directive, &context, 0, context.len());
    if definitions.is_empty()
        || definitions
            .iter()
            .any(|line| group(&context, line, 0).iter().collect::<String>().trim() != MACRO)
        || contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let initial = re_m(&format!(
        concat!(
            r"^[ \t]*u16 ({id});\r?\n",
            r"([ \t]*({id}) = \(\(({id}) \*\)({id})\)->indices\[1\];\r?\n",
            r"[ \t]*\1 = \3 >> 0xC;\r?\n)"
        ),
        id = IDENT,
    ));
    let text = |value: &[char]| value.iter().collect::<String>();
    let mut groups: BTreeMap<(String, String), Vec<Edit>> = BTreeMap::new();
    for head in finditer(&initial, clean, start, stop) {
        let palette = text(group(clean, &head, 1));
        let index = text(group(clean, &head, 3));
        let kind = text(group(clean, &head, 4));
        let face = text(group(clean, &head, 5));
        let layout = re(&format!(
            r"\btypedef\s+struct\s*\{{\s*u16\s+indices\[4\]\s*,\s*texture\[4\]\s*;\s*\}}\s*{kind}\s*;"
        ));
        if layout.search(&context, 0).is_none()
            || [&index, &palette]
                .iter()
                .any(|name| address_taken(view.body(), &cs(name)))
        {
            continue;
        }
        let index_decl = re_m(&format!(r"^[ \t]*u16 {index};\r?$"));
        if finditer(&index_decl, clean, start, stop).len() != 1 {
            continue;
        }

        let member = format!(r"\(\({kind} \*\){face}\)->indices");
        let lookups = re(&format!(
            concat!(
                r"\A[ \t]*({id}) = M2C_FIELD\(\(\(\({member}\[3\] & 0xFFF\) \* 8\) \+ ({id})\), u16 \*, 6\);\r?\n",
                r"[ \t]*({id}) = M2C_FIELD\(\(\(\({member}\[2\] & 0xFFF\) \* 8\) \+ \2\), u16 \*, 6\);\r?\n",
                r"[ \t]*({id}) = M2C_FIELD\(\(\(\(\(\(s16\){member}\[0\]\) & 0xFFF\) \* 8\) \+ \2\), u16 \*, 6\);\r?\n",
                r"[ \t]*({id}) = \(\(u32\) \(\4 & 0xF800\) >> 8\);\r?\n",
                r"([ \t]*({id}) = M2C_FIELD\(\(\(\({index} & 0xFFF\) \* 8\) \+ \2\), u16 \*, 6\);\r?\n)",
            ),
            id = IDENT,
            member = member,
            index = index,
        ));
        let (cut, after_head) = span(&head, 2);
        let rest = &clean[after_head..stop];
        let Some(body) = lookups.search(rest, 0) else {
            continue;
        };
        let names: BTreeSet<_> = [1, 2, 3, 4, 5, 7]
            .into_iter()
            .map(|n| text(group(rest, &body, n)))
            .chain([face, palette, index])
            .collect();
        if names.len() != 9
            || names
                .iter()
                .map(String::as_str)
                .chain([kind.as_str(), "u16"])
                .any(|name| {
                    re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{name}\b"))
                        .search(&context, 0)
                        .is_some()
                })
        {
            continue;
        }
        let (before_final, _) = span(&body, 6);
        let at = after_head + before_final;
        let base = text(group(rest, &body, 2));
        // The first three loads and red extraction do not read either moved value.
        groups.entry((kind, base)).or_default().extend([
            (cut, after_head, vec![]),
            (at, at, source[cut..after_head].to_vec()),
        ]);
    }
    groups
        .into_values()
        .map(|edits| (cs(FAMILY), edit(source, &edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "delay_overlay_palette_index.variants" {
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

    const LOOKUPS: &str = concat!(
        "{\nu16 palette;\n",
        "packed = ((Face *)face)->indices[1];\npalette = packed >> 0xC;\n",
        "a = M2C_FIELD((((((Face *)face)->indices[3] & 0xFFF) * 8) + colors), u16 *, 6);\n",
        "b = M2C_FIELD((((((Face *)face)->indices[2] & 0xFFF) * 8) + colors), u16 *, 6);\n",
        "c = M2C_FIELD((((((s16)((Face *)face)->indices[0]) & 0xFFF) * 8) + colors), u16 *, 6);\n",
        "red = ((u32) (c & 0xF800) >> 8);\n",
        "d = M2C_FIELD((((packed & 0xFFF) * 8) + colors), u16 *, 6);\n",
        "}\n",
    );
    const LAYOUT: &str = "typedef struct { u16 indices[4], texture[4]; } Face;";

    fn proposals(body: &str, header: &str) -> Vec<(Text, Text)> {
        let source = format!("void f(void) {{\nu16 packed;\n{body}}}");
        variants(&cs(&source), &cs("f"), &cs(header))
    }

    #[test]
    fn moves_the_index_and_nibble_together_before_the_final_lookup() {
        let header = format!("{MACRO}\n{LAYOUT}");
        let result = proposals(LOOKUPS, &header);
        assert_eq!(result.len(), 1);
        let output: String = result[0].1.iter().collect();
        assert!(output.contains(
            "red = ((u32) (c & 0xF800) >> 8);\npacked = ((Face *)face)->indices[1];\npalette = packed >> 0xC;\nd = M2C_FIELD"
        ));
    }

    #[test]
    fn rejects_aliased_values_and_observable_accesses() {
        let header = format!("{MACRO}\n{LAYOUT}");
        assert!(proposals(
            &LOOKUPS.replace("b = M2C_FIELD", "palette = M2C_FIELD"),
            &header
        )
        .is_empty());
        assert!(proposals(
            &LOOKUPS.replace("c = M2C_FIELD", "touch();\nc = M2C_FIELD"),
            &header
        )
        .is_empty());
        assert!(proposals(&format!("touch(&packed);\n{LOOKUPS}"), &header).is_empty());
        assert!(proposals(LOOKUPS, LAYOUT).is_empty());
        assert!(proposals(LOOKUPS, &format!("{header}\n# define colors colorBuffer()")).is_empty());
        assert!(proposals(LOOKUPS, &format!("{header}\n# undef M2C_FIELD")).is_empty());
    }
}
