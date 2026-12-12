//! Use the primary red channel for the tint's two reads when both locals
//! receive the same bounded RGB565 value. The primary channel's consumers
//! use only its low halfword, so its storage can be narrowed.
use std::collections::BTreeSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{arm_at, initialized_region, jumps_stay_in_arm, switch_arms, Scope};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "reuse_tinted_red_with_primary_halfword";
type Text = Vec<char>;
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 127,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

fn writes_and_reads_in_arm(
    clean: &[char],
    token: &crate::pyre::Regex,
    write: &crate::pyre::Regex,
    packed: &crate::pyre::Regex,
    arm: Scope,
) -> Option<(usize, usize)> {
    let mentions = finditer(token, clean, arm.0, arm.1);
    let assignments = finditer(write, clean, arm.0, arm.1);
    let reads = finditer(packed, clean, arm.0, arm.1);
    if mentions.len() != 2 || assignments.len() != 1 || reads.len() != 1 {
        return None;
    }
    initialized_region(clean, arm, span(&assignments[0], 1).0, span(&reads[0], 1).0)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, " & 0xF800") || !contains(source, " / 4) + 0xC0") {
        return vec![];
    }
    let Some(body) = view(source, name) else { return vec![] };
    let clean = &body.clean;
    let (start, end) = (body.opening, body.end);
    let Some(mut arms) = switch_arms(clean, start, end) else { return vec![] };
    arms.extend(unbraced_arms(clean, start, end));
    let duplicate = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(u32\) \(({id}) & 0xF800\) >> 8;\r?\n",
        r"([ \t]*({id}) = \(\(u32\) \(\2 & 0xF800\) >> 8\);\r?\n)"
    ),id=IDENT));
    let mut out = Vec::new();
    for hit in finditer(&duplicate, clean, start, end) {
        let tint = spelling(group(clean, &hit, 1));
        let primary = spelling(group(clean, &hit, 4));
        if tint == primary {
            continue;
        }
        let assigned = span(&hit, 1);
        let remove = span(&hit, 3);
        let Some(arm) = arm_at(&arms, assigned.0) else { continue };
        let tint_decl = re_m(&format!(r"^[ \t]*u16 ({tint});\r?$"));
        let base_decl = re_m(&format!(r"^[ \t]*(u32) ({primary});\r?$"));
        let tint_declarations = finditer(&tint_decl, clean, start, arm.0);
        let base_declarations = finditer(&base_decl, clean, start, arm.0);
        if tint_declarations.len() != 1 || base_declarations.len() != 1 {
            continue;
        }
        let tint_token = re(&format!(r"\b{tint}\b"));
        let base_token = re(&format!(r"\b{primary}\b"));
        let quarter = re(&format!(r"\(s16\)\s*({tint}) / 4\) \+ 0xC0"));
        let tint_pack = re(&format!(r"\(({tint}) << 0x10\)"));
        let quarters = finditer(&quarter, clean, remove.1, arm.1);
        let tint_packs = finditer(&tint_pack, clean, remove.1, arm.1);
        if quarters.len() != 1 || tint_packs.len() != 1
            || finditer(&tint_token, clean, arm.0, arm.1).len() != 3
            || finditer(&base_token, clean, arm.0, arm.1).len() != 1
        {
            continue;
        }
        let quarter = span(&quarters[0], 1);
        let tint_packed = span(&tint_packs[0], 1);
        let Some(life) = initialized_region(clean, arm, assigned.0, quarter.0.max(tint_packed.0)) else {
            continue;
        };
        let tint_write = re_m(&format!(
            r"^[ \t]*({tint}) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
        ));
        let other_pack = re(&format!(r"\((?:\(u32\))?({tint}) << 0x10\)"));
        let mut affected = BTreeSet::new();
        let mut lifetimes = vec![life];
        let mut accounted_tint = 4; // declaration and the three references in the tint arm
        for &other in &arms {
            if other == arm || other.2 != arm.2 {
                continue;
            }
            if let Some(region) = writes_and_reads_in_arm(clean, &tint_token, &tint_write, &other_pack, other) {
                affected.insert(other);
                lifetimes.push(region);
                accounted_tint += 2;
            }
        }
        if affected.is_empty() || finditer(&tint_token, clean, start, end).len() != accounted_tint
            || !jumps_stay_in_arm(clean, start, end, &arms, &affected, arm, &lifetimes)
        {
            continue;
        }

        let base_write = re_m(&format!(r"^[ \t]*({primary}) = [^;\r\n]+;\r?$"));
        let base_cast = re(&format!(r"\(s16\)\s*({primary})\b"));
        let base_shift = re(&format!(r"\((\(u32\))?({primary}) << 0x10\)"));
        let mut allowed: BTreeSet<Span> = [span(&base_declarations[0], 2)].into_iter().collect();
        for (pattern, index) in [(&base_write, 1), (&base_cast, 1), (&base_shift, 2)] {
            allowed.extend(finditer(pattern, clean, start, end).iter().map(|hit| span(hit, index)));
        }
        if finditer(&base_token, clean, start, end).iter().any(|hit| !allowed.contains(&span(hit, 0))) {
            continue;
        }
        let width = span(&base_declarations[0], 1);
        let mut changes = vec![
            (width.0, width.1, cs("u16")),
            (assigned.0, assigned.1, cs(&primary)),
            (remove.0, remove.1, vec![]),
            (quarter.0, quarter.1, cs(&primary)),
            (tint_packed.0, tint_packed.1, cs(&format!("(u32){primary}"))),
        ];
        changes.extend(finditer(&base_shift, clean, start, end).iter().filter(|hit| hit[2].is_none()).map(|hit| {
            let (lo, hi) = span(hit, 2);
            (lo, hi, cs(&format!("(u32){primary}")))
        }));
        out.push((cs(FAMILY), edit(source, &changes)));
        if out.len() == 4 { break; }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "reuse_tinted_red_with_primary_halfword.variants" {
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
        "void f(int kind) {\nu16 tint;\nu32 primary;\nswitch (kind) {\n",
        "case 1:\n{\ntint = (u32) (packed & 0xF800) >> 8;\n",
        "primary = ((u32) (packed & 0xF800) >> 8);\n",
        "opacity = opacity * (((s16)tint / 4) + 0xC0);\n",
        "color = ((s32) (tint << 0x10) >> 8);\n}\nbreak;\n",
        "case 2:\n{\ntint = ((u32) (shadeA & 0xF800) >> 8);\n",
        "color = ((s32) ((u32)tint << 0x10) >> 8);\n}\nbreak;\n",
        "case 3:\n{\nprimary = unpacked;\nscale = (s16)primary;\n",
        "color = ((s32) (primary << 0x10) >> 8);\n}\nbreak;\n}\n}"
    );

    #[test]
    fn narrows_only_the_primary_value_and_keeps_the_shifts_unsigned() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let child = spelling(&children[0].1);
        assert!(child.contains("u16 primary;"));
        assert!(child.contains("(s16)primary / 4"));
        assert_eq!(child.matches("(u32)primary << 0x10").count(), 2);
        assert!(!child.contains("tint = (u32) (packed"));
    }

    #[test]
    fn rejects_a_different_source_or_a_use_of_the_whole_word() {
        for source in [
            SOURCE.replace("primary = ((u32) (packed", "primary = ((u32) (otherPacked"),
            SOURCE.replace("scale = (s16)primary;", "scale = primary;"),
            SOURCE.replace("switch (kind)", "use(&tint); switch (kind)"),
        ] {
            assert!(variants(&cs(&source), &cs("f")).is_empty());
        }
    }
}
