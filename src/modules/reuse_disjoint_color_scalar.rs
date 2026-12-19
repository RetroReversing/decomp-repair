//! Reuse a bounded red-channel carrier in mutually exclusive switch arms.
use super::c_scan::enclosing_block;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
pub(super) type Scope = (usize, usize, usize);
const FAMILY: &str = "reuse_disjoint_color_scalar";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub(super) fn arm_at(arms: &[Scope], at: usize) -> Option<Scope> {
    arms.iter()
        .copied()
        .find(|&(open, end, _)| open < at && at < end)
}

pub(super) fn switch_arms(clean: &[char], start: usize, stop: usize) -> Option<Vec<Scope>> {
    let switch = re(r"\bswitch\s*\(\s*[A-Za-z_]\w*\s*\)\s*\{");
    let switches: BTreeSet<_> = finditer(&switch, clean, start, stop)
        .iter()
        .map(|m| span(m, 0).1 - 1)
        .collect();
    let case = re_m(r"^[ \t]*(?:case[ \t]+(?:[0-9]+|0x[0-9A-Fa-f]+):[ \t]*\r?\n[ \t]*)+(\{)");
    let mut arms: Vec<Scope> = Vec::new();
    let after_break = re(r"^\s*break\s*;");
    for m in finditer(&case, clean, start, stop) {
        let (opening, _) = span(&m, 1);
        let Some(parent) = enclosing_block(clean, opening as isize, start as isize)
            .and_then(|at| usize::try_from(at).ok())
        else {
            continue;
        };
        let Some(end) = close(clean, opening, '{', '}') else {
            return None;
        };
        if switches.contains(&parent) && after_break.search(&clean[end + 1..stop], 0).is_some() {
            arms.push((opening, end, parent));
        }
    }
    Some(arms)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u16 overlayThirdRed;") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let stop = function.end;
    let Some(arms) = switch_arms(clean, start, stop) else { return vec![] };

    let overlay_decl = re_m(r"^([ \t]*)u16 overlayThirdRed;\r?\n");
    let declarations = finditer(&overlay_decl, clean, start, stop);
    let [overlay] = declarations.as_slice() else {
        return vec![];
    };
    let (overlay_lo, overlay_hi) = span(overlay, 0);
    if enclosing_block(clean, overlay_lo as isize, start as isize) != Some(start as isize) {
        return vec![];
    }
    let overlay_write = re_m(&format!(
        r"^[ \t]*(overlayThirdRed) = \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let overlay_read = re_m(&format!(
        r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ \(\(s32\) \((overlayThirdRed) << 0x10\) >> 8\)\);\r?$"
    ));
    let writes = finditer(&overlay_write, clean, start, stop);
    let reads = finditer(&overlay_read, clean, start, stop);
    let overlay_token = re(r"\boverlayThirdRed\b");
    if writes.len() < 2
        || writes.len() != reads.len()
        || finditer(&overlay_token, clean, 0, clean.len()).len() != 1 + 2 * writes.len()
    {
        return vec![];
    }
    let mut used = BTreeSet::new();
    let mut switch_open = None;
    let mut refs = Vec::new();
    let mut live_regions = Vec::new();
    for (write, read) in writes.iter().zip(&reads) {
        let (write_lo, write_hi) = span(write, 1);
        let (read_lo, read_hi) = span(read, 1);
        let Some(arm) = arm_at(&arms, write_lo) else {
            return vec![];
        };
        if write_lo >= read_lo
            || arm_at(&arms, read_lo) != Some(arm)
            || !used.insert(arm)
            || switch_open.is_some_and(|opening| arm.2 != opening)
        {
            return vec![];
        }
        let Some(region) = initialized_region(clean, arm, write_lo, read_lo) else {
            return vec![];
        };
        live_regions.push(region);
        switch_open = Some(arm.2);
        refs.extend([(write_lo, write_hi), (read_lo, read_hi)]);
    }

    let primary_write = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u32\) \({IDENT} & 0xF800\) >> 8;\r?$"
    ));
    let mut variants = Vec::new();
    for write in finditer(&primary_write, clean, start, stop) {
        let (write_pos, _) = span(&write, 1);
        let Some(primary) = arm_at(&arms, write_pos) else {
            continue;
        };
        if Some(primary.2) != switch_open || used.contains(&primary) {
            continue;
        }
        let carrier: String = group(clean, &write, 1).iter().collect();
        let declaration = re_m(&format!(r"^[ \t]*(u32) {carrier};\r?$"));
        let declarations = finditer(&declaration, clean, start, stop);
        let [local] = declarations.as_slice() else {
            continue;
        };
        let (type_lo, type_hi) = span(local, 1);
        if enclosing_block(clean, type_lo as isize, start as isize) != Some(start as isize) {
            continue;
        }
        let token = re(&format!(r"\b{carrier}\b"));
        let mentions = finditer(&token, clean, 0, clean.len());
        let cast = re(&format!(r"\(s16\)[ \t]*{carrier}\b"));
        let pack = re_m(&format!(
            r"^[ \t]*s32 {IDENT} = \(\(s32\) \({carrier} << 0x10\) >> 8\);\r?$"
        ));
        let casts = finditer(&cast, clean, write_pos, primary.1);
        let packs = finditer(&pack, clean, write_pos, primary.1);
        if casts.len() != 1 || packs.len() != 1 || mentions.len() != 4 {
            continue;
        }

        let last_read = span(&casts[0], 0).0.max(span(&packs[0], 0).0);
        let Some(region) = initialized_region(clean, primary, write_pos, last_read) else {
            continue;
        };
        let mut regions = live_regions.clone();
        regions.push(region);

        // A cross-arm jump could overwrite a value that the old arm still needs.
        if !jumps_stay_in_arm(clean, start, stop, &arms, &used, primary, &regions) {
            continue;
        }
        let mut changes = vec![
            (overlay_lo, overlay_hi, vec![]),
            (type_lo, type_hi, cs("u16")),
        ];
        changes.extend(refs.iter().map(|&(lo, hi)| (lo, hi, cs(&carrier))));
        variants.push((cs(FAMILY), edit(source, &changes)));
    }
    variants
}

// The assignment has to execute on each entry to its block before either use.
pub(super) fn initialized_region(
    clean: &[char],
    arm: Scope,
    write: usize,
    read: usize,
) -> Option<(usize, usize)> {
    assignment_region(clean, arm, write, read, false)
}

pub(super) fn assignment_region(
    clean: &[char],
    arm: Scope,
    write: usize,
    read: usize,
    after_block: bool,
) -> Option<(usize, usize)> {
    let block = enclosing_block(clean, write as isize, arm.0 as isize)? as usize;
    let end = close(clean, block, '{', '}')?;
    let prefix = &clean[block..write];
    let previous = prefix.iter().rev().find(|c| !c.is_whitespace())?;
    let unclosed_expression = prefix.iter().filter(|&&c| c == '(').count()
        != prefix.iter().filter(|&&c| c == ')').count();
    if unclosed_expression || !(matches!(previous, ';' | '{') || after_block && *previous == '}') || read >= end {
        return None;
    }
    let case_entry = re(r"\b(?:case\s+[^:]+|default\s*):");
    if case_entry.search(&clean[arm.0..arm.1], 0).is_some() {
        return None;
    }
    Some((write, end))
}

pub(super) fn jumps_stay_in_arm(
    clean: &[char],
    start: usize,
    stop: usize,
    arms: &[Scope],
    used: &BTreeSet<Scope>,
    primary: Scope,
    regions: &[(usize, usize)],
) -> bool {
    let body = &clean[start..stop];
    let control =
        re(r"\b(?:goto\s*\*|(?:_+|sig)?setjmp\s*\(|asm\b|__asm__?\b)|&&\s*[A-Za-z_]\w*\s*;");
    if control.search(body, 0).is_some() {
        return false;
    }
    let labels = re(&format!(r"(?:^|[;{{}}\n])[ \t]*({IDENT})[ \t]*:(?!:)"));
    let jumps = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let labels = finditer(&labels, clean, start, stop);
    for jump in finditer(&jumps, clean, start, stop) {
        let from = span(&jump, 0).0;
        let origin = arm_at(arms, from);
        let name = group(clean, &jump, 1);
        let Some(label) = labels.iter().find(|label| group(clean, label, 1) == name) else {
            return false;
        };
        let to = span(label, 1).0;
        let target = arm_at(arms, to);
        let enters_live_region = regions.iter().any(|&(write, end)| {
            let after_write = |at| write < at && at < end;
            after_write(to) && !after_write(from)
        });
        let affected =
            |arm: Option<Scope>| arm.is_some_and(|arm| arm == primary || used.contains(&arm));
        if enters_live_region || (origin != target && (affected(origin) || affected(target))) {
            return false;
        }
    }
    true
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_disjoint_color_scalar.variants" {
        return None;
    }
    let [source, name] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: &str = concat!(
        "nativeRed = (u32) (raw & 0xF800) >> 8;\n",
        "shade = (s16)nativeRed / 4;\n",
        "{\ns32 packed = ((s32) (nativeRed << 0x10) >> 8);\n",
        "out->rg = (s16) (packed + green);\n}\n",
    );
    const OVERLAY: &str = concat!(
        "overlayThirdRed = ((u32) (raw & 0xF800) >> 8);\n",
        "out->rg = (s16) (green + ((s32) (overlayThirdRed << 0x10) >> 8));\n",
    );

    fn check(first: &str, second: &str) -> Vec<(Text, Text)> {
        let source = format!(
            "void f(void) {{\nu16 overlayThirdRed;\nu32 nativeRed;\nswitch (mode) {{\n\
             case 1:\ncase 2:\n{{\n{first}}}\nbreak;\ncase 3:\n{{\n{second}}}\nbreak;\n\
             case 4:\n{{\n{OVERLAY}}}\nbreak;\n}}\n}}"
        );
        variants(&cs(&source), &cs("f"))
    }

    #[test]
    fn reuses_the_bounded_red_component_in_other_arms() {
        let children = check(NATIVE, OVERLAY);
        assert_eq!(children.len(), 1);
        let output: String = children[0].1.iter().collect();
        assert!(!output.contains("overlayThirdRed"));
        assert!(output.contains("u16 nativeRed;"));
        assert_eq!(output.matches("nativeRed << 0x10").count(), 3);
    }

    #[test]
    fn rejects_escaping_values_and_cross_arm_jumps() {
        assert!(check(&format!("{NATIVE}share(&nativeRed);\n"), OVERLAY).is_empty());
        assert!(check(NATIVE, &format!("{OVERLAY}{OVERLAY}")).is_empty());
        assert!(check(NATIVE, &format!("if (ready)\n{OVERLAY}")).is_empty());
        let header_write = OVERLAY
            .replace("overlayThirdRed =", "if (ready) for (;\noverlayThirdRed =")
            .replace("out->rg", ") {}\nout->rg");
        assert!(check(NATIVE, &header_write).is_empty());
        let bypassed = format!(
            "goto emit;\n{}",
            OVERLAY.replace("out->rg", "emit:\nout->rg"),
        );
        assert!(check(NATIVE, &bypassed).is_empty());
        assert!(check(
            &format!("{NATIVE}goto other_arm;\n"),
            &format!("other_arm:\n{OVERLAY}"),
        )
        .is_empty());
        assert!(check(&format!("{NATIVE}{OVERLAY}"), OVERLAY,).is_empty());
    }
}
