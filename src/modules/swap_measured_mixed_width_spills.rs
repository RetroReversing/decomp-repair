//! Exchange uninitialized declarations when measured word and narrow spills compete for the same aligned stack slot.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "swap_measured_mixed_width_spills";
type Text = Vec<char>;
type Row = (Text, Text, Text);
type Span = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Copy, Eq, Ord, PartialOrd, PartialEq)]
enum Width {
    Word,
    Half,
    Byte,
}

fn spill(text: &[char]) -> Option<(Width, Text, usize)> {
    let pattern =
        re(r"(lw|sw|lh|lhu|sh|lb|lbu|sb) \$[A-Za-z0-9]+, (0x[0-9a-fA-F]+|[0-9]+)\(\$sp\)\Z");
    let found = pattern.match_at(text, 0)?;
    let op = group(text, &found, 1).to_vec();
    let raw: String = group(text, &found, 2).iter().collect();
    let offset = if let Some(hex) = raw.strip_prefix("0x") {
        usize::from_str_radix(hex, 16).ok()?
    } else {
        raw.parse().ok()?
    };
    let width = match op.as_slice() {
        ['l', 'w'] | ['s', 'w'] if offset % 8 == 4 => Width::Word,
        ['l', 'h'] | ['l', 'h', 'u'] | ['s', 'h'] if offset % 8 == 6 => Width::Half,
        ['l', 'b'] | ['l', 'b', 'u'] | ['s', 'b'] if offset % 8 == 7 => Width::Byte,
        _ => return None,
    };
    Some((width, op, offset))
}

fn dominant_relocations(rows: &[Row]) -> BTreeMap<(Width, usize), usize> {
    let mut votes = BTreeMap::<_, BTreeMap<usize, usize>>::new();
    for (_, target, candidate) in rows {
        let Some((width, op, old)) = spill(target) else {
            continue;
        };
        let Some((new_width, new_op, new)) = spill(candidate) else {
            continue;
        };
        if width == new_width && op == new_op {
            *votes
                .entry((width, old))
                .or_default()
                .entry(new)
                .or_default() += 1;
        }
    }
    votes
        .into_iter()
        .filter_map(|(key, counts)| {
            counts.iter().find_map(|(&offset, &count)| {
                (count >= 3 && count > counts.values().sum::<usize>() - count)
                    .then_some((key, offset))
            })
        })
        .collect()
}

fn declarations(
    source: &[char],
    name: &[char],
    header: &[char],
) -> BTreeMap<(Width, usize), Option<Span>> {
    let Some(part) = view(source, name) else {
        return BTreeMap::new();
    };
    if re(r"\b(?:asm|__asm|__asm__)\b")
        .search(part.body(), 0)
        .is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
    {
        return BTreeMap::new();
    }
    let macro_decl = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)\s+({IDENT})"));
    let mut macros = BTreeSet::new();
    for context in [source, header] {
        for m in macro_decl.find_all(context) {
            macros.insert(group(context, &m, 1).to_vec());
        }
    }
    let ordinary = re(
        r"^[ \t]*(?:(s8|u8|(?:unsigned |signed )?char)\s+|(s16|u16|(?:unsigned |signed )?short(?: int)?)\s+|(?:s32|u32|(?:unsigned |signed )?int)\s+|(?:void|[su](?:8|16|32))\s*\*\s*)(sp[0-9A-Fa-f]+)[ \t]*;[ \t]*\r?\n$",
    );
    // Permit unrelated scalar lists and named or one-line record declarations
    // in the initial run, but stop before executable code or initializers.
    let plain = re(&format!(
        concat!(
            r"^[ \t]*(?:(?:const|volatile|register|unsigned|signed)[ \t]+)*",
            r"(?:(?:struct|union|enum)[ \t]+(?:{id}|\{{[^{{}}\r\n]+\}})|{id})[ \t]+",
            r"(?:\*[ \t]*(?:(?:const|volatile)[ \t]+)*)*{id}",
            r"(?:[ \t]*,[ \t]*(?:\*[ \t]*(?:(?:const|volatile)[ \t]+)*)*{id})*[ \t]*;[ \t]*\r?\n$"
        ),
        id = IDENT
    ));
    let statement = re(
        r"^[ \t]*(?:return|goto|break|continue|else|case|default|do|if|for|while|switch|typedef)\b",
    );
    let identifier = re(IDENT);
    let mut result = BTreeMap::new();
    let mut start = part.opening + 1;
    while let Some(newline) = part.clean[start..part.end]
        .iter()
        .position(|&ch| ch == '\n')
    {
        let end = start + newline + 1;
        let clean = &part.clean[start..end];
        if statement.match_at(clean, 0).is_some()
            || (!clean.iter().all(|ch| ch.is_whitespace()) && plain.match_at(clean, 0).is_none())
        {
            break;
        }
        if identifier
            .find_all(clean)
            .iter()
            .any(|m| macros.contains(&clean[m[0].unwrap()..m[1].unwrap()]))
        {
            break;
        }
        if let Some(m) = ordinary.match_at(&source[start..end], 0) {
            let width = if m[2].is_some() {
                Width::Byte
            } else if m[4].is_some() {
                Width::Half
            } else {
                Width::Word
            };
            let raw: String = group(&source[start..end], &m, 3)[2..].iter().collect();
            if let Ok(offset) = usize::from_str_radix(&raw, 16) {
                result
                    .entry((width, offset))
                    .and_modify(|previous| *previous = None)
                    .or_insert(Some((start, end)));
            }
        }
        start = end;
    }
    result
}

/// Propose one mixed-width declaration exchange per candidate, then let the judge rank them.
pub fn variants(
    source: &[char],
    name: &[char],
    rows: &[Row],
    header: &[char],
) -> Vec<(Text, Text)> {
    let relocations = dominant_relocations(rows);
    let mut pairs = BTreeSet::new();
    for (&(width, target_word), &candidate_word) in &relocations {
        if width != Width::Word || target_word == candidate_word {
            continue;
        }
        // GCC assigns each of these spills an eight-byte slot. A narrow
        // value at +6 or +7 displaces the word that should start at +4.
        for (&(other_width, target_narrow), &candidate_narrow) in &relocations {
            if other_width != Width::Word
                && candidate_narrow / 8 == target_word / 8
                && target_narrow != candidate_narrow
            {
                pairs.insert((target_word, other_width, target_narrow));
            }
        }
    }
    if pairs.is_empty() {
        return Vec::new();
    }
    let declarations = declarations(source, name, header);
    pairs
        .into_iter()
        .filter_map(|(word, narrow_width, narrow)| {
            let (a, b) = declarations.get(&(Width::Word, word)).copied().flatten()?;
            let (c, d) = declarations
                .get(&(narrow_width, narrow))
                .copied()
                .flatten()?;
            Some((
                cs(FAMILY),
                edit(
                    source,
                    &[(a, b, source[c..d].to_vec()), (c, d, source[a..b].to_vec())],
                ),
            ))
        })
        .take(8)
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "swap_measured_mixed_width_spills.variants" {
        return None;
    }
    Some(list(
        &variants(
            &text(args[0]),
            &text(args[1]),
            &decode_rows(args[2]),
            &text(args[3]),
        ),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_rows() -> Vec<Row> {
        let word = (cs("s"), cs("lw $t0, 0x44($sp)"), cs("lw $t1, 0x24($sp)"));
        let half = (cs("s"), cs("sh $t2, 0x5e($sp)"), cs("sh $t2, 0x46($sp)"));
        [vec![word; 4], vec![half; 4]].concat()
    }

    #[test]
    fn trades_uninitialized_word_and_halfword_declarations() {
        let source = cs("void f(void) {\nvoid *sp44;\ns32 spare;\nu16 sp5E;\nuse(sp44, sp5E);\n}");
        let expected =
            cs("void f(void) {\nu16 sp5E;\ns32 spare;\nvoid *sp44;\nuse(sp44, sp5E);\n}");
        assert_eq!(
            variants(&source, &cs("f"), &example_rows(), &[]),
            vec![(cs(FAMILY), expected)]
        );
    }

    #[test]
    fn exchanges_a_byte_with_a_word_across_plain_record_declarations() {
        let source = cs(concat!(
            "void f(void) {\ns32 sp44;\n",
            "struct Point input, output;\nstruct { u8 value; } sample;\nu8 sp5F;\n",
            "use(sp44, sp5F);\n}"
        ));
        let expected = cs(concat!(
            "void f(void) {\nu8 sp5F;\n",
            "struct Point input, output;\nstruct { u8 value; } sample;\ns32 sp44;\n",
            "use(sp44, sp5F);\n}"
        ));
        let mut rows = example_rows();
        rows.truncate(4);
        rows.extend(vec![
            (
                cs("s"),
                cs("lbu $t0, 0x5f($sp)"),
                cs("lbu $t0, 0x47($sp)")
            );
            4
        ]);
        assert_eq!(
            variants(&source, &cs("f"), &rows, &[]),
            vec![(cs(FAMILY), expected)]
        );
    }

    #[test]
    fn requires_consistent_diff_evidence_and_plain_declarations() {
        let source = cs("void f(void) {\nvoid *sp44;\nu16 sp5E;\nuse(sp44, sp5E);\n}");
        let mut rows = example_rows();
        rows.extend(vec![
            (
                cs("s"),
                cs("lw $t0, 0x44($sp)"),
                cs("lw $t0, 0x34($sp)")
            );
            4
        ]);
        assert!(variants(&source, &cs("f"), &rows, &[]).is_empty());
        for declaration in ["u16 sp5E = 3;", "volatile u16 sp5E;", "u16 sp5E[2];"] {
            let unsafe_source = cs(&format!(
                "void f(void) {{\nvoid *sp44;\n{declaration}\nuse(sp44, sp5E);\n}}"
            ));
            assert!(variants(&unsafe_source, &cs("f"), &example_rows(), &[]).is_empty());
        }
        assert!(variants(&source, &cs("f"), &example_rows(), &cs("#define sp5E 3")).is_empty());
    }
}
