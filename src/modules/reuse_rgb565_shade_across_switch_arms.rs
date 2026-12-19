//! Reuse a decoded color halfword in a separate switch arm.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_rgb565_shade_across_switch_arms";
const EXCHANGE: &str = "exchange_native_red_green_carriers";
const COORDINATE: &str = "reuse_coordinate_for_native_green";
const BLUE_TEXTURE: &str = "exchange_native_blue_texture_carriers";
const RED_TEXTURE: &str = "exchange_native_red_texture_carriers";
const UV_CYCLE: &str = "cycle_native_uv_carriers";
const RED_UV_CYCLE: &str = "cycle_native_red_and_uv_carriers";
const RED_GREEN_TEXTURE: &str = "cycle_native_red_green_texture_carriers";
const HIGH_TEXTURE_PAIR: &str = "exchange_native_high_texture_carriers";
const GREEN_TEXTURE: &str = "exchange_native_green_texture_carriers";
const REBIND_RED_TEXTURE: &str = "rebind_red_and_texture_s";
const REBIND_GREEN_TEXTURE: &str = "rebind_native_green_and_texture_s";
const GREEN_BLUE: &str = "exchange_native_green_blue_carriers";
const BLUE_BLUE: &str = "exchange_native_blue_halfwords";
const RED_BLUE: &str = "exchange_native_red_blue_carriers";
const IDLE_BLUE: &str = "reuse_idle_halfword_for_native_blue";
const PACKED_BLUE_PEER: &str = "reuse_packed_blue_halfword_across_arms";
const REUSE_SCOPED_BLUE: &str = "reuse_scoped_native_blue_carrier";
const IDLE_FOG_RED: &str = "reuse_idle_native_fog_red";
const PACKED_BLUE_GREEN_CYCLE: &str = "cycle_native_packed_blue_green_stack_carriers";
const BLUE_GREEN_CYCLE: &str = "cycle_native_blue_green_stack_carriers";
const OVERLAY_RED: &str = "reuse_base_red_in_overlay";
const IDLE_OVERLAY_RED: &str = "reuse_idle_overlay_red_halfword";
const OVERLAY_GREEN: &str = "reuse_base_green_in_overlay";
const IDLE_SCALED_GREEN: &str = "reuse_idle_scaled_green_halfword";
const TAIL_GREEN: &str = "reuse_idle_halfword_for_native_tail_green";
const NATIVE_TRIANGLE_RED: &str = "reuse_shared_native_triangle_red";
const IDLE_QUAD_RED: &str = "reuse_idle_halfword_for_quad_red";
const RED_GREEN_T: &str = "cycle_native_triangle_red_green_t";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, EXCHANGE, COORDINATE, BLUE_TEXTURE, RED_TEXTURE, GREEN_TEXTURE, GREEN_BLUE, BLUE_BLUE, RED_BLUE, REUSE_SCOPED_BLUE, RED_GREEN_TEXTURE, HIGH_TEXTURE_PAIR, IDLE_QUAD_RED, BLUE_GREEN_CYCLE, PACKED_BLUE_GREEN_CYCLE, IDLE_FOG_RED, TAIL_GREEN, OVERLAY_GREEN, IDLE_BLUE, OVERLAY_RED, IDLE_OVERLAY_RED, IDLE_SCALED_GREEN, REBIND_GREEN_TEXTURE, NATIVE_TRIANGLE_RED, RED_UV_CYCLE, REBIND_RED_TEXTURE, UV_CYCLE, RED_GREEN_T, PACKED_BLUE_PEER],
    needs: &["source", "name", "header"],
    order: 132,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Decode {
    write: Span,
    arm: Scope,
    role: Text,
    red: bool,
}

struct Lifetime {
    arms: BTreeSet<Scope>,
    regions: Vec<Span>,
}

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let blue = contains(source, " & 0x1F");
    let high_texture = contains(source, " >> 8) * 0x10;") || contains(source, " >> 8) * 0x10);");
    let low_texture = contains(source, " & 0xFF");
    let split_texture = high_texture && contains(source, " %= 256;")
        && contains(source, "struct { u16 ");
    let blue_texture = blue && (low_texture || high_texture);
    let fog_red_texture = (low_texture || high_texture) && contains(source, " & 0xF800")
        && contains(source, " / 4) + 0xC0");
    let scoped_blue = blue
        && (contains(source, "= (s16)((") || contains(source, " & 0x1F) * 8"))
        && contains(source, "->ba =");
    if !blue_texture && !scoped_blue && !split_texture
        && !contains(source, " & 0xF800") && !contains(source, " & 0x7E0")
    {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let body = function.body();
    let context = [header, &['\n'], &clean[..start]].concat();
    if contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu16\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }
    let Some(mut arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, start, end));

    let decode = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(u16\) \(\(u32\) \({id} & ",
            r"(?:(0xF800)\) >> 8|0x7E0\) >> 3)\);\r?$"
        ),
        id = IDENT,
    ));
    let mut decodes = Vec::new();
    for hit in finditer(&decode, clean, start, end) {
        let write = span(&hit, 1);
        if let Some(arm) = arm_at(&arms, write.0) {
            decodes.push(Decode {
                write,
                arm,
                role: group(clean, &hit, 1).to_vec(),
                red: hit[4].is_some(),
            });
        }
    }

    let declared = re_m(&format!(r"^[ \t]*u16 ({IDENT});\r?$"));
    let available: BTreeMap<_, _> = finditer(&declared, clean, start, end)
        .iter()
        .filter_map(|declaration| {
            let at = span(declaration, 1).0;
            (enclosing_block(clean, at as isize, start as isize) == Some(start as isize))
                .then(|| (group(clean, declaration, 1).to_vec(), at))
        })
        .collect();
    let macro_mentions = |id: &str| {
        re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{id}\b"
        ))
        .search(&context, 0)
        .is_some()
    };
    if re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:u16|u32|s32)\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let private_binding = |id: &[char]| {
        !macro_mentions(&spelling(id))
            && !address_taken(body, id)
            && super::loaded_byte_repairs::declarators(body, id).len() == 1
    };
    let complex = super::loaded_byte_repairs::complex_declarator;
    let private = |id: &[char]| available.contains_key(id) && private_binding(id) && !complex(body, id);
    let coordinate = re_m(&format!(
        r"^[ \t]*{IDENT}->s = (?:\(s16\)[ \t]*({IDENT})|({IDENT})\(({IDENT})\));\r?$"
    ));
    let mut uses = BTreeMap::<Text, BTreeSet<Scope>>::new();
    let mut value_arguments = BTreeMap::<Text, Vec<Span>>::new();
    for hit in finditer(&coordinate, clean, start, end) {
        let argument = hit[2].is_none();
        let field = if argument { 3 } else { 1 };
        let (lo, hi) = span(&hit, field);
        let name = group(clean, &hit, field).to_vec();
        if argument {
            if macro_mentions(&spelling(group(clean, &hit, 2))) {
                continue;
            }
            value_arguments.entry(name.clone()).or_default().push((lo, hi));
        }
        if let Some(arm) = arm_at(&arms, lo) {
            uses.entry(name).or_default().insert(arm);
        }
    }
    let ordinary_coordinate = |name: &[char]| {
        if let Some(arguments) = value_arguments.get(name) {
            // An argument in the right-hand side of a store cannot declare
            // a shadowing local. Keep the declarator check for other uses.
            let mut cleaned = body.to_vec();
            for &(lo, hi) in arguments {
                cleaned[lo - start - 1..hi - start - 1].fill(' ');
            }
            !complex(&cleaned, name)
        } else {
            !complex(body, name)
        }
    };
    let arch = cs("mips");
    let compatible_green_types = !body.contains(&'#')
        && re_m(r"^[ \t]*#[ \t]*(?:(?:define|undef)[ \t]+s16\b|include\b)")
            .search(&context, 0).is_none()
        && [("s16", (16, true)), ("u16", (16, false)), ("u32", (32, false))]
            .into_iter()
            .all(|(ty, layout)| {
                super::integer_abi::scalar(&cs(ty), &context, Some(&arch), &[]) == Some(layout)
            })
        && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bs16\s*;")
            .search(&context, 0).is_none();
    let mut coordinates = Vec::new();
    if compatible_green_types {
        let signed = re_m(&format!(r"^[ \t]*s16 ({IDENT});\r?$"));
        for hit in finditer(&signed, clean, start, end) {
            let at = span(&hit, 1).0;
            let name = group(clean, &hit, 1);
            if let Some(arms) = uses.get(name) {
                if arms.len() >= 2 && private_binding(name) && ordinary_coordinate(name)
                    && enclosing_block(clean, at as isize, start as isize) == Some(start as isize)
                {
                    coordinates.push((name.to_vec(), at, arms.len()));
                }
            }
        }
        coordinates.sort_by_key(|(_, _, count)| std::cmp::Reverse(*count));
    }
    let mut coordinate_proposals = BTreeMap::<Scope, Vec<_>>::new();
    let red_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let mut exchanges = Vec::new();
    let allow_exchange = !body.contains(&'#');
    let payload_call = re_m(&format!(
        r"^[ \t]*({id})\(&{id}->{id},[ \t]+&{id}->{id},[ \t]+(?:{id}(?:\.{id})?,[ \t]+)*({id})\);\r?$",
        id = IDENT,
    ));
    let mut exchange_arguments = BTreeMap::<Text, Vec<Span>>::new();
    if allow_exchange {
        for hit in finditer(&payload_call, clean, start, end) {
            if !macro_mentions(&spelling(group(clean, &hit, 1))) {
                exchange_arguments.entry(group(clean, &hit, 2).to_vec())
                    .or_default().push(span(&hit, 2));
            }
        }
    }
    let exchange_private = |name: &[char]| {
        if private(name) {
            return true;
        }
        if !available.contains_key(name) || !private_binding(name) {
            return false;
        }
        let Some(arguments) = exchange_arguments.get(name) else { return false };
        // The addressed output members make this a call expression. Ignore
        // its plain value operand when looking for a shadowing declarator.
        let mut cleaned = body.to_vec();
        for &(lo, hi) in arguments {
            cleaned[lo - start - 1..hi - start - 1].fill(' ');
        }
        !complex(&cleaned, name)
    };
    let mut children = Vec::new();
    let mut alternate_greens = Vec::new();
    for decoded in &decodes {
        let role = spelling(&decoded.role);
        let ordinary = private(&decoded.role);
        let exchange = allow_exchange && !decoded.red && exchange_private(&decoded.role);
        if !ordinary && !exchange {
            continue;
        }
        let reads = re(&format!(r"\b{role}\b"));
        let mentions = finditer(&reads, clean, decoded.arm.0, decoded.arm.1);
        let [write, read] = mentions.as_slice() else {
            continue;
        };
        let read = span(read, 0);
        if span(write, 0) != decoded.write {
            continue;
        }
        let packing = if decoded.red {
            format!(r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({role}) << 0x10\) >> 8\);\r?$")
        } else {
            format!(r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ ({role})\);\r?$")
        };
        if !finditer(&re_m(&packing), clean, decoded.write.1, decoded.arm.1)
            .iter()
            .any(|hit| span(hit, 1) == read)
        {
            continue;
        }
        let Some(region) = initialized_region(clean, decoded.arm, decoded.write.0, read.0) else {
            continue;
        };

        if ordinary && !decoded.red && !coordinates.is_empty() {
            let proposals = coordinate_proposals.entry(decoded.arm).or_default();
            for (peer, at, _) in &coordinates {
                if proposals.len() == 4 {
                    break;
                }
                let Some(lifetime) = private_lifetime(
                    clean, start, end, &arms, decoded.arm, peer, *at, &[],
                ) else { continue };
                let mut regions = lifetime.regions;
                regions.push(region);
                if !jumps_stay_in_arm(
                    clean, start, end, &arms, &lifetime.arms, decoded.arm, &regions,
                ) {
                    continue;
                }
                // The RGB565 green mask and shift produce 0 through 252.
                // A signed halfword carries the same promoted value.
                let (lo, hi) = decoded.write;
                let changes = [(lo, hi, peer.clone()), (read.0, read.1, peer.clone())];
                proposals.push((cs(COORDINATE), edit(source, &changes)));
            }
        }

        let red_writes = if exchange && exchanges.len() < 8 {
            finditer(&red_decode, clean, decoded.write.1, read.0)
        } else {
            Vec::new()
        };
        if !red_writes.is_empty() {
            let green_uses = [decoded.write, read];
            if let Some(green) = private_lifetime(
                clean, start, end, &arms, decoded.arm, &decoded.role, available[&decoded.role],
                &green_uses,
            ) {
                for candidate in red_writes {
                    let red = group(clean, &candidate, 1);
                    if red == decoded.role || !exchange_private(red) {
                        continue;
                    }
                    let red_name = spelling(red);
                    let token = re(&format!(r"\b{red_name}\b"));
                    let refs = finditer(&token, clean, decoded.arm.0, decoded.arm.1);
                    let [write, use_] = refs.as_slice() else { continue };
                    let red_uses = [span(write, 0), span(use_, 0)];
                    let pack = re_m(&format!(
                        r"^[ \t]*s32 {IDENT} = \(\(s32\) \((?:\(u32\)[ \t]*)?({red_name}) << 0x10\) >> 8\);\r?$"
                    ));
                    if red_uses[0] != span(&candidate, 1)
                        || !finditer(&pack, clean, read.1, decoded.arm.1)
                            .iter()
                            .any(|hit| span(hit, 1) == red_uses[1])
                    {
                        continue;
                    }
                    let Some(red_region) = initialized_region(
                        clean, decoded.arm, red_uses[0].0, red_uses[1].0,
                    ) else { continue };
                    let Some(peer) = private_lifetime(
                        clean, start, end, &arms, decoded.arm, red, available[red], &red_uses,
                    ) else { continue };
                    let mut regions = green.regions.clone();
                    regions.extend(peer.regions);
                    regions.extend([region, red_region]);
                    let used = green.arms.union(&peer.arms).copied().collect();
                    if !jumps_stay_in_arm(clean, start, end, &arms, &used, decoded.arm, &regions) {
                        continue;
                    }
                    let changes: Vec<_> = green_uses.into_iter().map(|(lo, hi)| (lo, hi, red.to_vec()))
                        .chain(red_uses.into_iter().map(|(lo, hi)| (lo, hi, decoded.role.clone())))
                        .collect();
                    exchanges.push((cs(EXCHANGE), edit(source, &changes)));
                    if exchanges.len() == 8 {
                        break;
                    }
                }
            }
        }

        if !ordinary {
            continue;
        }
        let source_arms: BTreeSet<_> = decodes
            .iter()
            .filter(|other| other.role == decoded.role && other.arm.2 == decoded.arm.2)
            .map(|other| other.arm)
            .collect();
        let mut seen = BTreeSet::new();
        for peer in &decodes {
            if peer.red != decoded.red
                || peer.arm == decoded.arm
                || peer.arm.2 != decoded.arm.2
                || peer.role == decoded.role
                || !seen.insert(&peer.role)
                || !private(&peer.role)
            {
                continue;
            }
            let Some(lifetime) = private_lifetime(clean, start, end, &arms, decoded.arm, &peer.role, available[&peer.role], &[])
            else {
                continue;
            };
            // Keep the main proposals that consolidate lifetimes. A
            // green carrier already shared by several other arms can also
            // be worth trying when the usual carrier remains more common.
            let proposals = if lifetime.arms.len() > source_arms.len() {
                if children.len() >= 24 {
                    continue;
                }
                &mut children
            } else if !decoded.red
                && (2..source_arms.len()).contains(&lifetime.arms.len())
                && alternate_greens.len() < 8
            {
                &mut alternate_greens
            } else {
                continue;
            };
            let mut regions = lifetime.regions;
            regions.push(region);
            if !jumps_stay_in_arm(clean, start, end, &arms, &lifetime.arms, decoded.arm, &regions) {
                continue;
            }
            let (lo, hi) = decoded.write;
            let edits = [(lo, hi, peer.role.clone()), (read.0, read.1, peer.role.clone())];
            proposals.push((cs(FAMILY), edit(source, &edits)));
            if children.len() == 24 && alternate_greens.len() == 8 {
                break;
            }
        }
    }
    children.extend(reuse_native_triangle_red(
        source, clean, start, end, &arms, &available, &private, &context,
    ));
    children.extend(alternate_greens);
    children.extend(exchanges);
    children.extend(coordinate_proposals.into_values().flatten().take(24));
    let overlay_texture = contains(source, " & 0x7E0") && contains(source, ", u8 *, 6) * 0x10;");
    if blue_texture || scoped_blue || fog_red_texture || split_texture || overlay_texture
        || (contains(source, "struct { u16 ") && low_texture)
        || (contains(source, " & 0x7E0")
            && (high_texture || low_texture || blue || contains(source, " & 0xF800")))
    {
        children.extend(exchange_bounded_carriers(source, &function, &arms, &context));
    }
    if contains(body, " >= 0x100) {") && contains(body, " & 0xF800") {
        children.extend(reuse_idle_quad_red(source, &function, &arms, &context, &available));
    }
    if contains(body, " << 0x10) >> 8)") && contains(body, ", u8 *, 6) * 0x10;") {
        children.extend(cycle_native_blue_green(source, &function, &arms, &context));
    }
    if contains(body, " / 4) + 0xC0") {
        children.extend(reuse_idle_fog_red(source, &function, &arms, &context, &available));
    }
    if compatible_green_types {
        children.extend(reuse_native_tail_green(source, &function, &context, &arms, &decodes, &available));
        children.extend(reuse_base_shade_in_overlay(source, &function, &context, &arms, OverlayCarrier::Green));
        children.extend(reuse_base_shade_in_overlay(source, &function, &context, &arms, OverlayCarrier::Red));
        children.extend(reuse_base_shade_in_overlay(source, &function, &context, &arms, OverlayCarrier::TextureS));
    }
    if compatible_green_types && contains(body, " / 4096;") {
        children.extend(reuse_idle_scaled_green(
            source, &function, &context, &arms, &decodes, &ordinary_coordinate,
        ));
    }
    children.extend(rebind_red_and_texture_s(source, &function, &arms, &context, &available));
    children.extend(cycle_native_triangle_red_green_t(source, &function, &arms, &context, header));
    children
}

// Keep the texture's signed type while giving its former carrier the bounded
// red channel. The texture and red remain live together until vertex output.
fn rebind_red_and_texture_s(
    source: &[char],
    function: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
    available: &BTreeMap<Text, usize>,
) -> Vec<(Text, Text)> {
    type Changes = Vec<(usize, usize, Text)>;
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let arch = cs("mips");
    let scalar = |name: &str| super::integer_abi::scalar(&cs(name), context, Some(&arch), &[]);
    if scalar("s16") != Some((16, true)) || scalar("u16") != Some((16, false))
        || scalar("u32") != Some((32, false))
        || re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s16|u16|u32)\b").search(context, 0).is_some()
    {
        return vec![];
    }
    let definition = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let staged = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(u32\) \({id} & 0xF800\) >> 8;\r?\n",
        r"[ \t]*({id}) = \(u16\) (\1);\r?$"
    ), id = IDENT));
    let signed = re_m(&format!(r"^[ \t]*s16 ({IDENT});\r?$"));
    let packing = re_m(&format!(
        r"^[ \t]*{IDENT}->rg = \(s16\) [^;\r\n]*\(\(s32\) \(({IDENT}) << 0x10\) >> 8\)[^;\r\n]*;\r?$"
    ));
    let texture_def = re_m(&format!(
        r"^[ \t]*({IDENT}) = (?:\({IDENT} >> 8\)|{IDENT}\([^;\r\n]+, u8 \*, [0-9]+\)) \* 0x10;\r?$"
    ));
    let texture_read = re_m(&format!(concat!(
        r"^[ \t]*(?:{id}->s = \(s16\) ({id})|",
        r"({id})\(&({id})->t, &\3->s, {id}, ({id})\));\r?$"
    ), id = IDENT));
    let macro_reference = |name: &str| re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{name}\b"
    )).search(context, 0).is_some();
    let all_texture_writes = finditer(&texture_def, clean, start, end);
    let all_texture_reads = finditer(&texture_read, clean, start, end);
    let signed_decls: BTreeMap<_, _> = finditer(&signed, clean, start, end).iter()
        .filter_map(|hit| {
            let at = span(hit, 1).0;
            (enclosing_block(clean, at as isize, start as isize) == Some(start as isize))
                .then(|| (group(clean, hit, 1).to_vec(), at))
        }).collect();
    let mut changes_by_carrier: BTreeMap<(Text, usize), Vec<Changes>> = BTreeMap::new();
    for pack in finditer(&packing, clean, start, end) {
        let red_pack = span(&pack, 1);
        let red = group(clean, &pack, 1);
        let Some(&red_decl) = available.get(red) else { continue };
        let Some(arm) = arm_at(arms, red_pack.0) else { continue };
        if clean.get(arm.0 + 1) != Some(&'\n') || macro_reference(&spelling(red))
            || address_taken(&clean[start..end], red)
        {
            continue;
        }
        let red_name = spelling(red);
        let red_token = re(&format!(r"\b{red_name}\b"));
        let red_refs: Vec<_> = finditer(&red_token, clean, arm.0, arm.1)
            .iter().map(|hit| span(hit, 0)).collect();
        let mut shapes: Vec<Vec<Span>> = Vec::new();
        for write in finditer(&definition, clean, arm.0, red_pack.0) {
            if group(clean, &write, 1) != red { continue; }
            let fog = re(&format!(r"\(\(\(s16\) {red_name} / 4\) \+ 0xC0\)"));
            let effects = finditer(&fog, clean, span(&write, 0).1, red_pack.0);
            let [effect] = effects.as_slice() else { continue };
            let read = finditer(&red_token, clean, span(effect, 0).0, span(effect, 0).1);
            if let [read] = read.as_slice() {
                shapes.push(vec![span(&write, 1), span(read, 0), red_pack]);
            }
        }
        for write in finditer(&staged, clean, arm.0, red_pack.0) {
            if group(clean, &write, 2) != red { continue; }
            let raw_name = spelling(group(clean, &write, 1));
            let raw_token = re(&format!(r"\b{raw_name}\b"));
            if macro_reference(&raw_name) || address_taken(&clean[start..end], group(clean, &write, 1))
                || finditer(&raw_token, clean, span(&write, 0).0, span(&write, 0).1).len() != 2
            {
                continue;
            }
            let clamp = re_m(&format!(concat!(
                r"^[ \t]*s32 ({id}) = \(s32\) \(\(s16\) ({red}) \* {id}\) / 4096;\r?\n",
                r"[ \t]*if \(\1 >= 0x100\) \{{\r?\n",
                r"[ \t]*({red}) = 0xFF;\r?\n[ \t]*\}} else \{{\r?\n",
                r"[ \t]*({red}) = \(u16\) \1;\r?\n[ \t]*\}}\r?$"
            ), id = IDENT, red = red_name));
            for clamp in finditer(&clamp, clean, span(&write, 0).1, red_pack.0) {
                shapes.push(vec![span(&write, 2), span(&clamp, 2), span(&clamp, 3), span(&clamp, 4), red_pack]);
            }
        }
        if !shapes.contains(&red_refs) { continue; }
        let Some(red_region) = initialized_region(clean, arm, red_refs[0].0, red_pack.0) else { continue };
        let Some(red_life) = private_lifetime(clean, start, end, arms, arm, red, red_decl, &red_refs)
        else { continue };
        for write in &all_texture_writes {
            let texture_write = span(write, 1);
            if !(red_refs[0].0 < texture_write.0 && texture_write.0 < red_pack.0) { continue; }
            let texture = group(clean, write, 1);
            let Some(&texture_decl) = signed_decls.get(texture) else { continue };
            let texture_name = spelling(texture);
            let stem = texture_name.strip_suffix('S').unwrap_or(&texture_name);
            let new_name = format!("{stem}TextureS");
            let new_token = re(&format!(r"\b{new_name}\b"));
            if new_token.search(clean, 0).is_some() || new_token.search(context, 0).is_some()
                || macro_reference(&texture_name) || address_taken(&clean[start..end], texture)
            {
                continue;
            }
            let token = re(&format!(r"\b{texture_name}\b"));
            let refs: Vec<_> = finditer(&token, clean, arm.0, arm.1)
                .iter().map(|hit| span(hit, 0)).collect();
            let [first, second, tail @ ..] = refs.as_slice() else { continue };
            if *first != texture_write || !all_texture_reads.iter().any(|hit| {
                (hit[2].is_some() && span(hit, 1) == *second)
                    || (hit[8].is_some() && span(hit, 4) == *second
                        && !macro_reference(&spelling(group(clean, hit, 2))))
            }) {
                continue;
            }
            let Some(texture_region) = initialized_region(clean, arm, first.0, second.0) else { continue };
            let mut regions = vec![red_region, texture_region];
            if let Some(later) = tail.first() {
                if later.0 <= red_pack.0.max(second.0)
                    || !finditer(&definition, clean, second.1, arm.1).iter().any(|hit| span(hit, 1) == *later)
                {
                    continue;
                }
                let Some(region) = initialized_region(clean, arm, later.0, tail.last().unwrap().0)
                else { continue };
                regions.push(region);
            }
            let Some(texture_life) = private_lifetime(clean, start, end, arms, arm, texture, texture_decl, &refs)
            else { continue };
            let used = red_life.arms.union(&texture_life.arms).copied().collect();
            regions.extend(red_life.regions.iter().chain(&texture_life.regions).copied());
            if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) { continue; }
            let insert = arm.0 + 2;
            let indent: Text = clean[insert..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut changes = vec![(insert, insert, [indent, cs(&format!("s16 {new_name};\n"))].concat())];
            changes.extend(red_refs.iter().map(|&(lo, hi)| {
                let spelling = if (lo, hi) == red_pack {
                    format!("(u32) (u16) {texture_name}")
                } else {
                    texture_name.clone()
                };
                (lo, hi, cs(&spelling))
            }));
            changes.extend([first, second].map(|&(lo, hi)| (lo, hi, cs(&new_name))));
            if changes.iter().all(|(lo, hi, _)| source[*lo..*hi] == clean[*lo..*hi]) {
                let group = changes_by_carrier.entry((texture.to_vec(), arm.2)).or_default();
                if group.len() < 4 && !group.iter().any(|other| other[0].0 == insert) {
                    group.push(changes);
                }
            }
        }
    }
    let mut proposals = Vec::new();
    for group in changes_by_carrier.into_values() {
        for (index, changes) in group.iter().enumerate() {
            proposals.push((cs(REBIND_RED_TEXTURE), edit(source, changes)));
            for peer in &group[..index] {
                proposals.push((cs(REBIND_RED_TEXTURE), edit(source, &[peer.clone(), changes.clone()].concat())));
            }
        }
    }
    proposals.truncate(16);
    proposals
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayCarrier {
    Green,
    Red,
    TextureS,
}

// The projected base draw can finish using a halfword before
// the overlay decodes a new value for the same output.
fn reuse_base_shade_in_overlay(
    source: &[char],
    part: &super::integer_repair_support::View,
    context: &[char],
    arms: &[Scope],
    carrier: OverlayCarrier,
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::macro_argument_mentions;
    use super::narrow_projected_base_shade::{arm_flow, confines_live_range};
    use super::pattern_repairs::rstrip;

    let clean = &part.clean;
    let body = part.body();
    let (start, end) = (part.opening, part.end);
    let texture = carrier == OverlayCarrier::TextureS;
    let red = carrier == OverlayCarrier::Red;
    if texture && (!contains(body, ", u8 *,") || re(r"\btypedef\b").search(body, 0).is_some()) {
        return vec![];
    }
    let declarations = re_m(&format!(r"^[ \t]*(u16|s16) ({IDENT});\r?$"));
    let locals: BTreeMap<_, _> = finditer(&declarations, clean, start, end).iter()
        .filter_map(|decl| {
            let at = span(decl, 2).0;
            (enclosing_block(clean, at as isize, start as isize) == Some(start as isize)
                && matches!(rstrip(&clean[..span(decl, 0).0]).last(), Some(';' | '{' | '}')))
                .then(|| (group(clean, decl, 2).to_vec(), (at, group(clean, decl, 1))))
        })
        .collect();
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = definitions.find_all(context);
    let values_in_store = re_m(&format!(r"^[ \t]*{IDENT}->s = {IDENT}\(({IDENT})\);\r?$"));
    let mut argument_spans: Vec<_> = finditer(&values_in_store, clean, start, end).iter()
        .map(|hit| span(hit, 1)).collect();
    if texture {
        // An explicitly cast store value is also an expression, even
        // when its local operand is parenthesized like a declarator.
        let cast_store = re_m(&format!(
            r"^[ \t]*{IDENT}->{IDENT} = \(s16\) \(({IDENT})\);\r?$"
        ));
        argument_spans.extend(finditer(&cast_store, clean, start, end).iter().map(|hit| span(hit, 1)));
    }
    let private = |role: &[char], word: &Regex, ty: &str| -> Option<usize> {
        let &(at, declared_type) = locals.get(role)?;
        if declared_type != cs(ty) {
            return None;
        }
        if address_taken(body, role)
            || super::loaded_byte_repairs::declarators(body, role) != [at - start - 1]
            || definitions.iter().any(|def| word.search(group(context, def, 0), 0).is_some())
            || macro_argument_mentions(context, body, word)
        {
            return None;
        }
        let mut declarations = body.to_vec();
        for &(lo, hi) in &argument_spans {
            if &clean[lo..hi] == role {
                declarations[lo - start - 1..hi - start - 1].fill(' ');
            }
        }
        (!super::loaded_byte_repairs::complex_declarator(&declarations, role)).then_some(at)
    };
    let (packed_overlay, base_shade, base_output, family) = if red {
        (
            re_m(&format!(
                r"^[ \t]*({id})->rg = \(s16\) \({id} \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?$",
                id = IDENT,
            )),
            re_m(&format!(concat!(
                r"^[ \t]*s32 ({id}) = \(\(s32\) \((?:\(u32\))?({id}) << 0x10\) >> 8\);\r?\n",
                r"[ \t]*({id})->rg = \(s16\) \((?:{id}|\(\(u16\){id}\)) \+ \1\);\r?$",
            ), id = IDENT)),
            3,
            OVERLAY_RED,
        )
    } else if texture {
        (
            re_m(&format!(concat!(
                r"^[ \t]*({id})->rg = \(s16\) \(\(\(u16\){id}\) \+ ",
                r"\(\(s32\) \(({id}) << 0x10\) >> 8\)\);\r?$",
            ), id = IDENT)),
            re_m(&format!(r"^[ \t]*({IDENT})->s = ({IDENT})\(({IDENT})\);\r?$")),
            1,
            IDLE_OVERLAY_RED,
        )
    } else {
        (
            re_m(&format!(concat!(
                r"^[ \t]*({id})->rg = \(s16\) \(\(\(u16\)({id})\) \+ ",
                r"\(\(s32\) \({id} << 0x10\) >> 8\)\);\r?$",
            ), id = IDENT)),
            re_m(&format!(
                r"^[ \t]*({id})->rg = \(s16\) \(\(\(u16\)({id})\) \+ {id}\);\r?$",
                id = IDENT,
            )),
            1,
            OVERLAY_GREEN,
        )
    };
    let normalized = red.then(|| normalize_red_once(clean, start, end)).flatten();
    let lifetime_clean = normalized.as_deref().unwrap_or(clean);
    let overlays = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)\r?$"));
    let overlay_blocks: BTreeSet<_> = if texture {
        finditer(&overlays, clean, start, end).iter().map(|hit| span(hit, 1).0).collect()
    } else {
        BTreeSet::new()
    };
    let ty = if red || texture { "u16" } else { "s16" };
    let mut result = Vec::new();
    for pack in finditer(&packed_overlay, clean, start, end) {
        let packed = span(&pack, 2);
        let shade = group(clean, &pack, 2);
        let shade_name = spelling(shade);
        let shade_word = re(&format!(r"\b{shade_name}\b"));
        let Some(shade_decl) = private(shade, &shade_word, ty) else { continue };
        let Some(arm) = arm_at(arms, packed.0) else { continue };
        let decode = if red {
            re_m(&format!(r"^[ \t]*({shade_name}) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"))
        } else if texture {
            re_m(&format!(r"^[ \t]*({shade_name}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"))
        } else {
            re_m(&format!(r"^[ \t]*({shade_name}) = \(u16\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\);\r?$"))
        };
        let decoded = finditer(&decode, clean, arm.0, packed.0);
        let Some(decoded) = decoded.last() else { continue };
        let write = span(decoded, 1);
        let Some((_, overlay_end)) = initialized_region(clean, arm, write.0, packed.0) else { continue };
        let base_end = if texture {
            let Some(block) = enclosing_block(clean, write.0 as isize, arm.0 as isize) else { continue };
            if !overlay_blocks.contains(&(block as usize)) {
                continue;
            }
            block as usize
        } else {
            write.0
        };
        let shade_refs: Vec<_> = finditer(&shade_word, clean, arm.0, arm.1).iter()
            .map(|hit| span(hit, 0)).collect();
        if shade_refs.iter().filter(|&&(at, _)| at >= write.0).copied().collect::<Vec<_>>()
            != [write, packed]
        {
            continue;
        }
        let Some(shade_lifetime) = private_lifetime(lifetime_clean, start, end, arms, arm, shade, shade_decl, &shade_refs)
        else { continue };
        for base in finditer(&base_shade, clean, arm.0, base_end).iter().rev() {
            let peer = group(clean, base, if texture { 3 } else { 2 });
            if peer == shade || group(clean, base, base_output) != group(clean, &pack, 1) {
                continue;
            }
            let peer_name = spelling(peer);
            let peer_word = re(&format!(r"\b{peer_name}\b"));
            let Some(peer_decl) = private(peer, &peer_word, if texture { "s16" } else { ty }) else { continue };
            let peer_refs: Vec<_> = finditer(&peer_word, clean, arm.0, arm.1).iter()
                .map(|hit| span(hit, 0)).collect();
            if peer_refs.iter().any(|&(at, _)| at >= write.0) {
                continue;
            }
            if texture && !is_finished_base_texture(clean, context, arm, group(clean, base, 2), span(base, 3), &peer_name, &peer_refs) {
                continue;
            }
            let Some(mut peer_lifetime) = private_lifetime(lifetime_clean, start, end, arms, arm, peer, peer_decl, &peer_refs)
            else { continue };
            peer_lifetime.arms.extend(shade_lifetime.arms.iter());
            peer_lifetime.regions.extend(shade_lifetime.regions.iter());
            peer_lifetime.regions.push((write.0, overlay_end));
            if !jumps_stay_in_arm(clean, start, end, arms, &peer_lifetime.arms, arm, &peer_lifetime.regions) {
                continue;
            }
            let arm_text = &clean[arm.0..arm.1];
            let Some((flow, offset)) = arm_flow(arm_text, peer) else { continue };
            if !confines_live_range(&flow, peer, offset + write.0 - arm.0, offset + overlay_end - arm.0) {
                continue;
            }
            let Some((flow, offset)) = arm_flow(arm_text, shade) else { continue };
            if !confines_live_range(&flow, shade, offset + write.0 - arm.0, offset + overlay_end - arm.0) {
                continue;
            }
            let packed_peer = if texture { cs(&format!("(u32) (u16) {peer_name}")) } else { peer.to_vec() };
            result.push((cs(family), edit(source, &[
                (write.0, write.1, peer.to_vec()), (packed.0, packed.1, packed_peer),
            ])));
            if result.len() == 8 {
                return result;
            }
        }
    }
    result
}

// The base draw has to consume the signed coordinate before it can hold
// a masked red value. Its pack explicitly converts back to unsigned.
fn is_finished_base_texture(
    clean: &[char],
    context: &[char],
    arm: Scope,
    helper: &[char],
    output: Span,
    peer: &str,
    references: &[Span],
) -> bool {
    let [capture, read] = references else { return false };
    if *read != output {
        return false;
    }
    let helper = spelling(helper);
    let normalization = re_m(&format!(concat!(
        r"^[ \t]*static[ \t]+__inline__[ \t]+s16[ \t]+{helper}\(s32 ({id})\) \{{\r?\n",
        r"[ \t]*return \(s16\)\(u16\)\1;\r?\n[ \t]*\}}[ \t]*\r?$",
    ), helper = helper, id = IDENT));
    let shadow = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{helper}\b"));
    if finditer(&normalization, context, 0, context.len()).len() != 1
        || shadow.search(context, 0).is_some()
    {
        return false;
    }
    let coordinate = re_m(&format!(
        r"^[ \t]*({peer}) = {id}\({id}, u8 \*, [0-9]+\) \* 0x10;\r?$",
        id = IDENT,
    ));
    finditer(&coordinate, clean, arm.0, output.0)
        .iter()
        .any(|hit| span(hit, 1) == *capture)
}

// A verified inline tail accepts green by value. An idle unsigned
// halfword already used for green in a sibling arm can hold that input.
fn reuse_native_tail_green(
    source: &[char],
    part: &super::integer_repair_support::View,
    context: &[char],
    arms: &[Scope],
    decodes: &[Decode],
    available: &BTreeMap<Text, usize>,
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::macro_argument_mentions;
    let signature = re_m(&format!(
        concat!(
            r"^[ \t]*static[ \t]+(?:inline|__inline__)[ \t]+void[ \t]+({id})\({id}\s*\*\s*{id},\s*",
            r"s16\s+{id},\s*s16\s+{id},\s*u16\s+{id},\s*u16\s+{id},\s*",
            r"u16\s+{id},\s*u8\s+{id},\s*s16\s+{id}\)\s*\{{"
        ),
        id = IDENT,
    ));
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = definitions.find_all(context);
    let macro_safe = |word: &crate::pyre::Regex| {
        !definitions.iter().any(|def| word.search(group(context, def, 0), 0).is_some())
            && !macro_argument_mentions(context, part.body(), word)
    };
    let independent = |name: &[char], word: &crate::pyre::Regex| {
        !address_taken(part.body(), name)
            && super::loaded_byte_repairs::declarators(part.body(), name).len() == 1
            && macro_safe(word)
    };
    let clean = &part.clean;
    let (start, end) = (part.opening, part.end);
    let mut children = Vec::new();
    for helper in signature.find_all(context) {
        let name = spelling(group(context, &helper, 1));
        if !macro_safe(&re(&format!(r"\b{name}\b"))) {
            continue;
        }
        let tail = re_m(&format!(
            r"^[ \t]*{name}\(({id}), {id}, {id}, {id}, ({id}), {id}, {id}(?:\.{id})?, \(s16\) {id}\);\r?\n[ \t]*\1\+\+;",
            id = IDENT,
        ));
        for hit in finditer(&tail, clean, start, end) {
            let (lo, hi) = span(&hit, 0);
            let read = span(&hit, 2);
            let role = group(clean, &hit, 2);
            let Some(arm) = arm_at(arms, lo) else { continue };
            let Some(&decl) = available.get(role) else { continue };
            let Some(decode) = decodes.iter().find(|decode| {
                !decode.red && decode.role == role && decode.arm == arm && decode.write.1 < read.0
            }) else { continue };
            let word = re(&format!(r"\b{}\b", spelling(role)));
            let mentions: Vec<_> = finditer(&word, clean, arm.0, arm.1).iter()
                .map(|hit| span(hit, 0)).collect();
            if source[lo..hi] != clean[lo..hi] || mentions != [decode.write, read]
                || !independent(role, &word)
            {
                continue;
            }
            let Some(region) = initialized_region(clean, arm, decode.write.0, read.0) else { continue };
            let Some(old) = private_lifetime(
                clean, start, end, arms, arm, role, decl, &[decode.write, read],
            ) else { continue };
            let peers: BTreeSet<_> = decodes.iter().filter(|peer| !peer.red && peer.arm != arm)
                .map(|peer| peer.role.as_slice()).collect();
            for peer in peers {
                let Some(&peer_decl) = available.get(peer) else { continue };
                let word = re(&format!(r"\b{}\b", spelling(peer)));
                if word.search(&clean[arm.0..arm.1], 0).is_some() || !independent(peer, &word) {
                    continue;
                }
                let Some(idle) = private_lifetime(clean, start, end, arms, arm, peer, peer_decl, &[])
                    else { continue };
                let relevant = old.arms.union(&idle.arms).copied().collect();
                let regions = [&[region], old.regions.as_slice(), idle.regions.as_slice()].concat();
                if !jumps_stay_in_arm(clean, start, end, arms, &relevant, arm, &regions) {
                    continue;
                }
                let (from, to) = decode.write;
                let edits = [(from, to, peer.to_vec()), (read.0, read.1, peer.to_vec())];
                children.push((cs(TAIL_GREEN), edit(source, &edits)));
                if children.len() == 8 {
                    return children;
                }
            }
        }
    }
    children
}

// Use a signed halfword already used by another arm for green. Keep
// each original cast at its use, including the unsigned pack operand.
fn reuse_idle_scaled_green(
    source: &[char],
    part: &super::integer_repair_support::View,
    context: &[char],
    arms: &[Scope],
    decodes: &[Decode],
    ordinary_coordinate: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::macro_argument_mentions;
    use super::loaded_byte_repairs::declarators;
    let clean = &part.clean;
    let body = part.body();
    let (start, end) = (part.opening, part.end);
    let definitions = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*")
        .find_all(context);
    let control = re(r"\b(?:goto|break|continue|return|case|setjmp|longjmp)\b");
    if definitions.iter().any(|def| control.search(group(context, def, 0), 0).is_some()) {
        return vec![];
    }
    let private_signed = |value: &[char], word: &Regex| {
        let name = spelling(value);
        let declaration = re_m(&format!(r"^[ \t]*s16 ({name});\r?$"));
        let declarations = finditer(&declaration, clean, start, end);
        let [binding] = declarations.as_slice() else { return None };
        let at = span(binding, 1).0;
        (enclosing_block(clean, at as isize, start as isize) == Some(start as isize)
            && !address_taken(body, value)
            && re(&format!(r"(?&)\s*\(+\s*{name}\b")).search(body, 0).is_none()
            && declarators(body, value) == [at - start - 1]
            && ordinary_coordinate(value)
            && !definitions.iter().any(|def| word.search(group(context, def, 0), 0).is_some())
            && !macro_argument_mentions(context, body, word))
            .then_some(at)
    };
    let mut proposals = Vec::new();
    for decode in decodes.iter().filter(|decode| !decode.red) {
        let shade = &decode.role;
        let arm = decode.arm;
        let name = spelling(shade);
        let word = re(&format!(r"\b{name}\b"));
        let scaled = re_m(&format!(
            concat!(
                r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({name}) \* {id}\) / 4096;\r?\n",
                r"[ \t]*({name}) = \(u16\) \1;\r?\n",
                r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n",
                r"[ \t]*({name}) = 0xFF;\r?\n[ \t]*\}}"
            ),
            id = IDENT,
            name = name,
        ));
        let packed = re_m(&format!(
            r"^[ \t]*{IDENT}->rg = \(s16\) \(\(\(u16\)({name})\) \+ {IDENT}\);\r?$"
        ));
        let scale_hits = finditer(&scaled, clean, decode.write.1, arm.1);
        let [scale] = scale_hits.as_slice() else { continue };
        let pack_hits = finditer(&packed, clean, span(scale, 0).1, arm.1);
        let [pack] = pack_hits.as_slice() else { continue };
        let refs = [decode.write, span(scale, 2), span(scale, 3), span(scale, 4), span(pack, 1)];
        if !finditer(&word, clean, arm.0, arm.1)
            .iter().map(|hit| span(hit, 0)).eq(refs)
        {
            continue;
        }
        let Some(decl) = private_signed(shade, &word) else { continue };
        let Some(region) = initialized_region(clean, arm, refs[0].0, refs[4].0) else { continue };
        let Some(old) = private_lifetime(clean, start, end, arms, arm, shade, decl, &refs)
        else { continue };
        let peers: BTreeSet<_> = decodes.iter()
            .filter(|peer| !peer.red && peer.arm != arm && peer.arm.2 == arm.2)
            .map(|peer| peer.role.as_slice()).collect();
        for peer in peers {
            let peer_word = re(&format!(r"\b{}\b", spelling(peer)));
            if peer_word.search(&clean[arm.0..arm.1], 0).is_some() {
                continue;
            }
            let Some(peer_decl) = private_signed(peer, &peer_word) else { continue };
            let Some(idle) = private_lifetime(clean, start, end, arms, arm, peer, peer_decl, &[])
            else { continue };
            let relevant = old.arms.union(&idle.arms).copied().collect();
            let regions = [&[region], old.regions.as_slice(), idle.regions.as_slice()].concat();
            if !jumps_stay_in_arm(clean, start, end, arms, &relevant, arm, &regions) {
                continue;
            }
            let cast = cs(&format!("((s16){})", spelling(peer)));
            let edits = refs.into_iter().enumerate().map(|(i, (lo, hi))| {
                let value = if i == 1 || i == 4 { cast.clone() } else { peer.to_vec() };
                (lo, hi, value)
            }).collect::<Vec<_>>();
            proposals.push((cs(IDLE_SCALED_GREEN), edit(source, &edits)));
            if proposals.len() == 12 {
                return proposals;
            }
        }
    }
    proposals
}

// The blue and green values fit either signed or unsigned halfwords.
// Rename all three simultaneous live values to distinct homes.
fn cycle_native_blue_green(
    source: &[char],
    part: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
) -> Vec<(Text, Text)> {
    use super::integer_abi::scalar;
    use super::integer_repair_support::{locals_for, macro_argument_mentions};
    let clean = &part.clean;
    let (start, end) = (part.opening, part.end);
    if re_m(r"^[ \t]*#|\b(?:asm|__asm|__asm__|longjmp|siglongjmp)\b")
        .search(part.body(), 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+(?:s16|u16|s32|u32)\b")
            .search(context, 0).is_some()
        || [("s16", true), ("u16", false)].into_iter().any(|(name, signed)| {
            scalar(&cs(name), context, Some(&cs("mips")), &[]) != Some((16, signed))
        })
    {
        return vec![];
    }
    let capture = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(({id}) & 0x1F\) \* 8;\r?\n",
        r"[ \t]*{id} = \(u16\) \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
        r"[ \t]*({id}) = \(u16\) \(\(u32\) \(\3 & 0x7E0\) >> 3\);\r?\n",
        r"[ \t]*{id} = [^;{{}}\r\n]+;\r?\n",
        r"[ \t]*({id}) = \(\3 & 0x1F\) \* 8;"
    ), id = IDENT));
    let donor = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 6\) \* 0x10;"
    ));
    let candidates: BTreeSet<_> = finditer(&donor, clean, start, end).iter()
        .map(|hit| group(clean, hit, 1).to_vec()).collect();
    let locals = locals_for(part);
    let declaration = |name: &[char]| locals.iter().find(|d| {
        d.name(part) == name && matches!(d.type_(part), ['s' | 'u', '1', '6'])
            && enclosing_block(clean, d.start as isize, start as isize) == Some(start as isize)
    });
    let macro_decls = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\\r?\n)*");
    let macro_decls = finditer(&macro_decls, context, 0, context.len());
    let safe_word = |name: &[char]| {
        let word = re(&format!(r"\b{}\b", spelling(name)));
        (!macro_decls.iter().any(|m| word.search(group(context, m, 0), 0).is_some())
            && !macro_argument_mentions(context, part.body(), &word))
            .then_some(word)
    };
    let mut children = Vec::new();
    let mut packed_children = Vec::new();
    for hit in finditer(&capture, clean, start, end) {
        let (lo, hi) = span(&hit, 0);
        let Some(arm) = arm_at(arms, lo) else { continue };
        if group(clean, &hit, 2) == group(clean, &hit, 3)
            || source[lo..hi] != clean[lo..hi]
        {
            continue;
        }
        let first_blue = group(clean, &hit, 1);
        let green = group(clean, &hit, 4);
        let second_blue = group(clean, &hit, 5);
        let read_patterns = [
            format!(r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({}) << 0x10\) >> 8\);", spelling(first_blue)),
            format!(r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ ({})\);", spelling(green)),
            format!(r"^[ \t]*{IDENT} = \(u16\) ({});", spelling(second_blue)),
        ];
        let mut old_lives = BTreeSet::new();
        let mut active_regions = Vec::new();
        let mut sites = Vec::new();
        let mut family = BLUE_GREEN_CYCLE;
        for ((role, group_index), read) in [(first_blue, 1), (green, 4), (second_blue, 5)].into_iter().zip(read_patterns) {
            let Some(decl) = declaration(role) else { break };
            let Some(word) = safe_word(role) else { break };
            let refs = finditer(&word, clean, arm.0, arm.1);
            let [write, read_ref] = refs.as_slice() else { break };
            let spans = [span(write, 0), span(read_ref, 0)];
            let reads_role = |pattern: &str| {
                finditer(&re_m(pattern), clean, hi, arm.1)
                    .iter().any(|r| span(r, 1) == spans[1])
            };
            let packed_read = group_index == 5 && reads_role(&format!(
                r"^[ \t]*{IDENT} = \(\(s32\) \(({}) << 0x10\) >> 8\);",
                spelling(second_blue),
            ));
            if spans[0] != span(&hit, group_index) || !(packed_read || reads_role(&read)) {
                break;
            }
            let Some(region) = initialized_region(clean, arm, spans[0].0, spans[1].0) else { break };
            let Some(lifetime) = private_lifetime(
                clean, start, end, arms, arm, role, decl.name_span.0, &spans,
            ) else { break };
            if packed_read {
                family = PACKED_BLUE_GREEN_CYCLE;
            }
            old_lives.extend(lifetime.arms);
            active_regions.extend(lifetime.regions);
            active_regions.push(region);
            sites.push(spans);
        }
        if sites.len() != 3 || first_blue == green || first_blue == second_blue || green == second_blue {
            continue;
        }
        let output = if family == PACKED_BLUE_GREEN_CYCLE {
            &mut packed_children
        } else {
            &mut children
        };
        for texture in &candidates {
            if output.len() == 4 {
                break;
            }
            let Some(decl) = declaration(texture) else { continue };
            let Some(word) = safe_word(texture) else { continue };
            if decl.type_(part) != cs("s16") || !finditer(&word, clean, arm.0, arm.1).is_empty() {
                continue;
            }
            let Some(lifetime) = private_lifetime(
                clean, start, end, arms, arm, texture, decl.name_span.0, &[],
            ) else { continue };
            let used = old_lives.union(&lifetime.arms).copied().collect();
            let regions = [&active_regions[..], &lifetime.regions].concat();
            if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                continue;
            }
            let changes: Vec<_> = sites.iter().zip([green, texture.as_slice(), first_blue])
                .flat_map(|(pair, role)| pair.iter().map(move |&(a, b)| (a, b, role.to_vec())))
                .collect();
            output.push((cs(family), edit(source, &changes)));
        }
    }
    children.extend(packed_children);
    children
}

fn reuse_idle_fog_red(
    source: &[char],
    part: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
    available: &BTreeMap<Text, usize>,
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::{locals_for, macro_argument_mentions};
    let clean = &part.clean;
    let (start, end) = (part.opening, part.end);
    if super::integer_abi::scalar(&cs("u16"), context, Some(&cs("mips")), &[]) != Some((16, false))
        || re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || re_m(r"^[ \t]*#|\btypedef\b|\b(?:asm|__asm|__asm__)\b").search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let captures = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);"
    ));
    let sites = finditer(&captures, clean, start, end);
    let locals = locals_for(part);
    let plain = |role: &[char]| locals.iter().any(|d| {
        d.name(part) == role && d.type_(part) == cs("u16")
            && enclosing_block(clean, d.start as isize, start as isize) == Some(start as isize)
    });
    let safe_word = |role: &[char]| {
        let word = re(&format!(r"\b{}\b", spelling(role)));
        (word.search(context, 0).is_none() && !macro_argument_mentions(context, part.body(), &word))
            .then_some(word)
    };
    let mut result = Vec::new();
    for hit in &sites {
        let write = span(hit, 1);
        let role = group(clean, hit, 1);
        let Some(arm) = arm_at(arms, write.0) else { continue };
        let Some(&decl) = available.get(role).filter(|_| plain(role)) else { continue };
        let Some(word) = safe_word(role) else { continue };
        let refs = finditer(&word, clean, arm.0, arm.1);
        let [first, fog, pack] = refs.as_slice() else { continue };
        let spans = [span(first, 0), span(fog, 0), span(pack, 0)];
        let red = spelling(role);
        let fog = re_m(&format!(
            r"^[ \t]*{IDENT}\.{IDENT} = \(u8\)\(\({IDENT}\.{IDENT} \* \(\(\(s16\) ({red}) / 4\) \+ 0xC0\)\) / 256\);"
        ));
        let pack = re_m(&format!(
            r"^[ \t]*{IDENT}->rg = \(s16\) \(\(\(s32\) \(({red}) << 0x10\) >> 8\) \+ {IDENT}\);"
        ));
        if spans[0] != write
            || !finditer(&fog, clean, write.1, arm.1).iter().any(|r| span(r, 1) == spans[1])
            || !finditer(&pack, clean, spans[1].1, arm.1).iter().any(|r| span(r, 1) == spans[2])
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, write.0, spans[2].0) else { continue };
        let Some(old) = private_lifetime(clean, start, end, arms, arm, role, decl, &spans) else { continue };
        let donors: BTreeSet<_> = sites.iter().filter_map(|peer| {
            let name = group(clean, peer, 1);
            (arm_at(arms, span(peer, 0).0) != Some(arm) && plain(name)).then_some(name.to_vec())
        }).collect();
        for peer in donors {
            let Some(&decl) = available.get(&peer) else { continue };
            let Some(word) = safe_word(&peer) else { continue };
            if !finditer(&word, clean, arm.0, arm.1).is_empty() {
                continue;
            }
            let Some(life) = private_lifetime(clean, start, end, arms, arm, &peer, decl, &[]) else { continue };
            let used = old.arms.union(&life.arms).copied().collect();
            let regions = [&old.regions[..], &life.regions, &[region]].concat();
            if jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                let changes = spans.map(|(a, b)| (a, b, peer.clone()));
                result.push((cs(IDLE_FOG_RED), edit(source, &changes)));
                if result.len() >= 8 {
                    return result;
                }
            }
        }
    }
    result
}

// An unused function-scope halfword can carry a complete, narrower-scope
// shade without changing which draw phase initializes it.
fn reuse_idle_quad_red(
    source: &[char],
    function: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
    available: &BTreeMap<Text, usize>,
) -> Vec<(Text, Text)> {
    let clean = &function.clean;
    let body = function.body();
    let (start, end) = (function.opening, function.end);
    if re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || re_m(r"^[ \t]*#|\btypedef\b").search(body, 0).is_some()
        || super::integer_abi::scalar(&cs("u16"), context, Some(&cs("mips")), &[])
            != Some((16, false))
    {
        return vec![];
    }
    let shade_name = re(r"(?i)shade|color|red");
    let idle: Vec<_> = available.iter().filter(|(role, _)| {
        let word = re(&format!(r"\b{}\b", spelling(role)));
        shade_name.search(role, 0).is_some()
            && word.search(context, 0).is_none()
            && finditer(&word, body, 0, body.len()).len() == 1
    }).take(8).collect();
    if idle.is_empty() {
        return vec![];
    }

    let declared = re_m(&format!(r"^[ \t]*u16 ({IDENT});\r?\n"));
    let mut children = Vec::new();
    for local in finditer(&declared, clean, start, end) {
        let at = span(&local, 1).0;
        let Some(arm) = arm_at(arms, at) else { continue };
        if enclosing_block(clean, at as isize, start as isize) != Some(arm.0 as isize) {
            continue;
        }
        let role = group(clean, &local, 1);
        let role_name = spelling(role);
        let word = re(&format!(r"\b{role_name}\b"));
        let refs = finditer(&word, body, 0, body.len());
        if refs.len() != 8 || word.search(context, 0).is_some()
            || address_taken(body, role)
            || super::integer_repair_support::macro_argument_mentions(context, body, &word)
        {
            continue;
        }
        let refs: Vec<_> = refs.iter().map(|hit| {
            let (lo, hi) = span(hit, 0);
            (lo + start + 1, hi + start + 1)
        }).collect();
        if refs[0].0 != at || refs[7].1 >= arm.1 {
            continue;
        }

        let phase = re_m(&format!(
            concat!(
                r"^[ \t]*s32 (?P<quot>{id}) = \(s32\) \(\(s16\) {role} \* {id}\) / 4096;\r?\n",
                r"[ \t]*if \((?P=quot) >= 0x100\) \{{\r?\n",
                r"[ \t]*{role} = 0xFF;\r?\n[ \t]*\}} else \{{\r?\n",
                r"[ \t]*{role} = \(u16\) (?P=quot);\r?\n[ \t]*\}}",
            ),
            role = role_name,
            id = IDENT,
        ));
        let pack = re_m(&format!(
            r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ \(\(s32\) \({role_name} << 0x10\) >> 8\)\);\r?$"
        ));
        let overlay = re_m(&format!(
            r"^[ \t]*{role_name} = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
        ));
        let seed = re_m(&format!(r"^[ \t]*{role_name} = \(u16\) {IDENT};\r?$"));
        let is_line = |line: &Regex, reference: Span| {
            let (lo, hi) = reference;
            let front = clean[..lo].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let tail = clean[hi..].iter().position(|&c| c == '\n').map_or(clean.len(), |i| hi + i);
            line.search(&clean[front..tail], 0).is_some()
        };
        let phases = finditer(&phase, clean, refs[1].1, refs[5].0);
        if let [phase] = phases.as_slice() {
            let (lo, hi) = span(phase, 0);
            if !refs[2..5].iter().all(|&(a, b)| lo <= a && b <= hi)
                || !is_line(&seed, refs[1]) || !is_line(&pack, refs[5])
                || !is_line(&overlay, refs[6]) || !is_line(&pack, refs[7])
            {
                continue;
            }
        } else {
            continue;
        }
        let (lo, hi) = span(&local, 0);
        if clean[lo..hi] != source[lo..hi] {
            continue;
        }
        for &(peer, _) in idle.iter().filter(|(_, declaration)| **declaration < at)
            .take(8 - children.len())
        {
            let mut changes = vec![(lo, hi, Vec::new())];
            changes.extend(refs[1..].iter().map(|&(a, b)| (a, b, peer.clone())));
            children.push((cs(IDLE_QUAD_RED), edit(source, &changes)));
        }
        if children.len() >= 8 {
            break;
        }
    }
    children
}

// The decoded channels and texture byte start as bounded, nonnegative
// halfwords. Exchanging their two initialized webs leaves every
// promoted operand unchanged, including the high-byte shift.
fn exchange_bounded_carriers(
    source: &[char],
    function: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
) -> Vec<(Text, Text)> {
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let body = function.body();
    let macro_line = re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let macros = macro_line.find_all(context);
    let macro_mentions = |name: &[char]| {
        let word = re(&format!(r"\b{}\b", spelling(name)));
        macros.iter().any(|hit| word.search(group(context, hit, 0), 0).is_some())
    };
    let types = [("s16", (16, true)), ("u16", (16, false)), ("s32", (32, true))];
    let arch = cs("mips");
    if re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || re_m(r"^[ \t]*#|\btypedef\b").search(body, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(context, 0).is_some()
        || types.iter().any(|(ty, layout)| {
            re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+{ty}\b"))
                .search(context, 0).is_some()
                || super::integer_abi::scalar(&cs(ty), context, Some(&arch), &[]) != Some(*layout)
        })
    {
        return vec![];
    }

    let control = re(r"\b(?:goto|return|continue|case|default|setjmp|longjmp|asm|__asm__?)\b");
    let mut macro_arguments = Vec::new();
    for definition in &macros {
        let name = spelling(group(context, definition, 1));
        if control.search(group(context, definition, 0), 0).is_some() {
            if re(&format!(r"\b{name}\b")).search(body, 0).is_some() {
                return vec![];
            }
        }
        let call = re(&format!(r"\b{name}\s*\("));
        for site in finditer(&call, clean, start, end) {
            let opening = span(&site, 0).1 - 1;
            let Some(closing) = close(clean, opening, '(', ')') else { return vec![] };
            macro_arguments.push(&clean[opening + 1..closing]);
        }
    }

    let local = re_m(&format!(r"^[ \t]*(?:s16|u16) ({IDENT});\r?$"));
    let addressed_payload = re_m(&format!(
        r"^[ \t]*({id})\(&{id}->{id},[ \t]+&{id}->{id},[ \t]+((?:{id}(?:\.{id})?,[ \t]+)*{id}(?:\.{id})?)\);\r?$",
        id = IDENT,
    ));
    let cast_payload = re_m(&format!(
        r"^[ \t]*({id})\(&{id}->{id},[ \t]+&{id}->{id},[ \t]+((?:(?:\([su]16\)[ \t]*)?{id}(?:\.{id})?,[ \t]+)*(?:\([su]16\)[ \t]*)?{id}(?:\.{id})?)\);\r?$",
        id = IDENT,
    ));
    let blue_payload = re_m(&format!(
        r"^[ \t]*({id})\(&({id})->ba,[ \t]+&\2->rg,[ \t]+({id})(?:,[ \t]+{id}(?:\.{id})?){{3}}\);\r?$",
        id = IDENT,
    ));
    let blue_arguments: Vec<_> = finditer(&blue_payload, clean, start, end)
        .into_iter()
        .filter(|call| !macro_mentions(group(clean, call, 1)))
        .map(|call| span(&call, 3))
        .collect();
    let vertex_tail = re_m(&format!(
        r"^[ \t]*({id})\({id},[ \t]+({id})(?:,[ \t]+{id}){{5}},[ \t]+\(s16\)[ \t]+{id}\);\r?$",
        id = IDENT,
    ));
    let vertex_green = re_m(&format!(
        r"^[ \t]*({id})\({id}(?:,[ \t]+{id}){{3}},[ \t]+({id})(?:,[ \t]+{id}){{2}},[ \t]+\(s16\)[ \t]+{id}\);\r?$",
        id = IDENT,
    ));
    let green_arguments: Vec<_> = finditer(&vertex_green, clean, start, end)
        .into_iter()
        .filter(|call| !macro_mentions(group(clean, call, 1)))
        .map(|call| span(&call, 2))
        .collect();
    let converted_coordinate = re_m(&format!(
        r"^[ \t]*{id}->s = ({id})\(({id})\);\r?$",
        id = IDENT,
    ));
    let parenthesized_store = re_m(&format!(
        r"^[ \t]*({id})->[stz] = \(s16\)[ \t]+\(({id})\);\r?$",
        id = IDENT,
    ));
    let coordinate_arguments: Vec<_> = [&vertex_tail, &converted_coordinate, &parenthesized_store]
        .into_iter()
        .flat_map(|pattern| finditer(pattern, clean, start, end))
        .filter(|call| !macro_mentions(group(clean, call, 1)))
        .map(|call| span(&call, 2))
        .collect();
    // The earlier S value may be passed by value to the paired texture
    // store helper. Check its full definition before recognizing arguments.
    let texture_helper_definition = re(concat!(
        r"\bstatic\s+__inline__\s+void\s+writeTriangleUv\(s16 \*sOut, s16 \*tOut, s16 s, s16 t\)\s*\{\s*",
        r"\*sOut = s;\s*\*tOut = t;\s*\}",
    ));
    let mut texture_helper_arguments = Vec::new();
    if !["writeTriangleUv", "s16", "sOut", "tOut", "s", "t"].iter()
        .any(|name| macro_mentions(&cs(name)))
        && texture_helper_definition.find_all(&clean[..start]).len() == 1
    {
        let texture_pair_call = re_m(&format!(
            r"^[ \t]*writeTriangleUv\(&({id})->s, &\1->t, ({id}), ({id})\);\r?$",
            id = IDENT,
        ));
        texture_helper_arguments.extend(
            finditer(&texture_pair_call, clean, start, end).iter()
                .filter(|call| (1..=3).all(|slot| !macro_mentions(group(clean, call, slot))))
                .map(|call| span(call, 2))
        );
    }
    let local_decls = finditer(&local, clean, start, end);
    let payload_calls = finditer(&addressed_payload, clean, start, end);
    let cast_payload_calls = finditer(&cast_payload, clean, start, end);
    let declaration_with_payload = |name: &[char], allow_tail_coordinate: bool, allow_cast_payload: bool| {
        let hit = local_decls.iter().find(|hit| group(clean, hit, 1) == name)?;
        let at = span(hit, 1).0;
        if enclosing_block(clean, at as isize, start as isize) != Some(start as isize)
            || macro_mentions(name)
            || address_taken(body, name)
            || super::loaded_byte_repairs::declarators(body, name) != [at - start - 1]
        {
            return None;
        }
        let word = re(&format!(r"\b{}\b", spelling(name)));
        // A macro can take the address of an otherwise plain value argument.
        if macro_arguments.iter().any(|args| word.search(args, 0).is_some()) {
            return None;
        }
        let mut declaration_scan = body.to_vec();
        for call in payload_calls.iter().chain(cast_payload_calls.iter().filter(|_| allow_cast_payload)) {
            if macro_mentions(group(clean, call, 1)) {
                continue;
            }
            // This statement already passes pointers to two output
            // members. Plain value arguments are not local declarations.
            let (lo, hi) = span(call, 2);
            for value in finditer(&word, clean, lo, hi) {
                let (a, b) = span(&value, 0);
                declaration_scan[a - start - 1..b - start - 1].fill(' ');
            }
        }
        if allow_tail_coordinate {
            // Parenthesized or plain value uses can resemble complex declarators.
            for &(lo, hi) in coordinate_arguments.iter().chain(&texture_helper_arguments) {
                if &clean[lo..hi] == name {
                    declaration_scan[lo - start - 1..hi - start - 1].fill(' ');
                }
            }
        }
        (!super::loaded_byte_repairs::complex_declarator(&declaration_scan, name)).then_some(at)
    };

    let declaration = |name: &[char], allow_tail_coordinate: bool| {
        declaration_with_payload(name, allow_tail_coordinate, false)
    };
    let one_member = re_m(&format!(
        r"^[ \t]*struct \{{ u16 ({IDENT}); \}} ({IDENT});\r?$"
    ));
    let record_decls = finditer(&one_member, clean, start, end);
    let record_declaration = |record: &[char], member: &[char]| {
        let hit = record_decls.iter().find(|hit| {
            group(clean, hit, 1) == member && group(clean, hit, 2) == record
        })?;
        let at = span(hit, 2).0;
        let word = re(&format!(r"\b{}\b", spelling(record)));
        let field_prefix = re(&format!(r"^\.{}\b", spelling(member)));
        // A whole-record use, another binding, or a macro can make the
        // field visible outside the selected arm.
        if enclosing_block(clean, at as isize, start as isize) != Some(start as isize)
            || macro_mentions(record)
            || macro_mentions(member)
            || address_taken(body, record)
            || macro_arguments.iter().any(|args| word.search(args, 0).is_some())
            || finditer(&word, clean, start, end).iter().any(|mark| {
                let (lo, hi) = span(mark, 0);
                lo != at && (field_prefix.search(&clean[hi..end], 0).is_none()
                    || matches!(clean[..lo].iter().rev().find(|c| !c.is_whitespace()), Some('.' | '>')))
            })
        {
            return None;
        }
        Some(at)
    };

    let blue_decode = re_m(&format!(r"^[ \t]*({IDENT}) = \({IDENT} & 0x1F\) \* 8;\r?$"));
    let wrapped_blue_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\({IDENT} & 0x1F\) \* 8\);\r?$"
    ));
    let red_decode = re_m(&format!(
        r"^[ \t]*(({IDENT})\.({IDENT})) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let green_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \(({IDENT}) & 0x7E0\) >> 3\);\r?$"
    ));
    let scalar_red_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?$"
    ));
    let fog_red_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u32\) \({IDENT} & 0xF800\) >> 8;\r?$"
    ));
    let texture_t = re_m(&format!(r"^[ \t]*({IDENT}) = \(\({IDENT} & 0xFF\) \* 0x10\);\r?$"));
    let texture_s = re_m(&format!(r"^[ \t]*({IDENT}) = \(({IDENT}) >> 8\) \* 0x10;\r?$"));
    let texture_s_earlier = re_m(&format!(r"^[ \t]*({IDENT}) = \(\(({IDENT}) >> 8\) \* 0x10\);\r?$"));
    let unsigned_word = re_m(&format!(r"^[ \t]*u16 ({IDENT});\r?$"));
    let unsigned_decls = finditer(&unsigned_word, clean, start, end);
    let reads = |role: &[char], arm: Scope, written: Span, pattern: &Regex, value_arguments: &[Span]| {
        let word = re(&format!(r"\b{}\b", spelling(&super::escape(role))));
        let uses = finditer(&word, clean, arm.0, arm.1);
        let [first, last] = uses.as_slice() else { return None };
        let read = span(last, 0);
        (span(first, 0) == written
            && (finditer(pattern, clean, written.1, arm.1)
                .iter().any(|hit| span(hit, 1) == read)
                || value_arguments.contains(&read)))
            .then_some([written, read])
    };
    let packed_high = |name: &[char]| {
        let escaped = spelling(&super::escape(name));
        re_m(&format!(r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({escaped}) << 0x10\) >> 8\);\r?$"))
    };
    let scalar_flow_lifetime = |arm: Scope, role: &[char], declaration, region: Span| {
        use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
        let name = spelling(role);
        let word = re(&format!(r"\b{name}\b"));
        let declaration_pattern = re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
        ));
        let switch_end = close(clean, arm.2, '{', '}')?;
        let ranges = super::paired_case_shade_lifetimes::arms(clean, arm.2, switch_end)?;
        // In a separate arm a capture can be inside its own block while
        // the local stays live for a later draw. Check that lifetime in the
        // arm's control flow rather than requiring it to end at the brace.
        if !independent_arms(function, &ranges, role, declaration, &word, &declaration_pattern) {
            return None;
        }
        let (flow, offset) = arm_flow(&clean[arm.0..arm.1], role)?;
        if !confines_live_range(
            &flow, role, offset + region.0 - arm.0, offset + region.1 - arm.0,
        ) {
            return None;
        }
        let used = finditer(&word, clean, start, end).iter()
            .filter_map(|hit| arm_at(arms, span(hit, 0).0)).collect();
        Some(Lifetime { arms: used, regions: vec![region] })
    };

    enum StoreOrder {
        PrimaryFirst,
        TextureFirst,
        ScalarTextureFirst,
        PackedRedGreen,
        WrappedBlueAfterGreen,
        BlueFirst,
        BluePayload,
        GreenLowTexture,
        EarlierGreenLowTexture,
        EarlierScalarTexture,
        EarlierMemberTexture,
        EarlierHelperTexture,
        EarlierFogRedTexture,
        EarlierWideFogRedTexture,
    }
    use StoreOrder::{
        BlueFirst, BluePayload, EarlierFogRedTexture, EarlierGreenLowTexture, EarlierHelperTexture, EarlierMemberTexture,
        EarlierScalarTexture, EarlierWideFogRedTexture,
        GreenLowTexture, WrappedBlueAfterGreen, PackedRedGreen, PrimaryFirst, ScalarTextureFirst, TextureFirst,
    };

    // Both values are at most 248, so either signedness of the halfword
    // preserves the extraction and the subsequent packed high byte.
    let paired_red_green = format!(
        concat!(
            r"^[ \t]*({id}) = \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
            r"[ \t]*{id} = \(u16\) \(\(u32\) \(\2 & 0x7E0\) >> 3\);\r?\n",
        ),
        id = IDENT,
    );
    let paired_red_blue = re_m(&format!(
        r"{paired_red_green}[ \t]*({IDENT}) = \(s16\)\(\(\2 & 0x1F\) << 3\);\r?$",
    ));
    let multiplied_blue = re_m(&format!(
        r"{paired_red_green}[ \t]*({IDENT}) = \(\(\2 & 0x1F\) \* 8\);\r?$",
    ));
    let mut proposals = Vec::new();
    if super::integer_abi::scalar(&cs("u32"), context, Some(&arch), &[]) == Some((32, false))
        && !re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+u32\b").search(context, 0).is_some()
    {
        // Keep the existing shift-form proposals first under the candidate cap.
        let mut pairs = finditer(&paired_red_blue, clean, start, end);
        pairs.extend(finditer(&multiplied_blue, clean, start, end));
        for decoded in pairs {
            let red = group(clean, &decoded, 1);
            let blue = group(clean, &decoded, 3);
            if red == blue {
                continue;
            }
            let red_write = span(&decoded, 1);
            let blue_write = span(&decoded, 3);
            let Some(arm) = arm_at(arms, red_write.0) else { continue };
            if arm_at(arms, blue_write.0) != Some(arm) {
                continue;
            }
            let Some(red_decl) = declaration(red, false) else { continue };
            let Some(blue_decl) = declaration(blue, false) else { continue };
            let red_name = spelling(red);
            let blue_name = spelling(blue);
            let red_pack = re_m(&format!(
                r"^[ \t]*s32 {IDENT} = \(\(s32\) \(\(u32\)({red_name}) << 0x10\) >> 8\);\r?$",
            ));
            let Some(red_uses) = reads(red, arm, red_write, &red_pack, &[]) else { continue };
            let Some(blue_uses) = reads(blue, arm, blue_write, &packed_high(blue), &[]) else { continue };
            if red_uses[1].0 >= blue_uses[1].0 {
                continue;
            }
            let Some(red_region) = initialized_region(clean, arm, red_write.0, red_uses[1].0)
            else { continue };
            let Some(blue_region) = initialized_region(clean, arm, blue_write.0, blue_uses[1].0)
            else { continue };
            let Some(red_life) = scalar_flow_lifetime(arm, red, red_decl, red_region) else { continue };
            let Some(blue_life) = scalar_flow_lifetime(arm, blue, blue_decl, blue_region) else { continue };
            let used = red_life.arms.union(&blue_life.arms).copied().collect();
            let regions = [red_region, blue_region];
            if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                continue;
            }
            let changes: Vec<_> = red_uses.into_iter().map(|(lo, hi)| (lo, hi, blue.to_vec()))
                .chain(blue_uses.into_iter().map(|(lo, hi)| (lo, hi, red.to_vec())))
                .collect();
            proposals.push((cs(RED_BLUE), edit(source, &changes)));
            if proposals.len() == 8 {
                break;
            }
        }
    }

    // The unsigned remainder and the upper byte of a halfword both
    // bound the scaled texture value to 4080.
    if (contains(source, " %= 256;") || contains(source, " >> 8) * 0x10);"))
        && super::integer_abi::scalar(&cs("u32"), context, Some(&arch), &[]) == Some((32, false))
        && !re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+u32\b|\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\bu32\s*;")
            .search(context, 0).is_some()
    {
        let modulo_texture = re_m(&format!(
            r"^[ \t]*({id}) %= 256;\r?\n[ \t]*({id}) = \1 \* 0x10;\r?$", id = IDENT
        ));
        let unsigned_local = re_m(&format!(r"^[ \t]*u(?:16|32) ({IDENT});\r?$"));
        let words = finditer(&unsigned_local, clean, start, end);
        for (decode, word_field, texture_field, field) in [
            (&modulo_texture, 1, 2, "t"),
            (&texture_s_earlier, 2, 1, "s"),
        ] {
            let first = proposals.len();
            'red: for decoded in finditer(&paired_red_blue, clean, start, end) {
                let red = group(clean, &decoded, 1);
                let red_write = span(&decoded, 1);
                let Some(arm) = arm_at(arms, red_write.0) else { continue };
                let Some(red_decl) = declaration(red, false) else { continue };
                let red_pack = re_m(&format!(
                    r"^[ \t]*s32 {IDENT} = \(\(s32\) \(\(u32\)({}) << 0x10\) >> 8\);\r?$",
                    spelling(red)
                ));
                let Some(red_uses) = reads(red, arm, red_write, &red_pack, &[]) else { continue };
                let Some(red_region) = initialized_region(clean, arm, red_write.0, red_uses[1].0)
                else { continue };
                let Some(red_life) = scalar_flow_lifetime(arm, red, red_decl, red_region) else { continue };
                for coordinate in finditer(decode, clean, red_write.1, red_uses[1].0) {
                    let word = group(clean, &coordinate, word_field);
                    let texture = group(clean, &coordinate, texture_field);
                    let entry = span(&coordinate, 1).0;
                    let texture_write = span(&coordinate, texture_field);
                    let word_token = re(&format!(r"\b{}\b", spelling(word)));
                    if word == texture || texture == red || macro_mentions(word)
                        || address_taken(body, word)
                        || super::loaded_byte_repairs::declarators(body, word).len() != 1
                        || super::loaded_byte_repairs::complex_declarator(body, word)
                        || macro_arguments.iter().any(|args| word_token.search(args, 0).is_some())
                        || !words.iter().any(|hit| {
                            let at = span(hit, 1).0;
                            if group(clean, hit, 1) != word || at >= entry
                                || !matches!(
                                    super::pattern_repairs::rstrip(&clean[..span(hit, 0).0]).last(),
                                    Some(';' | '{' | '}')
                                )
                            {
                                return false;
                            }
                            let Some(block) = enclosing_block(clean, at as isize, start as isize)
                            else { return false };
                            if field == "t" {
                                enclosing_block(clean, entry as isize, start as isize) == Some(block)
                            } else {
                                clean[at - 4..at] == cs("u16 ")
                                    && close(clean, block as usize, '{', '}').is_some_and(|end| entry < end)
                            }
                        })
                    {
                        continue;
                    }
                    let Some(texture_decl) = declaration(texture, false) else { continue };
                    let read_coordinate = re_m(&format!(
                        r"^[ \t]*{IDENT}->{field} = \(s16\)[ \t]*({});\r?$", spelling(texture)
                    ));
                    let Some(texture_uses) = reads(texture, arm, texture_write, &read_coordinate, &[])
                    else { continue };
                    let Some(texture_region) = initialized_region(
                        clean, arm, entry, texture_uses[1].0,
                    ) else { continue };
                    let Some(texture_life) = scalar_flow_lifetime(arm, texture, texture_decl, texture_region)
                    else { continue };
                    let used = red_life.arms.union(&texture_life.arms).copied().collect();
                    if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &[red_region, texture_region]) {
                        continue;
                    }
                    let changes: Vec<_> = red_uses.into_iter().map(|(lo, hi)| (lo, hi, texture.to_vec()))
                        .chain(texture_uses.into_iter().map(|(lo, hi)| (lo, hi, red.to_vec())))
                        .collect();
                    proposals.push((cs(RED_TEXTURE), edit(source, &changes)));
                    if proposals.len() - first == 8 {
                        break 'red;
                    }
                }
            }
        }
    }

    let adjacent_uv_pairs = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\2 & 0xFF\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(\4 & 0xFF\) \* 0x10\);\r?$",
        ),
        id = IDENT,
    ));
    let mut uv_cycles = Vec::new();
    // A red channel and any scaled texture byte fit either halfword type.
    // The four assignments and their consumers move together.
    if super::integer_abi::scalar(&cs("u32"), context, Some(&arch), &[]) == Some((32, false))
        && !re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+u32\b").search(context, 0).is_some()
    {
        let first = proposals.len();
        'uv_cycle: for pair in finditer(&adjacent_uv_pairs, clean, start, end) {
            let first_s = group(clean, &pair, 1);
            let second_s = group(clean, &pair, 3);
            let second_t = group(clean, &pair, 5);
            let first_write = span(&pair, 1);
            let Some(arm) = arm_at(arms, first_write.0) else { continue };
            let first_token = re(&format!(r"\b{}\b", spelling(first_s)));
            let arm_body = &clean[arm.0..arm.1];
            let Some(local) = local_decls.iter().find(|decl| {
                let at = span(decl, 1).0;
                group(clean, decl, 1) == first_s && arm.0 < at && at < first_write.0
            }) else { continue };
            let first_decl = span(local, 1);
            if enclosing_block(clean, first_decl.0 as isize, start as isize) != Some(arm.0 as isize)
                || macro_mentions(first_s)
                || address_taken(arm_body, first_s)
                || super::loaded_byte_repairs::declarators(arm_body, first_s).len() != 1
                || super::loaded_byte_repairs::complex_declarator(arm_body, first_s)
                || macro_arguments.iter().any(|args| first_token.search(args, 0).is_some())
                || ![2, 4].into_iter().all(|n| {
                    let word = group(clean, &pair, n);
                    declaration(word, false).is_some_and(|decl| {
                        unsigned_decls.iter().any(|hit| span(hit, 1).0 == decl)
                    })
                })
            {
                continue;
            }
            let first_sites = finditer(&first_token, clean, arm.0, arm.1);
            let [decl, capture, consume] = first_sites.as_slice() else { continue };
            let first_read = span(consume, 0);
            let first_store = re_m(&format!(
                r"^[ \t]*{IDENT}->s = \(s16\)[ \t]*({});\r?$", spelling(first_s)
            ));
            if span(decl, 0) != first_decl || span(capture, 0) != first_write
                || !finditer(&first_store, clean, first_write.1, arm.1).iter()
                    .any(|hit| span(hit, 1) == first_read)
            {
                continue;
            }
            let Some(first_region) = initialized_region(clean, arm, first_write.0, first_read.0)
            else { continue };
            let second_store = re_m(&format!(
                r"^[ \t]*({IDENT})->s = \(s16\)[ \t]*({});\r?\n[ \t]*\1->t = \(s16\)[ \t]*({});\r?$",
                spelling(second_s), spelling(second_t)
            ));
            let stores = finditer(&second_store, clean, first_read.1, arm.1);
            let [store] = stores.as_slice() else { continue };
            let second_regions = [(second_s, span(&pair, 3), span(store, 2)),
                                  (second_t, span(&pair, 5), span(store, 3))];
            let mut regions = vec![first_region];
            let mut used = BTreeSet::new();
            for (role, write, read) in second_regions {
                let Some(decl) = declaration(role, false) else { continue 'uv_cycle };
                let token = re(&format!(r"\b{}\b", spelling(role)));
                if !finditer(&token, clean, arm.0, arm.1).iter().map(|hit| span(hit, 0)).eq([write, read]) {
                    continue 'uv_cycle;
                }
                let Some(region) = initialized_region(clean, arm, write.0, read.0) else { continue 'uv_cycle };
                let Some(life) = scalar_flow_lifetime(arm, role, decl, region) else { continue 'uv_cycle };
                regions.push(region);
                used.extend(life.arms);
            }
            // The three texture coordinates can also move without touching
            // the decoded red. The fourth coordinate retains its own carrier.
            if uv_cycles.len() < 8
                && BTreeSet::from([first_s, second_s, second_t]).len() == 3
                && jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions)
            {
                let changes: Vec<_> = [
                    ([first_write, first_read], second_t),
                    ([second_regions[0].1, second_regions[0].2], first_s),
                    ([second_regions[1].1, second_regions[1].2], second_s),
                ].into_iter().flat_map(|(sites, peer)| {
                    sites.into_iter().map(move |(lo, hi)| (lo, hi, peer.to_vec()))
                }).collect();
                uv_cycles.push((cs(UV_CYCLE), edit(source, &changes)));
            }
            for decoded in finditer(&paired_red_blue, clean, arm.0, first_write.0) {
                let red = group(clean, &decoded, 1);
                let red_write = span(&decoded, 1);
                if BTreeSet::from([red, first_s, second_s, second_t]).len() != 4 {
                    continue;
                }
                let Some(red_decl) = declaration(red, false) else { continue };
                let red_pack = re_m(&format!(
                    r"^[ \t]*s32 {IDENT} = \(\(s32\) \(\(u32\)({}) << 0x10\) >> 8\);\r?$",
                    spelling(red),
                ));
                let Some(red_uses) = reads(red, arm, red_write, &red_pack, &[]) else { continue };
                if red_uses[1].0 <= second_regions[1].2.0 {
                    continue;
                }
                let Some(red_region) = initialized_region(clean, arm, red_write.0, red_uses[1].0)
                else { continue };
                let Some(red_life) = scalar_flow_lifetime(arm, red, red_decl, red_region) else { continue };
                let used = used.union(&red_life.arms).copied().collect();
                let mut regions = regions.clone();
                regions.push(red_region);
                if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                    continue;
                }
                let changes: Vec<_> = [
                    (red_uses, second_s),
                    ([first_write, first_read], second_t),
                    ([second_regions[0].1, second_regions[0].2], first_s),
                    ([second_regions[1].1, second_regions[1].2], red),
                ].into_iter().flat_map(|(sites, peer)| {
                    sites.into_iter().map(move |(lo, hi)| (lo, hi, peer.to_vec()))
                }).collect();
                proposals.push((cs(RED_UV_CYCLE), edit(source, &changes)));
                if proposals.len() - first == 8 {
                    break 'uv_cycle;
                }
            }
        }
    }

    for (family, decode, peer_decode, order) in [
        (BLUE_TEXTURE, &blue_decode, &texture_t, PrimaryFirst),
        (RED_TEXTURE, &red_decode, &texture_t, PrimaryFirst),
        (GREEN_TEXTURE, &green_decode, &texture_s, PrimaryFirst),
        (GREEN_BLUE, &green_decode, &blue_decode, PrimaryFirst),
        (GREEN_BLUE, &green_decode, &wrapped_blue_decode, WrappedBlueAfterGreen),
        (BLUE_BLUE, &blue_decode, &blue_decode, PrimaryFirst),
        (EXCHANGE, &green_decode, &scalar_red_decode, PrimaryFirst),
        (EXCHANGE, &scalar_red_decode, &green_decode, PackedRedGreen),
        (GREEN_TEXTURE, &green_decode, &texture_s_earlier, TextureFirst),
        (GREEN_TEXTURE, &green_decode, &texture_s_earlier, ScalarTextureFirst),
        (GREEN_BLUE, &blue_decode, &green_decode, BlueFirst),
        (BLUE_TEXTURE, &blue_decode, &texture_s, BluePayload),
        (GREEN_TEXTURE, &green_decode, &texture_t, GreenLowTexture),
        (GREEN_TEXTURE, &green_decode, &texture_t, EarlierGreenLowTexture),
        (GREEN_TEXTURE, &green_decode, &texture_s_earlier, EarlierScalarTexture),
        (GREEN_TEXTURE, &green_decode, &texture_s_earlier, EarlierMemberTexture),
        (GREEN_TEXTURE, &green_decode, &texture_s_earlier, EarlierHelperTexture),
        (RED_TEXTURE, &fog_red_decode, &texture_t, EarlierFogRedTexture),
        (RED_TEXTURE, &scalar_red_decode, &texture_s_earlier, EarlierWideFogRedTexture),
    ] {
        let red_first = matches!(order, PackedRedGreen);
        let wrapped_blue = matches!(order, WrappedBlueAfterGreen);
        let blue_first = matches!(order, BlueFirst);
        let green = !red_first && !blue_first && matches!(family, GREEN_TEXTURE | GREEN_BLUE | EXCHANGE);
        let blue_payload = matches!(order, BluePayload);
        let green_low_texture = matches!(order, GreenLowTexture | EarlierGreenLowTexture);
        let wide_fog_red = matches!(order, EarlierWideFogRedTexture);
        let fog_red = wide_fog_red || matches!(order, EarlierFogRedTexture);
        let helper_texture = matches!(order, EarlierHelperTexture);
        let earlier_texture = fog_red || helper_texture
            || matches!(order, EarlierGreenLowTexture | EarlierScalarTexture | EarlierMemberTexture);
        if helper_texture && texture_helper_arguments.is_empty() {
            continue;
        }
        let scalar_texture = wide_fog_red || matches!(order, ScalarTextureFirst | EarlierScalarTexture);
        let texture_first = !wide_fog_red && (earlier_texture || scalar_texture || matches!(order, TextureFirst));
        let high_texture_byte = wide_fog_red || (family == GREEN_TEXTURE && !green_low_texture) || blue_payload;
        let allow_tail_coordinate = high_texture_byte || green_low_texture || fog_red;
        let first = proposals.len();
        'decodes: for decoded in finditer(decode, clean, start, end) {
            let shade = group(clean, &decoded, 1);
            let shade_write = span(&decoded, 1);
            let Some(arm) = arm_at(arms, shade_write.0) else { continue };
            let shade_decl = if wide_fog_red {
                let name = spelling(shade);
                let word = re(&format!(r"\b{name}\b"));
                let wide = re_m(&format!(r"^[ \t]*s32 ({name});\r?$"));
                let selected = &clean[arm.0..arm.1];
                if macro_mentions(shade) || address_taken(body, shade)
                    || !super::loaded_byte_repairs::declarators(selected, shade).is_empty()
                    || super::loaded_byte_repairs::complex_declarator(selected, shade)
                    || macro_arguments.iter().any(|args| word.search(args, 0).is_some())
                {
                    continue;
                }
                // Other arms may have an equivalent halfword shadow.
                // The control-flow check below limits the changed binding.
                finditer(&wide, clean, start, end).iter().find_map(|hit| {
                    let at = span(hit, 1).0;
                    (enclosing_block(clean, at as isize, start as isize) == Some(start as isize)
                        && matches!(
                            super::pattern_repairs::rstrip(&clean[..span(hit, 0).0]).last(),
                            Some(';' | '{' | '}')
                        )).then_some(at)
                })
            } else if family == RED_TEXTURE && !fog_red {
                record_declaration(group(clean, &decoded, 2), group(clean, &decoded, 3))
            } else {
                declaration(shade, allow_tail_coordinate)
            };
            let Some(shade_decl) = shade_decl else { continue };
            // The separate red/green pass handles the unsigned carrier shape.
            // A signed halfword can also carry either bounded channel.
            if family == EXCHANGE && clean[shade_decl - 4..shade_decl] != cs("s16 ") {
                continue;
            }
            let pack = if wrapped_blue {
                re_m(&format!(
                    r"^[ \t]*{IDENT}->rg = \(s16\) \((?:{IDENT}|\(\(s32\) \({IDENT} << 0x10\) >> 8\)) \+ ({})\);\r?$",
                    spelling(shade)
                ))
            } else if green {
                re_m(&format!(
                    r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ ({})\);\r?$",
                    spelling(shade)
                ))
            } else if fog_red && !wide_fog_red {
                re_m(&format!(
                    r"^[ \t]*s32 {IDENT} = \(\(s32\) \(\(u32\)({}) << 0x10\) >> 8\);\r?$",
                    spelling(shade),
                ))
            } else {
                packed_high(shade)
            };
            let shade_arguments: &[Span] = if blue_payload { &blue_arguments } else { &[] };
            let shade_uses = if fog_red {
                let name = spelling(shade);
                let word = re(&format!(r"\b{name}\b"));
                let alpha = if wide_fog_red {
                    re_m(&format!(
                        r"^[ \t]*({id}\.{id}) = \(u8\)\(\(\1 \* \(\(\(s16\) ({name}) / 4\) \+ 0xC0\)\) / 256\);\r?$",
                        id = IDENT,
                    ))
                } else {
                    re_m(&format!(
                    r"^[ \t]*({IDENT}) = \(u8\)\(\(\(\1 & 0xFF\) \* \(\(\(s16\)({name}) / 4\) \+ 0xC0\)\) / 256\);\r?$"
                    ))
                };
                let uses = finditer(&word, clean, arm.0, arm.1);
                let [write, scaled, high] = uses.as_slice() else { continue };
                let high = span(high, 0);
                let scaled = span(scaled, 0);
                if span(write, 0) != shade_write
                    || !finditer(&alpha, clean, shade_write.1, high.0).iter()
                        .any(|hit| span(hit, 2) == scaled)
                    || !finditer(&pack, clean, scaled.1, arm.1).iter()
                        .any(|hit| span(hit, 1) == high)
                {
                    continue;
                }
                vec![shade_write, high, scaled]
            } else {
                let Some(uses) = reads(shade, arm, shade_write, &pack, shade_arguments) else { continue };
                uses.to_vec()
            };
            if blue_payload && !blue_arguments.contains(&shade_uses[1]) {
                continue;
            }
            let Some(shade_region) = initialized_region(clean, arm, shade_write.0, shade_uses[1].0)
            else { continue };
            let shade_life = if fog_red || wrapped_blue || helper_texture {
                scalar_flow_lifetime(arm, shade, shade_decl, shade_region)
            } else {
                private_lifetime(clean, start, end, arms, arm, shade, shade_decl, &shade_uses)
            };
            let Some(shade_life) = shade_life else { continue };
            let (peer_start, peer_end) = if earlier_texture {
                (arm.0, shade_write.0)
            } else {
                (shade_write.1, shade_uses[1].0)
            };
            for decoded_peer in finditer(peer_decode, clean, peer_start, peer_end) {
                let peer = group(clean, &decoded_peer, 1);
                let peer_write = span(&decoded_peer, 1);
                if peer == shade
                    || (red_first && group(clean, &decoded, 2) != group(clean, &decoded_peer, 2))
                {
                    continue;
                }
                if high_texture_byte {
                    let word = group(clean, &decoded_peer, 2);
                    let Some(word_decl) = declaration(word, false) else { continue };
                    // An unsigned 16-bit input makes the scaled high byte at most 4080.
                    if !unsigned_decls.iter().any(|hit| span(hit, 1).0 == word_decl) {
                        continue;
                    }
                }
                let Some(peer_decl) = declaration(peer, allow_tail_coordinate) else { continue };
                if wide_fog_red && !matches!(
                    super::pattern_repairs::rstrip(&clean[..peer_decl - 4]).last(),
                    Some(';' | '{' | '}')
                ) {
                    continue;
                }
                let read = if red_first || blue_first {
                    re_m(&format!(r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ ({})\);\r?$", spelling(peer)))
                } else if matches!(family, GREEN_BLUE | BLUE_BLUE | EXCHANGE) {
                    packed_high(peer)
                } else if scalar_texture {
                    re_m(&format!(
                        r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){IDENT} \+ 8\) = \(s16\)[ \t]*({});\r?$",
                        spelling(peer),
                    ))
                } else {
                    let field = if high_texture_byte { "s" } else { "t" };
                    re_m(&format!(
                        r"^[ \t]*{IDENT}->{field} = \(s16\)[ \t]*({});\r?$",
                        spelling(peer),
                    ))
                };
                let value_arguments: &[Span] = if blue_first {
                    &green_arguments
                } else if helper_texture {
                    &texture_helper_arguments
                } else if high_texture_byte && !earlier_texture && !scalar_texture {
                    &coordinate_arguments
                } else {
                    &[]
                };
                let Some(peer_uses) = reads(peer, arm, peer_write, &read, value_arguments) else { continue };
                if helper_texture && !texture_helper_arguments.contains(&peer_uses[1]) {
                    continue;
                }
                if (peer_uses[1].0 < shade_uses[1].0) != texture_first {
                    continue;
                }
                if red_first {
                    let packed_pair = re_m(&format!(
                        concat!(
                            r"^[ \t]*s32 ({id}) = \(\(s32\) \(({red}) << 0x10\) >> 8\);\r?\n",
                            r"[ \t]*{id}->rg = \(s16\) \(\1 \+ ({green})\);\r?$"
                        ),
                        id = IDENT,
                        red = spelling(shade),
                        green = spelling(peer),
                    ));
                    if !finditer(&packed_pair, clean, peer_write.1, arm.1).iter().any(|hit| {
                        span(hit, 2) == shade_uses[1] && span(hit, 3) == peer_uses[1]
                    }) {
                        continue;
                    }
                }
                let Some(peer_region) = initialized_region(clean, arm, peer_write.0, peer_uses[1].0)
                else { continue };
                let peer_life = if fog_red || wrapped_blue || helper_texture {
                    scalar_flow_lifetime(arm, peer, peer_decl, peer_region)
                } else {
                    private_lifetime(clean, start, end, arms, arm, peer, peer_decl, &peer_uses)
                };
                let Some(peer_life) = peer_life else { continue };
                let used = shade_life.arms.union(&peer_life.arms).copied().collect();
                let mut regions = shade_life.regions.clone();
                regions.extend(peer_life.regions);
                regions.extend([shade_region, peer_region]);
                if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                    continue;
                }
                let changes: Vec<_> = shade_uses.iter().copied().map(|(lo, hi)| {
                    let replacement = if wide_fog_red && (lo, hi) == shade_uses[1] {
                        cs(&format!("((u16){})", spelling(peer)))
                    } else {
                        peer.to_vec()
                    };
                    (lo, hi, replacement)
                })
                    .chain(peer_uses.into_iter().map(|(lo, hi)| (lo, hi, shade.to_vec())))
                    .collect();
                proposals.push((cs(family), edit(source, &changes)));
                if proposals.len() - first == 8 {
                    break 'decodes;
                }
            }
        }
    }

    // The split source word already feeds adjacent S and T stores. Both
    // destinations convert each assignment to the same unsigned halfword.
    let split_texture = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*\2 %= 256;\r?\n",
            r"[ \t]*(({id})\.({id})) = \2 \* 0x10;\r?$"
        ),
        id = IDENT,
    ));
    let split_start = proposals.len();
    for split in finditer(&split_texture, clean, start, end) {
        let high = group(clean, &split, 1);
        let low = group(clean, &split, 3);
        let high_write = span(&split, 1);
        let low_write = span(&split, 3);
        let Some(arm) = arm_at(arms, high_write.0) else { continue };
        let Some(high_decl) = declaration(high, false) else { continue };
        if !unsigned_decls.iter().any(|hit| span(hit, 1).0 == high_decl) {
            continue;
        }
        let Some(low_decl) = record_declaration(group(clean, &split, 4), group(clean, &split, 5))
        else { continue };
        let high_text = spelling(high);
        let low_text = spelling(&super::escape(low));
        let paired_stores = re_m(&format!(
            concat!(
                r"^[ \t]*({id})->s = \(s16\)[ \t]+({high_text});\r?\n",
                r"[ \t]*\1->t = \(s16\)[ \t]+({low_text});\r?$"
            ),
            id = IDENT,
            high_text = high_text,
            low_text = low_text,
        ));
        let stores = finditer(&paired_stores, clean, low_write.1, arm.1);
        let [stores] = stores.as_slice() else { continue };
        let high_uses = [high_write, span(stores, 2)];
        let low_uses = [low_write, span(stores, 3)];
        let Some(high_region) = initialized_region(clean, arm, high_write.0, high_uses[1].0)
        else { continue };
        let Some(low_region) = initialized_region(clean, arm, low_write.0, low_uses[1].0)
        else { continue };
        let high_token = re(&format!(r"\b{high_text}\b"));
        if !finditer(&high_token, clean, arm.0, arm.1)
            .iter().map(|hit| span(hit, 0)).eq(high_uses)
        {
            continue;
        }
        let Some(high_life) = scalar_flow_lifetime(arm, high, high_decl, high_region)
        else { continue };
        let Some(low_life) = private_lifetime(clean, start, end, arms, arm, low, low_decl, &low_uses)
        else { continue };
        let used = high_life.arms.union(&low_life.arms).copied().collect();
        let mut regions = high_life.regions;
        regions.extend(low_life.regions);
        regions.extend([high_region, low_region]);
        if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
            continue;
        }
        let changes: Vec<_> = high_uses.into_iter().map(|(lo, hi)| (lo, hi, low.to_vec()))
            .chain(low_uses.into_iter().map(|(lo, hi)| (lo, hi, high.to_vec())))
            .collect();
        proposals.push((cs(RED_TEXTURE), edit(source, &changes)));
        if proposals.len() - split_start == 8 {
            break;
        }
    }

    // The two RGB565 channels and the scaled texture byte fit either
    // halfword type. Their consumers still see the same promoted values.
    let cycle_start = proposals.len();
    'cycle: for decoded in finditer(&scalar_red_decode, clean, start, end) {
        let red = group(clean, &decoded, 1);
        let red_write = span(&decoded, 1);
        let Some(arm) = arm_at(arms, red_write.0) else { continue };
        let Some(red_decl) = declaration(red, true) else { continue };
        let Some(red_uses) = reads(red, arm, red_write, &packed_high(red), &[])
        else { continue };
        let Some(red_region) = initialized_region(clean, arm, red_write.0, red_uses[1].0)
        else { continue };
        let Some(red_life) = scalar_flow_lifetime(arm, red, red_decl, red_region)
        else { continue };
        for decoded_green in finditer(&green_decode, clean, red_write.1, red_uses[1].0) {
            let green = group(clean, &decoded_green, 1);
            let green_write = span(&decoded_green, 1);
            let Some(green_decl) = declaration(green, true) else { continue };
            let green_store = re_m(&format!(
                r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ ({})\);\r?$",
                spelling(green),
            ));
            let Some(green_uses) = reads(green, arm, green_write, &green_store, &[])
            else { continue };
            let Some(green_region) = initialized_region(clean, arm, green_write.0, green_uses[1].0)
            else { continue };
            let Some(green_life) = scalar_flow_lifetime(arm, green, green_decl, green_region)
            else { continue };
            for decoded_texture in finditer(&texture_t, clean, green_write.1, red_uses[1].0) {
                let texture = group(clean, &decoded_texture, 1);
                let texture_write = span(&decoded_texture, 1);
                let Some(texture_decl) = declaration(texture, true) else { continue };
                let texture_store = re_m(&format!(
                    r"^[ \t]*{IDENT}->t = \(s16\)[ \t]+({});\r?$",
                    spelling(texture),
                ));
                let Some(texture_uses) = reads(texture, arm, texture_write, &texture_store, &[])
                else { continue };
                if !(red_uses[1].0 < green_uses[1].0 && green_uses[1].0 < texture_uses[1].0) {
                    continue;
                }
                let Some(texture_region) = initialized_region(clean, arm, texture_write.0, texture_uses[1].0)
                else { continue };
                let Some(texture_life) = scalar_flow_lifetime(arm, texture, texture_decl, texture_region)
                else { continue };
                let mut used = red_life.arms.clone();
                used.extend(green_life.arms.iter().chain(&texture_life.arms).copied());
                if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &[red_region, green_region, texture_region]) {
                    continue;
                }
                let changes: Vec<_> = [(red_uses, green), (green_uses, texture), (texture_uses, red)]
                    .into_iter()
                    .flat_map(|(uses, keep)| uses.map(|(lo, hi)| (lo, hi, keep.to_vec())))
                    .collect();
                proposals.push((cs(RED_GREEN_TEXTURE), edit(source, &changes)));
                if proposals.len() - cycle_start == 8 {
                    break 'cycle;
                }
            }
        }
    }

    // Two unsigned packed words supply consecutive S coordinates. Their
    // scaled high bytes fit the signed scalar and unsigned record field.
    let high_texture_pair = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\2 & 0xFF\) \* 0x10\);\r?\n",
            r"[ \t]*(({id})\.({id})) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*\6 %= 256;\r?$"
        ),
        id = IDENT,
    ));
    let high_pair_start = proposals.len();
    if super::integer_abi::scalar(&cs("u32"), context, Some(&arch), &[]) == Some((32, false))
    {
        for pair in finditer(&high_texture_pair, clean, start, end) {
            let first = group(clean, &pair, 1);
            let second = group(clean, &pair, 3);
            let first_raw = group(clean, &pair, 2);
            let second_raw = group(clean, &pair, 6);
            let first_write = span(&pair, 1);
            let second_write = span(&pair, 3);
            let Some(arm) = arm_at(arms, first_write.0) else { continue };
            let Some(first_decl) = declaration(first, true) else { continue };
            let Some(second_decl) = record_declaration(group(clean, &pair, 4), group(clean, &pair, 5))
            else { continue };
            let Some(raw_decl) = declaration(first_raw, false) else { continue };
            if !unsigned_decls.iter().any(|hit| span(hit, 1).0 == raw_decl) {
                continue;
            }
            let a = spelling(first_raw);
            let b = spelling(second_raw);
            let word = re(&format!(r"\b{b}\b"));
            let raw_declaration = re_m(&format!(r"^[ \t]*u32 ({b});\r?$"));
            let declared = finditer(&raw_declaration, clean, start, end);
            let [declared] = declared.as_slice() else { continue };
            let raw_at = span(declared, 1).0;
            if a == b || macro_mentions(second_raw) || address_taken(body, second_raw)
                || super::loaded_byte_repairs::declarators(body, second_raw) != [raw_at - start - 1]
                || macro_arguments.iter().any(|args| word.search(args, 0).is_some())
            {
                continue;
            }
            let captures = re_m(&format!(
                concat!(
                    r"^[ \t]*({a}) = ({id})\[-?[0-9]+\];\r?\n",
                    r"[ \t]*({b}) = \2\[-?[0-9]+\];\r?$"
                ),
                id = IDENT,
                a = a,
                b = b,
            ));
            let inputs = finditer(&captures, clean, arm.0, first_write.0);
            let [inputs] = inputs.as_slice() else { continue };
            let in_scope = |binding: usize, first_use, last_use| {
                enclosing_block(clean, binding as isize, start as isize)
                    .and_then(|opening| close(clean, opening as usize, '{', '}'))
                    .is_some_and(|closing| binding < first_use && last_use < closing)
            };
            if !in_scope(raw_at, span(inputs, 3).0, span(&pair, 0).1) {
                continue;
            }
            let base = group(clean, inputs, 2);
            let base_name = spelling(base);
            let pointer = re_m(&format!(r"^[ \t]*const u16 \*({base_name});\r?$"));
            let bindings = finditer(&pointer, clean, arm.0, span(inputs, 0).0);
            let [binding] = bindings.as_slice() else { continue };
            let binding_at = span(binding, 1).0;
            if macro_mentions(base)
                || !in_scope(binding_at, span(inputs, 2).0, span(inputs, 0).1)
                || super::loaded_byte_repairs::declarators(&clean[arm.0..arm.1], base) != [binding_at - arm.0]
                || !finditer(&re(&format!(r"\b{a}\b")), clean, span(inputs, 0).1, first_write.0).is_empty()
                || word.search(&clean[span(inputs, 0).1..second_write.0], 0).is_some()
            {
                continue;
            }
            let Some(first_input_region) = initialized_region(clean, arm, span(inputs, 1).0, first_write.0)
            else { continue };
            let Some(second_input_region) = initialized_region(clean, arm, span(inputs, 3).0, second_write.0)
            else { continue };
            let first_s = re_m(&format!(
                r"^[ \t]*{IDENT}->s = \(s16\)[ \t]+({});\r?$", spelling(first),
            ));
            let second_s = re_m(&format!(
                r"^[ \t]*{IDENT}->s = \(s16\)[ \t]+({});\r?$",
                spelling(&super::escape(second)),
            ));
            let Some(first_uses) = reads(first, arm, first_write, &first_s, &[]) else { continue };
            let Some(second_uses) = reads(second, arm, second_write, &second_s, &[]) else { continue };
            if first_uses[1].0 >= second_uses[1].0 {
                continue;
            }
            let Some(first_region) = initialized_region(clean, arm, first_write.0, first_uses[1].0)
            else { continue };
            let Some(second_region) = initialized_region(clean, arm, second_write.0, second_uses[1].0)
            else { continue };
            let Some(first_life) = scalar_flow_lifetime(arm, first, first_decl, first_region)
            else { continue };
            let Some(second_life) = private_lifetime(clean, start, end, arms, arm, second, second_decl, &second_uses)
            else { continue };
            let used = first_life.arms.union(&second_life.arms).copied().collect();
            let mut regions = first_life.regions;
            regions.extend(second_life.regions);
            regions.extend([first_input_region, second_input_region, second_region]);
            if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                continue;
            }
            let changes: Vec<_> = first_uses.into_iter().map(|(lo, hi)| (lo, hi, second.to_vec()))
                .chain(second_uses.into_iter().map(|(lo, hi)| (lo, hi, first.to_vec())))
                .collect();
            proposals.push((cs(HIGH_TEXTURE_PAIR), edit(source, &changes)));
            if proposals.len() - high_pair_start == 8 {
                break;
            }
        }
    }
    let scoped_decl = re_m(&format!(r"^[ \t]*(?:s16|u16) ({IDENT});\r?\n"));
    let decode_blue = format!(r"({IDENT}) = \(?\({IDENT} & 0x1F\) \* 8\)?;");
    let donor_decode = re_m(&format!(r"^[ \t]*{decode_blue}\r?$"));
    // A single assignment in a do/while (0) also initializes the
    // carrier on the following path. Remove the wrapper from the
    // lifetime scan while retaining source offsets for jump checks.
    let once = re_m(&format!(
        r"^[ \t]*(do[ \t]*\{{)[ \t]*\r?\n[ \t]*{decode_blue}[ \t]*\r?\n[ \t]*(\}}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;)[ \t]*\r?$"
    ));
    let wrappers = finditer(&once, clean, start, end);
    let normalized = (!wrappers.is_empty()).then(|| {
        let mut view = clean.to_vec();
        for hit in &wrappers {
            for field in [1, 3] {
                let (lo, hi) = span(hit, field);
                view[lo..hi].fill(' ');
            }
        }
        view
    });
    let lifetime_clean = normalized.as_deref().unwrap_or(clean);
    let mut donor_roles = BTreeMap::<Vec<char>, BTreeSet<Scope>>::new();
    for hit in finditer(&donor_decode, clean, start, end) {
        let name = group(clean, &hit, 1).to_vec();
        if let Some(arm) = arm_at(arms, span(&hit, 1).0) {
            donor_roles.entry(name).or_default().insert(arm);
        }
    }
    let donors: Vec<_> = donor_roles.iter().filter_map(|(name, drawn)| {
        let at = declaration(name, false)?;
        (drawn.len() >= 2 && clean[at - 4..at] == cs("s16 ")).then_some((name, at, drawn))
    }).collect();
    let packed_blue = re_m(&format!(concat!(
        r"^[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
        r"[ \t]*{id}->ba = \(s16\) \(\1 \+ [^;\r\n]+\);\r?$",
    ), id = IDENT));
    let plain_halfword = |at: usize| {
        matches!(clean[..at - 4].iter().rev().find(|c| !c.is_whitespace()), Some(';' | '{' | '}'))
    };
    let idle_blue_start = proposals.len();
    for pack in finditer(&packed_blue, clean, start, end) {
        let source_role = group(clean, &pack, 2);
        let Some(source_decl) = declaration_with_payload(source_role, true, true) else { continue };
        if clean[source_decl - 4..source_decl] != cs("u16 ") || !plain_halfword(source_decl) {
            continue;
        }
        let read = span(&pack, 2);
        let Some(arm) = arm_at(arms, read.0) else { continue };
        let token = re(&format!(r"\b{}\b", spelling(source_role)));
        let sites = finditer(&token, clean, arm.0, arm.1);
        let [write, use_] = sites.as_slice() else { continue };
        let write = span(write, 0);
        if span(use_, 0) != read || !finditer(&donor_decode, clean, arm.0, read.0)
            .iter().any(|hit| span(hit, 1) == write)
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, write.0, read.0) else { continue };
        let Some(source_life) = private_lifetime(lifetime_clean, start, end, arms, arm, source_role,
            source_decl, &[write, read]) else { continue };
        for &(donor, at, drawn) in &donors {
            if donor == source_role || drawn.contains(&arm) || !plain_halfword(at) {
                continue;
            }
            let Some(mut life) = private_lifetime(lifetime_clean, start, end, arms, arm, donor, at, &[])
            else { continue };
            life.arms.extend(source_life.arms.iter());
            life.regions.extend(source_life.regions.iter());
            life.regions.push(region);
            if !jumps_stay_in_arm(clean, start, end, arms, &life.arms, arm, &life.regions) {
                continue;
            }
            // A decoded blue value is 0 through 248. Preserve the
            // unsigned halfword at the high-byte shift.
            proposals.push((cs(IDLE_BLUE), edit(source, &[
                (write.0, write.1, donor.to_vec()),
                (read.0, read.1, cs(&format!("((u16){})", spelling(donor)))),
            ])));
            if proposals.len() - idle_blue_start == 8 {
                break;
            }
        }
        if proposals.len() - idle_blue_start == 8 {
            break;
        }
    }

    // A peer can already pack its bounded blue directly from an unsigned
    // halfword. Keep the shift exactly as written when both types agree.
    let shifted_blue = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(s16\)\(\({IDENT} & 0x1F\) << 3\);\r?$",
    ));
    let packed_sites = finditer(&packed_blue, clean, start, end);
    let packed_life = |pack: &[Option<usize>], decoded: &Regex| {
        let read = span(pack, 2);
        let role = &clean[read.0..read.1];
        let at = declaration_with_payload(role, true, true)?;
        if clean[at - 4..at] != cs("u16 ") || !plain_halfword(at) {
            return None;
        }
        let arm = arm_at(arms, read.0)?;
        let token = re(&format!(r"\b{}\b", spelling(role)));
        let refs = finditer(&token, clean, arm.0, arm.1);
        let [write, use_] = refs.as_slice() else { return None };
        let write = span(write, 0);
        if span(use_, 0) != read
            || !finditer(decoded, clean, arm.0, read.0).iter().any(|hit| span(hit, 1) == write)
        {
            return None;
        }
        let region = initialized_region(clean, arm, write.0, read.0)?;
        Some((arm, role, at, [write, read], region))
    };
    let packed_peers: Vec<_> = packed_sites.iter().filter_map(|site| {
        packed_life(site, &shifted_blue)
    }).collect();
    let peer_scan = normalize_red_once(lifetime_clean, start, end);
    let peer_scan = peer_scan.as_deref().unwrap_or(lifetime_clean);
    let peer_start = proposals.len();
    for (arm, role, at, replaced, region) in packed_sites.iter().filter_map(|site| {
        packed_life(site, &donor_decode)
    }) {
        let Some(source_life) = private_lifetime(
            peer_scan, start, end, arms, arm, role, at, &replaced,
        ) else { continue };
        let mut seen = BTreeSet::new();
        for &(peer_arm, donor, donor_at, _, _) in &packed_peers {
            if peer_arm == arm || peer_arm.2 != arm.2 || !seen.insert(donor) {
                continue;
            }
            let Some(mut life) = private_lifetime(
                peer_scan, start, end, arms, arm, donor, donor_at, &[],
            ) else { continue };
            life.arms.extend(&source_life.arms);
            life.regions.extend(&source_life.regions);
            life.regions.push(region);
            if !jumps_stay_in_arm(clean, start, end, arms, &life.arms, arm, &life.regions) {
                continue;
            }
            proposals.push((cs(PACKED_BLUE_PEER), edit(source, &replaced.map(|(lo, hi)| {
                (lo, hi, donor.to_vec())
            }))));
            if proposals.len() - peer_start == 8 {
                break;
            }
        }
        if proposals.len() - peer_start == 8 {
            break;
        }
    }

    let previous_proposals = proposals.len();
    for hit in finditer(&scoped_decl, clean, start, end) {
        let role = group(clean, &hit, 1);
        let before = span(&hit, 1).0;
        let Some(arm) = arm_at(arms, before) else { continue };
        let Some(block) = enclosing_block(clean, before as isize, start as isize).map(|n| n as usize)
        else { continue };
        let Some(block_end) = close(clean, block, '{', '}') else { continue };
        if block <= arm.0 || block_end >= arm.1 || macro_mentions(role)
            || address_taken(&clean[block + 1..block_end], role)
        {
            continue;
        }
        let token = re(&format!(r"\b{}\b", spelling(role)));
        if macro_arguments.iter().any(|args| token.search(args, 0).is_some()) {
            continue;
        }
        let uses = finditer(&token, clean, block + 1, block_end);
        let [original, write, read] = uses.as_slice() else { continue };
        let write = span(write, 0);
        let read = span(read, 0);
        let decoded = re_m(&format!(
            concat!(
                r"^[ \t]*({}) = (?:\(s16\)\(\({id} & 0x1F\) << 3\)",
                r"|\(?\({id} & 0x1F\) \* 8\)?);\r?$"
            ),
            spelling(role),
            id = IDENT,
        ));
        let packed = re_m(&format!(
            concat!(
                r"^[ \t]*s32 ({id}) = \(\(s32\) \(({blue}) << 0x10\) >> 8\);\r?\n",
                r"[ \t]*{id}->ba = \(s16\) \(\1 \+ [^;\r\n]+\);\r?$"
            ),
            id = IDENT,
            blue = spelling(role),
        ));
        if span(original, 0).0 != before
            || !finditer(&decoded, clean, span(&hit, 0).1, block_end).iter().any(|m| span(m, 1) == write)
            || !finditer(&packed, clean, write.1, block_end).iter().any(|m| span(m, 2) == read)
        {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, write.0, read.0) else { continue };
        let (lo, hi) = span(&hit, 0);
        if source[lo..hi] != clean[lo..hi] {
            continue;
        }
        for &(donor, at, drawn) in &donors {
            if donor == role || drawn.contains(&arm) || drawn.iter().any(|other| other.2 != arm.2) {
                continue;
            }
            let Some(mut life) = private_lifetime(lifetime_clean, start, end, arms, arm, donor, at, &[]) else { continue };
            life.regions.push(region);
            if !jumps_stay_in_arm(clean, start, end, arms, &life.arms, arm, &life.regions) {
                continue;
            }
            let changes = [(lo, hi, vec![]), (write.0, write.1, donor.to_vec()), (read.0, read.1, donor.to_vec())];
            proposals.push((cs(REUSE_SCOPED_BLUE), edit(source, &changes)));
            if proposals.len() - previous_proposals == 8 {
                return proposals;
            }
        }
    }
    let byte_field = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*");
    let definitions = finditer(&byte_field, context, 0, context.len());
    if let [definition] = definitions.as_slice() {
        if group(context, definition, 0)
            == cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))")
        {
            let texture = re_m(&format!(
                r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 6\) \* 0x10;\r?$"
            ));
            for hit in finditer(&green_decode, clean, start, end) {
                let green = group(clean, &hit, 1);
                let green_write = span(&hit, 1);
                let Some(arm) = arm_at(arms, green_write.0) else { continue };
                let Some(open) = enclosing_block(clean, green_write.0 as isize, start as isize) else { continue };
                let open = open as usize;
                if open <= arm.0 {
                    continue;
                }
                let Some(stop) = close(clean, open, '{', '}') else { continue };
                let Some(green_decl) = declaration_with_payload(green, true, true) else { continue };
                if clean[green_decl - 4..green_decl] != cs("u16 ") {
                    continue;
                }
                let green_name = spelling(green);
                let write_green = re_m(&format!(
                    r"^[ \t]*{IDENT}->rg = \(s16\) \(({green_name}) \+ \(\(s32\) \({IDENT} << 0x10\) >> 8\)\);\r?$"
                ));
                let [green_store] = &finditer(&write_green, clean, green_write.1, stop)[..] else { continue };
                let green_read = span(green_store, 1);
                let store_end = span(green_store, 0).1;
                for decoded_peer in finditer(&texture, clean, green_write.1, green_read.0) {
                    let peer = group(clean, &decoded_peer, 1);
                    let peer_write = span(&decoded_peer, 1);
                    let Some(peer_decl) = declaration_with_payload(peer, true, true) else { continue };
                    if clean[peer_decl - 4..peer_decl] != cs("s16 ")
                        || enclosing_block(clean, peer_write.0 as isize, start as isize) != Some(open as isize)
                    {
                        continue;
                    }
                    let peer_name = spelling(peer);
                    let write_peer = re_m(&format!(
                        r"^[ \t]*{IDENT}->s = ({IDENT})\(({peer_name})\);\r?$"
                    ));
                    let [peer_store] = &finditer(&write_peer, clean, store_end, stop)[..] else { continue };
                    let peer_read = span(peer_store, 2);
                    let helper = spelling(group(clean, peer_store, 1));
                    let pure = re(&format!(
                        r"\bstatic\s+(?:__inline__|inline)\s+s16\s+{helper}\(s32[ \t]+({IDENT})\)\s*\{{\s*return \(s16\)\(u16\)\1;\s*\}}"
                    ));
                    if macro_mentions(&cs(&helper)) || pure.search(context, 0).is_none() {
                        continue;
                    }
                    let uses = |name: &str| finditer(&re(&format!(r"\b{name}\b")), clean, open, stop)
                        .iter().map(|use_| span(use_, 0)).collect::<Vec<_>>();
                    if uses(&green_name) != [green_write, green_read] || uses(&peer_name) != [peer_write, peer_read] {
                        continue;
                    }
                    let regions = [(green_write.0, stop), (peer_write.0, stop)];
                    let Some(left) = scalar_flow_lifetime(arm, green, green_decl, regions[0]) else { continue };
                    let Some(right) = scalar_flow_lifetime(arm, peer, peer_decl, regions[1]) else { continue };
                    let used = left.arms.union(&right.arms).copied().collect();
                    if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                        continue;
                    }
                    let (a, b) = green_write;
                    let (c, d) = peer_write;
                    let (e, f) = green_read;
                    let (g, h) = peer_read;
                    proposals.push((cs(GREEN_TEXTURE), edit(source, &[
                        (a, b, peer.to_vec()),
                        (c, d, green.to_vec()),
                        (e, f, cs(&format!("((u16){peer_name})"))),
                        (g, h, cs(&format!("((s16){green_name})"))),
                    ])));
                }
            }
        }
    }

    // The earlier S uses the old green local. Move green into a halfword
    // already used for that channel in a sibling arm but idle here.
    let green_store = re_m(&format!(
        r"^[ \t]*({IDENT})->rg = \(s16\) \(\(\(s32\) \({IDENT} << 0x10\) >> 8\) \+ ({IDENT})\);\r?$"
    ));
    let scalar_s_store = re_m(&format!(
        r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({IDENT}) \+ 8\) = \(s16\)[ \t]*({IDENT});\r?$"
    ));
    let greens = finditer(&green_decode, clean, start, end);
    let rewrite_start = proposals.len();
    'rebind: for green_pack in finditer(&green_store, clean, start, end) {
        let green = group(clean, &green_pack, 2);
        let green_use = span(&green_pack, 2);
        let Some(arm) = arm_at(arms, green_use.0) else { continue };
        let Some(green_decl) = declaration(green, true) else { continue };
        let green_defs: Vec<_> = greens.iter().filter(|hit| {
            group(clean, hit, 1) == green && arm.0 < span(hit, 1).0 && span(hit, 1).1 < green_use.0
        }).collect();
        let [green_def] = green_defs.as_slice() else { continue };
        let green_write = span(green_def, 1);
        let green_token = re(&format!(r"\b{}\b", spelling(green)));
        if !finditer(&green_token, clean, arm.0, arm.1).iter()
            .map(|hit| span(hit, 0)).eq([green_write, green_use])
        {
            continue;
        }
        let Some(green_region) = initialized_region(clean, arm, green_write.0, green_use.0)
        else { continue };
        let Some(green_life) = scalar_flow_lifetime(arm, green, green_decl, green_region)
        else { continue };
        let output = group(clean, &green_pack, 1);
        for texture_store in finditer(&scalar_s_store, clean, green_write.1, green_use.0) {
            let texture = group(clean, &texture_store, 2);
            let texture_use = span(&texture_store, 2);
            let cursor = group(clean, &texture_store, 1);
            let interval = (span(&texture_store, 0).1, span(&green_pack, 0).0);
            let cursor_name = spelling(cursor);
            let cursor_write = re(&format!(
                r"(?:\+\+|--)\s*\b{cursor_name}\b|\b{cursor_name}\s*(?:\+\+|--|[-+*/%&|^<>]?=(?:[^=]|$))",
            ));
            if address_taken(&clean[interval.0..interval.1], cursor)
                || !finditer(&cursor_write, clean, interval.0, interval.1).is_empty()
            {
                continue;
            }
            if cursor != output {
                let output_name = spelling(output);
                let alias = re_m(&format!(
                    r"^[ \t]*{IDENT}[ \t]+\*[ \t]*{output_name} = {cursor_name};\r?$",
                ));
                if finditer(&alias, clean, interval.0, interval.1).len() != 1
                    || finditer(&re(&format!(r"\b{output_name}\b")), clean, interval.0, interval.1).len() != 1
                {
                    continue;
                }
            }
            let Some(texture_decl) = declaration(texture, true) else { continue };
            let texture_defs: Vec<_> = finditer(&texture_s_earlier, clean, arm.0, green_write.0)
                .into_iter().filter(|hit| group(clean, hit, 1) == texture).collect();
            let [texture_def] = texture_defs.as_slice() else { continue };
            let Some(raw_decl) = declaration(group(clean, texture_def, 2), false) else { continue };
            if !unsigned_decls.iter().any(|hit| span(hit, 1).0 == raw_decl) {
                continue;
            }
            let texture_write = span(texture_def, 1);
            let texture_token = re(&format!(r"\b{}\b", spelling(texture)));
            if !finditer(&texture_token, clean, arm.0, arm.1).iter()
                .map(|hit| span(hit, 0)).eq([texture_write, texture_use])
            {
                continue;
            }
            let Some(texture_region) = initialized_region(clean, arm, texture_write.0, texture_use.0)
            else { continue };
            let Some(texture_life) = scalar_flow_lifetime(arm, texture, texture_decl, texture_region)
            else { continue };
            let Some(ranges) = close(clean, arm.2, '{', '}')
                .and_then(|stop| super::paired_case_shade_lifetimes::arms(clean, arm.2, stop))
            else { continue };
            let mut checked = BTreeSet::new();
            for other in &greens {
                let idle = group(clean, other, 1);
                let Some(other_arm) = arm_at(arms, span(other, 1).0) else { continue };
                if other_arm == arm || other_arm.2 != arm.2 || !checked.insert(idle) {
                    continue;
                }
                let Some(idle_decl) = declaration(idle, true) else { continue };
                if clean[idle_decl - 4..idle_decl] != cs("s16 ") {
                    continue;
                }
                let idle_name = spelling(idle);
                let token = re(&format!(r"\b{idle_name}\b"));
                let decls = re(&format!(
                    r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{idle_name}\b[ \t]*(?=[,;=)\[])"
                ));
                if token.search(&clean[arm.0..arm.1], 0).is_some()
                    || !super::narrow_projected_base_shade::independent_arms(
                        function, &ranges, idle, idle_decl, &token, &decls,
                    )
                {
                    continue;
                }
                let mut used: BTreeSet<_> = green_life.arms.union(&texture_life.arms).copied().collect();
                used.extend(finditer(&token, clean, start, end).iter()
                    .filter_map(|hit| arm_at(arms, span(hit, 0).0)));
                if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &[green_region, texture_region]) {
                    continue;
                }
                let changes = [green_write, green_use].into_iter()
                    .map(|(lo, hi)| (lo, hi, idle.to_vec()))
                    .chain([texture_write, texture_use].into_iter()
                        .map(|(lo, hi)| (lo, hi, green.to_vec())))
                    .collect::<Vec<_>>();
                if changes.iter().all(|(lo, hi, _)| source[*lo..*hi] == clean[*lo..*hi]) {
                    proposals.push((cs(REBIND_GREEN_TEXTURE), edit(source, &changes)));
                    if proposals.len() - rewrite_start == 8 {
                        break 'rebind;
                    }
                }
            }
        }
    }

    proposals.extend(uv_cycles);
    proposals
}

// A one-statement do/while (0) seeds the carrier for the following
// straight-line path. Keep offsets when dropping only its delimiters.
fn normalize_red_once(clean: &[char], start: usize, end: usize) -> Option<Text> {
    let once = re_m(&format!(concat!(
        r"^[ \t]*(do[ \t]*\{{)[ \t]*\r?\n",
        r"[ \t]*{id} = \(u32\) \({id} & 0xF800\) >> 8;\r?\n",
        r"[ \t]*(\}}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;)[ \t]*\r?$",
    ), id = IDENT));
    let wrappers = finditer(&once, clean, start, end);
    if wrappers.is_empty() {
        return None;
    }
    let mut flat = clean.to_vec();
    for wrapper in wrappers {
        for part in [1, 2] {
            let (lo, hi) = span(&wrapper, part);
            flat[lo..hi].fill(' ');
        }
    }
    Some(flat)
}

fn reuse_native_triangle_red(
    source: &[char],
    clean: &[char],
    start: usize,
    end: usize,
    arms: &[Scope],
    available: &BTreeMap<Text, usize>,
    private: &impl Fn(&[char]) -> bool,
    context: &[char],
) -> Vec<(Text, Text)> {
    if !contains(source, "->fields.indices[0]") {
        return vec![];
    }
    let decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?$"
    ));
    let writes = finditer(&decode, clean, start, end);
    let pack = re_m(&format!(concat!(
        r"^[ \t]*s32 ({id}) = \(\(s32\) \(\(u32\)({id}) << 0x10\) >> 8\);\r?\n",
        r"[ \t]*{id}->rg = \(s16\) \(\1 \+ {id}\);\r?$",
    ), id = IDENT));
    let normalized = normalize_red_once(clean, start, end);
    let lifetime_clean = normalized.as_deref().unwrap_or(clean);
    let mut children = Vec::new();
    for hit in finditer(&pack, clean, start, end) {
        let role = group(clean, &hit, 2);
        let read = span(&hit, 2);
        let Some(arm) = arm_at(arms, read.0) else { continue };
        let Some(&decl) = available.get(role).filter(|_| private(role)) else { continue };
        let token = re(&format!(r"\b{}\b", spelling(role)));
        let sites = finditer(&token, clean, start, end);
        let [declaration, assignment, use_] = sites.as_slice() else { continue };
        let write = span(assignment, 0);
        if span(declaration, 0).0 != decl || span(use_, 0) != read || write.0 < arm.0 {
            continue;
        }
        let Some(decoded) = writes.iter().find(|site| span(site, 1) == write) else { continue };
        let color = spelling(group(clean, decoded, 2));
        let mesh = re_m(&format!(
            r"^[ \t]*{color} = M2C_FIELD\([^;\r\n]*->fields\.indices\[0\][^;\r\n]*, u16 \*, 6\);\r?$"
        ));
        if finditer(&mesh, clean, arm.0, write.0).len() != 1 {
            continue;
        }
        let Some(region) = initialized_region(clean, arm, write.0, read.0) else { continue };
        let mut seen = BTreeSet::new();
        for donor in &writes {
            let donor_at = span(donor, 1).0;
            let Some(other) = arm_at(arms, donor_at) else { continue };
            if other == arm || other.2 != arm.2 {
                continue;
            }
            let peer = group(clean, donor, 1);
            let Some(&peer_decl) = available.get(peer).filter(|_| private(peer)) else { continue };
            let peer_name = spelling(peer);
            let emit = re_m(&format!(
                r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ \(\(s32\) \({peer_name} << 0x10\) >> 8\)\);\r?$"
            ));
            let [output] = &finditer(&emit, clean, donor_at, other.1)[..] else { continue };
            if initialized_region(clean, other, donor_at, span(output, 0).0).is_none()
                || !seen.insert(peer)
            {
                continue;
            }
            let Some(mut life) = private_lifetime(lifetime_clean, start, end, arms, arm, peer, peer_decl, &[])
            else { continue };
            let peer_token = re(&format!(r"\b{peer_name}\b"));
            if super::integer_repair_support::macro_argument_mentions(
                context, &clean[start..end], &peer_token,
            ) {
                continue;
            }
            life.regions.push(region);
            if jumps_stay_in_arm(clean, start, end, arms, &life.arms, arm, &life.regions) {
                children.push((cs(NATIVE_TRIANGLE_RED), edit(source, &[
                    (write.0, write.1, peer.to_vec()),
                    (read.0, read.1, peer.to_vec()),
                ])));
            }
            if children.len() == 8 {
                return children;
            }
        }
    }
    children
}

// A bounded red channel, T coordinate and green channel stay live together.
// Move all three definitions and reads so no live value is overwritten.
fn cycle_native_triangle_red_green_t(
    source: &[char],
    part: &super::integer_repair_support::View,
    arms: &[Scope],
    context: &[char],
    header: &[char],
) -> Vec<(Text, Text)> {
    use super::integer_abi::scalar;
    use super::integer_repair_support::{locals_for, macro_argument_mentions};
    let clean = &part.clean;
    let body = part.body();
    let (start, end) = (part.opening, part.end);
    if !contains(body, " & 0xFF) * 0x10);") || !contains(body, " & 0x7E0) >> 3)")
        || re_m(r"^[ \t]*#|\b(?:asm|__asm|__asm__|longjmp|siglongjmp)\b").search(body, 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*include\b").search(context, 0).is_some()
        || re(r"\btypedef\b[^;{}]*\b(?:volatile|_Atomic)\b[^;{}]*\b[su]16\s*;")
            .search(context, 0).is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true), ("u32", 32, false)]
            .into_iter().any(|(ty, width, signed)| {
                scalar(&cs(ty), context, Some(&cs("mips")), &[]) != Some((width, signed))
            })
    {
        return vec![];
    }
    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&directives, context, 0, context.len());
    let macro_free = |word: &crate::pyre::Regex| {
        !macros.iter().any(|hit| word.search(group(context, hit, 0), 0).is_some())
    };
    let definition = re_m(&format!(concat!(
        r"^[ \t]*static[ \t]+(?:inline|__inline__)[ \t]+void[ \t]+({id})\(",
        r"s16[ \t]+\*[ \t]*({id}),[ \t]*s16[ \t]+\*[ \t]*({id}),[ \t]*",
        r"s16[ \t]+({id}),[ \t]*s16[ \t]+({id})\)[ \t]*\{{\s*",
        r"\*\2\s*=\s*\4;\s*\*\3\s*=\s*\5;\s*\}}"
    ), id = IDENT));
    let helpers = finditer(&definition, context, 0, context.len());
    let [helper] = helpers.as_slice() else { return vec![] };
    let helper_name = group(context, helper, 1);
    let helper_word = re(&format!(r"\b{}\b", spelling(helper_name)));
    let definition_words = group(context, helper, 0);
    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    if finditer(&helper_word, context, 0, context.len()).len() != 1
        || !macro_free(&helper_word)
        || !super::loaded_byte_repairs::declarators(body, helper_name).is_empty()
        || super::loaded_byte_repairs::complex_declarator(body, helper_name)
        || finditer(&macro_name, context, 0, context.len()).iter().any(|hit| {
            let name = spelling(group(context, hit, 1));
            matches!(name.as_str(), "s16" | "u16" | "s32" | "u32")
                || re(&format!(r"\b{name}\b")).search(definition_words, 0).is_some()
        })
    {
        return vec![];
    }
    let helper_name = spelling(helper_name);
    let locals = locals_for(part);
    let local = |name: &[char], signed: bool| {
        let word = re(&format!(r"\b{}\b", spelling(name)));
        let declaration = locals.iter().find(|d| {
            d.name(part) == name
                && (d.type_(part) == cs("s16") || (!signed && d.type_(part) == cs("u16")))
                && enclosing_block(clean, d.start as isize, start as isize) == Some(start as isize)
        })?;
        if !macro_free(&word) || address_taken(body, name)
            || macro_argument_mentions(context, body, &word)
            || super::loaded_byte_repairs::declarators(body, name).len() != 1
        {
            return None;
        }
        Some((word, declaration.name_span.0))
    };
    let channel = |mask: &str, shift: u8| re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & {mask}\) >> {shift}\);\r?$"
    ));
    let red = channel("0xF800", 8);
    let green = channel("0x7E0", 3);
    let t = re_m(&format!(r"^[ \t]*({IDENT}) = \(\({IDENT} & 0xFF\) \* 0x10\);\r?$"));
    let cursors = super::vertex_texture_scalar_stores::texture_cursors(source, clean, header, start, end);
    let mut children = Vec::new();
    for cursor in cursors {
        if !macro_free(&re(&format!(r"\b{cursor}\b"))) {
            continue;
        }
        let red_store = re_m(&format!(concat!(
            r"^[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(\1 \+ {id}\);\r?$"
        ), id = IDENT, cursor = cursor));
        let uv_green_store = re_m(&format!(concat!(
            r"^[ \t]*{helper}\(&{cursor}->s, &{cursor}->t, {id}, ({id})\);\r?\n",
            r"[ \t]*\{{\r?\n[ \t]*s32 ({id}) = \(\(s32\) \(",
            r"(?:\(u32\)\(u16\))?({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{cursor}->rg = \(s16\) \(\2 \+ ({id})\);\r?\n[ \t]*\}}"
        ), helper = helper_name, cursor = cursor, id = IDENT));
        let stores = finditer(&uv_green_store, clean, start, end);
        let life = |arm: Scope, read: Span, write: &crate::pyre::Regex, signed: bool| {
            let name = &clean[read.0..read.1];
            let (token, decl) = local(name, signed)?;
            let refs = finditer(&token, clean, arm.0, arm.1);
            let [def, use_] = refs.as_slice() else { return None };
            let def = span(def, 0);
            if span(use_, 0) != read
                || !finditer(write, clean, arm.0, read.0).iter().any(|hit| span(hit, 1) == def)
            {
                return None;
            }
            let sites = [def, read];
            let mut life = private_lifetime(clean, start, end, arms, arm, name, decl, &sites)?;
            life.regions.push(initialized_region(clean, arm, def.0, read.0)?);
            Some((sites, life))
        };
        for store in &stores {
            let uv = span(store, 1);
            let g = span(store, 4);
            let Some(arm) = arm_at(arms, uv.0) else { continue };
            let Some((uv_sites, uv_life)) = life(arm, uv, &t, true) else { continue };
            let Some((g_sites, g_life)) = life(arm, g, &green, true) else { continue };
            let mut seen = BTreeSet::new();
            for peer in &stores {
                let peer_read = span(peer, 4);
                let Some(peer_arm) = arm_at(arms, peer_read.0) else { continue };
                if peer_arm == arm || peer_arm.2 != arm.2 {
                    continue;
                }
                let donor = &clean[peer_read.0..peer_read.1];
                let Some((donor_word, decl)) = local(donor, true) else { continue };
                if donor_word.search(&clean[arm.0..arm.1], 0).is_some()
                    || !seen.insert(donor)
                    || life(peer_arm, peer_read, &green, true).is_none()
                {
                    continue;
                }
                let Some(donor_life) = private_lifetime(clean, start, end, arms, arm, donor, decl, &[])
                else { continue };
                for pack in finditer(&red_store, clean, g_sites[0].1, uv.0) {
                    let r = span(&pack, 2);
                    let Some((r_sites, r_life)) = life(arm, r, &red, false) else { continue };
                    if !(r_sites[0].0 < uv_sites[0].0 && uv_sites[0].0 < g_sites[0].0)
                        || !distinct_roles(clean, [r, uv, g])
                    {
                        continue;
                    }
                    let lives = [&r_life, &uv_life, &g_life, &donor_life];
                    let used = lives.iter().flat_map(|life| life.arms.iter().copied()).collect();
                    let regions = lives.iter().flat_map(|life| life.regions.iter().copied()).collect::<Vec<_>>();
                    if !jumps_stay_in_arm(clean, start, end, arms, &used, arm, &regions) {
                        continue;
                    }
                    let changes = [r_sites, uv_sites, g_sites].into_iter()
                        .zip([&clean[uv.0..uv.1], &clean[g.0..g.1], donor])
                        .flat_map(|(sites, name)| sites.into_iter().map(move |(a, b)| (a, b, name.to_vec())))
                        .collect::<Vec<_>>();
                    children.push((cs(RED_GREEN_T), edit(source, &changes)));
                    if children.len() == 8 {
                        return children;
                    }
                }
            }
        }
    }
    children
}

fn distinct_roles(clean: &[char], [a, b, c]: [Span; 3]) -> bool {
    let role = |(lo, hi)| &clean[lo..hi];
    role(a) != role(b) && role(a) != role(c) && role(b) != role(c)
}

fn private_lifetime(
    clean: &[char],
    start: usize,
    end: usize,
    arms: &[Scope],
    primary: Scope,
    role: &[char],
    declaration: usize,
    replaced: &[Span],
) -> Option<Lifetime> {
    let name = spelling(&super::escape(role));
    let token = re(&format!(r"\b{name}\b"));
    let write = re_m(&format!(r"^[ \t]*({name}) = ([^=;{{}}\r\n]+);\r?$"));
    let writes: BTreeSet<usize> = finditer(&write, clean, start, end)
        .iter()
        .filter(|hit| token.search(group(clean, hit, 2), 0).is_none())
        .map(|hit| span(hit, 1).0)
        .collect();
    let mut lifetime = Lifetime { arms: BTreeSet::new(), regions: Vec::new() };
    for hit in finditer(&token, clean, start, end) {
        let at = span(&hit, 0).0;
        if at == declaration || replaced.contains(&span(&hit, 0)) {
            continue;
        }
        let arm = arm_at(arms, at)?;
        if arm == primary || arm.2 != primary.2 {
            return None;
        }
        if lifetime.regions.iter().any(|&(lo, hi)| lo <= at && at < hi) {
            continue;
        }
        if !writes.contains(&at) {
            return None;
        }
        lifetime.regions.push(initialized_region(clean, arm, at, at)?);
        lifetime.arms.insert(arm);
    }
    Some(lifetime)
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_rgb565_shade_across_switch_arms.variants" {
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
    fn rebinds_red_in_two_arms_when_texture_moves_to_a_scoped_local() {
        let input = concat!(
            "void f(int kind) {\nu16 red;\ns16 secondS;\nu32 part;\n",
            "switch (kind) {\ncase 0:\n{\n",
            "red = (u16) ((u32) (raw & 0xF800) >> 8);\n",
            "secondS = (word >> 8) * 0x10;\n",
            "alpha = (u8)((alpha * (((s16) red / 4) + 0xC0)) / 256);\n",
            "v->rg = (s16) (((s32) (red << 0x10) >> 8) + green);\n",
            "w->s = (s16) secondS;\n",
            "}\nbreak;\ncase 1:\n{\n",
            "part = (u32) (raw & 0xF800) >> 8;\nred = (u16) part;\n",
            "{\ns32 q = (s32) ((s16) red * scale) / 4096;\n",
            "if (q >= 0x100) {\nred = 0xFF;\n} else {\nred = (u16) q;\n}\n}\n",
            "firstT = FIELD(uv, u8 *, 1) * 0x10;\nsecondS = FIELD(uv, u8 *, 2) * 0x10;\n",
            "store_uv(&v->t, &v->s, t, secondS);\n",
            "v->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "if (overlay) {\nsecondS = (u16) ((u32) (next & 0xF800) >> 8);\n",
            "v->rg = (s16) (((s32) ((u32) (u16) secondS << 0x10) >> 8) + green);\n",
            "}\n}\nbreak;\n}\n}\n",
        );
        let types = "typedef short s16;\ntypedef unsigned short u16;\ntypedef unsigned int u32;";
        let propose = |code: &str, header: &str| {
            variants(&cs(code), &cs("f"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(REBIND_RED_TEXTURE))
                .map(|(_, child)| spelling(&child)).collect::<Vec<_>>()
        };
        let variants = propose(input, types);
        assert_eq!(variants.len(), 3);
        let pair = variants.iter().find(|out| out.matches("s16 secondTextureS;").count() == 2).unwrap();
        assert_eq!(pair.matches("((u32) (u16) secondS << 0x10)").count(), 3);
        assert!(pair.contains("w->s = (s16) secondTextureS;"));
        assert!(pair.contains("store_uv(&v->t, &v->s, t, secondTextureS);"));
        assert!(pair.contains("secondS = (u16) q;"));
        assert!(pair.contains("((s16) secondS / 4)"));
        assert!(pair.contains("secondS = (u16) ((u32) (next & 0xF800) >> 8);"));
        assert!(propose(input, &format!("{types}\n#define secondS alias")).is_empty());
        assert!(propose(&input.replace("w->s = (s16) secondS;", "touch(&secondS);\nw->s = (s16) secondS;"), types).is_empty());
        let extra_read = input.replace("if (overlay) {", "save(secondS);\nif (overlay) {");
        assert_eq!(propose(&extra_read, types).len(), 1);
        let jump = input.replace("case 0:\n{", "case 0:\n{\ngoto shade;")
            .replace("store_uv", "shade:\nstore_uv");
        assert!(propose(&jump, types).is_empty());
    }

    #[test]
    fn rotates_native_red_and_three_bounded_texture_halfwords() {
        let input = concat!(
            "void f(int kind) {\nu16 red;\ns16 secondS;\nu16 secondT;\nu16 firstWord;\nu16 nextWord;\n",
            "switch (kind) {\ncase 0:\n{\ns16 firstS;\nfirstWord = words[1];\nnextWord = words[2];\n",
            "red = ((u32) (raw & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (raw & 0x7E0) >> 3);\n",
            "blue = (s16)((raw & 0x1F) << 3);\n",
            "firstS = ((firstWord >> 8) * 0x10);\nfirstT = ((firstWord & 0xFF) * 0x10);\n",
            "secondS = ((nextWord >> 8) * 0x10);\nsecondT = ((nextWord & 0xFF) * 0x10);\n",
            "out->s = (s16) firstS;\nout->t = (s16) firstT;\nout++;\n",
            "out->s = (s16) secondS;\nout->t = (s16) secondT;\n",
            "{\ns32 pack = ((s32) ((u32)red << 0x10) >> 8);\nout->rg = (s16) (pack + green);\n}\n",
            "}\nbreak;\ncase 6:\n{\ns16 firstS;\nfirstS = 0;\nout->s = firstS;\n}\nbreak;\n}\n}",
        );
        let header = cs("typedef signed short s16; typedef unsigned short u16;\n\
                         typedef signed int s32; typedef unsigned int u32;\n#define WORD_VALUE(x) ((u32)(x))");
        let propose = |source: &str| variants(&cs(source), &cs("f"), &header)
            .into_iter().filter(|(family, _)| family == &cs(RED_UV_CYCLE)).collect::<Vec<_>>();
        let expect = input
            .replace("red = ((u32)", "secondS = ((u32)")
            .replace("firstS = ((firstWord", "secondT = ((firstWord")
            .replace("secondS = ((nextWord", "firstS = ((nextWord")
            .replace("secondT = ((nextWord", "red = ((nextWord")
            .replace("(s16) firstS;", "(s16) secondT;")
            .replace("(s16) secondS;", "(s16) firstS;")
            .replace("out->t = (s16) secondT;", "out->t = (s16) red;")
            .replace("(u32)red << 0x10", "(u32)secondS << 0x10");
        assert_eq!(propose(input), [(cs(RED_UV_CYCLE), cs(&expect))]);
        let texture_only = |source: &str| variants(&cs(source), &cs("f"), &header)
            .into_iter().filter(|(family, _)| family == &cs(UV_CYCLE)).collect::<Vec<_>>();
        let expected_uv = input
            .replace("firstS = ((firstWord", "secondT = ((firstWord")
            .replace("secondS = ((nextWord", "firstS = ((nextWord")
            .replace("secondT = ((nextWord", "secondS = ((nextWord")
            .replace("(s16) secondS;", "(s16) firstS;")
            .replace("out->s = (s16) firstS;\nout->t = (s16) firstT;",
                "out->s = (s16) secondT;\nout->t = (s16) firstT;")
            .replace("(s16) secondT;\n{", "(s16) secondS;\n{");
        assert_eq!(texture_only(input), [(cs(UV_CYCLE), cs(&expected_uv))]);
        for invalid in [
            input.replace("u16 nextWord;", "s32 nextWord;"),
            input.replace("firstS = ((firstWord", "touch(&firstS);\nfirstS = ((firstWord"),
            input.replace("out->t = (s16) secondT;", "out->t = (s16) secondT;\nout->t = secondS;"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
            assert!(texture_only(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn exchanges_native_red_with_the_high_byte_of_an_unsigned_halfword() {
        let input = concat!(
            "void f(int kind) {\ns16 red;\nu16 texture;\nu16 word;\nswitch (kind) {\n",
            "case 4:\n{\nword = input[1];\n",
            "red = ((u32) (raw & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (raw & 0x7E0) >> 3);\n",
            "blue = (s16)((raw & 0x1F) << 3);\n",
            "texture = ((word >> 8) * 0x10);\n",
            "out->s = (s16) texture;\n",
            "{\ns32 packed = ((s32) ((u32)red << 0x10) >> 8);\n",
            "out->rg = (s16) (packed + green);\n}\n}\nbreak;\n}\n}",
        );
        let header = cs("typedef signed short s16; typedef unsigned short u16;\n\
                         typedef signed int s32; typedef unsigned int u32;");
        let propose = |source: &str| variants(&cs(source), &cs("f"), &header)
            .into_iter().filter(|(family, _)| family == &cs(RED_TEXTURE)).collect::<Vec<_>>();
        let expected = input.replace("red =", "swap_marker =").replace("texture =", "red =")
            .replace("swap_marker =", "texture =")
            .replace("(s16) texture", "(s16) red").replace("(u32)red <<", "(u32)texture <<");
        assert_eq!(propose(input), [(cs(RED_TEXTURE), cs(&expected))]);
        for invalid in [
            input.replace("u16 word;", "s16 word;"),
            input.replace("u16 word;", "u32 word;"),
            input.replace("u16 word;", "{\nu16 word;\n}"),
            input.replace("word = input[1];", "touch(&word);\nword = input[1];"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn exchanges_native_red_with_an_unsigned_modulo_texture() {
        let input = concat!(
            "void f(int kind) {\ns16 red;\nu16 texture;\nswitch (kind) {\n",
            "case 4:\n{\nu32 word;\nword = input[1];\n",
            "red = ((u32) (raw & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (raw & 0x7E0) >> 3);\n",
            "blue = (s16)((raw & 0x1F) << 3);\n",
            "word %= 256;\ntexture = word * 0x10;\n",
            "out->t = (s16) texture;\n",
            "{\ns32 packed = ((s32) ((u32)red << 0x10) >> 8);\n",
            "out->rg = (s16) (packed + green);\n}\n}\nbreak;\n}\n}",
        );
        let header = cs("typedef signed short s16; typedef unsigned short u16;\n\
                         typedef signed int s32; typedef unsigned int u32;");
        let propose = |source: &str| variants(&cs(source), &cs("f"), &header)
            .into_iter().filter(|(family, _)| family == &cs(RED_TEXTURE)).collect::<Vec<_>>();
        let expected = input.replace("red =", "swap_marker =").replace("texture =", "red =")
            .replace("swap_marker =", "texture =")
            .replace("(s16) texture", "(s16) red").replace("(u32)red <<", "(u32)texture <<");
        assert_eq!(propose(input), [(cs(RED_TEXTURE), cs(&expected))]);
        for invalid in [
            input.replace("u32 word;", "s32 word;"),
            input.replace("u32 word;", "volatile\nu32 word;"),
            input.replace("word %= 256;", "if (kind != 0)\nword %= 256;"),
            input.replace("word %= 256;", "touch(&word);\nword %= 256;"),
            input.replace("out->t = (s16) texture;", "touch(&texture);\nout->t = (s16) texture;"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn reuses_a_shared_red_halfword_in_one_native_triangle() {
        let source = concat!(
            "void f(int kind) {\nu16 shared;\nu16 native;\nswitch (kind) {\n",
            "case 1:\n{\nraw = M2C_FIELD(face->fields.indices[0] * 8 + mesh, u16 *, 6);\n",
            "native = ((u32) (raw & 0xF800) >> 8);\n",
            "{\ns32 packed = ((s32) ((u32)native << 0x10) >> 8);\n",
            "out->rg = (s16) (packed + green);\n}\n}\nbreak;\n",
            "case 2:\n{\nshared = ((u32) (shade & 0xF800) >> 8);\n",
            "out->rg = (s16) (green + ((s32) (shared << 0x10) >> 8));\n}\nbreak;\n",
            "case 3:\n{\ndo {\nshared = (u32) (shade & 0xF800) >> 8;\n} while (0);\n",
            "out->s = (s16) shared;\n}\nbreak;\n}\n}",
        );
        let proposals = |text: &str| {
            variants(&cs(text), &cs("f"), &[])
                .into_iter().filter(|(family, _)| family == &cs(NATIVE_TRIANGLE_RED))
                .map(|(_, child)| spelling(&child)).collect::<Vec<_>>()
        };
        assert_eq!(proposals(source), [source.replace("native =", "shared =")
            .replace("(u32)native", "(u32)shared")]);
        assert!(proposals(&source.replace("shared = (u32) (shade & 0xF800) >> 8;", "shared += shade;")).is_empty());
        assert!(proposals(&source.replace("out->s = (s16) shared;", "leak(&shared);")).is_empty());
        assert!(proposals(&source.replace("case 2:\n{", "case 2:\n{\ngoto inside;")
            .replace("s32 packed", "inside:\ns32 packed")).is_empty());
    }

    #[test]
    fn reuses_an_idle_signed_halfword_for_scaled_green() {
        let source = concat!(
            "void draw(void) {\ns16 peer;\ns16 green;\ns32 quotient;\n",
            "switch (mode) {\ncase 1:\n{\n",
            "peer = (u16) ((u32) (first & 0x7E0) >> 3);\n",
            "out->rg = (s16) (((u16)peer) + high);\n}\nbreak;\n",
            "case 2:\n{\ngreen = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "if (scale != 0x1000) {\n",
            "quotient = (s32) ((s16) green * scale) / 4096;\n",
            "green = (u16) quotient;\nif ((s16) quotient >= 0x100) {\ngreen = 0xFF;\n}\n}\n",
            "out->rg = (s16) (((u16)green) + high);\n}\nbreak;\n}\n}\n",
        );
        let types = cs("typedef short s16; typedef int s32; typedef unsigned short u16; typedef unsigned int u32;");
        let select = |program: &str, header: &[char]| {
            variants(&cs(program), &cs("draw"), header).into_iter()
                .filter_map(|(family, child)| (family == cs(IDLE_SCALED_GREEN)).then_some(child))
                .collect::<Vec<_>>()
        };
        let expected = source.replace("green = ", "peer = ")
            .replace("(s16) green *", "(s16) ((s16)peer) *")
            .replace("(u16)green)", "(u16)((s16)peer))");
        assert_eq!(select(source, &types), [cs(&expected)]);
        for changed in [
            source.replace("case 2:\n{", "case 2:\n{\npeer = 1; use(peer);"),
            source.replace("case 2:\n{", "case 2:\n{\nobserve(&(peer));"),
            source.replace("case 2:\n{", "case 2:\n{\nif (mode) goto publish;")
                .replace("out->rg = (s16) (((u16)green)", "publish:;\nout->rg = (s16) (((u16)green)"),
            source.replace("green = (u16) quotient;", "green = (u16) quotient;\nuse(green);"),
            source.replace("s16 peer;", "volatile s16 peer;"),
        ] {
            assert!(select(&changed, &types).is_empty(), "{changed}");
        }
        let macros = [types.as_slice(), &cs("\n#define TAKE(x) observe(&(x))\n")].concat();
        assert!(select(&source.replace("case 2:\n{", "case 2:\n{\nTAKE(peer);"), &macros).is_empty());
    }

    #[test]
    fn exchanges_inline_green_and_a_later_vertex_blue() {
        let source = concat!(
            "void draw(void) {\nu16 green;\ns16 blue;\n",
            "switch (mode) {\ncase 6:\n{\n",
            "green = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "blue = ((third & 0x1F) * 8);\n",
            "out->rg = (s16) (((s32) (red << 0x10) >> 8) + green);\n",
            "out++;\n{\ns32 high = ((s32) (blue << 0x10) >> 8);\n",
            "out->ba = (s16) (high + alpha);\n}\n",
            "}\nbreak;\ncase 3:\ngreen = 5;\nblue = 8;\nuse(green + blue);\nbreak;\n}\n}\n",
        );
        let types = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &types).into_iter()
            .filter_map(|(family, child)| (family == cs(GREEN_BLUE)).then(|| spelling(&child)))
            .collect::<Vec<_>>();
        let expected = source.replace("green = (u16)", "blue = (u16)")
            .replace("blue = ((third", "green = ((third")
            .replace(">> 8) + green);", ">> 8) + blue);")
            .replace("(blue <<", "(green <<");
        let partial = "out->rg = (s16) (((s32) (red << 0x10) >> 8) + green);";
        let split = "{\ns32 redHigh = ((s32) (red << 0x10) >> 8);\nout->rg = (s16) (redHigh + green);\n}";
        let split_source = source.replace(partial, split);
        let split_expected = expected.replace(
            &partial.replace(" + green", " + blue"),
            &split.replace(" + green", " + blue"),
        );
        assert_eq!(propose(source), [expected]);
        assert_eq!(propose(&split_source), [split_expected]);
        assert!(propose(&split_source.replace("redHigh + green", "redHigh + (green + green)")).is_empty());
        for invalid in [
            source.replace("third & 0x1F", "third & 0xFFFF"),
            source.replace("out++;", "borrow(&green);\nout++;"),
            source.replace("case 3:\n", "case 3:\nuse(blue);\n"),
            source.replace("out->rg = ", "out->s = "),
        ] {
            assert!(propose(&invalid).is_empty());
        }
    }

    #[test]
    fn exchanges_bounded_red_and_blue_packed_high_carriers() {
        let source = concat!(
            "void draw(void) {\nu16 shadeR;\ns16 shadeB;\ns16 shadeG;\n",
            "switch (mode) {\ncase 4:\n{\n",
            "shadeR = ((u32) (packed & 0xF800) >> 8);\n",
            "shadeG = (u16) ((u32) (packed & 0x7E0) >> 3);\n",
            "shadeB = (s16)((packed & 0x1F) << 3);\n",
            "{\ns32 high = ((s32) ((u32)shadeR << 0x10) >> 8);\n",
            "out->rg = (s16) (high + shadeG);\n}\n",
            "{\ns32 high = ((s32) (shadeB << 0x10) >> 8);\n",
            "out->ba = (s16) (high + alpha);\n}\n",
            "}\nbreak;\ncase 0:\nshadeR = 2;\nshadeB = 3;\nput(shadeR + shadeB);\nbreak;\n}\n}\n",
        );
        let types = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &types).into_iter()
            .filter_map(|(family, child)| (family == cs(RED_BLUE)).then(|| spelling(&child)))
            .collect::<Vec<_>>();
        let expected = source.replace("shadeR = ((u32)", "shadeB = ((u32)")
            .replace("shadeB = (s16)((packed", "shadeR = (s16)((packed")
            .replace("((u32)shadeR <<", "((u32)shadeB <<")
            .replace("(shadeB <<", "(shadeR <<");
        assert_eq!(propose(source), [expected.clone()]);
        let multiplied = source.replace("(s16)((packed & 0x1F) << 3)", "((packed & 0x1F) * 8)");
        let multiplied_expected = expected.replace("(s16)((packed & 0x1F) << 3)", "((packed & 0x1F) * 8)");
        assert_eq!(propose(&multiplied), [multiplied_expected]);
        for unsafe_input in [
            multiplied.replace("packed & 0x1F) * 8", "packed & 0xFF) * 8"),
            multiplied.replace("packed & 0x1F) * 8", "packed & 0x1F) * 16"),
            multiplied.replace("packed & 0x1F) * 8", "other & 0x1F) * 8"),
            source.replace("packed & 0x1F", "other & 0x1F"),
            source.replace("packed & 0x1F", "packed & 0xFFFF"),
            source.replace("out->rg = ", "observe(&shadeR);\nout->rg = "),
            source.replace("break;\ncase 0:", "break;\ncase 0:\nput(shadeB);"),
            source.replace("out->ba = ", "label:\nout->ba = ").replace("shadeR = 2;", "goto label;\nshadeR = 2;"),
        ] {
            assert!(propose(&unsafe_input).is_empty());
        }
    }

    #[test]
    fn reuses_a_finished_base_texture_coordinate_for_overlay_red() {
        let source = concat!(
            "static __inline__ s16 halfword(s32 value) {\nreturn (s16)(u16)value;\n}\n",
            "void draw(void) {\ns16 textureS;\nu16 red;\nswitch (mode) {\ncase 1:\n{\n",
            "textureS = FIELD(texture, u8 *, 2) * 0x10;\n",
            "red = (u16) ((u32) (base & 0xF800) >> 8);\n",
            "out->s = halfword(textureS);\nout->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "if (flag != 0x60) {\nred = (u16) ((u32) (overlay & 0xF800) >> 8);\n",
            "out->rg = (s16) (((u16)green) + ((s32) (red << 0x10) >> 8));\n}\n",
            "}\nbreak;\ncase 2:\n{\ntextureS = 7;\nout->s = (s16) (textureS);\n}\nbreak;\n}\n}\n",
        );
        let types = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| {
            variants(&cs(input), &cs("draw"), &types).into_iter()
                .filter_map(|(family, child)| (family == cs(IDLE_OVERLAY_RED)).then_some(child))
                .collect::<Vec<_>>()
        };
        let expected = source.replace("red = (u16) ((u32) (overlay", "textureS = (u16) ((u32) (overlay")
            .replace("(((u16)green) + ((s32) (red", "(((u16)green) + ((s32) ((u32) (u16) textureS");
        assert_eq!(propose(source), [cs(&expected)]);
        for (before, after) in [
            ("out->s = halfword(textureS);", "escape(&textureS);\nout->s = halfword(textureS);"),
            ("if (flag != 0x60) {", "if (flag != 0x60) {\nconsume(textureS);"),
            ("return (s16)(u16)value;", "return (s16)(u16)(value + 1);"),
        ] {
            let rejected = source.replace(before, after);
            assert!(propose(&rejected).is_empty(), "{rejected}");
        }
        let jump = source.replace("if (flag != 0x60) {", "goto pack;\nif (flag != 0x60) {")
            .replace("out->rg = (s16) (((u16)green)", "pack:\nout->rg = (s16) (((u16)green)");
        assert!(propose(&jump).is_empty());
    }

    #[test]
    fn exchanges_an_earlier_s_capture_with_wide_fog_red() {
        let src = concat!(
            "void draw(void) {\ns32 red;\ns16 textureS;\nu16 textureWord;\nswitch (mode) {\ncase 1:\n{\n",
            "textureS = ((textureWord >> 8) * 0x10);\n",
            "red = (u16) ((u32) (shadeWord & 0xF800) >> 8);\n",
            "if (fog) {\nshade.value = (u8)((shade.value * (((s16) red / 4) + 0xC0)) / 256);\n}\n",
            "{\ns32 high = ((s32) (red << 0x10) >> 8);\nout->rg = (s16) (high + green);\n}\n",
            "*(s16 *)((u8 *)out + 8) = (s16) textureS;\n}\nbreak;\n",
            "case 2:\n{\nu16 red;\nred = 12;\nresult = red;\n}\nbreak;\n}\n}\n",
        );
        let types = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &types);
        let expected = src.replace("textureS = ((textureWord", "red = ((textureWord")
            .replace("red = (u16) ((u32)", "textureS = (u16) ((u32)")
            .replace("(s16) red / 4", "(s16) textureS / 4")
            .replace("(red << 0x10)", "(((u16)textureS) << 0x10)")
            .replace("= (s16) textureS;", "= (s16) red;");
        assert!(propose(src).contains(&(cs(RED_TEXTURE), cs(&expected))));
        for invalid in [
            src.replace("s16 textureS;", "volatile\ns16 textureS;"),
            src.replace("u16 textureWord;", "s16 textureWord;"),
            src.replace("case 1:\n{\n", "case 1:\n{\nvolatile s32 red;\n"),
            src.replace("if (fog)", "escape(&red);\nif (fog)"),
        ] {
            assert!(propose(&invalid).iter().all(|(family,_)| *family != cs(RED_TEXTURE)), "{invalid}");
        }
    }

    #[test]
    fn keeps_the_unsigned_shift_when_reusing_packed_blue_across_arms() {
        let source = r#"void draw(int mode, u16 color, u16 peerColor, int alpha) {
u16 blue;
u16 peer;
switch (mode) {
case 1:
if (mode) {
peer = (s16)((peerColor & 0x1F) << 3);
{
s32 high = ((s32) (peer << 0x10) >> 8);
out->ba = (s16) (high + alpha);
}
}
break;
case 2:
if (mode) {
blue = ((color & 0x1F) * 8);
{
s32 high = ((s32) (blue << 0x10) >> 8);
out->ba = (s16) (high + alpha);
}
}
break;
case 3:
if (mode) {
do {
blue = (u32) (color & 0xF800) >> 8;
} while (0);
out->rg = blue;
}
break;
default:
break;
}
}
"#;
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &header)
            .into_iter().filter(|(family, _)| *family == cs(PACKED_BLUE_PEER))
            .collect::<Vec<_>>();
        let expected = source.replace("blue = ((color", "peer = ((color")
            .replace("(blue << 0x10)", "(peer << 0x10)");
        assert_eq!(propose(source), [(cs(PACKED_BLUE_PEER), cs(&expected))]);
        for invalid in [
            source.replace("u16 peer;", "s16 peer;"),
            source.replace("peerColor & 0x1F", "peerColor & 0xFF"),
            source.replace("(peer << 0x10)", "(peerColor << 0x10)"),
            source.replace("blue = ((color", "read_state(peer);\nblue = ((color"),
            source.replace("blue = ((color", "observe(&peer);\nblue = ((color"),
            source.replace("switch (mode) {", "goto bypass;\nswitch (mode) {")
                .replace("s32 high = ((s32) (blue", "bypass:\ns32 high = ((s32) (blue"),
        ] {
            assert!(propose(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn reuses_an_unsigned_native_blue_path_in_a_signed_halfword() {
        let src = concat!(
            "void draw(int mode) {\nu16 blue;\ns16 peer;\nswitch (mode) {\n",
            "case 1:\n{\npeer = (raw1 & 0x1F) * 8;\nx = peer;\n}\nbreak;\n",
            "case 2:\n{\npeer = (raw2 & 0x1F) * 8;\nx = peer;\n}\nbreak;\n",
            "case 3:\n{\ns32 packed;\nblue = (raw3 & 0x1F) * 8;\n{\n",
            "s32 high = ((s32) (blue << 0x10) >> 8);\n",
            "out->ba = (s16) (high + alpha);\n}\n}\nbreak;\n}\n}\n",
        );
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &header).into_iter()
            .filter(|(family, _)| *family == cs(IDLE_BLUE)).collect::<Vec<_>>();
        let expected = src.replace("blue = (raw3", "peer = (raw3")
            .replace("(blue << 0x10)", "(((u16)peer) << 0x10)");
        assert_eq!(propose(src), [(cs(IDLE_BLUE), cs(&expected))]);
        for input in [
            src.replace("u16 blue;", "volatile\nu16 blue;"),
            src.replace("s16 peer;", "volatile\ns16 peer;"),
            src.replace("s32 packed;", "s32 packed;\nx = peer;"),
            src.replace("x = peer;", "observe(&peer);"),
            src.replace("blue = (raw3", "if (skip)\nblue = (raw3"),
        ] {
            assert!(propose(&input).is_empty(), "{input}");
        }
    }

    #[test]
    fn reuses_projected_base_red_after_its_last_read() {
        let src = concat!(
            "void draw(void) {\nu16 baseRed;\nu16 overlayRed;\nswitch (mode) {\ncase 1:\n",
            "baseRed = (u32) (raw0 & 0xF800) >> 8;\n{\n",
            "s32 high = ((s32) ((u32)baseRed << 0x10) >> 8);\n",
            "out->rg = (s16) (((u16)green) + high);\n}\n",
            "if (overlay) {\noverlayRed = ((u32) (raw1 & 0xF800) >> 8);\n",
            "out->rg = (s16) (green + ((s32) (overlayRed << 0x10) >> 8));\n}\nbreak;\n",
            "case 2:\n{\ndo {\nbaseRed = (u32) (raw2 & 0xF800) >> 8;\n} while (0);\n",
            "result = baseRed;\n}\nbreak;\n}\n}\n",
        );
        let header = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &header).into_iter()
            .filter(|(family, _)| *family == cs(OVERLAY_RED)).collect::<Vec<_>>();
        let expected = src.replace("overlayRed = ((u32)", "baseRed = ((u32)")
            .replace("(overlayRed << 0x10)", "(baseRed << 0x10)");
        assert_eq!(propose(src), [(cs(OVERLAY_RED), cs(&expected))]);
        for input in [
            src.replace("}\nbreak;\ncase 2:", "}\nuse(baseRed);\nbreak;\ncase 2:"),
            src.replace("if (overlay)", "escape(&baseRed);\nif (overlay)"),
            src.replace("} while (0);", "} while (flag);"),
            src.replace("overlayRed = ((u32)", "if (skip)\noverlayRed = ((u32)"),
        ] {
            assert!(propose(&input).is_empty(), "{input}");
        }
    }

    #[test]
    fn reuses_projected_base_green_after_its_last_read() {
        let src = concat!(
            "void draw(void) {\ns16 baseGreen;\ns16 overlayGreen;\nswitch (mode) {\ncase 1:\n",
            "baseGreen = (s16) ((u32) (raw0 & 0x7E0) >> 3);\n",
            "out->rg = (s16) (((u16)baseGreen) + highColor);\n",
            "if (overlay) {\noverlayGreen = (u16) ((u32) (raw1 & 0x7E0) >> 3);\n",
            "out->rg = (s16) (((u16)overlayGreen) + ((s32) (red << 0x10) >> 8));\n}\nbreak;\n",
            "default:\nbreak;\n}\n}\n",
        );
        let header = cs("typedef short s16; typedef unsigned short u16; typedef unsigned int u32; typedef int s32;");
        let propose = |input: &str| variants(&cs(input), &cs("draw"), &header).into_iter()
            .filter(|(family, _)| *family == cs(OVERLAY_GREEN)).collect::<Vec<_>>();
        let expected = src.replace("overlayGreen = (u16)", "baseGreen = (u16)")
            .replace("((u16)overlayGreen)", "((u16)baseGreen)");
        assert_eq!(propose(src), [(cs(OVERLAY_GREEN), cs(&expected))]);
        for input in [
            src.replace("}\nbreak;", "}\nuse(baseGreen);\nbreak;"),
            src.replace("if (overlay)", "escape(&baseGreen);\nif (overlay)"),
            src.replace("default:\nbreak;", "default:\nuse(overlayGreen);\nbreak;"),
            src.replace("overlayGreen = (u16)", "if (skip)\noverlayGreen = (u16)"),
        ] {
            assert!(propose(&input).is_empty(), "{input}");
        }
    }

    #[test]
    fn exchanges_overlay_green_and_texture_without_touching_the_base_draw() {
        let header = concat!(
            "typedef signed short s16;\ntypedef unsigned short u16;\n",
            "typedef signed int s32;\ntypedef unsigned int u32;\n",
            "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n",
        );
        let input = concat!(
            "static __inline__ s16 normalize(s32 value) { return (s16)(u16)value; }\n",
            "void draw(void) {\nu16 green;\ns16 coordinate;\n",
            "switch (selector) {\ncase 1:\n{\n",
            "green = baseGreen;\ncoordinate = baseTexture;\n",
            "capture(&out->ba, &out->rg, (u16) coordinate, green);\n",
            "if (overlay) {\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "coordinate = M2C_FIELD(cache, u8 *, 6) * 0x10;\n",
            "out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));\n",
            "out->s = normalize(coordinate);\n}\n}\nbreak;\n}\n}\n",
        );
        let expected = input.replace("green = (u16) ((u32)", "coordinate = (u16) ((u32)")
            .replace("coordinate = M2C_FIELD", "green = M2C_FIELD")
            .replace("(s16) (green +", "(s16) (((u16)coordinate) +")
            .replace("normalize(coordinate)", "normalize(((s16)green))");
        let propose = |text: &str, context: &str| {
            variants(&cs(text), &cs("draw"), &cs(context))
                .into_iter().filter(|(tag, _)| tag == &cs(GREEN_TEXTURE)).collect::<Vec<_>>()
        };
        assert_eq!(propose(input, header), [(cs(GREEN_TEXTURE), cs(&expected))]);
        for invalid in [
            input.replace("cache, u8 *, 6", "cache, u8 *, 7"),
            input.replace("out->s = normalize(coordinate);", "out->s = normalize(coordinate);\nobserve(green);"),
            input.replace("out->s = normalize(coordinate);", "out->s = normalize(coordinate);\nobserve(&coordinate);"),
            input.replace("return (s16)(u16)value;", "return sample(value);"),
        ] {
            assert!(propose(&invalid, header).is_empty(), "{invalid}");
        }
        let wrong_macro = header.replace(" + (offset)", " + (offset) + 2");
        assert!(propose(input, &wrong_macro).is_empty());
    }


    #[test]
    fn reuses_an_idle_halfword_for_the_scaled_and_raw_red_draws() {
        let header = concat!(
            "typedef unsigned short u16;\ntypedef signed short s16;\n",
            "typedef unsigned int u32;\ntypedef signed int s32;\n",
        );
        let source = concat!(
            "void draw(void) {\nu16 peerShade;\nswitch (mode) {\ncase 1:\n{\n",
            "u16 localRed;\n",
            "decoded = (u32) (raw & 0xF800) >> 8;\n",
            "localRed = (u16) decoded;\n",
            "if (scaled) {\n{\n",
            "s32 quotient = (s32) ((s16) localRed * scale) / 4096;\n",
            "if (quotient >= 0x100) {\nlocalRed = 0xFF;\n",
            "} else {\nlocalRed = (u16) quotient;\n}\n}\n}\n",
            "out->rg = (s16) (green + ((s32) (localRed << 0x10) >> 8));\n",
            "if (overlay) {\nlocalRed = (u16) ((u32) (raw2 & 0xF800) >> 8);\n",
            "out->rg = (s16) (green + ((s32) (localRed << 0x10) >> 8));\n}\n",
            "}\nbreak;\n}\n}\n",
        );
        let propose = |input: &str, context: &str| {
            variants(&cs(input), &cs("draw"), &cs(context)).into_iter()
                .filter(|(family, _)| family == &cs(IDLE_QUAD_RED)).collect::<Vec<_>>()
        };
        let expected = source.replace("u16 localRed;\n", "").replace("localRed", "peerShade");
        assert_eq!(propose(source, header), [(cs(IDLE_QUAD_RED), cs(&expected))]);

        for invalid in [
            source.replace("switch (mode)", "peerShade = 0;\nswitch (mode)"),
            source.replace("u16 peerShade;\n", "").replace("break;\n}\n}", "break;\n}\nu16 peerShade;\n}"),
            source.replace("u16 peerShade;", "s16 peerShade;"),
            source.replace("out->rg", "out->ba"),
            source.replace("localRed = 0xFF;", "localRed = 0xFE;"),
            source.replace("if (overlay) {", "escape(&localRed);\nif (overlay) {"),
        ] {
            assert!(propose(&invalid, header).is_empty(), "{invalid}");
        }
        let macro_header = format!("{header}#define peerShade unrelated\n");
        assert!(propose(source, &macro_header).is_empty());
    }


    const SOURCE: &str = concat!(
        "void draw(int mode) {\nu16 peerRed;\nu16 triangleRed;\nu16 peerGreen;\nu16 triangleGreen;\n",
        "switch (mode) {\ncase 1:\nif (ready) {\n",
        "triangleRed = (u16) ((u32) (sourceWord & 0xF800) >> 8);\n",
        "triangleGreen = (u16) ((u32) (sourceWord & 0x7E0) >> 3);\n",
        "{\ns32 packed = ((s32) (triangleRed << 0x10) >> 8);\n",
        "out->rg = (s16) (packed + triangleGreen);\n}\n}\nbreak;\n",
        "case 2:\n{\npeerRed = (u16) ((u32) (otherWord & 0xF800) >> 8);\n",
        "peerGreen = (u16) ((u32) (otherWord & 0x7E0) >> 3);\n",
        "emit(peerRed + peerGreen);\n}\nbreak;\n",
        "case 3:\n{\npeerRed = (u16) ((u32) (thirdWord & 0xF800) >> 8);\n",
        "peerGreen = (u16) ((u32) (thirdWord & 0x7E0) >> 3);\n",
        "emit(peerRed + peerGreen);\n}\nbreak;\n}\n}\n",
    );

    #[test]
    fn reuses_one_initialized_red_or_green_halfword() {
        let children = variants(&cs(SOURCE), &cs("draw"), &[]);
        assert_eq!(children.len(), 2);
        let expected_red = SOURCE
            .replace("triangleRed = (u16)", "peerRed = (u16)")
            .replace("(triangleRed <<", "(peerRed <<");
        let expected_green = SOURCE
            .replace("triangleGreen = (u16)", "peerGreen = (u16)")
            .replace("packed + triangleGreen", "packed + peerGreen");
        assert!(children.contains(&(cs(FAMILY), cs(&expected_red))));
        assert!(children.contains(&(cs(FAMILY), cs(&expected_green))));
    }

    #[test]
    fn puts_bounded_green_in_a_signed_coordinate_from_other_arms() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\ns16 coordinate;\nswitch (mode) {\n",
            "case 1:\n{\ngreen = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "out->rg = (s16) (high + green);\n}\nbreak;\n",
            "case 2:\n{\ncoordinate = a;\nout->s = (s16) coordinate;\n}\nbreak;\n",
            "case 3:\n{\ncoordinate = b;\nout->s = normalize(coordinate);\n}\nbreak;\n}\n}\n",
        );
        let header = cs("typedef unsigned short u16; typedef unsigned int u32; typedef signed short s16;");
        let expected = input.replace("green = ", "coordinate = ")
            .replace("high + green", "high + coordinate");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &header)
            .into_iter().filter(|(family, _)| *family == cs(COORDINATE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        assert!(proposals(&input.replace("coordinate = a;\n", "")).is_empty());
        assert!(proposals(&input.replace("green = (u16)", "coordinate = a;\ngreen = (u16)")).is_empty());
    }

    #[test]
    fn rebinds_native_green_and_earlier_texture_s_together() {
        let input = r#"void draw(int mode) {
u16 word;
u16 green_word;
u16 green_peer;
s16 green;
s16 texture_s;
s16 borrowed;
switch (mode) {
case 1:
{
texture_s = ((word >> 8) * 0x10);
green = (u16) ((u32) (green_word & 0x7E0) >> 3);
*(s16 *)((u8 *)cursor + 8) = (s16) texture_s;
{
OutputVertex *nativeOutput = cursor;
nativeOutput->rg = (s16) (((s32) (red << 0x10) >> 8) + green);
}
}
break;
case 2:
{
borrowed = (u16) ((u32) (green_peer & 0x7E0) >> 3);
cursor->rg = (s16) (high + borrowed);
}
break;
}
}
"#;
        let header = cs("typedef unsigned short u16; typedef signed short s16; typedef int s32; typedef unsigned int u32; typedef unsigned char u8;");
        let expected = input.replace("texture_s = ((word", "green = ((word")
            .replace("(s16) texture_s;", "(s16) green;")
            .replace("green = (u16) ((u32) (green_word", "borrowed = (u16) ((u32) (green_word")
            .replace(">> 8) + green);", ">> 8) + borrowed);");
        let read = |source: &str| variants(&cs(source), &cs("draw"), &header)
            .into_iter().filter(|(family, _)| *family == cs(REBIND_GREEN_TEXTURE))
            .collect::<Vec<_>>();
        assert_eq!(read(input), [(cs(REBIND_GREEN_TEXTURE), cs(&expected))]);
        for invalid in [
            input.replace("u16 word;", "s16 word;"),
            input.replace("s16 borrowed;", "volatile s16 borrowed;"),
            input.replace("green = (u16)", "use(borrowed);\ngreen = (u16)"),
            input.replace("texture_s = ((word", "use(&texture_s);\ntexture_s = ((word"),
            input.replace("OutputVertex *nativeOutput = cursor;", "OutputVertex *nativeOutput = other;"),
            input.replace("OutputVertex *nativeOutput = cursor;", "cursor++;\nOutputVertex *nativeOutput = cursor;"),
            input.replace("OutputVertex *nativeOutput = cursor;", "cursor = other;\nOutputVertex *nativeOutput = cursor;"),
            input.replace("OutputVertex *nativeOutput = cursor;", "OutputVertex *nativeOutput = cursor;\nnativeOutput = other;"),
            input.replace("borrowed = (u16) ((u32) (green_peer & 0x7E0) >> 3);\n", ""),
        ] {
            assert!(read(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn exchanges_a_native_green_and_later_red_with_independent_lifetimes() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\nu16 red;\nswitch (mode) {\n",
            "case 1:\n{\ngreen = (u16) ((u32) (first & 0x7E0) >> 3);\n",
            "red = ((u32) (third & 0xF800) >> 8);\n",
            "out->rg = (s16) (high + green);\n",
            "{\ns32 packedHigh = ((s32) ((u32)red << 0x10) >> 8);\n",
            "out->rg = (s16) (packedHigh + low);\n}\n}\nbreak;\n",
            "case 2:\n{\ngreen = 0;\nred = 1;\nemit(green + red);\n}\nbreak;\n}\n}\n",
        );
        let boundary = input.find("case 2:").unwrap();
        let expected = input[..boundary].replace("green", "place").replace("red", "green")
            .replace("place", "red")
            .replace("u16 red;\nu16 green;", "u16 green;\nu16 red;")
            + &input[boundary..];
        let exchanges = |source: &str| {
            variants(&cs(source), &cs("draw"), &[]).into_iter()
                .filter(|(family, _)| *family == cs(EXCHANGE))
                .map(|(_, child)| child)
                .collect::<Vec<_>>()
        };
        assert_eq!(exchanges(input), vec![cs(&expected)]);
        assert!(exchanges(&input.replace("out->rg = (s16) (high + green);", "emit(red);\nout->rg = (s16) (high + green);")).is_empty());
        assert!(exchanges(&input.replace("green = 0;\n", "")).is_empty());
        let passed = input.replace("emit(green + red);", "emit(&out->a, &out->b, red, green);");
        let expected_passed =
            expected.replace("emit(green + red);", "emit(&out->a, &out->b, red, green);");
        assert_eq!(exchanges(&passed), vec![cs(&expected_passed)]);
        assert!(exchanges(&passed.replace("&out->b, red, green", "&out->b, red, &green")).is_empty());
        let macro_call = format!("#define emit(a, b, c, d) take(a, b, c, &(d))\n{passed}");
        assert!(exchanges(&macro_call).is_empty());
    }

    #[test]
    fn tries_a_green_carrier_shared_by_fewer_arms() {
        let head = "void draw(int mode) {\nu16 common;\nu16 peer;\nswitch (mode) {\n";
        let arm = |n, carrier| format!(
            "case {n}:\n{{\n{carrier} = (u16) ((u32) (word & 0x7E0) >> 3);\nout->rg = (s16) (high + {carrier});\n}}\nbreak;\n"
        );
        let input = format!(
            "{head}{}{}{}{}{}}}}}",
            arm(1, "common"), arm(2, "common"), arm(3, "common"), arm(4, "peer"), arm(5, "peer")
        );
        let expected = input.replace(&arm(1, "common"), &arm(1, "peer"));
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &[]);
        assert!(proposals(&input).contains(&(cs(FAMILY), cs(&expected))));

        let overlap = input.replace("case 1:\n{\n", "case 1:\n{\npeer = 0;\n");
        assert!(!proposals(&overlap).contains(&(
            cs(FAMILY), cs(&expected.replace("case 1:\n{\n", "case 1:\n{\npeer = 0;\n")),
        )));
    }

    #[test]
    fn rejects_a_peer_read_before_its_write_or_outside_its_arm() {
        for changed in [
            SOURCE.replace("peerRed = (u16)", "emit(peerRed + peerGreen);\npeerRed = (u16)"),
            SOURCE.replace("switch (mode)", "touch(&peerRed);\ntouch(&peerGreen);\nswitch (mode)"),
            SOURCE.replace("case 2:\n{\n", "case 2:\n{\nif (mode) goto entered;\n")
                .replacen("emit(peerRed + peerGreen);", "entered:\nemit(peerRed + peerGreen);", 1),
            SOURCE.replace("case 2:\n{\n", "case 2:\n{\nvolatile u16 peerRed;\nvolatile u16 peerGreen;\n"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &[]).is_empty(), "{changed}");
        }
        assert!(variants(&cs(SOURCE), &cs("draw"), &cs("#define HIDE touch(&peerRed, &peerGreen)\n")).is_empty());
    }

    const BLUE_HEADER: &str = "typedef short s16; typedef unsigned short u16; typedef int s32;";
    const BLUE_INPUT: &str = concat!(
        "void draw(int mode) {
u16 blue;
s16 coordinate;
switch (mode) {
",
        "case 1:
{
if (visible) {
",
        "blue = (rgb & 0x1F) * 8;
",
        "coordinate = ((texture & 0xFF) * 0x10);
",
        "{
s32 high = ((s32) (blue << 0x10) >> 8);
",
        "out->ba = (s16) (high + alpha);
}
out++;
",
        "out->t = (s16) coordinate;
}
}
break;
",
        "case 2:
{
blue = (other & 0x1F) * 8;
",
        "coordinate = ((uv & 0xFF) * 0x10);
",
        "payload(&out->ba, &out->rg, blue, alpha);
out->t = coordinate;
}
break;
}
}
",
    );

    #[test]
    fn exchanges_bounded_blue_and_texture_halfwords_in_one_arm() {
        let expected = BLUE_INPUT
            .replace("blue = (rgb", "coordinate = (rgb")
            .replace("coordinate = ((texture", "blue = ((texture")
            .replace("(blue << 0x10)", "(coordinate << 0x10)")
            .replace("out->t = (s16) coordinate;", "out->t = (s16) blue;");
        let children = variants(&cs(BLUE_INPUT), &cs("draw"), &cs(BLUE_HEADER));
        assert_eq!(children, vec![(cs(BLUE_TEXTURE), cs(&expected))]);
    }

    #[test]
    fn keeps_the_original_storage_for_escaping_or_incompatible_roles() {
        for input in [
            BLUE_INPUT.replace("u16 blue;", "volatile u16 blue;"),
            BLUE_INPUT.replace("s16 coordinate;", "unsigned char coordinate;"),
            BLUE_INPUT.replace("out++;", "touch(&coordinate);
out++;"),
            BLUE_INPUT.replace("blue = (other & 0x1F) * 8;
", ""),
            BLUE_INPUT.replace("if (visible) {", "if (visible) {
goto draw_payload;")
                .replace("out->t = (s16) coordinate;", "draw_payload:
out->t = (s16) coordinate;"),
        ] {
            assert!(!variants(&cs(&input), &cs("draw"), &cs(BLUE_HEADER))
                .iter().any(|(family, _)| family == &cs(BLUE_TEXTURE)), "{input}");
        }
        let header = format!("{BLUE_HEADER}
#define HIDDEN take_address(&blue)
");
        assert!(!variants(&cs(BLUE_INPUT), &cs("draw"), &cs(&header))
            .iter().any(|(family, _)| family == &cs(BLUE_TEXTURE)));
    }


    #[test]
    fn exchanges_fog_red_with_an_earlier_texture_t() {
        let input = r#"void draw(int mode) {
u16 color;
s16 texture_t;
switch (mode) {
case 2:
{
texture_t = ((packed & 0xFF) * 0x10);
color = (u32) (shade & 0xF800) >> 8;
if (fog) {
alpha = (u8)(((alpha & 0xFF) * (((s16)color / 4) + 0xC0)) / 256);
}
out->t = (s16) texture_t;
out++;
{
s32 high = ((s32) ((u32)color << 0x10) >> 8);
out->rg = (s16) (high + green);
}
}
break;
case 3:
{
{
color = 64;
}
texture_t = 32;
out->rg = (s16) (color + texture_t);
}
break;
}
}
"#;
        let expected = input
            .replace("texture_t = ((packed", "color = ((packed")
            .replace("color = (u32)", "texture_t = (u32)")
            .replace("(s16)color / 4", "(s16)texture_t / 4")
            .replace("out->t = (s16) texture_t;", "out->t = (s16) color;")
            .replace("(u32)color <<", "(u32)texture_t <<");
        assert!(variants(&cs(input), &cs("draw"), &cs(BLUE_HEADER))
            .contains(&(cs(RED_TEXTURE), cs(&expected))));
        for changed in [
            input.replace("if (fog) {", "observe(&texture_t);\nif (fog) {"),
            input.replace("out->t = (s16) texture_t;", "observe(color);\nout->t = (s16) texture_t;"),
            input.replace("color = (u32)", "if (ready)\ncolor = (u32)"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &cs(BLUE_HEADER))
                .iter().all(|(family, _)| *family != cs(RED_TEXTURE)));
        }
    }




    #[test]
    fn exchanges_first_and_second_high_texture_halfwords() {
        let input = r#"void draw(int mode, const u16 *data) {
s16 firstS;
u16 firstT;
u16 firstWord;
u16 secondT;
struct { u16 value; } secondS;
switch (mode) {
case 4:
{
const u16 *words;
u32 secondWord;
words = data;
firstWord = words[2];
secondWord = words[1];
firstS = ((firstWord >> 8) * 0x10);
firstT = ((firstWord & 0xFF) * 0x10);
secondS.value = ((secondWord >> 8) * 0x10);
secondWord %= 256;
secondT = secondWord * 0x10;
out->s = (s16) firstS;
out->t = (s16) firstT;
out++;
out->s = (s16) secondS.value;
out->t = (s16) secondT;
}
break;
}
}
"#;
        let expected = input.replace("firstS = ((firstWord", "secondS.value = ((firstWord")
            .replace("secondS.value = ((secondWord", "firstS = ((secondWord")
            .replace("out->s = (s16) firstS;", "out->s = (s16) secondS.value;")
            .replace("out->s = (s16) secondS.value;\nout->t = (s16) secondT;", "out->s = (s16) firstS;\nout->t = (s16) secondT;");
        let header = format!("{BLUE_HEADER} typedef unsigned int u32;");
        let propose = |source: &str| variants(&cs(source), &cs("draw"), &cs(&header));
        assert!(propose(input).contains(&(cs(HIGH_TEXTURE_PAIR), cs(&expected))));
        for changed in [
            input.replace("u16 firstWord;", "s32 firstWord;"),
            input.replace("const u16 *words;", "const u32 *words;"),
            format!("const u32 *words;\n{}", input.replace("const u16 *words;", "{\nconst u16 *words;\n}")),
            format!("u32 secondWord;\n{}", input.replace("u32 secondWord;", "{\nu32 secondWord;\n}")),
            input.replace("firstS = ((firstWord", "secondWord = external;\nfirstS = ((firstWord"),
            input.replace("out++;", "observe(&secondS.value);\nout++;"),
            input.replace("out++;", "observe(firstS);\nout++;"),
            input.replace("secondWord %= 256;", "secondWord %= 512;"),
            input.replace("firstWord = words[2];", "if (mode)\nfirstWord = words[2];"),
            input.replace("firstWord = words[2];", "goto entry;\nfirstWord = words[2];")
                .replace("firstS = ((firstWord", "entry:\nfirstS = ((firstWord"),
        ] {
            assert!(!propose(&changed).iter().any(|(family, _)| *family == cs(HIGH_TEXTURE_PAIR)), "{changed}");
        }
    }

    #[test]
    fn reuses_a_red_halfword_across_an_independent_native_fog_arm() {
        let source = r#"void draw(int mode) {
u16 red;
u16 peerRed;
switch (mode) {
case 0:
{
red = (u16) ((u32) (packed & 0xF800) >> 8);
if (fog) {
alpha.value = (u8)((alpha.value * (((s16) red / 4) + 0xC0)) / 256);
}
out->rg = (s16) (((s32) (red << 0x10) >> 8) + green);
}
break;
case 1:
{
peerRed = (u16) ((u32) (other & 0xF800) >> 8);
out->rg = (s16) peerRed;
}
break;
}
}
"#;
        let expected = source
            .replace("red = (u16)", "peerRed = (u16)")
            .replace("(s16) red / 4", "(s16) peerRed / 4")
            .replace("(red <<", "(peerRed <<");
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs("typedef unsigned short u16;"))
                .into_iter().filter(|(family, _)| *family == cs(IDLE_FOG_RED))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(source), [(cs(IDLE_FOG_RED), cs(&expected))]);
        for invalid in [
            source.replace("u16 peerRed;", "volatile u16 peerRed;"),
            source.replace("if (fog) {", "if (fog) {\nobserve(&red);"),
            source.replace("if (fog) {", "if (fog) {\nobserve(peerRed);"),
            source.replace("out->rg = (s16) (((s32)", "entry:\nout->rg = (s16) (((s32)")
                .replace("case 1:\n{", "case 1:\n{\ngoto entry;"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn reuses_an_idle_green_halfword_for_an_inline_tail_argument() {
        let src = r#"static __inline__ void tail(Vertex *out, s16 s, s16 t, u16 r, u16 g, u16 b, u8 a, s16 z) {
out->rg = g;
}
void draw(int mode) {
u16 tailGreen;
u16 sharedGreen;
switch (mode) {
case 0:
{
tailGreen = (u16) ((u32) (color & 0x7E0) >> 3);
tail(out, s, t, red, tailGreen, blue, alpha, (s16) depth);
out++;
}
break;
case 1:
{
sharedGreen = (u16) ((u32) (peer & 0x7E0) >> 3);
out->rg = (s16) (red + sharedGreen);
}
break;
}
}
"#;
        let expected = src.replace("tailGreen =", "sharedGreen =")
            .replace("red, tailGreen, blue", "red, sharedGreen, blue");
        let header = "typedef signed short s16; typedef unsigned short u16; typedef unsigned int u32;";
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(TAIL_GREEN))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(src), [(cs(TAIL_GREEN), cs(&expected))]);
        for invalid in [
            src.replace("u16 g,", "u16 *g,"),
            src.replace("out++;", "other++;"),
            src.replace("out++;", "out++;\nescape(&tailGreen);"),
            src.replace("tail(out,","use(sharedGreen);\ntail(out,"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn cycles_two_native_blue_values_and_the_second_green() {
        let source = r#"void draw(int mode) {
u16 blue0;
s16 green1;
s16 blue1;
s16 texture;
switch (mode) {
case 0:
{
blue0 = (first & 0x1F) * 8;
red = (u16) ((u32) (second & 0xF800) >> 8);
green1 = (u16) ((u32) (second & 0x7E0) >> 3);
third = load();
blue1 = (second & 0x1F) * 8;
{
s32 high = ((s32) (blue0 << 0x10) >> 8);
out->ba = (s16) (high + alpha);
}
out++;
captured = (u16) blue1;
out->rg = (s16) (high + green1);
out->ba = (s16) (((s32) ((u32) captured << 0x10) >> 8) + alpha);
}
break;
case 1:
{
texture = M2C_FIELD(projected, u8 *, 6) * 0x10;
out->s = texture;
}
break;
}
}
"#;
        let expected = source
            .replace("blue0 = (first", "green1 = (first")
            .replace("green1 = (u16)", "texture = (u16)")
            .replace("blue1 = (second", "blue0 = (second")
            .replace("(blue0 <<", "(green1 <<")
            .replace("captured = (u16) blue1", "captured = (u16) blue0")
            .replace("high + green1", "high + texture");
        let header = "typedef signed short s16; typedef unsigned short u16;";
        let select = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(BLUE_GREEN_CYCLE))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(source), [(cs(BLUE_GREEN_CYCLE), cs(&expected))]);
        let pack_at_capture = |input: &str, blue: &str| {
            input
                .replace(&format!("captured = (u16) {blue}"), &format!("captured = ((s32) ({blue} << 0x10) >> 8)"))
                .replace("(((s32) ((u32) captured << 0x10) >> 8) + alpha)", "(captured + alpha)")
        };
        let packed = pack_at_capture(source, "blue1");
        let matching = |input: &str| {
            variants(&cs(input), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(PACKED_BLUE_GREEN_CYCLE))
                .collect::<Vec<_>>()
        };
        assert_eq!(matching(&packed), [(cs(PACKED_BLUE_GREEN_CYCLE), cs(&pack_at_capture(&expected, "blue0")))]);
        assert!(matching(&packed.replace("out++;", "use(&blue1);\nout++;")).is_empty());
        for invalid in [
            source.replace("s16 texture;", "volatile s16 texture;"),
            source.replace("out++;", "use(blue0);\nout++;"),
            source.replace("out++;", "use(&texture);\nout++;"),
            source.replace("blue1 = (second", "blue1 = (third"),
            source.replace("out++;", "first_store:\nout++;")
                .replace("case 1:\n{", "case 1:\n{\ngoto first_store;"),
        ] {
            assert!(select(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn moves_native_triangle_red_green_and_t_together() {
        let input = r#"typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *cursor;
static __inline__ void write_uv(s16 *sOut, s16 *tOut, s16 s, s16 t) {
    *sOut = s;
    *tOut = t;
}
void draw(int mode, u16 first, u16 second, u16 tex) {
u16 red;
s16 texture_t;
s16 green;
s16 peer_green;
switch (mode) {
case 1:
if (tex) {
red = (u16) ((u32) (first & 0xF800) >> 8);
texture_t = ((tex & 0xFF) * 0x10);
green = (u16) ((u32) (second & 0x7E0) >> 3);
{
s32 high = ((s32) (red << 0x10) >> 8);
cursor->rg = (s16) (high + first);
}
cursor++;
write_uv(&cursor->s, &cursor->t, first, texture_t);
{
s32 high = ((s32) (first << 0x10) >> 8);
cursor->rg = (s16) (high + green);
}
}
break;
case 2:
if (tex) {
peer_green = (u16) ((u32) (second & 0x7E0) >> 3);
write_uv(&cursor->s, &cursor->t, first, second);
{
s32 high = ((s32) ((u32)(u16)first << 0x10) >> 8);
cursor->rg = (s16) (high + peer_green);
}
}
break;
default:
break;
}
}
"#;
        let header = cs("typedef unsigned short u16; typedef signed short s16; typedef int s32; typedef unsigned int u32;");
        let expected = input
            .replace("\nred = ", "\ntexture_t = ")
            .replace("(red <<", "(texture_t <<")
            .replace("\ntexture_t = ((", "\ngreen = ((")
            .replace(", first, texture_t);", ", first, green);")
            .replace("\ngreen = (u16)", "\npeer_green = (u16)")
            .replace("high + green);", "high + peer_green);");
        let generate = |source: &str| {
            variants(&cs(source), &cs("draw"), &header)
                .into_iter().filter(|(family, _)| *family == cs(RED_GREEN_T))
                .collect::<Vec<_>>()
        };
        assert_eq!(generate(input), [(cs(RED_GREEN_T), cs(&expected))]);
        for invalid in [
            input.replace("*tOut = t;", "*tOut = s;"),
            input.replace("s16 peer_green;", "unsigned char peer_green;"),
            input.replace("case 1:", "case 1:\n*(&peer_green) = 0;"),
            input.replace("second & 0x7E0", "second & 0x3E0"),
            input.replace("switch (mode) {", "goto skip;\nswitch (mode) {")
                .replace("cursor++;\n", "skip:\ncursor++;\n"),
        ] {
            assert!(generate(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn cycles_native_red_green_and_texture_carriers() {
        let input = r#"void draw(int mode) {
u16 red;
s16 green;
s16 texture;
switch (mode) {
case 0:
{
red = (u16) ((u32) (first & 0xF800) >> 8);
green = (u16) ((u32) (second & 0x7E0) >> 3);
texture = ((uv & 0xFF) * 0x10);
{
s32 high = ((s32) (red << 0x10) >> 8);
out->rg = (s16) (high + firstGreen);
}
out++;
{
s32 high = ((s32) (otherRed << 0x10) >> 8);
out->rg = (s16) (high + green);
}
out->t = (s16) texture;
}
break;
case 1:
{
red = other;
green = depth;
out->rg = (s16) red;
out->z = (s16) (green);
}
break;
}
}
"#;
        let expected = input.replace("red = (u16)", "green = (u16)")
            .replace("green = (u16) ((u32) (second", "texture = (u16) ((u32) (second")
            .replace("texture = ((uv", "red = ((uv")
            .replace("(red <<", "(green <<")
            .replace("(high + green)", "(high + texture)")
            .replace("(s16) texture;", "(s16) red;");
        let propose = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER));
        assert!(propose(input).contains(&(cs(RED_GREEN_TEXTURE), cs(&expected))));
        for changed in [
            input.replace("texture = ((uv & 0xFF)", "texture = ((uv & 0xFFFF)"),
            input.replace("out++;", "observe(green);\nout++;"),
            input.replace("out++;", "observe(&texture);\nout++;"),
            input.replace("red = other;\n", ""),
            input.replace("green = (u16)", "if (mode)\ngreen = (u16)"),
            input.replace("out++;", "entry:\nout++;").replace("red = other;", "goto entry;\nred = other;"),
        ] {
            assert!(!propose(&changed).iter().any(|(family, _)| *family == cs(RED_GREEN_TEXTURE)), "{changed}");
        }
    }

    #[test]
    fn exchanges_u16_record_and_scalar_for_a_split_texture_word() {
        let input = r#"void draw(int mode) {
u16 high;
struct { u16 value; } low;
switch (mode) {
case 4:
{
raw = words[1];
high = ((raw >> 8) * 0x10);
raw %= 256;
low.value = raw * 0x10;
out->s = (s16) high;
out->t = (s16) low.value;
}
break;
case 6:
{
high = other;
out->rg = (s16) high;
}
break;
}
}
"#;
        let expected = input.replace("high = ((raw", "low.value = ((raw")
            .replace("low.value = raw", "high = raw")
            .replace("out->s = (s16) high;", "out->s = (s16) low.value;")
            .replace("out->t = (s16) low.value;", "out->t = (s16) high;");
        let propose = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER));
        assert!(propose(input).contains(&(cs(RED_TEXTURE), cs(&expected))));
        for changed in [
            input.replace("u16 high;", "s16 high;"),
            input.replace("struct { u16 value; } low;", "struct { u16 value; u16 extra; } low;"),
            input.replace("out->s =", "observe(&low.value);\nout->s ="),
            input.replace("out->s =", "observe(high);\nout->s ="),
            input.replace("out->t =", "otherOut->t ="),
            input.replace("raw %= 256;", "raw %= 512;"),
            input.replace("raw = words[1];", "raw = words[1];\nif (mode)"),
            input.replace("out->s =", "entry:\nout->s =")
                .replace("high = other;", "goto entry;\nhigh = other;"),
        ] {
            assert!(!propose(&changed).iter().any(|(family, _)| *family == cs(RED_TEXTURE)), "{changed}");
        }
    }
    #[test]
    fn exchanges_a_private_red_record_member_with_later_texture_t() {
        let input = BLUE_INPUT
            .replace("u16 blue;", "struct { u16 value; } red;")
            .replace("blue = (rgb & 0x1F) * 8;", "red.value = (u16) ((u32) (rgb & 0xF800) >> 8);")
            .replace("blue = (other & 0x1F) * 8;", "red.value = (u16) ((u32) (other & 0xF800) >> 8);")
            .replace("(blue <<", "(red.value <<")
            .replace("out->ba = (s16) (high + alpha);", "out->rg = (s16) (high + green);")
            .replace("payload(&out->ba, &out->rg, blue,", "payload(&out->ba, &out->rg, red.value,");
        let expected = input.replace("red.value = (u16) ((u32) (rgb", "coordinate = (u16) ((u32) (rgb")
            .replace("coordinate = ((texture", "red.value = ((texture")
            .replace("(red.value <<", "(coordinate <<")
            .replace("out->t = (s16) coordinate;", "out->t = (s16) red.value;");
        let children = variants(&cs(&input), &cs("draw"), &cs(BLUE_HEADER));
        assert!(children.contains(&(cs(RED_TEXTURE), cs(&expected))));
        for changed in [
            input.replace("out++;", "observe(&red.value);
out++;"),
            input.replace("out++;", "observe(&red);
out++;"),
            input.replace("out++;", "record = red;
out++;"),
            input.replace("struct { u16 value; } red;", "struct { u8 value; } red;"),
            input.replace("red.value = (u16) ((u32) (other & 0xF800) >> 8);
", ""),
        ] {
            assert!(!variants(&cs(&changed), &cs("draw"), &cs(BLUE_HEADER))
                .iter().any(|(family, _)| family == &cs(RED_TEXTURE)), "{changed}");
        }
    }

    #[test]
    fn exchanges_green_and_a_bounded_high_texture_byte_in_the_tail() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\ns16 coordinate;\nu16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ntexture = load(word);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "coordinate = (texture >> 8) * 0x10;\n",
            "out->rg = (s16) (high + green);\n",
            "out++;\ntail(out, coordinate, t, r, g, b, a, (s16) depth);\n}\nbreak;\n",
            "case 2:\n{\ngreen = value;\ncoordinate = other;\n",
            "out->rg = green;\nout->s = normalize(coordinate);\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("green = (u16)", "coordinate = (u16)")
            .replace("coordinate = (texture", "green = (texture")
            .replace("high + green", "high + coordinate")
            .replace("tail(out, coordinate,", "tail(out, green,");
        let proposals = |source: &str, header: &str| variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input, BLUE_HEADER), vec![cs(&expected)]);
        for changed in [
            input.replace("u16 texture;", "s16 texture;"),
            input.replace("out++;", "observe(&coordinate);\nout++;"),
            input.replace("out++;", "emit(green);\nout++;"),
            input.replace("coordinate = other;\n", ""),
        ] {
            assert!(proposals(&changed, BLUE_HEADER).is_empty(), "{changed}");
        }
        let hidden_address = format!("{BLUE_HEADER}\n#define tail(o, s, t, r, g, b, a, z) inspect(&s)\n");
        assert!(proposals(input, &hidden_address).is_empty());
    }

    #[test]
    fn exchanges_green_and_a_later_low_texture_byte() {
        let input = concat!(
            "void draw(int mode) {\ns16 green;\nu16 coordinate;\ns16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ngreen = (u16) ((u32) (color & 0x7E0) >> 3);\n",
            "coordinate = ((texture & 0xFF) * 0x10);\n",
            "out->rg = (s16) (high + green);\n",
            "out->z = depth;\nout->t = (s16) coordinate;\n}\nbreak;\n",
            "case 2:\n{\ngreen = value;\ncoordinate = other;\n",
            "out->rg = green;\nout->t = coordinate;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("green = (u16)", "coordinate = (u16)")
            .replace("coordinate = ((texture", "green = ((texture")
            .replace("high + green", "high + coordinate")
            .replace("out->t = (s16) coordinate;", "out->t = (s16) green;");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        for changed in [
            input.replace("texture & 0xFF", "texture & 0xFFFF"),
            input.replace("* 0x10);", "* 0x100);"),
            input.replace("out->t = (s16) coordinate;", "out->s = (s16) coordinate;"),
            input.replace("out->z = depth;", "inspect(&coordinate);"),
            input.replace("coordinate = other;\n", ""),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn exchanges_green_and_an_earlier_low_texture_byte() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\ns16 coordinate;\nu16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ncoordinate = ((texture & 0xFF) * 0x10);\n",
            "green = (u16) ((u32) (color & 0x7E0) >> 3);\n",
            "out->t = (s16) coordinate;\nout++;\nout->rg = (s16) (high + green);\n}\nbreak;\n",
            "case 2:\n{\ngreen = value;\ncoordinate = other;\n",
            "out->rg = green;\nout->t = coordinate;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("coordinate = ((texture", "green = ((texture")
            .replace("green = (u16)", "coordinate = (u16)")
            .replace("out->t = (s16) coordinate;", "out->t = (s16) green;")
            .replace("high + green", "high + coordinate");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        for changed in [
            input.replace("out++;", "inspect(&green);\nout++;"),
            input.replace("out++;", "emit(coordinate);\nout++;"),
            input.replace("coordinate = ((texture", "if (visible) coordinate = ((texture"),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn exchanges_green_and_blue_used_in_separate_vertex_stores() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\ns16 blue;\nswitch (mode) {\n",
            "case 1:\n{\ngreen = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "blue = (other & 0x1F) * 8;\n",
            "out->rg = (s16) (red + green);\nout++;\n",
            "{\ns32 packed = ((s32) (blue << 0x10) >> 8);\n",
            "out->ba = (s16) (packed + alpha);\n}\n}\nbreak;\n",
            "case 2:\n{\ngreen = a;\nblue = b;\nout->rg = green;\nout->ba = blue;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("green = (u16)", "blue = (u16)")
            .replace("blue = (other", "green = (other")
            .replace("red + green", "red + blue")
            .replace("blue << 0x10", "green << 0x10");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_BLUE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        for changed in [
            input.replace("u16 green;", "volatile u16 green;"),
            input.replace("out++;", "observe(&blue);\nout++;"),
            input.replace("green = a;\n", ""),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn exchanges_two_bounded_blue_halfwords_in_one_switch_arm() {
        let input = concat!(
            "void draw(int mode) {\nu16 firstBlue;\ns16 secondBlue;\nswitch (mode) {\n",
            "case 1:\n{\nfirstBlue = (word & 0x1F) * 8;\nsecondBlue = (other & 0x1F) * 8;\n",
            "{\ns32 high = ((s32) (firstBlue << 0x10) >> 8);\n",
            "out->ba = (s16) (high + alpha);\n}\nout++;\n",
            "{\ns32 high = ((s32) (secondBlue << 0x10) >> 8);\n",
            "out->ba = (s16) (high + alpha);\n}\n}\nbreak;\n",
            "case 2:\n{\nfirstBlue = a;\nsecondBlue = b;\n",
            "out->ba = firstBlue + secondBlue;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("firstBlue = (word", "secondBlue = (word")
            .replace("secondBlue = (other", "firstBlue = (other")
            .replace("firstBlue << 0x10", "swap << 0x10")
            .replace("secondBlue << 0x10", "firstBlue << 0x10")
            .replace("swap << 0x10", "secondBlue << 0x10");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter().filter(|(family, _)| family == &cs(BLUE_BLUE)).collect::<Vec<_>>();
        assert_eq!(proposals(input), [(cs(BLUE_BLUE), cs(&expected))]);
        for invalid in [
            input.replace("u16 firstBlue;", "volatile u16 firstBlue;"),
            input.replace("out++;", "observe(secondBlue);\nout++;"),
            input.replace("out++;", "observe(&firstBlue);\nout++;"),
            input.replace("firstBlue = a;\n", ""),
            input.replace("firstBlue = (word", "firstBlue = (word + 0x100"),
        ] {
            assert!(proposals(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn exchanges_green_in_a_signed_halfword_with_a_cast_red_decode() {
        let input = concat!(
            "void draw(int mode) {\ns16 green;\nu16 red;\nswitch (mode) {\n",
            "case 1:\n{\ngreen = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "red = (u16) ((u32) (other & 0xF800) >> 8);\n",
            "out->rg = (s16) (high + green);\nout++;\n",
            "{\ns32 packed = ((s32) (red << 0x10) >> 8);\n",
            "out->rg = (s16) (packed + low);\n}\n}\nbreak;\n",
            "case 2:\n{\ngreen = a;\nred = b;\nout->rg = green + red;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("green = (u16) ((u32) (word", "red = (u16) ((u32) (word")
            .replace("red = (u16) ((u32) (other", "green = (u16) ((u32) (other")
            .replace("high + green", "high + red")
            .replace("red << 0x10", "green << 0x10");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(EXCHANGE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        assert!(proposals(&input.replace("s16 green;", "volatile s16 green;")).is_empty());
        assert!(proposals(&input.replace("out++;", "observe(&red);\nout++;")).is_empty());
    }

    #[test]
    fn exchanges_a_signed_red_and_green_from_the_same_packed_word() {
        let input = concat!(
            "void draw(int mode) {\ns16 red;\nu16 green;\nswitch (mode) {\n",
            "case 1:\n{\nred = (u16) ((u32) (word & 0xF800) >> 8);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "{\ns32 packed = ((s32) (red << 0x10) >> 8);\n",
            "out->rg = (s16) (packed + green);\n}\n}\nbreak;\n",
            "case 2:\n{\ngreen = a;\nred = b;\nout->rg = green + red;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("red = (u16) ((u32) (word & 0xF800", "green = (u16) ((u32) (word & 0xF800")
            .replace("green = (u16) ((u32) (word & 0x7E0", "red = (u16) ((u32) (word & 0x7E0")
            .replace("red << 0x10", "green << 0x10")
            .replace("packed + green", "packed + red");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(EXCHANGE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        for changed in [
            input.replace("word & 0x7E0", "other & 0x7E0"),
            input.replace("packed + green", "other + green"),
            input.replace("s16 red;", "volatile s16 red;"),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn exchanges_green_with_a_texture_coordinate_read_by_an_earlier_vertex() {
        let input = concat!(
            "void draw(int mode) {\ns16 green;\ns16 coordinate;\nu16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ntexture = load(word);\n",
            "green = (u16) ((u32) (word & 0x7E0) >> 3);\n",
            "coordinate = ((texture >> 8) * 0x10);\n",
            "out->s = (s16) coordinate;\nout++;\n",
            "out->rg = (s16) (high + green);\n}\nbreak;\n",
            "case 2:\n{\ngreen = value;\ncoordinate = other;\n",
            "out->rg = green;\nout->s = normalize(coordinate);\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("green = (u16)", "coordinate = (u16)")
            .replace("coordinate = ((texture", "green = ((texture")
            .replace("out->s = (s16) coordinate;", "out->s = (s16) green;")
            .replace("high + green", "high + coordinate");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        assert!(proposals(&input.replace("u16 texture;", "s16 texture;")).is_empty());
        assert!(proposals(&input.replace("out++;", "touch(&coordinate);\nout++;")).is_empty());

        let scalar = |source: &str| source.replace("out->s = (s16)", "*(s16 *)((u8 *)out + 8) = (s16)");
        let scalar_input = scalar(input);
        assert_eq!(proposals(&scalar_input), vec![cs(&scalar(&expected))]);
        assert!(proposals(&scalar_input.replace("out + 8", "out + 10")).is_empty());
        assert!(proposals(&scalar_input.replace("u16 texture;", "s16 texture;")).is_empty());
    }

    #[test]
    fn exchanges_blue_with_green_passed_to_a_later_vertex() {
        let input = concat!(
            "void draw(int mode) {\nu16 green;\ns16 blue;\nswitch (mode) {\n",
            "case 1:\n{\nblue = (first & 0x1F) * 8;\n",
            "green = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "{\ns32 packed = ((s32) (blue << 0x10) >> 8);\n",
            "out->ba = (s16) (packed + alpha);\n}\nout++;\n",
            "tail(out, s, t, red, green, other, opacity, (s16) depth);\n}\nbreak;\n",
            "case 2:\n{\ngreen = a;\nblue = b;\nout->rg = green;\nout->ba = blue;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("blue = (first", "green = (first")
            .replace("green = (u16)", "blue = (u16)")
            .replace("blue << 0x10", "green << 0x10")
            .replace("red, green, other", "red, blue, other");
        let proposals = |source: &str, header: &str| variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_BLUE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input, BLUE_HEADER), vec![cs(&expected)]);
        let rebound = format!("{BLUE_HEADER}\n#define tail(o, s, t, r, g, b, a, z) observe(&g)\n");
        assert!(proposals(input, &rebound).is_empty());
        assert!(proposals(&input.replace("out++;", "observe(&green);\nout++;"), BLUE_HEADER).is_empty());
    }

    #[test]
    fn exchanges_green_with_an_earlier_high_texture_byte() {
        let input = concat!(
            "void draw(int mode) {\ns16 green;\ns16 coordinate;\nu16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ntexture = load(word);\ncoordinate = ((texture >> 8) * 0x10);\n",
            "green = (u16) ((u32) (color & 0x7E0) >> 3);\n",
            "*(s16 *)((u8 *)out + 8) = (s16) coordinate;\n",
            "out->rg = (s16) (high + green);\n}\nbreak;\n",
            "case 2:\n{\ngreen = value;\ncoordinate = other;\n",
            "out->rg = green;\nout->s = coordinate;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("coordinate = ((texture", "green = ((texture")
            .replace("green = (u16)", "coordinate = (u16)")
            .replace("+ 8) = (s16) coordinate;", "+ 8) = (s16) green;")
            .replace("high + green", "high + coordinate");
        let proposals = |source: &str| variants(&cs(source), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(GREEN_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input), vec![cs(&expected)]);
        let member = input.replace("*(s16 *)((u8 *)out + 8)", "out->s");
        let expected_member = expected.replace("*(s16 *)((u8 *)out + 8)", "out->s");
        assert_eq!(proposals(&member), vec![cs(&expected_member)]);
        assert!(proposals(&member.replace("out->s = (s16) coordinate;", "out->t = (s16) coordinate;")).is_empty());
        let helper = concat!(
            "static __inline__ void writeTriangleUv(s16 *sOut, s16 *tOut, s16 s, s16 t) {\n",
            "    *sOut = s;\n    *tOut = t;\n}\n",
        );
        let call = "writeTriangleUv(&out->s, &out->t, coordinate, texture);";
        let addressed = format!("{helper}{}", member.replace("out->s = (s16) coordinate;", call));
        let expected_addressed = format!("{helper}{}",
            expected_member.replace("out->s = (s16) green;", &call.replace("coordinate", "green")));
        assert_eq!(proposals(&addressed), vec![cs(&expected_addressed)]);
        for changed in [
            addressed.replace("*sOut = s;", "*sOut = t;"),
            addressed.replace("&out->t", "&other->t"),
            addressed.replace("coordinate, texture", "texture, coordinate"),
            addressed.replace("void draw", "#define writeTriangleUv(a,b,c,d) observe(&c)\nvoid draw"),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }

        for changed in [
            input.replace("u16 texture;", "s16 texture;"),
            input.replace("(u8 *)out + 8", "(u8 *)out + 10"),
            input.replace("out->rg = (s16)", "observe(&green);\nout->rg = (s16)"),
            input.replace("coordinate = ((texture", "if (visible) coordinate = ((texture"),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn exchanges_blue_passed_to_a_payload_with_a_later_high_texture_byte() {
        let input = concat!(
            "void draw(int mode) {\nu16 blue;\ns16 coordinate;\nu16 texture;\nswitch (mode) {\n",
            "case 1:\n{\ntexture = load(word);\nblue = (color & 0x1F) * 8;\n",
            "coordinate = (texture >> 8) * 0x10;\n",
            "payload(&out->ba, &out->rg, blue, opacity.value, red, green);\nout++;\n",
            "out->s = (s16) coordinate;\n}\nbreak;\n",
            "case 2:\n{\nblue = a;\ncoordinate = b;\nout->ba = blue;\nout->s = coordinate;\n}\nbreak;\n}\n}\n",
        );
        let expected = input
            .replace("blue = (color", "coordinate = (color")
            .replace("coordinate = (texture", "blue = (texture")
            .replace("blue, opacity.value", "coordinate, opacity.value")
            .replace("out->s = (s16) coordinate;", "out->s = (s16) blue;");
        let proposals = |source: &str, header: &str| variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .filter(|(family, _)| family == &cs(BLUE_TEXTURE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(input, BLUE_HEADER), vec![cs(&expected)]);
        for changed in [
            input.replace("u16 texture;", "s16 texture;"),
            input.replace("&out->rg", "&other->rg"),
            input.replace("out++;", "observe(&blue);\nout++;"),
        ] {
            assert!(proposals(&changed, BLUE_HEADER).is_empty(), "{changed}");
        }
        let hidden = format!("{BLUE_HEADER}\n#define payload(ba, rg, b, a, r, g) observe(&b)\n");
        assert!(proposals(input, &hidden).is_empty());
    }

    #[test]
    fn reuses_a_blue_halfword_from_other_switch_arms() {
        let source = concat!(
            "void draw(int mode) {\ns16 shared;\nswitch (mode) {\n",
            "case 1:\n{\nif (visible) {\ns16 local;\n",
            "local = (s16)((first & 0x1F) << 3);\n",
            "{\ns32 packed = ((s32) (local << 0x10) >> 8);\n",
            "out->ba = (s16) (packed + opacity);\n}\n}\n}\nbreak;\n",
            "case 2:\n{\nshared = ((second & 0x1F) * 8);\nout->ba = shared;\n}\nbreak;\n",
            "case 3:\n{\nshared = (third & 0x1F) * 8;\nout->ba = shared;\n}\nbreak;\n}\n}\n",
        );
        let expected = source
            .replace("s16 local;\n", "")
            .replace("local = (s16)", "shared = (s16)")
            .replace("local << 0x10", "shared << 0x10");
        let proposals = |input: &str| variants(&cs(input), &cs("draw"), &cs(BLUE_HEADER))
            .into_iter()
            .filter(|(family, _)| family == &cs(REUSE_SCOPED_BLUE))
            .map(|(_, child)| child)
            .collect::<Vec<_>>();
        assert_eq!(proposals(source), vec![cs(&expected)]);

        let peer = "shared = (third & 0x1F) * 8;\n";
        let wrapped = "do {\nshared = (third & 0x1F) * 8;\n} while (0);\n";
        assert_eq!(
            proposals(&source.replace(peer, wrapped)),
            vec![cs(&expected.replace(peer, wrapped))]
        );
        for invalid in [
            wrapped.replace("while (0)", "while (more)"),
            format!("if (ready)\n{wrapped}"),
            wrapped.replace("do {\n", "do {\nif (ready) break;\n"),
            wrapped.replace("do {\n", "goto packed;\ndo {\n").replace(
                "} while (0);\n",
                "} while (0);\npacked:\n",
            ),
        ] {
            assert!(proposals(&source.replace(peer, &invalid)).is_empty(), "{invalid}");
        }

        // Both halfwords preserve the original 0..248 through promotion.
        let unsigned = source
            .replace("s16 local;", "u16 local;")
            .replace("(s16)((first & 0x1F) << 3)", "((first & 0x1F) * 8)");
        let expected_unsigned = expected.replace("(s16)((first & 0x1F) << 3)", "((first & 0x1F) * 8)");
        assert_eq!(proposals(&unsigned), vec![cs(&expected_unsigned)]);
        for changed in [
            unsigned.replace("first & 0x1F", "first & 0xFFFF"),
            unsigned.replace("* 8);", "* 0x1000);"),
            unsigned.replace("u16 local;", "volatile u16 local;"),
            source.replace("s16 local;", "volatile s16 local;"),
            source.replace("s32 packed =", "observe(&local);\ns32 packed ="),
            source.replace("shared = (third & 0x1F) * 8;\n", ""),
            source.replace("s16 local;\n", "s16 local;\nemit(shared);\n"),
        ] {
            assert!(proposals(&changed).is_empty(), "{changed}");
        }
    }

}
