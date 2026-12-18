//! Use a halfword for a decoded blue component committed as the upper byte of a halfword store.
use super::c_scan::enclosing_block;
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, rstrip, span, Edit};
use super::narrow_store_repairs::declared;
use super::stage_repeated_vertex_depth_stores::{independent_payload_scalar, private_byte_field};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "widen_packed_blue_before_store";
const DEFER_BLUE_PACK: &str = "defer_staged_rgb565_blue_pack";
const HIGH_BYTE: &str = "stage_packed_blue_high_byte";
const HIGH_BLUE: &str = "thirdOverlayBlueHigh";
const LOW_BYTE: &str = "stage_packed_overlay_alpha_byte";
const LOW_ALPHA: &str = "thirdOverlayAlphaLow";
const BLUE_FIRST: &str = "order_packed_blue_before_alpha";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, HIGH_BYTE, LOW_BYTE, DEFER_BLUE_PACK, BLUE_FIRST],
    needs: &["source", "name", "header"],
    order: 121,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn defer_blue_pack(part: &View, source: &[char], context: &[char]) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let body = part.body();
    let capture = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \(u32\) \(({IDENT}) & 0x1F\) << 11;(\r?\n)"
    ));
    let macro_body = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = finditer(&macro_body, context, 0, context.len());
    let high_bits = fresh(clean, context, "highBlueBits");
    let mut proposals = Vec::new();
    for hit in finditer(&capture, clean, part.opening + 1, part.end) {
        let staged: String = group(clean, &hit, 2).iter().collect();
        let preferred = staged.strip_suffix("High").filter(|name| !name.is_empty()).unwrap_or("blueComponent");
        let low = fresh(clean, context, preferred);
        let high_bits = if low == high_bits {
            fresh(clean, context, "packedBlueBits")
        } else {
            high_bits.clone()
        };
        let (capture_start, capture_end) = span(&hit, 0);
        let word = re(&format!(r"\b{staged}\b"));
        if word.find_all(body).len() != 3
            || word.search(&clean[..part.opening], 0).is_some()
            || definitions.iter().any(|def| word.search(group(context, def, 0), 0).is_some())
            || super::integer_repair_support::macro_argument_mentions(context, body, &word)
        {
            continue;
        }
        let Some(open) = enclosing_block(clean, capture_start as isize, part.opening as isize)
            .and_then(|open| usize::try_from(open).ok()) else { continue; };
        let Some(end) = close(clean, open, '{', '}') else { continue; };
        let declaration = re_m(&format!(r"^([ \t]*)u16[ \t]+{staged};[ \t]*\r?$"));
        let [decl] = &finditer(&declaration, clean, open + 1, capture_start)[..] else { continue; };
        let store = re_m(&format!(r"^([ \t]*)({IDENT})->ba = \(s16\) \(({IDENT}) \+ {staged}\);"));
        let [sink] = &finditer(&store, clean, capture_end, end)[..] else { continue; };
        let (decl_start, decl_end) = span(decl, 0);
        let (sink_start, sink_end) = span(sink, 0);
        if enclosing_block(clean, decl_start as isize, part.opening as isize) != Some(open as isize)
            || [(decl_start, decl_end), (capture_start, capture_end), (sink_start, sink_end)]
                .into_iter().any(|(lo, hi)| source[lo..hi] != clean[lo..hi])
            || re(r"\b(?:asm|__asm|__asm__)\b").search(body, 0).is_some()
            || definitions.iter().any(|def| {
                let spelling = group(context, def, 0);
                [2, 3].into_iter().any(|slot| {
                    let token: String = group(clean, sink, slot).iter().collect();
                    re(&format!(r"^\s*#\s*define\s+{token}\b")).search(spelling, 0).is_some()
                })
            })
        {
            continue;
        }
        // Decode the same positive component at the original read. Its
        // unscaled value is at most 248, so the signed packing shifts
        // produce the same high byte without overflow.
        let declaration_indent: String = group(clean, decl, 1).iter().collect();
        let capture_indent: String = group(clean, &hit, 1).iter().collect();
        let sink_indent: String = group(clean, sink, 1).iter().collect();
        let input: String = group(clean, &hit, 3).iter().collect();
        let cursor: String = group(clean, sink, 2).iter().collect();
        let alpha: String = group(clean, sink, 3).iter().collect();
        let newline: String = group(clean, &hit, 4).iter().collect();
        let carriage = if clean[decl_end - 1] == '\r' { "\r" } else { "" };
        let packed = [
            "{".to_string(),
            format!("s32 {high_bits} = (s32) ((u32) {low} << 0x10);"),
            format!("{high_bits} >>= 8;"),
            format!("{cursor}->ba = (s16) ({alpha} + {high_bits});"),
            "}".to_string(),
        ].join(&format!("{newline}{sink_indent}"));
        proposals.push((cs(DEFER_BLUE_PACK), edit(source, &[
            (decl_start, decl_end, cs(&format!("{declaration_indent}s16 {low};{carriage}"))),
            (capture_start, capture_end, cs(&format!("{capture_indent}{low} = ({input} & 0x1F) * 8;{newline}"))),
            (sink_start, sink_end, cs(&format!("{sink_indent}{packed}"))),
        ])));
        if proposals.len() == 8 {
            break;
        }
    }
    proposals
}

fn stage_payload_bytes(part: &View, source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let direct_blue = contains(part.body(), "& 0x1F) * 8) << 0x10) >> 8");
    let staged_blue = contains(part.body(), "& 0x1F) << 11;");
    if !direct_blue && !staged_blue {
        return vec![];
    }
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || ["u8", "s16", "u16", "s32", "u32"].iter().any(|name| macros.contains(&cs(name)))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16|u16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("s32", 32, true), ("u16", 16, false), ("u32", 32, false)]
            .into_iter()
            .any(|(ty, bits, signed)| scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed)))
    {
        return vec![];
    }

    let blue = fresh(clean, &context, HIGH_BLUE);
    let alpha = fresh(clean, &context, LOW_ALPHA);
    let tokens = re(IDENT);
    let mut proposals = Vec::new();
    let deferred = if staged_blue { defer_blue_pack(part, source, &context) } else { Vec::new() };
    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        let stores = re_m(&format!(
            concat!(
                r"^([ \t]*){cursor}->rg = \(s16\) \({id} \+ \(\(s32\) \({id} << 0x10\) >> 8\)\);(\r?\n)",
                r"(?:[ \t]*{cursor}->z = {id};\r?\n)?",
                r"[ \t]*{cursor}->ba = \(s16\) \(\({id} & 0xFF\) \+ ",
                r"(\(\(s32\) \(\(\(({id}) & 0x1F\) \* 8\) << 0x10\) >> 8\))\);\r?\n",
                r"[ \t]*{cursor}\+\+;"
            ),
            cursor = cursor,
            id = IDENT,
        ));
        let alpha_stores = re_m(&format!(
            concat!(
                r"^([ \t]*)({id}) = \(u32\) \({id} & 0x1F\) << 11;(\r?\n)",
                r"[ \t]*{cursor}->rg = \(s16\) \({id} \+ \(\(s32\) \({id} << 0x10\) >> 8\)\);\r?\n",
                r"(?:[ \t]*{cursor}->z = {id};\r?\n)?",
                r"[ \t]*{cursor}->ba = \(s16\) \((\(({id}) & 0xFF\)) \+ \2\);\r?\n",
                r"[ \t]*{cursor}\+\+;"
            ),
            cursor = cursor,
            id = IDENT,
        ));
        for (enabled, pattern, family) in [
            (direct_blue, &stores, HIGH_BYTE),
            (staged_blue, &alpha_stores, LOW_BYTE),
        ] {
            if !enabled {
                continue;
            }
            for hit in finditer(pattern, clean, part.opening + 1, part.end) {
                let (start, end) = span(&hit, 0);
                let is_blue = family == HIGH_BYTE;
                let (newline_group, expression_group, value_group) =
                    if is_blue { (2, 3, 4) } else { (3, 4, 5) };
                let value = group(clean, &hit, value_group);
                let assign = if is_blue { start } else { span(&hit, newline_group).1 };
                if clean[start..end] != source[start..end]
                    || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                    || tokens.find_all(&clean[start..end]).iter()
                        .any(|word| macros.contains(group(&clean[start..end], word, 0)))
                    || !independent_payload_scalar(part, value, assign)
                {
                    continue;
                }
                let Some(opening) = enclosing_block(clean, start as isize, part.opening as isize) else {
                    continue;
                };
                let declaration = opening as usize + 1;
                let indent: String = group(clean, &hit, 1).iter().collect();
                let newline: String = group(clean, &hit, newline_group).iter().collect();
                if !clean[declaration..].starts_with(&cs(&newline)) {
                    continue;
                }
                let value: String = value.iter().collect();
                let (lo, hi) = span(&hit, expression_group);
                // Five bits shifted by 11 fit exactly in a halfword. The alpha
                // mask fits in a word, and the ordinary inputs cannot alias
                // any of the intervening vertex stores.
                let (ty, local, expr) = if is_blue {
                    ("u16", &blue, format!("(u32) ({value} & 0x1F) << 11"))
                } else {
                    ("u32", &alpha, format!("{value} & 0xFF"))
                };
                let edits = [
                    (declaration, declaration, cs(&format!("{newline}{indent}{ty} {local};"))),
                    (assign, assign, cs(&format!("{indent}{local} = {expr};{newline}"))),
                    (lo, hi, cs(local)),
                ];
                proposals.push((cs(family), edit(source, &edits)));
                if proposals.len() == 8 {
                    proposals.extend(deferred);
                    return proposals;
                }
            }
        }
    }
    proposals.extend(deferred);
    proposals
}

fn order_packed_blue(part: &View, source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(part.body(), "->ba = (s16)") || !contains(part.body(), "& 0x1F) * 8;") {
        return vec![];
    }
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || re_m(r"^[ \t]*#|\btypedef\b").search(part.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16|u16|s32)\s*;")
            .search(&context, 0).is_some()
        || [("u8", 8, false), ("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter().any(|(ty, width, signed)| {
                macros.contains(&cs(ty))
                    || scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((width, signed))
            })
    {
        return vec![];
    }

    let known = texture_cursors(source, clean, &header, part.opening, part.end);
    let stores = re_m(&format!(
        r"^[ \t]*({IDENT})->ba = \(s16\) \(({IDENT}) \+ (\(\(s32\) \(({IDENT}) << 0x10\) >> 8\))\);\r?\n[ \t]*\1\+\+;"
    ));
    let gates = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let overlays = finditer(&gates, clean, part.opening + 1, part.end);
    let mut changes = Vec::new();
    for store in finditer(&stores, clean, part.opening + 1, part.end) {
        let cursor = group(clean, &store, 1);
        let alpha = group(clean, &store, 2);
        let blue = group(clean, &store, 4);
        let at = span(&store, 0).0;
        if alpha == blue || !known.contains(&string(cursor))
            || [cursor, alpha, blue].into_iter().any(|name| macros.contains(name))
            || [(alpha, "u8"), (blue, "u16")].into_iter().any(|(name, kind)| {
                !declared(part, name, at, &header).is_some_and(|(ty, stars)| ty == cs(kind) && stars.is_empty())
                    || super::integer_repair_support::address_taken(part.body(), name)
            })
        {
            continue;
        }
        let Some(open) = overlays.iter().rev().find_map(|gate| {
            let opening = span(gate, 1).0;
            (opening < at && close(clean, opening, '{', '}').is_some_and(|end| at < end))
                .then_some(opening)
        }) else { continue };
        let decode = re_m(&format!(
            r"^[ \t]*{} = \({IDENT} & 0x1F\) \* 8;\r?$", string(blue)
        ));
        let token = re(&format!(r"\b{}\b", string(blue)));
        let definitions = finditer(&decode, clean, open + 1, at);
        let [definition] = definitions.as_slice() else { continue };
        let start = span(definition, 0).0;
        // Keep the same bounded blue value and the same alpha byte. The
        // source order changes which operand GCC chooses as the accumulator.
        if finditer(&token, clean, start, at).len() != 1 {
            continue;
        }
        let (a, _) = span(&store, 2);
        let (_, b) = span(&store, 3);
        if source[a..b] != clean[a..b] {
            continue;
        }
        changes.push((a, b, [group(clean, &store, 3), &cs(" + "), alpha].concat()));
        if changes.len() == 8 { break; }
    }
    let mut children: Vec<_> = changes.iter().map(|change| {
        (cs(BLUE_FIRST), edit(source, std::slice::from_ref(change)))
    }).collect();
    if changes.len() > 1 {
        children.push((cs(BLUE_FIRST), edit(source, &changes)));
    }

    let field_stores = re_m(&format!(
        r"^[ \t]*({IDENT})->ba = \(s16\) \((({IDENT})\.({IDENT})) \+ (\(\(s32\) \(\(\(u16\)({IDENT})\) << 0x10\) >> 8\))\);\r?\n[ \t]*\1\+\+;"
    ));
    let mut fields = Vec::new();
    for store in finditer(&field_stores, clean, part.opening + 1, part.end) {
        let cursor = group(clean, &store, 1);
        let record = group(clean, &store, 3);
        let member = group(clean, &store, 4);
        let blue = group(clean, &store, 6);
        let at = span(&store, 0).0;
        if !known.contains(&string(cursor))
            || [cursor, record, member, blue].into_iter().any(|name| macros.contains(name))
            || !private_byte_field(part, record, member, at)
            || !independent_payload_scalar(part, blue, at)
            || !declared(part, blue, at, &header)
                .is_some_and(|(ty, stars)| matches!(string(&ty).as_str(), "u16" | "s16") && stars.is_empty())
        {
            continue;
        }
        let (a, _) = span(&store, 2);
        let (_, b) = span(&store, 5);
        if source[a..b] == clean[a..b] {
            fields.push((a, b, [group(clean, &store, 5), &cs(" + "), group(clean, &store, 2)].concat()));
        }
        if fields.len() == 8 { break; }
    }
    children.extend(fields.iter().map(|change| {
        (cs(BLUE_FIRST), edit(source, std::slice::from_ref(change)))
    }));
    if fields.len() > 1 {
        children.push((cs(BLUE_FIRST), edit(source, &fields)));
    }
    children
}

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let declaration = re_m(&format!(r"^[ \t]*(s8)[ \t]+({IDENT})[ \t]*;"));
    let mut groups: Vec<Vec<Edit>> = vec![];
    for declared in finditer(&declaration, clean, part.opening + 1, part.end) {
        let scalar: String = group(clean, &declared, 2).iter().collect();
        let is_macro = re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s8|s16|s32|{scalar})\b"
        ));
        if is_macro.search(source, 0).is_some() || is_macro.search(header, 0).is_some() {
            continue;
        }
        let (start, _) = span(&declared, 0);
        let Some(opening) = enclosing_block(clean, start as isize, part.opening as isize) else {
            continue;
        };
        let opening = opening as usize;
        let Some(end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let body = &clean[opening..end];
        if re(&format!(r"\b{scalar}\b")).find_all(body).len() != 3 {
            continue;
        }
        let decode = re_m(&format!(
            r"^[ \t]*{scalar}[ \t]*=[ \t]*\((s8)\)[ \t]*\(\(({IDENT})[ \t]*&[ \t]*0[xX]1[fF]\)[ \t]*<<[ \t]*3\);"
        ));
        let packing = re_m(&format!(
            r"(?x)^[ \t]*s32[ \t]+({IDENT})[ \t]*=[ \t]*(\(\(s32\)[ \t]*{scalar}[ \t]*\*[ \t]*256\));"
        ));
        let (defs, fin) = (decode.find_all(body), packing.find_all(body));
        let ([packed_source], [packed_value]) = (defs.as_slice(), fin.as_slice()) else {
            continue;
        };
        let (_, decode_end) = span(packed_source, 0);
        let (packed_start, packed_end) = span(packed_value, 0);
        if decode_end > packed_start {
            continue;
        }
        let tmp: String = group(body, packed_value, 1).iter().collect();
        let sink = re(&format!(
            r"\s*{IDENT}->ba[ \t]*=[ \t]*\(s16\)[ \t]*\({tmp}[ \t]*\+[ \t]*\({IDENT}[ \t]*&[ \t]*0[xX][Ff][Ff]\)\);\s*\}}"
        ));
        if sink.match_at(body, packed_end).is_none()
            || re(&format!(r"\b{tmp}\b")).find_all(body).len() < 2
        {
            continue;
        }
        let Some(packing_block) =
            enclosing_block(clean, (opening + packed_start) as isize, opening as isize)
        else {
            continue;
        };
        let packing_block = packing_block as usize;
        let Some(packing_end) = close(clean, packing_block, '{', '}') else {
            continue;
        };
        if re(&format!(r"\b{tmp}\b"))
            .find_all(&clean[packing_block..packing_end])
            .len()
            != 2
        {
            continue;
        }
        let (a, b) = span(&declared, 1);
        let (c, d) = span(packed_source, 1);
        let (e, f) = span(packed_value, 2);
        if [
            [a, b],
            [opening + c, opening + d],
            [opening + e, opening + f],
        ]
        .iter()
        .any(|&[l, r]| clean[l..r] != source[l..r])
        {
            continue;
        }
        groups.push(vec![
            (a, b, cs("s16")),
            (opening + c, opening + d, cs("s16")),
            (
                opening + e,
                opening + f,
                cs(&format!("((s32) ({scalar} << 0x10) >> 8)")),
            ),
        ]);
        if groups.len() == 8 {
            break;
        }
    }
    let combined: Vec<_> = groups.iter().flatten().cloned().collect();
    let mut choices = Vec::new();
    if groups.len() > 1 {
        choices.push((cs(FAMILY), edit(source, &combined)));
    }
    choices.extend(groups.iter().map(|site| (cs(FAMILY), edit(source, site))));
    choices.extend(stage_payload_bytes(&part, source, header));
    choices.extend(order_packed_blue(&part, source, header));
    choices
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "widen_packed_blue_before_store.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn defers_the_rgb565_blue_shift_to_a_packed_halfword_store() {
        let types = cs("typedef unsigned short u16; typedef short s16; typedef unsigned int u32; typedef int s32;");
        let code = concat!(
            "void draw(int input, int alpha) {\n{\nu16 vertexBlueHigh;\n",
            "vertexBlueHigh = (u32) (input & 0x1F) << 11;\n",
            "out->rg = 1;\nout->ba = (s16) (alpha + vertexBlueHigh);\n}\n}\n",
        );
        let expected = code.replace("u16 vertexBlueHigh;", "s16 vertexBlue;")
            .replace("vertexBlueHigh = (u32) (input & 0x1F) << 11;", "vertexBlue = (input & 0x1F) * 8;")
            .replace("out->ba = (s16) (alpha + vertexBlueHigh);", concat!(
                "{\ns32 highBlueBits = (s32) ((u32) vertexBlue << 0x10);\n",
                "highBlueBits >>= 8;\nout->ba = (s16) (alpha + highBlueBits);\n}",
            ));
        let children = |source: &str| variants(&cs(source), &cs("draw"), &types);
        assert!(children(code).contains(&(cs(DEFER_BLUE_PACK), cs(&expected))));
        for changed in [
            code.replace("out->rg = 1;", "visit(&vertexBlueHigh);"),
            code.replace("out->rg = 1;", "observe(vertexBlueHigh);"),
            code.replace("u16 vertexBlueHigh;", "volatile u16 vertexBlueHigh;"),
        ] {
            assert!(children(&changed).iter().all(|(family, _)| family != &cs(DEFER_BLUE_PACK)));
        }
    }

    use super::*;

    #[test]
    fn orders_bounded_packed_blue_before_alpha_in_a_nested_store() {
        let header = [cs(HIGH_HEADER), cs("typedef unsigned char u8;")].concat();
        let input = concat!(
            "void draw(u16 input, u8 opacity) {\nu16 blue;\n",
            "if (mode != 0x60) {\nblue = (input & 0x1F) * 8;\nif (emit) {\n",
            "out->ba = (s16) (opacity + ((s32) (blue << 0x10) >> 8));\nout++;\n",
            "}\n}\n}\n",
        );
        let expected = input.replace(
            "opacity + ((s32) (blue << 0x10) >> 8)",
            "((s32) (blue << 0x10) >> 8) + opacity",
        );
        let children = |text: &str| variants(&cs(text), &cs("draw"), &header);
        assert!(children(input).contains(&(cs(BLUE_FIRST), cs(&expected))));
        for changed in [
            input.replace("u8 opacity", "volatile u8 opacity"),
            input.replace("0x1F", "0x3F"),
            input.replace("if (emit) {", "blue = 0;\nif (emit) {"),
            input.replace("out->ba", "other->ba"),
        ] {
            assert!(children(&changed).iter().all(|(family, _)| family != &cs(BLUE_FIRST)));
        }
    }

    #[test]
    fn orders_blue_before_a_private_alpha_byte_field() {
        let header = [cs(HIGH_HEADER), cs("typedef unsigned char u8;")].concat();
        let code = concat!(
            "void draw(u16 input) {\nstruct { u8 value; } alpha;\ns16 blue;\n",
            "alpha.value = 0xB0;\nblue = (input & 0x1F) * 8;\n",
            "out->ba = (s16) (alpha.value + ((s32) (((u16)blue) << 0x10) >> 8));\nout++;\n}\n",
        );
        let expected = code.replace(
            "alpha.value + ((s32) (((u16)blue) << 0x10) >> 8)",
            "((s32) (((u16)blue) << 0x10) >> 8) + alpha.value",
        );
        let variants_for = |input: &str| variants(&cs(input), &cs("draw"), &header);
        assert!(variants_for(code).contains(&(cs(BLUE_FIRST), cs(&expected))));
        for changed in [
            code.replace("alpha.value =", "escape(&alpha);\nalpha.value ="),
            code.replace("u8 value;", "volatile u8 value;"),
            code.replace("s16 blue;", "volatile s16 blue;"),
            code.replace("out++;", "other++;"),
        ] {
            assert!(variants_for(&changed).iter().all(|(family, _)| family != &cs(BLUE_FIRST)));
        }
    }

    const SAMPLE: &str = "void f(u16 value) {\nif (ready) {\ns8 blue;\nblue = (s8)((value & 0x1F) << 3);\n{\ns32 high = ((s32)blue * 256);\nout->ba = (s16) (high + (alpha & 0xFF));\n}\n}\n}";

    const HIGH_HEADER: &str = r#"
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef unsigned int u32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;

    const HIGH_SAMPLE: &str = r#"void f(void) {
u16 packed;
s16 red;
s16 green;
s16 alpha;
s16 depth;
if (ready) {
packed = read_color();
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out->z = depth;
out->ba = (s16) ((alpha & 0xFF) + ((s32) (((packed & 0x1F) * 8) << 0x10) >> 8));
out++;
}
}"#;

    #[test]
    fn stages_the_bounded_packed_blue_before_the_color_stores() {
        let expected = HIGH_SAMPLE
            .replace("if (ready) {", "if (ready) {\nu16 thirdOverlayBlueHigh;")
            .replace("out->rg", "thirdOverlayBlueHigh = (u32) (packed & 0x1F) << 11;\nout->rg")
            .replace("((s32) (((packed & 0x1F) * 8) << 0x10) >> 8)", "thirdOverlayBlueHigh");
        assert_eq!(
            variants(&cs(HIGH_SAMPLE), &cs("f"), &cs(HIGH_HEADER)),
            [(cs(HIGH_BYTE), cs(&expected))]
        );
    }

    #[test]
    fn rejects_aliased_or_volatile_input_and_a_conditionally_entered_store() {
        for (old, new) in [
            ("u16 packed;", "volatile u16 packed;"),
            ("packed = read_color();", "packed = read_color();\nobserve(&packed);"),
            ("out->rg", "if (ready)\nout->rg"),
            ("out->z = depth;", "again: out->z = depth;"),
            ("packed & 0x1F", "packed & 0x3F"),
        ] {
            let source = HIGH_SAMPLE.replace(old, new);
            assert!(variants(&cs(&source), &cs("f"), &cs(HIGH_HEADER)).is_empty(), "{new}");
        }
    }

    fn captured_overlay_blue() -> String {
        HIGH_SAMPLE
            .replace("if (ready) {", "if (ready) {\nu16 thirdOverlayBlueHigh;")
            .replace("s16 alpha;", "u8 alpha;")
            .replace("out->rg", "thirdOverlayBlueHigh = (u32) (packed & 0x1F) << 11;\nout->rg")
            .replace("((s32) (((packed & 0x1F) * 8) << 0x10) >> 8)", "thirdOverlayBlueHigh")
    }

    #[test]
    fn stages_the_alpha_byte_after_the_existing_blue_capture() {
        let src = captured_overlay_blue();
        let header = format!("typedef unsigned char u8;\n{HIGH_HEADER}");
        let expected = src
            .replace("if (ready) {", "if (ready) {\nu32 thirdOverlayAlphaLow;")
            .replace("out->rg", "thirdOverlayAlphaLow = alpha & 0xFF;\nout->rg")
            .replace("(alpha & 0xFF) +", "thirdOverlayAlphaLow +");
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(&header)),
            [(cs(LOW_BYTE), cs(&expected))]
        );
    }

    #[test]
    fn rejects_observable_alpha_reads_and_unrelated_blue_values() {
        let src = captured_overlay_blue();
        let header = format!("typedef unsigned char u8;\n{HIGH_HEADER}");
        for (old, new) in [
            ("u8 alpha;", "volatile u8 alpha;"),
            ("packed = read_color();", "packed = read_color();\nobserve(&alpha);"),
            (" + thirdOverlayBlueHigh", " + otherBlue"),
            ("out->z = depth;", "entry: out->z = depth;"),
        ] {
            assert!(variants(&cs(&src.replace(old, new)), &cs("f"), &cs(&header)).is_empty(), "{new}");
        }
    }

    #[test]
    fn keeps_the_low_halfword_and_preserves_the_blue_scale() {
        let out = variants(&cs(SAMPLE), &cs("f"), &[]);
        let expected = SAMPLE
            .replace("s8 blue;", "s16 blue;")
            .replace("= (s8)", "= (s16)")
            .replace("((s32)blue * 256)", "((s32) (blue << 0x10) >> 8)");
        assert_eq!(out, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn rejects_an_observable_wider_temporary_or_unsafe_sink() {
        for c in [
            SAMPLE.replace("s8 blue;", "s8 blue;\nuse(&blue);"),
            SAMPLE.replace("(s16) (high", "(s32) (high"),
            SAMPLE.replace("0x1F", "0x3F"),
            SAMPLE.replace("alpha & 0xFF", "alpha"),
        ] {
            assert!(variants(&cs(&c), &cs("f"), &[]).is_empty());
        }
    }
}
