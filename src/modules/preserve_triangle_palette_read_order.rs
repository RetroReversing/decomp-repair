//! Preserve an indexed palette read beside the existing ordered triangle texture reads.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "preserve_triangle_palette_read_order";
const FIELD_MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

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
    if !contains(source, " = faceTexture[-2];") || !contains(source, ">> 3) & 0xFC);") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef|include)\b[^\r\n]*");
    let definitions = finditer(&directives, &context, 0, context.len());
    let mut field_macro = false;
    for definition in definitions {
        let directive: String = group(&context, &definition, 0).iter().collect();
        if directive.trim() == FIELD_MACRO {
            field_macro = true;
        } else if directive.contains("M2C_FIELD")
            || directive.trim_start().starts_with("#include")
            || directive.trim_start().starts_with("#undef")
        {
            return vec![];
        }
    }
    if !field_macro
        || contains(&context, "##")
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || [("u16", 16), ("u32", 32)].into_iter().any(|(ty, width)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((width, false))
        })
    {
        return vec![];
    }
    let shape = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = M2C_FIELD\(\(\(\(faceTexture\[-1\] & 0xFFF\) \* 8\) \+ ({id})\), u16 \*, 6\);\r?\n",
            r"[ \t]*{id} = \(u16\) \(\(u32\) \(\1 & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*({id}) = (faceTexture\[-2\]);\r?\n",
            r"[ \t]*({id}) = \*\(const volatile u16 \*\)&faceTexture\[0\];\r?\n",
            r"(?:[ \t]*{id} = \(\((?:\5 >> 8|\5 & 0xFF)\) \* 0x10\);\r?\n)*",
            r"[ \t]*{id} = \3 >> 0xC;\r?\n",
            r"[ \t]*({id}) = (\(\(\1 >> 3\) & 0xFC\));\r?\n",
            r"[ \t]*{id} = M2C_FIELD\(\(\(\(\3 & 0xFFF\) \* 8\) \+ \2\), u16 \*, 6\);",
        ),
        id = IDENT
    ));
    let mut children = vec![];
    for matched in finditer(&shape, clean, part.opening + 1, part.end) {
        let (start, end) = span(&matched, 0);
        if source[start..end] != clean[start..end]
            || !declared(&part, &cs("faceTexture"), start, &header)
                .is_some_and(|(kind, stars)| kind == cs("const u16") && stars == cs("*"))
        {
            continue;
        }
        let names = [1, 3, 5, 6].map(|n| group(clean, &matched, n));
        if names.iter().enumerate().any(|(i, word)| names[..i].contains(word))
            || names.iter().any(|word| {
                !declared(&part, word, start, &header)
                    .is_some_and(|(kind, stars)| kind == cs("u16") && stars.is_empty())
            })
        {
            continue;
        }
        let word: String = names[0].iter().collect();
        let macros = re_m(&format!(
            r"^[ \t]*#[ \t]*define[ \t]+(?:faceTexture|u16|u32|{})\b",
            names.iter().map(|name| name.iter().collect::<String>()).collect::<Vec<_>>().join("|")
        ));
        if macros.search(&context, 0).is_some() {
            continue;
        }
        // The green forms extract the same six bits from the unsigned word.
        // Keep that mask before the shift when extending the neighboring
        // texture-read ordering to the palette halfword.
        let (read_start, read_end) = span(&matched, 4);
        let (green_start, green_end) = span(&matched, 7);
        let child = edit(source, &[
            (read_start, read_end, cs("*(const volatile u16 *)&faceTexture[-2]")),
            (green_start, green_end, cs(&format!("(u16) ((u32) ({word} & 0x7E0) >> 3)"))),
        ]);
        children.push((cs(FAMILY), child));
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "preserve_triangle_palette_read_order.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned short u16;\ntypedef unsigned int u32;\n#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n";
    const SOURCE: &str = r#"void f(const u16 *indices, u32 colors) {
const u16 *faceTexture = indices + 3;
u16 packed;
u16 palette;
u16 texture;
u16 red;
u16 green;
u16 s;
u16 t;
u16 nibble;
u16 nextColor;
packed = M2C_FIELD((((faceTexture[-1] & 0xFFF) * 8) + colors), u16 *, 6);
red = (u16) ((u32) (packed & 0xF800) >> 8);
palette = faceTexture[-2];
texture = *(const volatile u16 *)&faceTexture[0];
s = ((texture >> 8) * 0x10);
t = ((texture & 0xFF) * 0x10);
nibble = palette >> 0xC;
green = ((packed >> 3) & 0xFC);
nextColor = M2C_FIELD((((palette & 0xFFF) * 8) + colors), u16 *, 6);
}
"#;

    fn propose(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn keeps_the_palette_access_order_with_the_green_mask() {
        let expected = SOURCE
            .replace("palette = faceTexture[-2];", "palette = *(const volatile u16 *)&faceTexture[-2];")
            .replace("((packed >> 3) & 0xFC)", "(u16) ((u32) (packed & 0x7E0) >> 3)");
        assert_eq!(propose(SOURCE), vec![(cs(FAMILY), cs(&expected))]);
        for (from, to) in [
            ("*(const volatile u16 *)&faceTexture[0]", "faceTexture[0]"),
            ("u16 packed;", "s16 packed;"),
            ("nibble = palette >> 0xC;", "use_palette(palette);\nnibble = palette >> 0xC;"),
        ] {
            assert!(propose(&SOURCE.replace(from, to)).is_empty());
        }
    }
}
