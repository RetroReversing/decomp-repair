//! Share a halfword between packed native quad blue, a sibling depth and texture stores.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, locals_for, macro_argument_mentions, view, View, IDENT,
};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::independent_arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::separate_native_quad_texture_and_blue::quad;
use super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_native_quad_blue_depth_halfword";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 140,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Depth {
    arm: Scope,
    declaration: Span,
    definition: Span,
    read: Span,
    region: Span,
}

fn terminal_depths(part: &View, context: &[char], scopes: &[Scope], cursor: &str) -> Vec<Depth> {
    let clean = &part.clean;
    let pattern = re_m(&format!(
        concat!(
            r"^[ \t]*s16 ({id});\r?\n",
            r"[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
            r"[ \t]*(\1) = \(s16\) -\(s16\) \(u16\) \2->z;\r?$"
        ),
        cursor = cursor,
        id = IDENT
    ));
    let increment = re_m(&format!(r"^[ \t]*{cursor}\+\+;\r?$"));
    let mut depths = Vec::new();
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let name = group(clean, &hit, 1);
        let name_text: String = name.iter().collect();
        let input: String = group(clean, &hit, 2).iter().collect();
        let decl = span(&hit, 1).0;
        let Some(arm) = arm_at(scopes, decl) else {
            continue;
        };
        let Some(block) = enclosing_block(clean, decl as isize, arm.0 as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, block, '{', '}') else {
            continue;
        };
        if !clean[block + 1..span(&hit, 0).0]
            .iter()
            .all(|c| c.is_whitespace())
            || ordinary_screen_pointer_type(part, context, &input, cursor).is_none()
            || finditer(&increment, clean, arm.0, block).len() != 3
            || finditer(&increment, clean, arm.0, arm.1).len() != 4
        {
            continue;
        }
        let store = re_m(&format!(
            r"^[ \t]*{cursor}->z = ({name_text});\r?\n[ \t]*{cursor}\+\+;\s*\}}"
        ));
        let found = finditer(&store, clean, span(&hit, 0).1, end + 1);
        let [published] = found.as_slice() else {
            continue;
        };
        let definition = span(&hit, 3);
        let read = span(published, 1);
        let token = re(&format!(r"\b{name_text}\b"));
        let uses: Vec<_> = finditer(&token, clean, block, end)
            .iter()
            .map(|hit| span(hit, 0))
            .collect();
        if uses != [span(&hit, 1), definition, read]
            || macro_argument_mentions(context, &clean[block..end], &token)
            || re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{name_text}\b"
            ))
            .search(context, 0)
            .is_some()
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, definition.0, read.0) else {
            continue;
        };
        let start = span(&hit, 0).0;
        let Some(line_end) = clean[decl..definition.0].iter().position(|&c| c == '\n') else {
            continue;
        };
        let after = decl + line_end + 1;
        depths.push(Depth {
            arm,
            declaration: (start, after),
            definition,
            read,
            region,
        });
    }
    depths
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " & 0x1F) << 3") || !contains(source, " = (s16) -(s16) (u16) ") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        &super::csource::blank(header)[..],
        &['\n'],
        &clean[..part.opening],
    ]
    .concat();
    let body = part.body();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#|\b(?:asm|__asm|__asm__|typedef|longjmp|siglongjmp)\b")
            .search(body, 0)
            .is_some()
        || re_m(r"^[ \t]*#[ \t]*(?:include\b|(?:define|undef)[ \t]+(?:u8|u16|u32|s16|s32)\b)")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\b(?:volatile|_Atomic)\b[^;{}]*\b(?:u16|u32|s16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || [
            ("u16", 16, false),
            ("u32", 32, false),
            ("s16", 16, true),
            ("s32", 32, true),
        ]
        .into_iter()
        .any(|(ty, width, signed)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((width, signed))
        })
    {
        return vec![];
    }
    let Some(mut scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    scopes.extend(unbraced_arms(clean, part.opening, part.end));
    let locals = locals_for(&part);
    let ordinary = |local: &str, ty: &str| {
        let token = re(&format!(r"\b{local}\b"));
        let binding = re_m(&format!(r"^[ \t]*({ty}) ({local});\r?$"));
        let name = cs(local);
        let matches = finditer(&binding, clean, part.opening, part.end);
        let [decl] = matches.as_slice() else {
            return None;
        };
        let declaration = span(decl, 2).0;
        if !locals
            .iter()
            .any(|d| d.name_span.0 == declaration && d.type_(&part) == cs(ty))
            || enclosing_block(clean, declaration as isize, part.opening as isize)
                != Some(part.opening as isize)
            || declarators(body, &name) != [declaration - part.opening - 1]
            || complex_declarator(body, &name)
            || address_taken(body, &name)
            || macro_argument_mentions(&context, body, &token)
            || re_m(&format!(
                r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{local}\b"
            ))
            .search(&context, 0)
            .is_some()
        {
            return None;
        }
        Some((token, binding, declaration, span(decl, 1)))
    };
    let cursors = super::vertex_texture_scalar_stores::texture_cursors(
        source,
        clean,
        header,
        part.opening,
        part.end,
    );
    let quads: Vec<_> = scopes.iter().filter_map(|&arm| quad(&part, arm)).collect();
    let mut proposals = Vec::new();
    for selected in quads.iter().filter(|quad| cursors.contains(&quad.cursor)) {
        let Some(uv) = &selected.uv_s else { continue };
        let blue = &selected.blue;
        let ranges: Vec<_> = scopes
            .iter()
            .filter(|arm| arm.2 == selected.arm.2)
            .map(|&(lo, hi, _)| (lo, hi))
            .collect();
        if [&uv.name, &blue.name].into_iter().any(|local| {
            let Some((word, binding, declaration, _)) = ordinary(local, "s16") else {
                return true;
            };
            !independent_arms(&part, &ranges, &cs(local), declaration, &word, &binding)
        }) {
            continue;
        }
        let depths = terminal_depths(&part, &context, &scopes, &selected.cursor);
        let store_shape = re_m(&format!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){} \+ 8\) = ({IDENT});\r?$",
            selected.cursor,
        ));
        let carriers: BTreeSet<String> = finditer(&store_shape, clean, part.opening, part.end)
            .iter()
            .map(|hit| group(clean, hit, 1).iter().collect())
            .collect();
        for name in carriers {
            let Some((word, binding, declaration, ty)) = ordinary(&name, "u32") else {
                continue;
            };
            if word
                .search(&clean[selected.arm.0..selected.arm.1], 0)
                .is_some()
            {
                continue;
            }
            // Narrowing is observable only through the existing signed
            // halfword stores, which already discard the upper 16 bits.
            let define = re_m(&format!(r"^[ \t]*({name}) = [^;{{}}\r\n]+;\r?$"));
            let store = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){} \+ 8\) = ({name});\r?$",
                selected.cursor,
            ));
            let mut used = BTreeSet::new();
            let mut regions = vec![uv.region, blue.region];
            let refs = finditer(&word, clean, part.opening, part.end);
            if refs.len() < 3 || refs.len() % 2 == 0 {
                continue;
            }
            let mut verified = true;
            for pair in refs
                .iter()
                .filter(|hit| span(hit, 0).0 != declaration)
                .collect::<Vec<_>>()
                .chunks_exact(2)
            {
                let [def, use_] = pair else { unreachable!() };
                let d = span(def, 0);
                let u = span(use_, 0);
                let Some(arm) = arm_at(&scopes, d.0) else {
                    verified = false;
                    break;
                };
                let region = initialized_region(clean, arm, d.0, u.0);
                if arm.2 != selected.arm.2
                    || u.0 >= arm.1
                    || used.contains(&arm)
                    || !finditer(&define, clean, arm.0, u.0)
                        .iter()
                        .any(|hit| span(hit, 1) == d)
                    || !finditer(&store, clean, d.1, arm.1)
                        .iter()
                        .any(|hit| span(hit, 1) == u)
                    || region.is_none()
                {
                    verified = false;
                    break;
                }
                used.insert(arm);
                regions.extend(region);
            }
            if !verified
                || !independent_arms(&part, &ranges, &cs(&name), declaration, &word, &binding)
            {
                continue;
            }
            for depth in depths.iter().filter(|depth| {
                depth.arm != selected.arm
                    && depth.arm.2 == selected.arm.2
                    && !used.contains(&depth.arm)
            }) {
                let mut peer_arms = used.clone();
                peer_arms.insert(depth.arm);
                let mut all_regions = regions.clone();
                all_regions.push(depth.region);
                if !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &peer_arms,
                    selected.arm,
                    &all_regions,
                ) || source[depth.declaration.0..depth.declaration.1]
                    != clean[depth.declaration.0..depth.declaration.1]
                {
                    continue;
                }
                let edits = [
                    (ty.0, ty.1, cs("u16")),
                    (uv.write.0, uv.write.1, cs(&blue.name)),
                    (uv.read.0, uv.read.1, cs(&blue.name)),
                    (blue.write.0, blue.write.1, cs(&name)),
                    (blue.read.0, blue.read.1, cs(&name)),
                    (depth.declaration.0, depth.declaration.1, Vec::new()),
                    (depth.definition.0, depth.definition.1, cs(&name)),
                    (depth.read.0, depth.read.1, cs(&format!("(s16){name}"))),
                ];
                proposals.push((cs(FAMILY), edit(source, &edits)));
                if proposals.len() == 8 {
                    return proposals;
                }
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_native_quad_blue_depth_halfword.variants" {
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

    #[test]
    fn reuses_the_blue_carrier_for_texture_and_shares_depth_with_a_narrowed_word() {
        let header = cs(concat!(
            "typedef unsigned char u8; typedef unsigned short u16; typedef unsigned int u32;\n",
            "typedef signed short s16; typedef signed int s32;\n",
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "typedef struct { s16 x, y, z; } Screen;\n",
            "extern Output *cursor;\nextern Screen *screen;\n",
        ));
        let input = r#"void draw(int mode, u16 word, u16 color, u8 alpha) {
s16 blue;
s16 textureS;
s16 textureT;
u32 shared;
switch (mode) {
case 1:
if (mode) {
blue = (s16)((color & 0x1F) << 3);
textureS = ((word >> 8) * 0x10);
textureT = ((word & 0xFF) * 0x10);
cursor++;
cursor->s = (s16) textureS;
cursor->t = (s16) textureT;
cursor++;
{
s32 packed = ((s32) (blue << 0x10) >> 8);
cursor->ba = (s16) (packed + (alpha & 0xFF));
}
cursor++;
cursor++;
}
break;
case 2:
if (mode) {
cursor++;
cursor++;
cursor++;
{
s16 depth;
*(s16 *)cursor = (u16) (u16) screen->x;
cursor->y = (s16) -(s16) (u16) screen->y;
depth = (s16) -(s16) (u16) screen->z;
cursor->s = word;
cursor->z = depth;
cursor++;
}
}
break;
case 3:
if (mode) {
shared = word * 0x10;
*(s16 *)((u8 *)cursor + 8) = shared;
}
break;
default:
break;
}
}
"#;
        let expected = input
            .replace("u32 shared;", "u16 shared;")
            .replace("blue = (s16)((", "shared = (s16)((")
            .replace("(blue << 0x10)", "(shared << 0x10)")
            .replace("textureS = ((word", "blue = ((word")
            .replace("(s16) textureS;", "(s16) blue;")
            .replace("s16 depth;\n", "")
            .replace("depth = (s16)", "shared = (s16)")
            .replace("cursor->z = depth;", "cursor->z = (s16)shared;");
        let generate = |source: &str| variants(&cs(source), &cs("draw"), &header);
        assert_eq!(generate(input), [(cs(FAMILY), cs(&expected))]);
        for invalid in [
            input.replace("*(s16 *)((u8 *)cursor + 8) = shared;", "use_word(shared);"),
            input.replace("u32 shared;", "volatile u32 shared;"),
            input.replace(
                "cursor->z = depth;",
                "use_address(&depth);\ncursor->z = depth;",
            ),
            input.replace("cursor->s = word;", "cursor->s = shared;"),
            input.replace("screen->z;", "screen->x;"),
        ] {
            assert!(generate(&invalid).is_empty(), "{invalid}");
        }
    }
}
