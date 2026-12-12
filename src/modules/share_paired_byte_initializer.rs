//! Reuse a byte set to the same constant in both arms of a decision.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "share_paired_byte_initializer";
type Text = Vec<char>;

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

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

struct ByteWrite {
    value: i128,
    start: usize,
    end: usize,
    literal: String,
}

struct Prefix {
    writes: BTreeMap<String, ByteWrite>,
    count: usize,
}

fn assignments(clean: &[char], start: usize, end: usize) -> Prefix {
    // Only a run of harmless assignments can precede the constant store on either edge.
    // This excludes side effects in calls, labels and branches in the prefix.
    let assignment = re(&format!(
        r"\A(?:\r?\n)?[ \t]*({IDENT}(?:\.{IDENT})?)[ \t]*=[ \t]*([\w() .+\-&|^<>]+);[ \t]*\r?\n"
    ));
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut result = Prefix {
        writes: BTreeMap::new(),
        count: 0,
    };
    let mut at = start;
    while let Some(hit) = assignment.match_at(&clean[at..end], 0) {
        let line = &clean[at..end];
        let rhs = group(line, &hit, 2);
        if call.search(rhs, 0).is_some() {
            break;
        }
        let stop = at + span(&hit, 0).1;
        if let Some(value) = integer(&cs(text(rhs).trim())) {
            let lo = at + span(&hit, 1).0;
            result
                .writes
                .entry(text(group(line, &hit, 1)))
                .or_insert_with(|| ByteWrite {
                    value,
                    start: lo,
                    end: stop,
                    literal: text(rhs).trim().to_string(),
                });
        }
        result.count += 1;
        at = stop;
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let header = blank(header);
    let gate = re_m(&format!(
        r"^([ \t]*)if[ \t]*\([ \t]*{IDENT}[ \t]*(?:==|!=)[ \t]*{NUMBER}[ \t]*\)[ \t]*\{{"
    ));
    let otherwise = re(r"\s*else\s*\{");
    let sink = |operand: &str| {
        re_m(&format!(
            r"^[ \t]*{IDENT}->{IDENT}[ \t]*=[ \t]*\(s16\)[ \t]*\(\(({operand})[ \t]*&[ \t]*({NUMBER})[ \t]*\)[ \t]*\+[^\n;]+;"
        ))
    };
    let sinks = [sink(NUMBER), sink(IDENT)];
    let labels = re(&format!(r"\b({IDENT})\s*:"));
    let jumps = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let jump_sites = finditer(&jumps, clean, part.opening + 1, part.end);
    let indirect = re(r"\bgoto\s*\*|\b(?:asm|__asm__|__asm)\b");
    if indirect.search(part.body(), 0).is_some() {
        return Vec::new();
    }
    let mut groups: BTreeMap<(String, i128, usize, usize), Vec<Edit>> = BTreeMap::new();
    let mut all = Vec::new();
    let mut local_sinks = Vec::new();

    let gates = || finditer(&gate, clean, part.opening + 1, part.end);
    for (first, sink) in sinks
        .iter()
        .flat_map(|sink| gates().into_iter().map(move |gate| (gate, sink)))
    {
        let (at, then_open) = span(&first, 0);
        if !matches!(
            clean[..at].iter().rev().find(|ch| !ch.is_whitespace()),
            Some(';' | '{' | '}')
        ) {
            continue;
        }
        let Some(then_end) = close(clean, then_open - 1, '{', '}') else {
            continue;
        };
        let Some(other) = otherwise.match_at(clean, then_end) else {
            continue;
        };
        let else_open = span(&other, 0).1;
        let Some(else_end) = close(clean, else_open - 1, '{', '}') else {
            continue;
        };
        let Some(block) =
            super::c_scan::enclosing_block(clean, at as isize, part.opening as isize - 1)
        else {
            continue;
        };
        let Some(end) = close(clean, block as usize, '{', '}') else {
            continue;
        };
        let tail_end = clean[else_end..end - 1]
            .iter()
            .enumerate()
            .filter(|(_, ch)| **ch == '\n')
            .nth(28)
            .map_or(end - 1, |(index, _)| else_end + index);
        let Some(store) = finditer(sink, clean, else_end, tail_end).into_iter().next() else {
            continue;
        };
        let (store_start, store_end) = span(&store, 0);
        let operand = group(clean, &store, 1);
        let value = integer(operand);
        if value.is_some()
            && clean[else_end..store_start]
                .iter()
                .any(|ch| matches!(ch, '{' | '}' | ':'))
        {
            continue;
        }
        if finditer(&labels, clean, then_open, store_end)
            .iter()
            .any(|label| {
                let symbol = group(clean, label, 1);
                jump_sites.iter().any(|jump| {
                    !(then_open..else_end).contains(&span(jump, 0).0)
                        && group(clean, jump, 1) == symbol
                })
            })
            || re(r"\b(?:case\s+[^;{}:]+|default)\s*:")
                .search(&clean[then_open..store_end], 0)
                .is_some()
        {
            continue;
        }
        if value.is_some_and(|value| !(0..=255).contains(&value)) {
            continue;
        }
        if integer(group(clean, &store, 2)) != Some(255) {
            continue;
        }

        let then_prefix = assignments(clean, then_open, then_end - 1);
        let else_prefix = assignments(clean, else_open, else_end - 1);
        let choices: Vec<_> = then_prefix
            .writes
            .iter()
            .filter_map(|(local, then_write)| {
                let else_write = else_prefix.writes.get(local)?;
                let shared = then_write.value;
                (shared == else_write.value
                    && (0..=255).contains(&shared)
                    && value.map_or_else(|| cs(local) == operand, |value| value == shared))
                .then_some((local, then_write, else_write))
            })
            .filter(|(local, _, _)| {
                let declaration = re_m(&format!(r"^[ \t]*u8[ \t]+{local}[ \t]*;"));
                let Some(hit) = declaration.search(clean, part.opening + 1) else {
                    return false;
                };
                let start = span(&hit, 0).0;
                start < at
                    && crate::scan::brace_balance(clean, part.opening as isize, start as isize)
                        == Some(1)
            })
            .collect();
        let mut eligible = Vec::new();
        for (local, then_write, else_write) in choices {
            let refs = re(&format!(r"\b{local}\b"));
            let uses: Vec<_> = finditer(&refs, clean, at, store_end)
                .iter()
                .map(|hit| span(hit, 0).0)
                .collect();
            let pointer = re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{local}\b"));
            let macro_ = re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b{local}\b"));
            let expected = [then_write.start, else_write.start, span(&store, 1).0];
            let expected = if value.is_none() {
                &expected[..]
            } else {
                &expected[..2]
            };
            if uses == expected
                && pointer.search(part.body(), 0).is_none()
                && macro_.search(clean, 0).is_none()
                && macro_.search(&header, 0).is_none()
                && super::loaded_byte_repairs::declarators(part.body(), &cs(local)).len() == 1
            {
                eligible.push((local, then_write, else_write));
            }
        }
        // A later assignment on both edges gives the same local precedence
        // without choosing between variables that cross in assignment order.
        let Some((local, then_write, else_write)) = eligible
            .iter()
            .max_by_key(|(_, then_write, _)| then_write.start)
        else {
            continue;
        };
        if eligible
            .iter()
            .any(|(_, _, other)| other.start > else_write.start)
        {
            continue;
        }
        let indentation = text(group(clean, &first, 1));
        let literal = value.map_or_else(|| then_write.literal.clone(), |_| text(operand));
        let begin = |offset| {
            clean[..offset]
                .iter()
                .rposition(|ch| *ch == '\n')
                .map_or(0, |index| index + 1)
        };
        if begin(then_write.start) < then_open || begin(else_write.start) < else_open {
            continue;
        }
        let mut changes = vec![
            (at, at, cs(&format!("{indentation}{local} = {literal};\n"))),
            (begin(then_write.start), then_write.end, vec![]),
            (begin(else_write.start), else_write.end, vec![]),
        ];
        // The packed store already uses this local. Try each decision on its own
        // because hoisting extends the local's lifetime across that decision.
        if value.is_none() {
            local_sinks.push(changes);
            continue;
        }
        let (lit_start, lit_end) = span(&store, 1);
        changes.push((lit_start, lit_end, cs(local)));
        if all
            .iter()
            .any(|&(lo, hi, _): &(usize, usize, Text)| lo < store_end && hi > at)
        {
            continue;
        }
        groups
            .entry((
                local.to_string(),
                then_write.value,
                then_prefix.count,
                else_prefix.count,
            ))
            .or_default()
            .extend(changes.clone());
        all.extend(changes);
    }

    let mut out = Vec::new();
    if !all.is_empty() {
        out.push((cs(FAMILY), edit(source, &all)));
        for changes in groups
            .values()
            .filter(|changes| changes.len() < all.len())
            .take(3)
        {
            out.push((cs(FAMILY), edit(source, changes)));
            // Other decision shapes can retain their assignments on each arm.
            let mut mixed = changes.clone();
            for site in all.chunks_exact(4) {
                let replacement = &site[3];
                if !changes.iter().any(|existing| existing.0 == replacement.0) {
                    mixed.push(replacement.clone());
                }
            }
            out.push((cs(FAMILY), edit(source, &mixed)));
        }
    }
    out.extend(
        local_sinks
            .into_iter()
            .take(16)
            .map(|changes| (cs(FAMILY), edit(source, &changes))),
    );
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "share_paired_byte_initializer.variants" {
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

    const SEED: &str = "void draw(s32 mode) {
    u8 alpha;
    if (mode == 1) {
        left = 4;
        alpha = 0x98;
        if (occupied()) goto ready;
        emit();
    ready:
        stage();
    } else {
        right = 3;
        alpha = 0x98;
        prepare();
    }
    out->ba = (s16) ((0x98 & 0xFF) + blue);
}";

    #[test]
    fn shares_the_common_byte_and_reuses_it_in_the_packed_store() {
        let output = variants(&cs(SEED), &cs("draw"), &[]);
        assert_eq!(output.len(), 1);
        let c = text(&output[0].1);
        assert!(c.contains("    alpha = 0x98;\n    if (mode == 1)"));
        assert_eq!(c.matches("alpha =").count(), 1);
        assert!(c.contains("((alpha & 0xFF) + blue)"));
    }

    #[test]
    fn hoists_a_byte_already_used_in_the_packed_store() {
        let seed = SEED.replace("(0x98 &", "(alpha &");
        let output = variants(&cs(&seed), &cs("draw"), &[]);
        assert_eq!(output.len(), 1);
        let c = text(&output[0].1);
        assert_eq!(
            c,
            seed.replace("    if (mode", "    alpha = 0x98;\n    if (mode")
                .replace("        alpha = 0x98;\n", "")
        );
    }

    #[test]
    fn keeps_the_literal_repair_when_an_unrelated_local_store_comes_first() {
        let seed = SEED.replace(
            "    out->ba",
            "    out->other = (s16) ((outside & 0xFF) + blue);\n    out->ba",
        );
        let output = variants(&cs(&seed), &cs("draw"), &[]);
        assert_eq!(output.len(), 1);
        assert!(text(&output[0].1).contains("out->ba = (s16) ((alpha &"));
    }

    #[test]
    fn leaves_conditional_or_conflicting_byte_writes_in_their_arms() {
        let seed = SEED.replace("(0x98 &", "(alpha &");
        for changed in [
            seed.replace(
                "right = 3;\n        alpha = 0x98;",
                "right = 3;\n        alpha = 0x99;",
            ),
            seed.replace("right = 3;", "if (other()) return;"),
            seed.replace("right = 3;", "right = alpha;"),
            seed.replace("prepare();", "prepare(&alpha);"),
            seed.replace("    if (mode", "    if (skip) goto ready;\n    if (mode"),
        ] {
            assert!(
                variants(&cs(&changed), &cs("draw"), &[]).is_empty(),
                "{changed}"
            );
        }
    }

    #[test]
    fn rejects_escaping_or_unproved_local_values() {
        for mutated in [
            SEED.replace("    u8 alpha;", "    volatile u8 alpha;"),
            SEED.replace("        left = 4;", "        left = alpha;"),
            SEED.replace("        left = 4;", "        if (stale()) goto ready;"),
            SEED.replace("    if (mode", "    if (skip) goto ready;\n    if (mode"),
            SEED.replace("        prepare();", "        prepare(&alpha);"),
            SEED.replace("    out->ba", "    more: out->ba"),
            SEED.replace("    if (mode", "    if (outer())\n    if (mode"),
        ] {
            assert!(
                variants(&cs(&mutated), &cs("draw"), &[]).is_empty(),
                "{mutated}"
            );
        }
    }
}
