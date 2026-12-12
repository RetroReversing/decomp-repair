//! Exchange uninitialized declarations when measured word and narrow spills compete for the same aligned stack slot.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::vertex_texture_scalar_stores::{scalar_texture_pair, texture_cursors};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "swap_measured_mixed_width_spills";
type Text = Vec<char>;
type Row = (Text, Text, Text);
type Span = (usize, usize);
type NamedSpills = BTreeMap<(Width, usize), Option<Span>>;
type UnlabelledSpill = (Width, Text, Span);
type NarrowAnchors = BTreeMap<(Width, usize), Vec<Span>>;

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
) -> (NamedSpills, NarrowAnchors, Vec<UnlabelledSpill>) {
    let Some(part) = view(source, name) else {
        return (BTreeMap::new(), BTreeMap::new(), Vec::new());
    };
    if re(r"\b(?:asm|__asm|__asm__)\b")
        .search(part.body(), 0)
        .is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
    {
        return (BTreeMap::new(), BTreeMap::new(), Vec::new());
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
    let unnamed = re(&format!(
        r"^[ \t]*(?:(u16|s16|(?:unsigned |signed )?short(?: int)?)|(?:u32|s32|(?:unsigned |signed )?int))[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n$"
    ));
    let record = re(&format!(
        r"^[ \t]*struct[ \t]+\{{[ \t]*[su](8|16)[ \t]+{IDENT}[ \t]*;[ \t]*\}}[ \t]+sp([0-9a-fA-F]+)(?:[G-Zg-z_]\w*)?[ \t]*;[ \t]*\r?\n$"
    ));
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
    let mut unlabelled = Vec::new();
    let mut narrow_anchors = NarrowAnchors::new();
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
        let original = &source[start..end];
        let measured_local = ordinary
            .match_at(original, 0)
            .map(|m| {
                let width = if m[2].is_some() {
                    Width::Byte
                } else if m[4].is_some() {
                    Width::Half
                } else {
                    Width::Word
                };
                (width, &group(original, &m, 3)[2..])
            })
            .or_else(|| {
                record.match_at(original, 0).map(|m| {
                    let width = if group(original, &m, 1) == ['8'] {
                        Width::Byte
                    } else {
                        Width::Half
                    };
                    (width, group(original, &m, 2))
                })
            });
        if let Some((width, offset)) = measured_local {
            let raw: String = offset.iter().collect();
            if let Ok(offset) = usize::from_str_radix(&raw, 16) {
                if width != Width::Word {
                    narrow_anchors
                        .entry((width, offset))
                        .or_default()
                        .push((start, end));
                }
                result
                    .entry((width, offset))
                    .and_modify(|previous| *previous = None)
                    .or_insert(Some((start, end)));
            }
        }
        if measured_local.is_none() {
            if let Some(m) = unnamed.match_at(original, 0) {
                let width = if m[2].is_some() {
                    Width::Half
                } else {
                    Width::Word
                };
                unlabelled.push((width, group(original, &m, 2).to_vec(), (start, end)));
            }
        }
        start = end;
    }
    (result, narrow_anchors, unlabelled)
}

// Some drafts name a narrow temporary by its register or role. Recover its
// packed scalar producer from candidate assembly rather than guessing a name.
fn packed_halfword_producers(rows: &[Row]) -> BTreeMap<usize, (usize, usize)> {
    let candidate: Vec<&[char]> = rows
        .iter()
        .map(|row| row.2.as_slice())
        .filter(|i| !i.is_empty())
        .collect();
    let mask = re(r"andi (\$\w+), \$\w+, 0x(f800|7e0)\Z");
    let shift = re(r"srl (\$\w+), (\$\w+), (?:0x)?([38])\Z");
    let stored = re(r"sh (\$\w+), .+\Z");
    let mut uses = BTreeMap::<usize, usize>::new();
    let mut decodes = BTreeMap::<usize, BTreeMap<usize, usize>>::new();
    for sequence in candidate.windows(3) {
        let [a, b, c] = sequence else { continue };
        let Some((Width::Half, op, offset)) = spill(c) else {
            continue;
        };
        if op != ['s', 'h'] {
            continue;
        }
        *uses.entry(offset).or_default() += 1;
        let (Some(m), Some(h), Some(w)) = (
            mask.match_at(a, 0),
            shift.match_at(b, 0),
            stored.match_at(c, 0),
        ) else {
            continue;
        };
        if group(a, &m, 1) != group(b, &h, 2) || group(b, &h, 1) != group(c, &w, 1) {
            continue;
        }
        let bits = if group(a, &m, 2) == cs("f800") {
            0xf800
        } else {
            0x7e0
        };
        if (bits == 0xf800 && group(b, &h, 3) == ['8'])
            || (bits == 0x7e0 && group(b, &h, 3) == ['3'])
        {
            *decodes.entry(offset).or_default().entry(bits).or_default() += 1;
        }
    }
    decodes
        .into_iter()
        .filter_map(|(offset, choices)| {
            choices.into_iter().find_map(|(mask, count)| {
                (count >= 3 && uses[&offset] == count).then_some((offset, (mask, count)))
            })
        })
        .collect()
}

fn packed_local_assignments(source: &[char], name: &[char]) -> BTreeMap<(Text, usize), usize> {
    let Some(part) = view(source, name) else {
        return BTreeMap::new();
    };
    let assignment = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*(?:\([ \t]*)*(?:u16\)[ \t]*\(*)?(?:u32\)[ \t]*\(*)?[ \t]*{IDENT}[ \t]*&[ \t]*0[xX]([Ff]800|7[Ee]0)[ \t]*\)+[ \t]*>>[ \t]*([38])[ \t]*\)*[ \t]*;"
    ));
    let body = part.body();
    let mut counts = BTreeMap::new();
    for found in assignment.find_all(body) {
        let local = group(body, &found, 1).to_vec();
        let bits = if group(body, &found, 2)[0].eq_ignore_ascii_case(&'f') {
            0xf800
        } else {
            0x7e0
        };
        if (bits == 0xf800 && group(body, &found, 3) == ['8'])
            || (bits == 0x7e0 && group(body, &found, 3) == ['3'])
        {
            *counts.entry((local, bits)).or_default() += 1;
        }
    }
    counts
}

// A halfword can also contain a byte coordinate scaled in fixed-point.
fn scaled_byte_stores(rows: &[Row]) -> BTreeMap<usize, usize> {
    let candidate: Vec<_> = rows
        .iter()
        .map(|row| row.2.as_slice())
        .filter(|i| !i.is_empty())
        .collect();
    let stores = re(r"(?:sh|sw) (\$\w+), .+\Z");
    let shift = re(r"sll (\$\w+), \$\w+, (?:0x)?4\Z");
    let dest = re(r"([a-z0-9]+) (\$\w+),");
    let barrier = re(r"^(?:b\w*|j\w*)\b");
    let mut evidence = BTreeMap::<usize, (usize, usize)>::new();
    for (at, line) in candidate.iter().enumerate() {
        let Some((_, op, offset)) = spill(line) else {
            continue;
        };
        if op != ['s', 'h'] && op != ['s', 'w'] {
            continue;
        }
        let Some(store) = stores.match_at(line, 0) else {
            continue;
        };
        let written = group(line, &store, 1);
        let pair = evidence.entry(offset).or_default();
        pair.0 += 1;
        for prev in candidate[at.saturating_sub(5)..at].iter().rev() {
            if barrier.match_at(prev, 0).is_some() {
                break;
            }
            let Some(operation) = dest.match_at(prev, 0) else {
                continue;
            };
            let opcode = group(prev, &operation, 1);
            if [cs("sb"), cs("sh"), cs("sw")]
                .iter()
                .any(|store| store == opcode)
            {
                continue;
            }
            if group(prev, &operation, 2) != written {
                continue;
            }
            if shift.match_at(prev, 0).is_some() {
                pair.1 += 1;
            }
            break;
        }
    }
    evidence
        .into_iter()
        .filter_map(|(offset, (all, scaled))| {
            (all >= 3 && all == scaled).then_some((offset, scaled))
        })
        .collect()
}

fn scaled_byte_assignments(source: &[char], name: &[char]) -> BTreeMap<Text, usize> {
    let Some(part) = view(source, name) else {
        return BTreeMap::new();
    };
    let assignment = re_m(&format!(
        concat!(
            r"^[ \t]*({id})[ \t]*=[ \t]*(?:",
            r"\(+[ \t]*{id}[ \t]*&[ \t]*0[xX][Ff][Ff][ \t]*\)",
            r"|M2C_FIELD\([ \t]*{id}[ \t]*,[ \t]*u8[ \t]*\*[ \t]*,[ \t]*[0-9]+[ \t]*\)",
            r")[ \t]*\*[ \t]*0[xX]10[ \t]*\)*[ \t]*;"
        ),
        id = IDENT,
    ));
    let body = part.body();
    let mut counts = BTreeMap::new();
    for found in assignment.find_all(body) {
        *counts.entry(group(body, &found, 1).to_vec()).or_default() += 1;
    }
    counts
}


/// The desired word slot can be occupied by a scaled byte that was drafted as a word.
/// Its values fit in a halfword when every assignment scales a byte and every read writes a texture field.
fn narrow_scaled_word_at_spill(
    source: &[char],
    name: &[char],
    header: &[char],
    mode: Span,
    texture: Span,
    local: &[char],
    assignments: usize,
) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, end)) = super::csource::find(source, name) else {
        return vec![];
    };
    let texture_name: String = local.iter().collect();
    let cursors = texture_cursors(source, &part.clean, header, start, end);
    let mut reads = 0;
    let mut companions: Vec<Edit> = vec![];
    for cursor in cursors {
        let scalar_s = format!(r"\*\(s16\s*\*\)\(\(u8\s*\*\){cursor}\s*\+\s*8\s*\)");
        let store = re_m(&format!(
            r"^[ \t]*(?:{cursor}->s|{scalar_s})\s*=\s*{texture_name}\s*;"
        ));
        reads += store.find_all(part.body()).len();
        for candidate in finditer(&scalar_texture_pair(&cursor), &part.clean, part.opening + 1, end) {
            if group(&part.clean, &candidate, 1) != local {
                continue;
            }
            let (lo, hi) = span(&candidate, 2);
            companions.push((lo, hi, cs(&format!("{cursor}->t"))));
        }
    }
    if reads == 0 || re(&format!(r"\b{texture_name}\b")).find_all(part.body()).len()
        != assignments + reads + 1
    {
        return vec![];
    }
    let offset = source[texture.0..texture.1]
        .iter().position(|ch| !ch.is_whitespace()).unwrap_or(0);
    let word_type = texture.0 + offset;
    if !matches!(source.get(word_type..word_type + 3), Some(['s' | 'u', '3', '2'])) {
        return vec![];
    }
    let narrowed = edit(
        &source[texture.0..texture.1],
        &[(offset, offset + 3, cs("u16"))],
    );
    let narrow_and_swap = [
        (mode.0, mode.1, narrowed),
        (texture.0, texture.1, source[mode.0..mode.1].to_vec()),
    ];
    let mut out = vec![(cs(FAMILY), edit(source, &narrow_and_swap))];
    for companion in companions.into_iter().take(4) {
        let edits = [narrow_and_swap[0].clone(), narrow_and_swap[1].clone(), companion];
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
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
    let packed = packed_halfword_producers(rows);
    let scaled = scaled_byte_stores(rows);
    if pairs.is_empty() && packed.is_empty() && scaled.is_empty() {
        return Vec::new();
    }
    let (declarations, narrow_anchors, unlabelled) = declarations(source, name, header);
    let mut exchanges = BTreeSet::new();
    for (word, narrow_width, narrow) in pairs {
        if let (Some(Some(first)), Some(Some(second))) = (
            declarations.get(&(Width::Word, word)),
            declarations.get(&(narrow_width, narrow)),
        ) {
            exchanges.insert((*first, *second));
        }
    }
    if !packed.is_empty() && !unlabelled.is_empty() {
        let assignments = packed_local_assignments(source, name);
        for (&(width, word), &current) in &relocations {
            if width != Width::Word || word == current {
                continue;
            }
            if let (Some(Some(first)), Some((bits, count))) = (
                declarations.get(&(Width::Word, word)),
                word.checked_add(2).and_then(|o| packed.get(&o)),
            ) {
                for (width, local, second) in &unlabelled {
                    if *width == Width::Half
                        && assignments.get(&(local.clone(), *bits)) == Some(count)
                    {
                        exchanges.insert((*first, *second));
                    }
                }
            }
        }
    }
    let mut reverse = BTreeSet::new();
    let mut narrowed = Vec::new();
    if !scaled.is_empty() && !unlabelled.is_empty() {
        let assignments = scaled_byte_assignments(source, name);
        for (&(width, target), &current) in &relocations {
            if width != Width::Word || target == current {
                continue;
            }
            let (Some(Some(mode)), Some(&count)) =
                (declarations.get(&(Width::Word, target)), scaled.get(&target))
            else {
                continue;
            };
            for (local_width, local, texture) in &unlabelled {
                if *local_width == Width::Word && assignments.get(local) == Some(&count) {
                    narrowed.extend(narrow_scaled_word_at_spill(
                        source, name, header, *mode, *texture, local, count
                    ));
                }
            }
        }
        for (&(width, target), &current) in &relocations {
            if width == Width::Word || target == current {
                continue;
            }
            for (local_width, local, second) in &unlabelled {
                let occupied = match local_width {
                    Width::Half if width == Width::Half => target,
                    Width::Word => target / 8 * 8 + 4,
                    _ => continue,
                };
                if !scaled
                    .get(&occupied)
                    .is_some_and(|count| assignments.get(local) == Some(count))
                {
                    continue;
                }
                if *local_width == Width::Word {
                    if let Some(anchors) = narrow_anchors
                        .get(&(width, target))
                        .filter(|a| a.len() <= 2)
                    {
                        reverse.extend(anchors.iter().map(|first| (*first, *second)));
                    }
                } else if let Some(Some(first)) = declarations.get(&(width, target)) {
                    exchanges.insert((*first, *second));
                }
            }
        }
    }
    exchanges
        .into_iter()
        .take(12)
        .chain(reverse.into_iter().take(16))
        .map(|((a, b), (c, d))| {
            (
                cs(FAMILY),
                edit(
                    source,
                    &[(a, b, source[c..d].to_vec()), (c, d, source[a..b].to_vec())],
                ),
            )
        })
        .chain(narrowed.into_iter().take(10))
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
    fn exchanges_a_named_single_field_spill_record() {
        let source = cs("void f(void) {\ns32 sp44;\nstruct { u8 value; } sp5FSaved;\nuse(sp44, sp5FSaved.value);\n}");
        let expected = cs("void f(void) {\nstruct { u8 value; } sp5FSaved;\ns32 sp44;\nuse(sp44, sp5FSaved.value);\n}");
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
        let multi = cs("void f(void) {\ns32 sp44;\nstruct { u8 value; u8 other; } sp5FSaved;\nuse(sp44, sp5FSaved.value);\n}");
        assert!(variants(&multi, &cs("f"), &rows, &[]).is_empty());
    }

    #[test]
    fn matches_an_unnamed_halfword_by_its_repeated_packed_producer() {
        let header = "void f(u16 packed) {\n";
        let body = "red = ((u32) (packed & 0xF800) >> 8);\n".repeat(3) + "use(red, sp44);\n}";
        let source = cs(&format!("{header}s32 sp44;\nu16 red;\n{body}"));
        let expected = cs(&format!("{header}u16 red;\ns32 sp44;\n{body}"));
        let mut rows = example_rows();
        rows.truncate(4);
        let producer = [
            (cs(">"), vec![], cs("andi $t0, $t1, 0xf800")),
            (cs(">"), vec![], cs("srl $t0, $t0, 8")),
            (cs(">"), vec![], cs("sh $t0, 0x46($sp)")),
        ];
        for _ in 0..3 {
            rows.extend(producer.clone());
        }
        assert_eq!(
            variants(&source, &cs("f"), &rows, &[]),
            vec![(cs(FAMILY), expected)]
        );
        rows.push((cs(">"), vec![], cs("sh $t2, 0x46($sp)")));
        assert!(variants(&source, &cs("f"), &rows, &[]).is_empty());
    }

    #[test]
    fn matches_a_halfword_exchange_by_its_repeated_scaled_byte_producer() {
        let body =
            "coordinate = ((input & 0xFF) * 0x10);\n".repeat(3) + "use(sp46, coordinate);\n}";
        let source = cs(&format!(
            "void f(u16 input) {{\nu16 sp46;\ns16 coordinate;\n{body}"
        ));
        let expected = cs(&format!(
            "void f(u16 input) {{\ns16 coordinate;\nu16 sp46;\n{body}"
        ));
        let group = [
            (cs(">"), vec![], cs("sll $t0, $t1, 4")),
            (cs(">"), vec![], cs("sh $t0, 0x46($sp)")),
            (cs("s"), cs("sh $t2, 0x46($sp)"), cs("sh $t2, 0x5e($sp)")),
        ];
        let rows = [group.clone(), group.clone(), group].concat();
        assert_eq!(
            variants(&source, &cs("f"), &rows, &[]),
            vec![(cs(FAMILY), expected)]
        );
    }

    #[test]
    fn clears_a_target_byte_slot_occupied_by_a_scaled_word() {
        let body = "word = ((packed & 0xFF) * 0x10);\n".repeat(3) + "use(word, sp47.value);\n}";
        let head = "void f(u16 packed) {\n";
        let source = cs(&format!(
            "{head}struct {{ u8 value; }} sp47;\ns32 word;\n{body}"
        ));
        let expected = cs(&format!(
            "{head}s32 word;\nstruct {{ u8 value; }} sp47;\n{body}"
        ));
        let group = [
            (cs(">"), vec![], cs("sll $t0, $t1, 4")),
            (cs(">"), vec![], cs("sw $t0, 0x44($sp)")),
            (cs("s"), cs("lbu $t2, 0x47($sp)"), cs("lbu $t2, 0x5f($sp)")),
        ];
        let rows = [group.clone(), group.clone(), group].concat();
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
    fn texture_spill_fixture() -> (Text, Vec<Row>) {
        let source = cs(concat!(
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n",
            "extern Vertex *out;\n",
            "void f(void) {\ns32 sp44;\ns32 a;\ns32 scaled;\n",
            "scaled = (tex & 0xFF) * 0x10;\n*(s16 *)((u8 *)out + 8) = scaled;\n",
            "*(s16 *)((u8 *)out + 10) = t;\n",
            "scaled = (tex & 0xFF) * 0x10;\nout->s = scaled;\n",
            "scaled = (tex & 0xFF) * 0x10;\nout->s = scaled;\n}"
        ));
        let mut rows = example_rows();
        rows.truncate(4);
        for _ in 0..3 {
            rows.push((cs(">"), vec![], cs("sll $t2, $t3, 4")));
            rows.push((cs(">"), vec![], cs("sw $t2, 0x44($sp)")));
        }
        (source, rows)
    }

    #[test]
    fn narrows_the_bounded_word_and_offers_the_companion_member_store() {
        let (source, rows) = texture_spill_fixture();
        let children = variants(&source, &cs("f"), &rows, &[]);
        assert!(children.iter().any(|(_, child)| {
            let text: String = child.iter().collect();
            text.contains("u16 scaled;\ns32 a;\ns32 sp44;")
                && text.contains("*(s16 *)((u8 *)out + 8) = scaled;\nout->t = t;")
        }));
    }

    #[test]
    fn does_not_narrow_a_texture_word_used_outside_the_bounded_stores() {
        let (source, rows) = texture_spill_fixture();
        let source: String = source.iter().collect();
        let wider_use = source.replace(
            "out->s = scaled;\n}", "out->s = scaled;\nobserve(scaled);\n}"
        );
        assert!(variants(&cs(&wider_use), &cs("f"), &rows, &[]).is_empty());
    }

}
