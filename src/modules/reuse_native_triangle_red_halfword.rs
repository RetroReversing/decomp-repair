//! Reuse the established third-red halfword for native triangle emission.
//! Each native triangle's decoded red channel is bounded by its RGB565 mask,
//! and its only read packs the channel into an output halfword.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_native_triangle_red_halfword";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

pub(super) fn unbraced_arms(clean: &[char], start: usize, end: usize) -> Vec<Scope> {
    let switch = re(r"\bswitch\s*\(\s*[A-Za-z_]\w*\s*\)\s*\{");
    let switches: BTreeSet<_> = finditer(&switch, clean, start, end)
        .iter().map(|hit| span(hit, 0).1 - 1).collect();
    let label = re_m(r"^[ \t]*(?:case[ \t]+(?:[0-9]+|0x[0-9A-Fa-f]+)|default):");
    let entries: Vec<_> = finditer(&label, clean, start, end).iter().filter_map(|hit| {
        let (lo, hi) = span(hit, 0);
        let parent = enclosing_block(clean, lo as isize, start as isize)? as usize;
        switches.contains(&parent).then_some((lo, hi, parent))
    }).collect();
    let mut arms = Vec::new();
    for (index, &(_, arm_start, parent)) in entries.iter().enumerate() {
        let arm_end = entries.get(index + 1).filter(|next| next.2 == parent)
            .map(|next| next.0).or_else(|| close(clean, parent, '{', '}'));
        let Some(arm_end) = arm_end else { continue };
        let body = spelling(&clean[arm_start..arm_end]);
        if !body.trim_start().starts_with('{') && body.trim_end().ends_with("break;") {
            arms.push((arm_start, arm_end, parent));
        }
    }
    arms
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->fields.indices[0]") || !contains(source, " & 0xF800") {
        return vec![];
    }
    let Some(function) = view(source, name) else { return vec![] };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let Some(mut arms) = switch_arms(clean, start, end) else { return vec![] };
    arms.extend(unbraced_arms(clean, start, end));
    let assignments = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(\(u32\) \(({IDENT}) & 0xF800\) >> 8\);\r?$"
    ));
    let writes = finditer(&assignments, clean, start, end);
    let scalar = re_m(&format!(r"^[ \t]*(u16|u32) ({IDENT});\r?$"));
    let declarations = finditer(&scalar, clean, start, end);
    let mut prospective = Vec::<(Scope, Span, Span, Span)>::new();
    for write in &writes {
        let variable = spelling(group(clean, write, 1));
        let color_word = spelling(group(clean, write, 2));
        let target = span(write, 1);
        let Some(arm) = arm_at(&arms, target.0) else { continue };
        let wide = declarations.iter().any(|decl| {
            spelling(group(clean, decl, 1)) == "u32"
                && spelling(group(clean, decl, 2)) == variable
                && span(decl, 0).0 < arm.0
        });
        let mesh_word = re_m(&format!(
            r"^[ \t]*{color_word} = M2C_FIELD\([^;\r\n]*->fields\.indices\[0\][^;\r\n]*, u16 \*, 6\);\r?$"
        ));
        if !wide || finditer(&mesh_word, clean, arm.0, target.0).len() != 1 {
            continue;
        }
        let pack = re_m(&format!(
            r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({variable}) << 0x10\) >> 8\);\r?$"
        ));
        let local_uses = finditer(&re(&format!(r"\b{variable}\b")), clean, arm.0, arm.1);
        let packs = finditer(&pack, clean, target.1, arm.1);
        if local_uses.len() != 2 || packs.len() != 1 {
            continue;
        }
        let read = span(&packs[0], 1);
        let Some(lifetime) = initialized_region(clean, arm, target.0, read.0) else { continue };
        prospective.push((arm, target, read, lifetime));
    }
    let mut found = Vec::new();
    for halfword in &declarations {
        if spelling(group(clean, halfword, 1)) != "u16" {
            continue;
        }
        let variable = spelling(group(clean, halfword, 2));
        let writes_in = writes.iter().filter(|hit| spelling(group(clean, hit, 1)) == variable);
        let emit = re_m(&format!(
            r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ \(\(s32\) \({variable} << 0x10\) >> 8\)\);\r?$"
        ));
        let mut overlays = BTreeSet::new();
        let mut regions = Vec::new();
        for hit in writes_in {
            let at = span(hit, 1).0;
            let Some(arm) = arm_at(&arms, at) else { continue };
            if span(halfword, 0).0 >= arm.0 {
                continue;
            }
            let emits = finditer(&emit, clean, at, arm.1);
            let [output] = emits.as_slice() else { continue };
            if let Some(region) = initialized_region(clean, arm, at, span(output, 0).0) {
                overlays.insert(arm);
                regions.push(region);
            }
        }
        if overlays.len() < 2 {
            continue;
        }
        let token = re(&format!(r"\b{variable}\b"));
        let addresses = re(&format!(r"(?<![&])&\s*{variable}\b"));
        if addresses.search(&clean[start..end], 0).is_some() {
            continue;
        }
        let mut edits = Vec::new();
        let mut used = BTreeSet::new();
        for (arm, target, read, lifetime) in &prospective {
            if overlays.contains(arm) || used.contains(arm)
                || !overlays.iter().all(|other| other.2 == arm.2)
                || !finditer(&token, clean, arm.0, arm.1).is_empty()
            {
                continue;
            }
            let mut alive = regions.clone();
            alive.push(*lifetime);
            if !jumps_stay_in_arm(clean, start, end, &arms, &overlays, *arm, &alive) {
                continue;
            }
            used.insert(*arm);
            edits.push((target.0, target.1, cs(&variable)));
            edits.push((read.0, read.1, cs(&format!("(u32){variable}"))));
        }
        if edits.len() >= 4 {
            found.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    found
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_native_triangle_red_halfword.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = concat!(
        "void f(int kind) {\nu16 overlayRed;\nu32 nativeRed;\nswitch (kind) {\n",
        "case 1:\n{\ncolorOne = M2C_FIELD(face->fields.indices[0] * 8 + mesh, u16 *, 6);\n",
        "nativeRed = ((u32) (colorOne & 0xF800) >> 8);\n",
        "s32 packedFirst = ((s32) (nativeRed << 0x10) >> 8);\n",
        "out->rg = (s16) (packedFirst + green);\n}\nbreak;\n",
        "case 2:\nif (count > 0) {\ncolorTwo = M2C_FIELD(face->fields.indices[0] * 8 + mesh, u16 *, 6);\n",
        "nativeRed = ((u32) (colorTwo & 0xF800) >> 8);\n",
        "s32 packedSecond = ((s32) (nativeRed << 0x10) >> 8);\n",
        "out->rg = (s16) (packedSecond + green);\n}\nbreak;\n",
        "case 3:\n{\noverlayRed = ((u32) (shadeA & 0xF800) >> 8);\n",
        "out->rg = (s16) (green + ((s32) (overlayRed << 0x10) >> 8));\n}\nbreak;\n",
        "case 4:\n{\noverlayRed = ((u32) (shadeB & 0xF800) >> 8);\n",
        "out->rg = (s16) (green + ((s32) (overlayRed << 0x10) >> 8));\n}\nbreak;\n}\n}"
    );

    #[test]
    fn carries_the_red_halfword_through_both_triangles() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert_eq!(child.matches("(u32)overlayRed << 0x10").count(), 2);
        assert!(!child.contains("nativeRed = "));
    }

    #[test]
    fn rejects_incoming_jumps_and_escaped_halfword_slots() {
        let jump = SOURCE.replace("case 3:\n{", "case 3:\n{\ngoto entered;")
            .replace("s32 packedFirst", "entered:\ns32 packedFirst");
        let escape = SOURCE.replace("switch (kind)", "touch(&overlayRed);\nswitch (kind)");
        assert!(variants(&cs(&jump), &cs("f")).is_empty());
        assert!(variants(&cs(&escape), &cs("f")).is_empty());
    }
}
