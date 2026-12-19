//! Keep a packed texture coordinate from sharing a native blue-shade binding.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, macro_argument_mentions, view, View, IDENT,
};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::independent_arms;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "separate_native_quad_texture_and_blue";
const TEXTURE_S: &str = "nativeSecondTextureS";
const TEXTURE_T: &str = "nativeSecondTextureT";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 136,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub(super) struct Lifetime {
    pub(super) name: String,
    pub(super) write: Span,
    pub(super) read: Span,
    pub(super) region: Span,
}

fn lifetime(part: &View, arm: Scope, write: Span, read: Span) -> Option<Lifetime> {
    let name: String = part.clean[read.0..read.1].iter().collect();
    let word = re(&format!(r"\b{name}\b"));
    let hits: Vec<_> = finditer(&word, &part.clean, arm.0, arm.1)
        .iter()
        .map(|hit| span(hit, 0))
        .collect();
    if hits != [write, read] {
        return None;
    }
    let region = initialized_region(&part.clean, arm, write.0, read.0)?;
    Some(Lifetime {
        name,
        write,
        read,
        region,
    })
}

fn declaration(part: &View, name: &str, before: usize, types: &str) -> Option<Span> {
    let binding = re_m(&format!(r"^[ \t]*(?:{types}) ({name});\r?$"));
    let sites = finditer(&binding, &part.clean, part.opening + 1, before);
    let [site] = &sites[..] else { return None };
    let at = span(site, 1).0;
    if enclosing_block(&part.clean, at as isize, part.opening as isize)
        != Some(part.opening as isize)
        || declarators(part.body(), &cs(name)).len() != 1
    {
        return None;
    }
    Some(span(site, 0))
}

pub(super) struct Quad {
    pub(super) arm: Scope,
    pub(super) cursor: String,
    pub(super) uv_s: Option<Lifetime>,
    uv_t: Lifetime,
    pub(super) blue: Lifetime,
}

pub(super) fn quad(part: &View, arm: Scope) -> Option<Quad> {
    let clean = &part.clean;
    let stores = re_m(&format!(
        r"^[ \t]*({IDENT})->s = \(s16\) ({IDENT});\r?\n[ \t]*\1->t = \(s16\) ({IDENT});\r?$",
    ));
    for pair in finditer(&stores, clean, arm.0, arm.1) {
        let cursor: String = group(clean, &pair, 1).iter().collect();
        let step = re_m(&format!(r"^[ \t]*{cursor}\+\+;\r?$"));
        let at = span(&pair, 0).0;
        if finditer(&step, clean, arm.0, arm.1).len() != 4
            || finditer(&step, clean, arm.0, at).len() != 1
        {
            continue;
        }
        let s: String = group(clean, &pair, 2).iter().collect();
        let t: String = group(clean, &pair, 3).iter().collect();
        let high = re_m(&format!(
            r"^[ \t]*({s}) = \(\(({IDENT}) >> 8\) \* 0x10\);\r?$"
        ));
        let captures = finditer(&high, clean, arm.0, at);
        let [high] = &captures[..] else { continue };
        let raw: String = group(clean, high, 2).iter().collect();
        let low = re_m(&format!(
            r"^[ \t]*({t}) = \(\({raw} & 0xFF\) \* 0x10\);\r?$",
        ));
        let reduced = re_m(&format!(
            r"^[ \t]*{raw} %= 256;\r?\n[ \t]*({t}) = {raw} \* 0x10;\r?$",
        ));
        let mut captures = finditer(&low, clean, span(high, 0).1, at);
        captures.extend(finditer(&reduced, clean, span(high, 0).1, at));
        let [low] = &captures[..] else { continue };
        let pack = re_m(&format!(
            r"^[ \t]*s32 ({IDENT}) = \(\(s32\) \(({IDENT}) << 0x10\) >> 8\);\r?\n[ \t]*{cursor}->ba = \(s16\) \(\1 \+ \({IDENT} & 0xFF\)\);\r?$",
        ));
        for use_site in finditer(&pack, clean, at, arm.1) {
            if finditer(&step, clean, at, span(&use_site, 0).0).len() != 1 {
                continue;
            }
            let blue: String = group(clean, &use_site, 2).iter().collect();
            let extract = re_m(&format!(
                r"^[ \t]*({blue}) = \(s16\)\(\({IDENT} & 0x1F\) << 3\);\r?$",
            ));
            let captures = finditer(&extract, clean, arm.0, at);
            let [extract] = &captures[..] else { continue };
            let Some(blue) = lifetime(part, arm, span(extract, 1), span(&use_site, 2)) else {
                continue;
            };
            // The peer's S carrier is only evidence for the packed input.
            // Its binding can be local because the repair leaves it alone.
            let uv_s = lifetime(part, arm, span(high, 1), span(&pair, 2));
            let Some(uv_t) = lifetime(part, arm, span(low, 1), span(&pair, 3)) else {
                continue;
            };
            return Some(Quad {
                arm,
                cursor,
                uv_s,
                uv_t,
                blue,
            });
        }
    }
    None
}

// Put the new halfwords beside the first texture coordinates of a native triangle.
fn triangle_texture_declarations(
    part: &View,
    arms: &[Scope],
    cursor: &str,
    switch: usize,
) -> Vec<Span> {
    let clean = &part.clean;
    let step = re_m(&format!(r"^[ \t]*{cursor}\+\+;\r?$"));
    let uv = re_m(&format!(
        r"^[ \t]*{IDENT}\(&{cursor}->s, &{cursor}->t, {IDENT}, {IDENT}\);\r?$",
    ));
    let first = re_m(&format!(
        r"^[ \t]*{cursor}->s = \(s16\) ({IDENT});\r?\n[ \t]*{cursor}->t = \(s16\) ({IDENT});\r?$",
    ));
    let mut positions = BTreeSet::new();
    for &(begin, end, owner) in arms {
        if owner != switch
            || finditer(&step, clean, begin, end).len() != 3
            || finditer(&uv, clean, begin, end).len() != 1
        {
            continue;
        }
        let pairs = finditer(&first, clean, begin, end);
        let Some(pair) = pairs.first() else { continue };
        if !finditer(&step, clean, begin, span(pair, 0).0).is_empty() {
            continue;
        }
        let t: String = group(clean, pair, 2).iter().collect();
        if let Some(site) = declaration(part, &t, switch, "s16") {
            positions.insert(site);
        }
    }
    positions.into_iter().take(4).collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " & 0x1F) << 3") || !contains(source, "->t = (s16)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(mut arms) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, part.opening, part.end));
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|s16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || scalar(&cs("s16"), &context, Some(&cs("mips")), &[]) != Some((16, true))
        || scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) != Some((16, false))
        || scalar(&cs("s32"), &context, Some(&cs("mips")), &[]) != Some((32, true))
        || [TEXTURE_S, TEXTURE_T].into_iter().any(|local| {
            let word = re(&format!(r"\b{local}\b"));
            word.search(clean, 0).is_some() || word.search(&context, 0).is_some()
        })
    {
        return vec![];
    }
    let quads: Vec<_> = arms.iter().filter_map(|&arm| quad(&part, arm)).collect();
    let mut children = Vec::new();
    for current in &quads {
        let Some(current_s) = &current.uv_s else {
            continue;
        };
        for peer in &quads {
            if current.arm == peer.arm
                || current.arm.2 != peer.arm.2
                || current.cursor != peer.cursor
                || current.blue.name != peer.blue.name
            {
                continue;
            }
            let old_t = &peer.uv_t.name;
            let joined_blue = &current_s.name;
            if old_t == joined_blue
                || old_t == &current.blue.name
                || joined_blue == &current.blue.name
            {
                continue;
            }
            let red = re_m(&format!(
                r"^[ \t]*{joined_blue} = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$",
            ));
            if finditer(&red, clean, peer.arm.0, peer.arm.1).len() != 1
                || declaration(&part, joined_blue, current.arm.2, "s16").is_none()
                || declaration(&part, &current.blue.name, current.arm.2, "u16").is_none()
                || declaration(&part, old_t, current.arm.2, "u16").is_none()
            {
                continue;
            }
            let old_names = [
                joined_blue.as_str(),
                current.blue.name.as_str(),
                old_t.as_str(),
            ];
            let ranges: Vec<_> = arms
                .iter()
                .filter(|arm| arm.2 == current.arm.2)
                .map(|&(begin, end, _)| (begin, end))
                .collect();
            if old_names.into_iter().any(|local| {
                let word = re(&format!(r"\b{local}\b"));
                let directive = re_m(&format!(
                    r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{local}\b",
                ));
                let binding = re_m(&format!(r"^[ \t]*(?:s16|u16) ({local});\r?$"));
                let sites = finditer(&binding, clean, part.opening + 1, current.arm.2);
                let [site] = &sites[..] else { return true };
                !independent_arms(&part, &ranges, &cs(local), span(site, 1).0, &word, &binding)
                    || address_taken(part.body(), &cs(local))
                    || macro_argument_mentions(&context, part.body(), &word)
                    || directive.search(&context, 0).is_some()
            }) {
                continue;
            }
            let lifetimes = [
                (current_s, TEXTURE_S),
                (&current.blue, joined_blue.as_str()),
                (&peer.uv_t, TEXTURE_T),
            ];
            let regions: Vec<_> = lifetimes.iter().map(|(lane, _)| lane.region).collect();
            if !jumps_stay_in_arm(
                clean,
                part.opening,
                part.end,
                &arms,
                &BTreeSet::from([peer.arm]),
                current.arm,
                &regions,
            ) {
                continue;
            }
            for (at, _) in
                triangle_texture_declarations(&part, &arms, &current.cursor, current.arm.2)
            {
                let mut changes =
                    vec![(at, at, cs(&format!("s16 {TEXTURE_S};\ns16 {TEXTURE_T};\n")))];
                for (lane, replacement) in lifetimes {
                    changes.push((lane.write.0, lane.write.1, cs(replacement)));
                    changes.push((lane.read.0, lane.read.1, cs(replacement)));
                }
                children.push((cs(FAMILY), edit(source, &changes)));
                if children.len() == 4 {
                    return children;
                }
            }
        }
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "separate_native_quad_texture_and_blue.variants" {
        return None;
    }
    let children = variants(&text(source), &text(function), &text(header));
    Some(list(&children, |(family, candidate)| {
        tuple(&[s(family), s(candidate)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = concat!(
        "typedef signed short s16; typedef unsigned short u16;\n",
        "typedef signed int s32; typedef unsigned int u32;\n",
    );
    const SOURCE: &str = r#"void draw(int kind) {
s16 color;
u16 blue;
u16 shadeOrT;
s16 secondT;
s16 triangleT;
switch (kind) {
case 4:
{
blue = (s16)((packed & 0x1F) << 3);
color = ((word >> 8) * 0x10);
word %= 256;
secondT = word * 0x10;
out++;
out->s = (s16) color;
out->t = (s16) secondT;
out++;
{
s32 high = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (high + (alpha & 0xFF));
}
out++;
out++;
}
break;
case 0:
{
s16 otherS;
color = ((u32) (packed & 0xF800) >> 8);
blue = (s16)((packed & 0x1F) << 3);
otherS = ((word >> 8) * 0x10);
shadeOrT = ((word & 0xFF) * 0x10);
out++;
out->s = (s16) otherS;
out->t = (s16) shadeOrT;
out++;
out->rg = color;
{
s32 high = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (high + (alpha & 0xFF));
}
out++;
out++;
}
break;
case 1:
{
out->s = (s16) s;
out->t = (s16) triangleT;
out++;
writeUv(&out->s, &out->t, s, t);
out++;
out++;
}
break;
default:
break;
}
}
"#;

    fn candidates(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(HEADER))
            .into_iter()
            .map(|(_, text)| text.into_iter().collect())
            .collect()
    }

    #[test]
    fn separates_both_uv_lifetimes_with_the_blue_rebinding() {
        let got = candidates(SOURCE);
        let [child] = &got[..] else {
            panic!("expected one repair, got {}", got.len());
        };
        let expected = SOURCE
            .replace(
                "s16 triangleT;",
                "s16 nativeSecondTextureS;\ns16 nativeSecondTextureT;\ns16 triangleT;",
            )
            .replacen(
                "blue = (s16)((packed & 0x1F) << 3);",
                "color = (s16)((packed & 0x1F) << 3);",
                1,
            )
            .replace(
                "color = ((word >> 8)",
                "nativeSecondTextureS = ((word >> 8)",
            )
            .replace(
                "out->s = (s16) color;",
                "out->s = (s16) nativeSecondTextureS;",
            )
            .replacen("(blue << 0x10)", "(color << 0x10)", 1)
            .replace(
                "shadeOrT = ((word & 0xFF)",
                "nativeSecondTextureT = ((word & 0xFF)",
            )
            .replace(
                "out->t = (s16) shadeOrT;",
                "out->t = (s16) nativeSecondTextureT;",
            );
        assert_eq!(*child, expected);
    }

    #[test]
    fn rejects_extra_uses_narrowing_and_shadowing() {
        assert!(
            candidates(&SOURCE.replace("word %= 256;", "remember(color);\nword %= 256;"))
                .is_empty()
        );
        assert!(
            candidates(&SOURCE.replace("word %= 256;", "remember(&blue);\nword %= 256;"))
                .is_empty()
        );
        assert!(candidates(&SOURCE.replace("(word & 0xFF)", "(word & 0xFFFF)")).is_empty());
        assert!(
            candidates(&SOURCE.replace("case 1:\n{", "case 1:\n{\ns16 nativeSecondTextureT;"))
                .is_empty()
        );
        assert!(candidates(&SOURCE.replace("u16 shadeOrT;", "s32 shadeOrT;")).is_empty());
    }
}
