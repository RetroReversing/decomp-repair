//! Reuse a decoded color halfword in a separate switch arm.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_rgb565_shade_across_switch_arms";
const EXCHANGE: &str = "exchange_native_red_green_carriers";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, EXCHANGE],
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
    if !contains(source, " & 0xF800") && !contains(source, " & 0x7E0") {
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
    let private = |id: &[char]| {
        available.contains_key(id)
            && !macro_mentions(&spelling(id))
            && !address_taken(body, id)
            && super::loaded_byte_repairs::declarators(body, id).len() == 1
            && !super::loaded_byte_repairs::complex_declarator(body, id)
    };
    let red_decode = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let mut exchanges = Vec::new();
    let allow_exchange = !body.contains(&'#');
    let mut children = Vec::new();
    let mut alternate_greens = Vec::new();
    for decoded in &decodes {
        let role = spelling(&decoded.role);
        if !private(&decoded.role) {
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

        let red_writes = if !decoded.red && allow_exchange && exchanges.len() < 8 {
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
                    if red == decoded.role || !private(red) {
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
    children.extend(alternate_greens);
    children.extend(exchanges);
    children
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
    let name = spelling(role);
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
}
