//! Stage packet refill control words through a branch-local scalar.
use super::arm_block_support::brace_pairs;
use super::compiler_phase_repairs::fresh;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "stage_packet_refill_control_words";
const LOW_WATER: &str = "stage_native_refill_opcodes";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, LOW_WATER],
    needs: &["source", "name", "header"],
    order: 109,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Site {
    enclosing: (usize, usize),
    switch_arm: Option<(usize, usize)>,
    edits: Vec<Edit>,
}

fn stage_store(
    source: &[char],
    found: &[Option<usize>],
    rhs_group: usize,
    local: &[char],
    newline: &[char],
) -> [Edit; 2] {
    let start = span(found, 0).0;
    let (lo, hi) = span(found, rhs_group);
    let indent = group(source, found, 1);
    let setup = [indent, local, &cs(" = "), &source[lo..hi], &cs(";"), newline].concat();
    [(start, start, setup), (lo, hi, local.to_vec())]
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = variants_for_guard(source, name, header, false);
    out.extend(variants_for_guard(source, name, header, true));
    out
}

fn variants_for_guard(source: &[char], name: &[char], header: &[char], low_water: bool) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (guard, family, local_stem) = if low_water {
        (re_m(r"^([ \t]*)if[ \t]*\(([^;{}=\r\n]+->remaining)[ \t]*<[ \t]*2\)[ \t]*\{(\r?\n)"),
            LOW_WATER, "refillControl")
    } else {
        (re_m(r"^([ \t]*)if[ \t]*\(([^;{}=\r\n]+\.remaining)[ \t]*==[ \t]*0\)[ \t]*\{(\r?\n)"),
            FAMILY, "controlWord")
    };
    let gates = finditer(&guard, clean, part.opening + 1, part.end);
    if gates.is_empty() {
        return vec![];
    }
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let unsafe_directives = re_m(r"##|\\\r?\n|^[ \t]*#[ \t]*(?:include|undef)\b|\b(?:__LINE__|__COUNTER__)\b");
    if scalar(&cs("u32"), &context, Some(&cs("mips")), &[]) != Some((32, false))
        || unsafe_directives.search(&context, 0).is_some()
        || unsafe_directives.search(part.body(), 0).is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let Some(Some(braces)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return vec![];
    };
    let defines = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = defines.find_all(&context).iter().map(|hit| group(&context, hit, 1)).collect();
    let tokens = re(IDENT);
    let labels = re_m(&format!(r"^[ \t]*(?:case\b|default[ \t]*:|{IDENT}[ \t]*:)"));
    let opcode = re_m(&format!(
        r"^([ \t]*)(\(\({IDENT}[ \t]*\*[ \t]*\)[ \t]*{IDENT}\)\[-1\]\.w0)[ \t]*=[ \t]*(\(u32\)[ \t]*\(({NUMBER})\));"
    ));
    let local = cs(&fresh(source, header, local_stem));
    let arm_markers = if low_water {
        let cases = re_m(r"^[ \t]*(?:case[ \t]+[^:\r\n]+|default)[ \t]*:");
        finditer(&cases, clean, part.opening + 1, part.end).iter()
            .map(|m| span(m, 0).0).collect()
    } else {
        Vec::new()
    };
    let mut sites = Vec::new();
    for gate in gates {
        let (start, open) = span(&gate, 0);
        let (newline_start, _) = span(&gate, 3);
        let Some(stop) = close(clean, newline_start - 1, '{', '}') else { continue };
        if stop <= open || source[start..stop] != clean[start..stop] {
            continue;
        }
        let region = &clean[start..stop];
        if labels.search(region, 0).is_some()
            || tokens.find_all(region).iter().any(|token| macros.contains(group(region, token, 0)))
        {
            continue;
        }
        let destination = group(clean, &gate, 2);
        let quoted: String = escape(destination).into_iter().collect();
        let count = re_m(&format!(r"^([ \t]*){quoted}[ \t]*=[ \t]*({NUMBER});"));
        let counts = finditer(&count, clean, open, stop);
        let [slot] = counts.as_slice() else { continue };
        if integer(group(clean, slot, 2)) != Some(16) {
            continue;
        }
        let words = finditer(&opcode, clean, open, stop);
        let [link, end] = words.as_slice() else { continue };
        if span(slot, 0).1 > span(link, 0).0
            || group(clean, link, 2) != group(clean, end, 2)
            || integer(group(clean, link, 4)) != Some(0x06010000)
            || integer(group(clean, end, 4)) != Some(0xB8000000)
        {
            continue;
        }
        let Some(&enclosing) = braces.iter().find(|&&(left, right)| left < start && stop <= right) else {
            continue;
        };
        let indent = group(clean, slot, 1);
        let newline = &source[newline_start..open];
        let declaration = [indent, &cs("u32 "), &local, &cs(";"), newline].concat();
        let mut edits = Vec::new();
        if low_water {
            edits.push((open, open, declaration));
        } else {
            let mut staged_count = stage_store(source, slot, 2, &local, newline);
            if staged_count[0].0 == open {
                staged_count[0].2.splice(..0, declaration);
            } else {
                edits.push((open, open, declaration));
            }
            edits.extend(staged_count);
        }
        edits.extend(stage_store(source, link, 3, &local, newline));
        edits.extend(stage_store(source, end, 3, &local, newline));
        let prior_arms = arm_markers.partition_point(|&marker| marker < start);
        let switch_arm = prior_arms.checked_sub(1).and_then(|arm| {
            let marker = arm_markers[arm];
            let &(block, block_end) = braces.iter().find(|&&(a, b)| a < marker && marker < b)?;
            (stop <= block_end).then_some((block, arm))
        });
        sites.push(Site { enclosing, switch_arm, edits });
        if sites.len() == 16 {
            break;
        }
    }
    let mut out = Vec::new();
    if low_water {
        for width in [3, 2] {
            for cohort in sites.windows(width) {
                let adjacent = cohort.windows(2).all(|pair| {
                    matches!((pair[0].switch_arm, pair[1].switch_arm),
                        (Some((a, i)), Some((b, j))) if a == b && i + 1 == j)
                });
                if adjacent {
                    let edits: Vec<_> = cohort.iter().flat_map(|site| site.edits.iter().cloned()).collect();
                    out.push((cs(family), edit(source, &edits)));
                }
            }
        }
    } else {
        for (i, left) in sites.iter().enumerate() {
            for right in &sites[i + 1..] {
                let (left_close, right_open) = (left.enclosing.1, right.enclosing.0);
                if left_close < right_open && super::csource::strip(&clean[left_close + 1..right_open]) == cs("else") {
                    let edits = [left.edits.as_slice(), right.edits.as_slice()].concat();
                    out.push((cs(family), edit(source, &edits)));
                }
            }
        }
    }
    out.extend(sites.into_iter().map(|site| (cs(family), edit(source, &site.edits))));
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "stage_packet_refill_control_words.variants" {
        return None;
    }
    let [source, function, header] = args else { return None };
    Some(list(&variants(&text(source), &text(function), &text(header)), |(family, child)| {
        tuple(&[s(family), s(child)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned int u32;";
    const ARM: &str = concat!(
        "    if (slots[index].remaining == 0) {\n",
        "        ptr = tail;\n",
        "        slots[index].remaining = 0x10;\n",
        "        if (link) {\n",
        "            ((Packet *)ptr)[-1].w0 = (u32)(0x06010000);\n",
        "        } else {\n",
        "            ((Packet *)ptr)[-1].w0 = (u32)(0xB8000000);\n",
        "        }\n",
        "    }\n",
    );

    #[test]
    fn stages_three_constants_in_each_sibling_refill() {
        let source = format!("void emit(void) {{\nif (mode) {{\n{ARM}}} else {{\n{ARM}}}\n}}\n");
        let changed = ARM
            .replace("        ptr = tail;", "        u32 controlWord;\n        ptr = tail;")
            .replace("        slots[index].remaining = 0x10;", "        controlWord = 0x10;\n        slots[index].remaining = controlWord;")
            .replace("            ((Packet *)ptr)[-1].w0 = (u32)(0x06010000);", "            controlWord = (u32)(0x06010000);\n            ((Packet *)ptr)[-1].w0 = controlWord;")
            .replace("            ((Packet *)ptr)[-1].w0 = (u32)(0xB8000000);", "            controlWord = (u32)(0xB8000000);\n            ((Packet *)ptr)[-1].w0 = controlWord;");
        let paired = format!("void emit(void) {{\nif (mode) {{\n{changed}}} else {{\n{changed}}}\n}}\n");
        let children = variants(&cs(&source), &cs("emit"), &cs(HEADER));
        assert_eq!(children.len(), 3);
        assert_eq!(children[0], (cs(FAMILY), cs(&paired)));
        let crlf = |text: &str| text.replace('\n', "\r\n");
        assert_eq!(variants(&cs(&crlf(&source)), &cs("emit"), &cs(HEADER))[0].1, cs(&crlf(&paired)));
    }

    #[test]
    fn stages_opcodes_in_consecutive_low_water_arms_without_moving_the_count() {
        let refill = ARM.replace("slots[index].remaining", "bucket->remaining").replace("== 0", "< 2");
        let source = format!("void emit(void) {{\nswitch (mode) {{\ncase 1:\n{refill}break;\ncase 2:\n{refill}break;\ncase 3:\n{refill}break;\n}}\n}}\n");
        let children = variants(&cs(&source), &cs("emit"), &cs(HEADER));
        assert_eq!(children.len(), 6);
        assert_eq!(children[0].0, cs(LOW_WATER));
        let combined: String = children[0].1.iter().collect();
        assert_eq!(combined.matches("u32 refillControl;").count(), 3);
        assert_eq!(combined.matches("bucket->remaining = 0x10;").count(), 3);
        assert_eq!(combined.matches(".w0 = refillControl;").count(), 6);
        let separated = source.replace("case 2:", "case 5:\n break;\ncase 2:");
        let children = variants(&cs(&separated), &cs("emit"), &cs(HEADER));
        assert_eq!(children.len(), 4);
        assert!(children.iter().all(|(_, child)| child.iter().collect::<String>().matches("u32 refillControl;").count() <= 2));
    }

    #[test]
    fn requires_the_same_packet_destination_and_safe_local_type() {
        let source = format!("void emit(void) {{\n{ARM}}}\n");
        for input in [
            source.replace("[-1].w0 = (u32)(0xB8000000)", "[-2].w0 = (u32)(0xB8000000)"),
            source.replace("remaining = 0x10", "remaining = 0x11"),
            source.replace("ptr = tail;", "resume:\n        ptr = tail;"),
            source.replace("ptr = tail;", "typedef unsigned short u32;\n        ptr = tail;"),
        ] {
            assert!(variants(&cs(&input), &cs("emit"), &cs(HEADER)).is_empty());
        }
        assert!(variants(&cs(&source), &cs("emit"), &cs("typedef int u32;")).is_empty());
        assert!(variants(&cs(&source), &cs("emit"), &cs(&format!("{HEADER}\n#define slots getSlots()"))).is_empty());
        assert!(!variants(&cs(&source), &cs("emit"), &cs(&format!("{HEADER}\n#define controlWord elsewhere")))[0].1
            .iter().collect::<String>().contains("u32 controlWord;"));
    }
}
