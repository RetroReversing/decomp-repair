//! Pass the actual destinations of two adjacent packed color stores to an inline helper.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "write_halfword_color_pair_through_pointers";
const INLINE_STAGED_PAYLOAD: &str = "inline_native_color_payload_before_staged_depth";
const INLINE_NATIVE_PAYLOAD: &str = "inline_native_color_payload_with_cursor";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, INLINE_NATIVE_PAYLOAD, INLINE_STAGED_PAYLOAD],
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
    if (!contains(source, "->rg = ") || !contains(source, "->ba = "))
        && !contains(source, "writeSecondNativePayload(&")
    {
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
    let helper_token = re(&format!(r"\b{helper}\b"));
    let helper_present = helper_token.search(clean, 0).is_some()
        || helper_token.search(header, 0).is_some();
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

    if helper_present {
        return reuse_existing_helper(source, &function, signature, header, &context, &macros);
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

pub(super) const NATIVE_PAYLOAD_HELPER: &str = concat!(
    "static __inline__ void writeSecondNativePayload(s16 *baOut, s16 *rgOut, ",
    "u16 baHigh, u8 baLow, u16 rgHigh, u16 rgLow) {\n",
    "*rgOut = (s16) (((s32) (rgHigh << 0x10) >> 8) + rgLow);\n",
    "*baOut = (s16) (((s32) (baHigh << 0x10) >> 8) + baLow);\n}\n",
);

// The previously emitted helper is safe to reuse when its exact
// implementation and the types of the two output fields are known.
fn reuse_existing_helper(
    source: &[char],
    function: &super::integer_repair_support::View,
    signature: usize,
    header: &[char],
    context: &[char],
    macros: &BTreeSet<Text>,
) -> Vec<(Text, Text)> {
    let helper_name = cs("writeSecondNativePayload");
    let body = function.body();
    let has_shadow = re(r"\bwriteSecondNativePayload\b")
        .search(&function.clean[signature..function.opening], 0)
        .is_some()
        || !super::loaded_byte_repairs::declarators(body, &helper_name).is_empty()
        || super::loaded_byte_repairs::complex_declarator(body, &helper_name);
    if !contains(context, NATIVE_PAYLOAD_HELPER)
        || macros.contains(&helper_name)
        || has_shadow
        || re(r"\btypedef\b").search(body, 0).is_some()
        || [("s16", 16, true), ("s32", 32, true), ("u16", 16, false), ("u8", 8, false)]
            .iter().any(|&(name, bits, signed)| {
                super::integer_abi::scalar(&cs(name), context, Some(&cs("mips")), &[])
                    != Some((bits, signed))
            })
    {
        return vec![];
    }
    let clean = &function.clean;
    let in_function_scope = |at: usize| {
        super::c_scan::enclosing_block(clean, at as isize, function.opening as isize)
            == Some(function.opening as isize)
    };
    let width = |role: &[char]| {
        if macros.contains(role) || address_taken(function.body(), role) {
            return None;
        }
        let decl = re_m(&format!(r"^[ \t]*(s16|u16) ({});\r?$", spell(role)));
        let declarations = finditer(&decl, clean, function.opening + 1, function.end);
        let [declaration] = declarations.as_slice() else { return None };
        let at = span(declaration, 2).0;
        if !in_function_scope(at)
            || super::loaded_byte_repairs::declarators(function.body(), role)
                != [at - function.opening - 1]
        {
            return None;
        }
        Some(spell(group(clean, declaration, 1)))
    };
    let opacity_member = |opacity: &[char], member: &[char]| {
        if macros.contains(opacity) || macros.contains(member) || address_taken(body, opacity) {
            return false;
        }
        let (opacity, member) = (spell(opacity), spell(member));
        let record = re_m(&format!(r"^[ \t]*struct \{{ ([^{{}}\r\n]+) \}} ({opacity});\r?$"));
        let records = finditer(&record, clean, function.opening + 1, function.end);
        let [record] = records.as_slice() else { return false };
        in_function_scope(span(record, 2).0)
            && group(clean, record, 1) == cs(&format!("u8 {member};"))
            && super::loaded_byte_repairs::declarators(body, &cs(&opacity)).is_empty()
            && !super::loaded_byte_repairs::complex_declarator(body, &cs(&opacity))
    };
    let mut inline = Vec::new();
    let mut direct = Vec::new();
    let mut children = Vec::new();
    for cursor in super::vertex_texture_scalar_stores::texture_cursors(
        source, clean, header, function.opening, function.end,
    ) {
        // The helper already takes both destination addresses before writing
        // either color. Use that same vertex address for the following Z store.
        if (inline.len() < 8 || direct.len() < 8)
            && !re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
            && !re_m(r"^[ 	]*#").search(body, 0).is_some()
            && !macros.contains(&cs("z"))
            && !re(&format!(r"&[ \t]*{cursor}\b(?![ \t]*->)")).search(body, 0).is_some()
        {
            let pointer = re_m(&format!(r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{cursor};\r?$"));
            let bindings = finditer(&pointer, context, 0, context.len());
            if let [binding] = bindings.as_slice() {
                let kind = group(context, binding, 1);
                let staged = re_m(&format!(concat!(
                    r"^(([ \t]*)writeSecondNativePayload\(&{cursor}->ba, &{cursor}->rg, ",
                    r"({id}), ({id})\.({id}), \(u16\) ({id}), ({id})\);(\r?\n))",
                    r"[ \t]*do \{{\r?\n[ \t]*{cursor}->z = ({id}) = \(s16\) -\9;\r?\n",
                    r"[ \t]*\}} while \(0\);\r?\n[ \t]*{cursor}\+\+;"
                ), cursor=cursor, id=IDENT));
                for hit in finditer(&staged, clean, function.opening + 1, function.end)
                    .into_iter().take(8 - direct.len())
                {
                    let (start, end) = span(&hit, 1);
                    let (indent, nl) = (spell(group(clean, &hit, 2)), spell(group(clean, &hit, 8)));
                    let (blue, opacity, member, red, green) = (
                        group(clean, &hit, 3), group(clean, &hit, 4), group(clean, &hit, 5),
                        group(clean, &hit, 6), group(clean, &hit, 7),
                    );
                    let names = [blue, opacity, red, green].map(spell).join("|");
                    let tokens = re(&format!(r"\b(?:{names})\b"));
                    // The original call evaluates every input before either store.
                    // Unescaped locals cannot be modified by the first store.
                    if source[start..end] != clean[start..end]
                        || !matches!(clean[..start].iter().rev().find(|ch| !ch.is_whitespace()),
                            Some(';' | '{' | '}'))
                        || macros.contains(kind)
                        || macros.contains(&cs(&cursor))
                        || tokens.search(context, 0).is_some()
                        || super::integer_repair_support::macro_argument_mentions(context, body, &tokens)
                        || width(blue).as_deref() != Some("u16")
                        || width(red).as_deref() != Some("s16")
                        || width(green).as_deref() != Some("u16")
                        || !opacity_member(opacity, member)
                    {
                        continue;
                    }
                    let (blue, opacity, member, red, green) =
                        (spell(blue), spell(opacity), spell(member), spell(red), spell(green));
                    let text = format!(
                        "{indent}{cursor}->rg = (s16) (((s32) (((u16) {red}) << 0x10) >> 8) + {green});{nl}\
                         {indent}{cursor}->ba = (s16) (((s32) ({blue} << 0x10) >> 8) + {opacity}.{member});{nl}"
                    );
                    direct.push((cs(INLINE_STAGED_PAYLOAD), edit(source, &[(start, end, cs(&text))])));
                }
                let tail = re_m(&format!(
                    concat!(
                        r"^([ \t]*)writeSecondNativePayload\(&{cursor}->ba, &{cursor}->rg, ",
                        r"({id}), ({id})\.({id}), ({id}), ({id})\);(\r?\n)",
                        r"[ \t]*{cursor}->z = ({id});\r?\n"
                    ),
                    cursor = cursor,
                    id = IDENT,
                ));
                for hit in finditer(&tail, clean, function.opening + 1, function.end)
                    .into_iter().take(8 - inline.len())
                {
                    let (start, end) = span(&hit, 0);
                    let blue = group(clean, &hit, 2);
                    let opacity = group(clean, &hit, 3);
                    let member = group(clean, &hit, 4);
                    let red = group(clean, &hit, 5);
                    let green = group(clean, &hit, 6);
                    let depth = group(clean, &hit, 8);
                    if source[start..end] != clean[start..end]
                        || !matches!(
                            clean[..start].iter().rev().find(|ch| !ch.is_whitespace()),
                            Some(';' | '{' | '}')
                        )
                        || macros.contains(kind)
                        || macros.contains(depth)
                        || macros.contains(&cs(&cursor))
                        || width(green).as_deref() != Some("u16")
                        || !opacity_member(opacity, member)
                    {
                        continue;
                    }
                    let unsigned_operand = |value: &[char]| match width(value).as_deref() {
                        Some("s16") => Some(format!("((u16){})", spell(value))),
                        Some("u16") => Some(spell(value)),
                        _ => None,
                    };
                    let (Some(blue), Some(red)) = (unsigned_operand(blue), unsigned_operand(red))
                    else { continue };
                    let out = super::compiler_phase_repairs::fresh(source, context, "nativeOutput");
                    let (indent, nl) = (spell(group(clean, &hit, 1)), spell(group(clean, &hit, 7)));
                    let (kind, green, opacity, member, depth) =
                        (spell(kind), spell(green), spell(opacity), spell(member), spell(depth));
                    let text = format!(
                        "{indent}{{{nl}{indent}{kind} *{out} = {cursor};{nl}\
                         {indent}{out}->rg = (s16) (((s32) ({red} << 0x10) >> 8) + {green});{nl}\
                         {indent}{out}->ba = (s16) (((s32) ({blue} << 0x10) >> 8) + {opacity}.{member});{nl}\
                         {indent}{out}->z = {depth};{nl}{indent}}}{nl}"
                    );
                    inline.push((cs(INLINE_NATIVE_PAYLOAD), edit(source, &[(start, end, cs(&text))])));
                }
            }
        }
        let pair = re_m(&format!(
            concat!(
                r"^([ \t]*){cursor}->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?\n",
                r"[ \t]*{cursor}->ba = \(s16\) \(({id})\.({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);(\r?\n)",
            ),
            cursor = cursor,
            id = IDENT,
        ));
        for hit in finditer(&pair, clean, function.opening + 1, function.end) {
            let (start, end) = span(&hit, 0);
            let green = group(clean, &hit, 2);
            let red = group(clean, &hit, 3);
            let opacity = group(clean, &hit, 4);
            let member = group(clean, &hit, 5);
            let blue = group(clean, &hit, 6);
            if source[start..end] != clean[start..end]
                || width(green).as_deref() != Some("u16")
                || width(blue).as_deref() != Some("u16")
                || !opacity_member(opacity, member)
            {
                continue;
            }
            let (opacity, member) = (spell(opacity), spell(member));
            let red = match width(red).as_deref() {
                Some("s16") => format!("(u16) {}", spell(red)),
                Some("u16") => spell(red),
                _ => continue,
            };
            let indent = spell(group(clean, &hit, 1));
            let newline = spell(group(clean, &hit, 7));
            let call = format!(
                "{indent}writeSecondNativePayload(&{cursor}->ba, &{cursor}->rg, {}, {opacity}.{member}, {red}, {});{newline}",
                spell(blue),
                spell(green),
            );
            children.push((cs(FAMILY), edit(source, &[(start, end, cs(&call))])));
            if children.len() == 24 {
                children.extend(inline);
                children.extend(direct);
                return children;
            }
        }
    }
    children.extend(inline);
    children.extend(direct);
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

    #[test]
    fn reuses_the_existing_helper_for_inline_color_fields() {
        let header = concat!(
            "typedef signed short s16;\ntypedef signed int s32;\n",
            "typedef unsigned short u16;\ntypedef unsigned char u8;\n",
        );
        let prefix = concat!(
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\nextern Vertex *out;\n",
            "static __inline__ void writeSecondNativePayload(s16 *baOut, s16 *rgOut, ",
            "u16 baHigh, u8 baLow, u16 rgHigh, u16 rgLow) {\n",
            "*rgOut = (s16) (((s32) (rgHigh << 0x10) >> 8) + rgLow);\n",
            "*baOut = (s16) (((s32) (baHigh << 0x10) >> 8) + baLow);\n}\n",
            "void draw(void) {\ns16 red;\nu16 green;\nu16 blue;\nstruct { u8 value; } opacity;\n",
        );
        let writes = concat!(
            "out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "out->ba = (s16) (opacity.value + ((s32) (blue << 0x10) >> 8));\n",
        );
        let source = format!("{prefix}{writes}}}\n");
        let expected = format!(
            "{prefix}writeSecondNativePayload(&out->ba, &out->rg, blue, opacity.value, (u16) red, green);\n}}\n"
        );
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &cs(header));
        assert_eq!(propose(&source), [(cs(FAMILY), cs(&expected))]);
        for invalid in [
            source.replace(" + baLow);", " + rgLow);"),
            source.replace("void draw(void) {", "void draw(void) {\nVertex *out;"),
            source.replace(
                "void draw(void) {",
                "void draw(void) {\nvoid (*writeSecondNativePayload)(void);",
            ),
            source.replace("struct { u8 value; } opacity;", "struct { u16 value; } opacity;"),
            source.replace("out->ba = (s16) (opacity.value", "out->ba = (s16) (read_alpha()"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn inlines_the_two_colors_without_moving_the_deferred_depth_store() {
        let header = concat!(
            "typedef signed short s16;\ntypedef signed int s32;\n",
            "typedef unsigned short u16;\ntypedef unsigned char u8;\n",
        );
        let call = "writeSecondNativePayload(&out->ba, &out->rg, blue, opacity.value, (u16) red, green);";
        let source = format!(
            "typedef struct {{ s16 x, y, z; u16 flag; s16 s, t, rg, ba; }} Vertex;\nextern Vertex *out;\n{}\nvoid draw(s16 depth) {{\ns16 red;\nu16 blue;\nu16 green;\nstruct {{ u8 value; }} opacity;\nready();\n{call}\ndo {{\nout->z = depth = (s16) -depth;\n}} while (0);\nout++;\n}}\n",
            NATIVE_PAYLOAD_HELPER,
        );
        let expected = source.replace(call, concat!(
            "out->rg = (s16) (((s32) (((u16) red) << 0x10) >> 8) + green);\n",
            "out->ba = (s16) (((s32) (blue << 0x10) >> 8) + opacity.value);",
        ));
        let select = |s: &str, h: &str| {
            variants(&cs(s), &cs("draw"), &cs(h)).into_iter()
                .filter(|(family, _)| *family == cs(INLINE_STAGED_PAYLOAD))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(&source, header), [(cs(INLINE_STAGED_PAYLOAD), cs(&expected))]);
        for invalid in [
            source.replace("ready();", "if (ready())"),
            source.replace("ready();", "escape(&blue);"),
            source.replace("ready();", "escape(&out);"),
            source.replace("u8 value;", "volatile u8 value;"),
            source.replace(" + baLow);", " + rgLow);"),
            source.replace("out->z = depth", "other->z = depth"),
        ] {
            assert!(select(&invalid, header).is_empty(), "{invalid}");
        }
        let macro_header = format!("{header}#define LEAK(x) escape(&(x))\n");
        assert!(select(&source.replace("ready();", "LEAK(opacity);"), &macro_header).is_empty());
    }

    #[test]
    fn captures_the_cursor_for_native_color_and_depth_stores() {
        let header = concat!(
            "typedef signed short s16;\ntypedef signed int s32;\n",
            "typedef unsigned short u16;\ntypedef unsigned char u8;\n",
        );
        let call = "writeSecondNativePayload(&out->ba, &out->rg, blue, opacity.value, red, green);";
        let source = format!(
            "typedef struct {{ s16 x, y, z; u16 flag; s16 s, t, rg, ba; }} Vertex;\nextern Vertex *out;\nextern s16 nativeOutput;\n{}\nvoid draw(s16 depth) {{\ns16 blue;\nu16 red;\nu16 green;\nstruct {{ u8 value; }} opacity;\nready();\n{call}\nout->z = depth;\n}}\n",
            NATIVE_PAYLOAD_HELPER
        );
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &cs(header));
        let children = propose(&source);
        let [(family, child)] = children.as_slice() else {
            panic!("expected one inline native payload");
        };
        assert_eq!(family, &cs(INLINE_NATIVE_PAYLOAD));
        let result = spell(child);
        assert!(result.contains(concat!(
            "{\nVertex *nativeOutput_ = out;\n",
            "nativeOutput_->rg = (s16) (((s32) (red << 0x10) >> 8) + green);\n",
            "nativeOutput_->ba = (s16) (((s32) (((u16)blue) << 0x10) >> 8) + opacity.value);\n",
            "nativeOutput_->z = depth;\n}\n",
        )));
        for invalid in [
            source.replace("ready();", "if (ready())"),
            source.replace("ready();", "#if VERTEX\nready();\n#endif"),
            source.replace("out->z = depth;", "next();\nout->z = depth;"),
            source.replace("out->z = depth;", "other->z = depth;"),
            source.replace("u8 value;", "u16 value;"),
            source.replace("s16 blue;", "s32 blue;"),
            source.replace(" + baLow);", " + rgLow);"),
            source.replace("ready();", "escape(&out);"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
        }
    }

}
