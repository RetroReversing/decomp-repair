//! Pass the actual destinations of two adjacent packed color stores to an inline helper.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "write_halfword_color_pair_through_pointers";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 135,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spell(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->rg = ") || !contains(source, "->ba = ") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let Some((signature, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let context = [header, &['\n'], &clean[..function.opening]].concat();
    let helper = "writeSecondNativePayload";
    if re(&format!(r"\b{helper}\b")).search(clean, 0).is_some()
        || re(&format!(r"\b{helper}\b")).search(header, 0).is_some()
    {
        return vec![];
    }
    let definitions = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = definitions
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if [
        "s16",
        "s32",
        "u8",
        "u16",
        "rg",
        "ba",
        "static",
        "__inline__",
    ]
    .iter()
    .any(|name| macros.contains(&cs(name)))
        || contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u8|u16)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let writes = re_m(&format!(
        concat!(
            r"^([ \t]*)\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*({id})->(rg|ba) = \(s16\) \(\2 \+ ({id})(?:\.({id}))?\);\r?\n[ \t]*\}}(\r?\n)"
        ),
        id = IDENT,
    ));
    let stores = finditer(&writes, clean, function.opening + 1, function.end);
    let width = |variable: &[char]| {
        if macros.contains(variable) || address_taken(function.body(), variable) {
            return None;
        }
        let spelling = spell(variable);
        let decl = re_m(&format!(r"^[ \t]*(u8|u16) {spelling};\r?$"));
        let found = finditer(&decl, clean, function.opening, function.end);
        if found.len() != 1 {
            return None;
        }
        Some(spell(group(clean, &found[0], 1)))
    };
    let mut children = Vec::new();
    for pair in stores.windows(2) {
        let [first, second] = pair else { continue };
        let (start, mid) = span(first, 0);
        let (after_first, end) = span(second, 0);
        let cursor = group(clean, first, 4);
        let fields = [
            spell(group(clean, first, 5)),
            spell(group(clean, second, 5)),
        ];
        if mid != after_first
            || group(clean, second, 4) != cursor
            || macros.contains(cursor)
            || fields[0] == fields[1]
            || clean[start..end] != source[start..end]
        {
            continue;
        }
        let cursor = spell(cursor);
        let staged_depth = re(&format!(r"^[ \t]*{cursor}->z = {IDENT};"));
        if staged_depth.search(&clean[end..function.end], 0).is_none() {
            continue;
        }
        let pointer = re(&format!(r"\bextern\s+({IDENT}) \*{cursor}\s*;"));
        let Some(pointer) = pointer.search(&context, 0) else {
            continue;
        };
        let kind = spell(group(&context, &pointer, 1));
        let record = re(&format!(
            r"\btypedef struct\s*\{{([^{{}}]+)\}}\s*{kind}\s*;"
        ));
        let Some(record) = record.search(&context, 0) else {
            continue;
        };
        let body = group(&context, &record, 1);
        let halfword_fields = re(r"\bs16\s+(?:[A-Za-z_]\w*\s*,\s*)*rg\s*,\s*ba\s*;");
        if halfword_fields.search(body, 0).is_none() || contains(body, "volatile") {
            continue;
        }
        let mut args: Vec<_> = fields
            .iter()
            .map(|field| format!("&{cursor}->{field}"))
            .collect();
        let mut params: Vec<_> = fields
            .iter()
            .map(|field| format!("s16 *{field}Out"))
            .collect();
        let mut generated = String::new();
        for (hit, field) in pair.iter().zip(&fields) {
            let high = group(clean, hit, 3);
            let low = group(clean, hit, 6);
            if width(high).as_deref() != Some("u16")
                || macros.contains(low)
                || address_taken(function.body(), low)
            {
                break;
            }
            let low_name = spell(low);
            let member = hit[14].is_some().then(|| group(clean, hit, 7));
            let (low_type, low_value) = if let Some(member) = member {
                if macros.contains(member) {
                    break;
                }
                let member = spell(member);
                let record = re_m(&format!(
                    r"^[ \t]*struct \{{ (u8|u16) {member}; \}} {low_name};\r?$"
                ));
                let declarations = finditer(&record, clean, function.opening, function.end);
                if declarations.len() != 1 {
                    break;
                }
                (
                    spell(group(clean, &declarations[0], 1)),
                    format!("{low_name}.{member}"),
                )
            } else if let Some(kind) = width(low) {
                (kind, low_name)
            } else {
                break;
            };
            params.extend([format!("u16 {field}High"), format!("{low_type} {field}Low")]);
            args.extend([spell(high), low_value]);
            generated.push_str(&format!(
                "*{field}Out = (s16) (((s32) ({field}High << 0x10) >> 8) + {field}Low);\n"
            ));
        }
        if args.len() != 6 {
            continue;
        }
        let indent = spell(group(clean, first, 1));
        let newline = spell(group(clean, first, 8));
        let definition = format!(
            "static __inline__ void {helper}({}) {{\n{generated}}}\n",
            params.join(", ")
        );
        let call = format!("{indent}{helper}({});{newline}", args.join(", "));
        children.push((
            cs(FAMILY),
            edit(
                source,
                &[
                    (signature, signature, cs(&definition)),
                    (start, end, cs(&call)),
                ],
            ),
        ));
        if children.len() == 24 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "write_halfword_color_pair_through_pointers.variants" {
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

    const EXAMPLE: &str = "\
typedef struct { s16 x, y, z, s, t, rg, ba; } Vertex;
extern Vertex *out;
void draw(s16 z) {
    u16 blue;
    u16 red;
    u16 green;
    struct { u8 value; } opacity;
    blue = palette[0];
    red = palette[1];
    green = palette[2];
    opacity.value = 255;
    {
        s32 high = ((s32) (blue << 0x10) >> 8);
        out->ba = (s16) (high + opacity.value);
    }
    {
        s32 high = ((s32) (red << 0x10) >> 8);
        out->rg = (s16) (high + green);
    }
    out->z = z;
}
";

    #[test]
    fn takes_the_two_output_addresses_in_the_original_store_order() {
        let children = variants(&cs(EXAMPLE), &cs("draw"), &[]);
        let [(_, child)] = children.as_slice() else {
            panic!("expected one adjacent pair");
        };
        let text = spell(child);
        assert!(text.contains(
            "writeSecondNativePayload(&out->ba, &out->rg, blue, opacity.value, red, green);"
        ));
        assert!(
            text.contains("s16 *baOut, s16 *rgOut, u16 baHigh, u8 baLow, u16 rgHigh, u16 rgLow")
        );
        assert!(text.find("*baOut =").unwrap() < text.find("*rgOut =").unwrap());
    }

    #[test]
    fn rejects_a_different_field_type_or_an_intervening_call() {
        for source in [
            EXAMPLE.replace("t, rg, ba;", "t; u16 rg, ba;"),
            EXAMPLE.replace("    }\n    {", "    }\n    opaque();\n    {"),
            EXAMPLE.replace("u16 red;", "u32 red;"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &[]).is_empty());
        }
        assert!(variants(&cs(EXAMPLE), &cs("draw"), &cs("#define ba rg")).is_empty());
    }
}
