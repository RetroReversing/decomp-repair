//! Preserve one clipped lower bound across arms that recompute it independently.
use super::compiler_phase_repairs::fresh;
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "share_switch_clipped_bound";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 116,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn declares(clean: &[char], open: usize, end: usize, ident: &str) -> Option<(usize, usize)> {
    let pattern = re_m(&format!(r"^[ \t]*s32[ \t]+{ident}[ \t]*;[ \t]*\n"));
    let declarations = finditer(&pattern, clean, open + 1, end);
    let [declaration] = declarations.as_slice() else {
        return None;
    };
    let place = span(declaration, 0);
    (crate::scan::brace_balance(clean, open as isize, place.0 as isize) == Some(1)).then_some(place)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let header_clean = blank(header);
    if re(r"\b(?:asm|__asm__|__asm)\b|\bgoto\s*\*")
        .search(part.body(), 0)
        .is_some()
    {
        return Vec::new();
    }
    let lowered = fresh(clean, header, "minimumDepth");
    let switches = re(r"\bswitch\s*\([^(){}]+\)\s*\{");
    let cases = re(r"\b(?:case\s+[^;{}:]+|default)\s*:");
    let labels = re(&format!(r"\b({IDENT})\s*:"));
    let jump_pattern = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let jumps = finditer(&jump_pattern, clean, part.opening + 1, part.end);
    let gate = re_m(&format!(
        r"(?x)
        ^[ \t]*({IDENT})\s*=\s*{IDENT}[ \t]*>>[ \t]*({NUMBER})[ \t]*;\s*
        ({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*>>[ \t]*\2[ \t]*;\s*
        if[ \t]*\([ \t]*\1[ \t]*>=[ \t]*({NUMBER})[ \t]*\)[ \t]*\{{\s*\3[ \t]*=[ \t]*\1[ \t]*;\s*\}}\s*
        if[ \t]*\([ \t]*\3[ \t]*<[ \t]*(-{NUMBER})[ \t]*\)[ \t]*\{{\s*\1[ \t]*=[ \t]*\3[ \t]*;\s*\}}"
    ));
    let mut result = Vec::new();
    for switch in finditer(&switches, clean, part.opening + 1, part.end) {
        let (_, opening) = span(&switch, 0);
        let Some(end) = close(clean, opening - 1, '{', '}') else {
            continue;
        };
        let markers: Vec<_> = finditer(&cases, clean, opening, end - 1)
            .iter()
            .map(|hit| span(hit, 0))
            .filter(|&(at, _)| {
                crate::scan::brace_balance(clean, opening as isize, at as isize) == Some(0)
            })
            .collect();
        let mut groups: Vec<(Vec<String>, Vec<Edit>, usize, usize)> = Vec::new();
        for (i, &(_, start)) in markers.iter().enumerate() {
            let finish = markers.get(i + 1).map_or(end - 1, |next| next.0);
            let arm_gates = finditer(&gate, clean, start, finish);
            let [found] = arm_gates.as_slice() else {
                continue;
            };
            let minimum = text(group(clean, found, 3));
            let anchor = span(found, 3).0;
            let seed = text(group(clean, found, 4));
            let Some(declaration) = declares(clean, part.opening, opening, &minimum) else {
                continue;
            };
            let Some(seed_declaration) = declares(clean, part.opening, opening, &seed) else {
                continue;
            };
            let uses = re(&format!(r"\b{minimum}\b"));
            let references: Vec<_> = finditer(&uses, clean, part.opening + 1, part.end)
                .iter()
                .map(|hit| span(hit, 0))
                .filter(|&(at, _)| !(declaration.0..declaration.1).contains(&at))
                .collect();
            let Some(block) =
                super::c_scan::enclosing_block(clean, anchor as isize, opening as isize - 1)
            else {
                continue;
            };
            let Some(block_end) = close(clean, block as usize, '{', '}') else {
                continue;
            };
            let stops = finish.min(block_end);
            let define = re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b{minimum}\b"));
            let pointer = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{minimum}\b"));
            if references.first().map(|r| r.0) != Some(anchor)
                || references.iter().any(|&(at, _)| at < anchor || at >= stops)
                || super::loaded_byte_repairs::declarators(part.body(), &cs(&minimum)).len() != 1
                || define.search(clean, 0).is_some()
                || define.search(&header_clean, 0).is_some()
                || pointer.search(part.body(), 0).is_some()
                || !finditer(&cases, clean, anchor, stops).is_empty()
                || finditer(&labels, clean, anchor, stops).iter().any(|label| {
                    let target = group(clean, label, 1);
                    jumps.iter().any(|jump| {
                        group(clean, jump, 1) == target
                            && !(anchor..stops).contains(&span(jump, 0).0)
                    })
                })
            {
                continue;
            }
            let key: Vec<_> = [2, 4, 5, 6]
                .into_iter()
                .map(|n| text(group(clean, found, n)))
                .collect();
            let idx = match groups.iter().position(|group| group.0 == key) {
                Some(idx) => idx,
                None => {
                    groups.push((key, Vec::new(), seed_declaration.1, 0));
                    groups.len() - 1
                }
            };
            let (_, edits, _, count) = &mut groups[idx];
            edits.push((declaration.0, declaration.1, Vec::new()));
            edits.extend(
                references
                    .into_iter()
                    .map(|(lo, hi)| (lo, hi, cs(&lowered))),
            );
            *count += 1;
        }
        for (_, mut edits, place, _) in groups.into_iter().filter(|group| group.3 > 1).take(4) {
            edits.push((place, place, cs(&format!("s32 {lowered};\n"))));
            result.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "share_switch_clipped_bound.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 mode, s32 a, s32 b) {
    s32 clipped;
    s32 high;
    s32 lowerA;
    s32 lowerB;
    switch (mode) {
    case 1:
        clipped = a;
        high = b >> 2;
        lowerA = clipped >> 2;
        if (high >= 0x1771) {
            lowerA = high;
        }
        if (lowerA < -0x3E8) {
            high = lowerA;
        }
        if (mode > high && (lowerA > 0)) goto paintA;
        first(high);
    paintA:
        emit(lowerA);
        break;
    case 2:
        clipped = b;
        high = a >> 2;
        lowerB = clipped >> 2;
        if (high >= 0x1771) {
            lowerB = high;
        }
        if (lowerB < -0x3E8) {
            high = lowerB;
        }
        emit(lowerB);
        break;
    }
}";

    #[test]
    fn shares_the_recomputed_lower_bound_including_its_late_branch_use() {
        let out = variants(&cs(SOURCE), &cs("f"), &[]);
        assert_eq!(out.len(), 1);
        let rendered = text(&out[0].1);
        assert!(rendered.contains("s32 clipped;\ns32 minimumDepth;"));
        assert!(!rendered.contains("lowerA"));
        assert!(!rendered.contains("lowerB"));
        assert_eq!(rendered.matches("emit(minimumDepth);").count(), 2);
    }

    #[test]
    fn skips_bounds_that_can_be_entered_unset_or_escape_the_arm() {
        for (before, after) in [
            (
                "clipped = a;",
                "if (mode) goto paintA;\n        clipped = a;",
            ),
            (
                "clipped = a;",
                "if (mode) goto\n            paintA;\n        clipped = a;",
            ),
            ("emit(lowerA);", "emit_pointer(&(lowerA));"),
            ("case 2:", "case 2:\n        emit(lowerA);"),
            ("first(high);", "case 3: first(high);"),
        ] {
            let source = SOURCE.replace(before, after);
            assert!(variants(&cs(&source), &cs("f"), &[]).is_empty(), "{after}");
        }
        let inline_label = SOURCE
            .replace("first(high);\n    paintA:", "first(high); paintA:")
            .replace("clipped = a;", "if (mode) goto paintA; clipped = a;");
        assert!(variants(&cs(&inline_label), &cs("f"), &[]).is_empty());
    }
}
