//! Reuse corresponding RGB565 components across two native triangle arms.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, macro_argument_mentions, view, view_cached, View, IDENT,
};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::independent_arms;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_paired_triangle_rgb565_homes";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 135,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone)]
struct Channel {
    local: String,
    packed_word: String,
    written: Span,
    read: Span,
    region: Span,
}

#[derive(Clone)]
struct Triangle {
    arm: Scope,
    output: Text,
    channels: [Channel; 3],
}

fn channel(part: &View, arm: Scope, read: Span, mask: &str, shift: u8) -> Option<Channel> {
    let clean = &part.clean;
    let local: String = clean[read.0..read.1].iter().collect();
    let decode = re_m(&format!(
        r"^[ \t]*({local}) = \(u16\) \(\(u32\) \(({IDENT}) & {mask}\) >> {shift}\);\r?$"
    ));
    let writes = finditer(&decode, clean, arm.0, read.0);
    let [write] = &writes[..] else { return None };
    let written = span(write, 1);
    let region = initialized_region(clean, arm, written.0, read.0)?;
    Some(Channel {
        local,
        packed_word: group(clean, write, 2).iter().collect(),
        written,
        read,
        region,
    })
}

fn triangles(part: &View, arms: &[Scope]) -> Vec<Triangle> {
    let pack = re_m(&format!(
        concat!(
            r"^[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?(?:\(u16\))?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*({id})->rg = \(s16\) \(\1 \+ ({id})\);\r?$"
        ),
        id = IDENT,
    ));
    let clean = &part.clean;
    arms.iter()
        .filter_map(|&arm| {
            let packed = finditer(&pack, clean, arm.0, arm.1);
            let [first, second, third] = &packed[..] else {
                return None;
            };
            let output = group(clean, first, 3);
            if group(clean, second, 3) != output || group(clean, third, 3) != output {
                return None;
            }
            let out: String = output.iter().collect();
            let uv = re_m(&format!(
                r"^[ \t]*{IDENT}\(&{out}->s, &{out}->t, {IDENT}, {IDENT}\);\r?$"
            ));
            let step = re_m(&format!(r"^[ \t]*{out}\+\+;\r?$"));
            if finditer(&uv, clean, span(first, 0).1, span(second, 0).0).len() != 1
                || finditer(&step, clean, span(first, 0).1, span(second, 0).0).len() != 1
                || finditer(&step, clean, span(second, 0).1, span(third, 0).0).len() != 1
            {
                return None;
            }
            let red1 = channel(part, arm, span(first, 2), "0xF800", 8)?;
            let green1 = channel(part, arm, span(first, 4), "0x7E0", 3)?;
            let red2 = channel(part, arm, span(second, 2), "0xF800", 8)?;
            if red1.packed_word != green1.packed_word
                || red1.packed_word == red2.packed_word
                || red1.written.0 >= green1.written.0
                || green1.written.0 >= red2.written.0
            {
                return None;
            }
            Some(Triangle {
                arm,
                output: output.to_vec(),
                channels: [red1, green1, red2],
            })
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " & 0xF800")
        || !contains(source, " & 0x7E0")
        || !contains(source, "->rg =")
    {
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
    let peers = view_cached(&part, FAMILY, || triangles(&part, &arms));
    if peers.len() < 2 {
        return vec![];
    }
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    // Text-based liveness cannot see a local name assembled by the preprocessor.
    if contains(&context, "##") {
        return vec![];
    }
    if [("u16", false), ("s16", true), ("u32", false), ("s32", true)]
        .iter()
        .any(|(ty, signed)| {
            let bits = if ty.ends_with("16") { 16 } else { 32 };
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, *signed))
        })
    {
        return vec![];
    }
    let mut children = Vec::new();
    for current in &peers {
        let scope = current.arm;
        let ranges: Vec<_> = arms
            .iter()
            .filter(|arm| arm.2 == scope.2)
            .map(|&(begin, end, _)| (begin, end))
            .collect();
        for peer in &peers {
            if peer.arm == scope || peer.arm.2 != scope.2 || peer.output != current.output {
                continue;
            }
            let old = current
                .channels
                .each_ref()
                .map(|channel| channel.local.as_str());
            let new = peer
                .channels
                .each_ref()
                .map(|channel| channel.local.as_str());
            if old == new
                || old.into_iter().collect::<BTreeSet<_>>().len() != 3
                || new.into_iter().collect::<BTreeSet<_>>().len() != 3
            {
                continue;
            }
            let regions: Vec<_> = current
                .channels
                .iter()
                .chain(&peer.channels)
                .map(|channel| channel.region)
                .collect();
            if !jumps_stay_in_arm(
                clean,
                part.opening,
                part.end,
                &arms,
                &BTreeSet::from([peer.arm]),
                scope,
                &regions,
            ) {
                continue;
            }
            let names: BTreeSet<_> = old.into_iter().chain(new).collect();
            let safe = names.into_iter().all(|local| {
                let word = re(&format!(r"\b{local}\b"));
                let declaration = re_m(&format!(r"^[ \t]*(?:s16|u16) ({local});\r?$"));
                let sites = finditer(&declaration, clean, part.opening, scope.2);
                let [binding] = &sites[..] else { return false };
                let at = span(binding, 1).0;
                if enclosing_block(clean, at as isize, part.opening as isize)
                    != Some(part.opening as isize)
                    || declarators(part.body(), &cs(local)).len() != 1
                    || address_taken(part.body(), &cs(local))
                    || macro_argument_mentions(&context, part.body(), &word)
                {
                    return false;
                }
                let definition = re_m(&format!(
                    r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{local}\b"
                ));
                if definition.search(&context, 0).is_some() {
                    return false;
                }
                let references: Vec<_> = finditer(&word, clean, scope.0, scope.1)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .collect();
                let correct = match current.channels.iter().find(|c| c.local == local) {
                    Some(channel) => references == [channel.written, channel.read],
                    None => references.is_empty(),
                };
                correct && independent_arms(&part, &ranges, &cs(local), at, &word, &declaration)
            });
            if !safe {
                continue;
            }
            let mut changes = Vec::new();
            for (channel, replacement) in current.channels.iter().zip(new) {
                if channel.local == replacement {
                    continue;
                }
                for (lo, hi) in [channel.written, channel.read] {
                    changes.push((lo, hi, cs(replacement)));
                }
            }
            children.push((cs(FAMILY), edit(source, &changes)));
            if children.len() == 8 {
                return children;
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
    if method != "reuse_paired_triangle_rgb565_homes.variants" {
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
        "typedef unsigned short u16; typedef signed short s16;\n",
        "typedef unsigned int u32; typedef signed int s32;\n"
    );

    const SOURCE: &str = r#"void f(int kind) {
u16 drawRed;
u16 drawGreen;
s16 followingRed;
s16 otherRed;
u16 otherGreen;
u16 nextRed;
switch (kind) {
case 1:
if (enabled) {
drawRed = (u16) ((u32) (first & 0xF800) >> 8);
drawGreen = (u16) ((u32) (first & 0x7E0) >> 3);
followingRed = (u16) ((u32) (second & 0xF800) >> 8);
{
s32 high = ((s32) (drawRed << 0x10) >> 8);
out->rg = (s16) (high + drawGreen);
}
out++;
writeUv(&out->s, &out->t, s, t);
{
s32 high = ((s32) ((u32)(u16)followingRed << 0x10) >> 8);
out->rg = (s16) (high + secondGreen);
}
out++;
{
s32 high = ((s32) (thirdRed << 0x10) >> 8);
out->rg = (s16) (high + thirdGreen);
}
followingRed = clippedDepth;
out->z = followingRed;
}
break;
case 2:
if (enabled) {
otherRed = (u16) ((u32) (a & 0xF800) >> 8);
otherGreen = (u16) ((u32) (a & 0x7E0) >> 3);
nextRed = (u16) ((u32) (b & 0xF800) >> 8);
{
s32 high = ((s32) (otherRed << 0x10) >> 8);
out->rg = (s16) (high + otherGreen);
}
out++;
writeUv(&out->s, &out->t, s, t);
{
s32 high = ((s32) (nextRed << 0x10) >> 8);
out->rg = (s16) (high + secondGreen);
}
out++;
{
s32 high = ((s32) (thirdRed << 0x10) >> 8);
out->rg = (s16) (high + thirdGreen);
}
}
break;
default:
break;
}
}
"#;

    fn propose(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(header))
    }

    #[test]
    fn rebinds_all_three_channels_together() {
        let (before, body) = SOURCE.split_once("case 2:\n").unwrap();
        let expected = format!(
            "{before}case 2:\n{}",
            body.replace("otherRed", "drawRed")
                .replace("otherGreen", "drawGreen")
                .replace("nextRed", "followingRed")
        );
        let proposed = propose(SOURCE, HEADER);
        assert_eq!(proposed.len(), 1);
        assert_eq!(proposed[0].0, cs(FAMILY));
        assert_eq!(proposed[0].1.iter().collect::<String>(), expected);
    }

    #[test]
    fn refuses_to_overwrite_a_read_outside_the_arm() {
        let source = SOURCE.replace("break;\n}\n}\n", "break;\n}\nsend(drawRed);\n}\n");
        assert!(propose(&source, HEADER).is_empty());
    }

    #[test]
    fn refuses_an_extra_use_and_a_different_first_color() {
        let with_read = SOURCE.replace("out++;\nwriteUv", "inspect(otherRed);\nout++;\nwriteUv");
        let with_other_color = SOURCE.replace("(a & 0x7E0)", "(b & 0x7E0)");
        for source in [with_read, with_other_color] {
            assert!(propose(&source, HEADER).is_empty());
        }
    }

    #[test]
    fn refuses_a_carrier_hidden_by_token_pasting() {
        let header = format!("{HEADER}\n#define JOIN(a, b) a ## b\n");
        let source = SOURCE.replace("break;\n}\n}\n", "break;\n}\nsend(JOIN(draw, Red));\n}\n");
        assert!(propose(&source, &header).is_empty());
    }

    #[test]
    fn requires_the_expected_halfword_types() {
        let header = HEADER.replace("unsigned short u16", "volatile unsigned short u16");
        assert!(propose(SOURCE, &header).is_empty());
    }
}
