//! Read the first two UV pairs before writing the later halfwords of the scratch record.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "interleave_projected_texture_bytes";
const DELAY_PALETTE: &str = "delay_overlay_palette_through_texture";
const ORDER_HIGH_PAIR: &str = "schedule_overlay_high_texture_bytes";
const ORDER_OVERLAY_WORDS: &str = "schedule_overlay_reads_after_word_updates";
const OVERLAY: &str = "reorder_projected_overlay_uv_reads";
const FIELD_ACCESS: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, OVERLAY, ORDER_OVERLAY_WORDS, ORDER_HIGH_PAIR, DELAY_PALETTE],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u16 *, 6)") || !contains(source, "u8 *, 3)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(&context, 0).is_some()
        || [("u16", (16, false)), ("u8", (8, false)), ("s8", (8, true))]
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let macro_rx = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b[^\r\n]*"));
    let macros = macro_rx.find_all(&context);
    let access: Vec<_> = macros.iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .collect();
    if access.len() != 1 || group(&context, access[0], 0) != cs(FIELD_ACCESS) {
        return vec![];
    }
    let macros: BTreeSet<_> = macros.iter()
        .map(|m| group(&context, m, 1).to_vec())
        .filter(|word| word != &cs("M2C_FIELD"))
        .collect();

    let writes = re_m(&format!(concat!(
        r"^[ \t]*M2C_FIELD\(({id}), u16 \*, 2\) = \(u16\) \(\(({id}) \*\)({id})\)->texture\[[0-3]\];\r?\n",
        r"((?:[ \t]*M2C_FIELD\(\1, u16 \*, [46]\) = \(u16\) \(\(\2 \*\)\3\)->texture\[[0-3]\];\r?\n){{2}})"
    ), id = IDENT));
    let later_offsets = re(r"u16 \*, 4\).*?\n[ \t]*M2C_FIELD\(\w+, u16 \*, 6\)");
    let words = re(IDENT);
    let mut out = Vec::new();
    for hit in finditer(&writes, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let (later_start, later_end) = span(&hit, 4);
        if later_offsets.search(&clean[later_start..later_end], 0).is_none()
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
        {
            continue;
        }
        let buffer: String = group(clean, &hit, 1).iter().collect();
        let input = group(clean, &hit, 3);
        let read = re(&format!(
            r"[ \t]*({IDENT}) = M2C_FIELD\({buffer}, u8 \*, ([0-7])\) \* (?:0x10|16);\r?\n"
        ));
        // The scratch writes stay together. Only move the first coordinate
        // read across other independent reads of the same byte record.
        let mut at = end;
        let mut spans = Vec::new();
        let mut destinations = BTreeSet::new();
        for offset in ['0', '1', '4', '2', '3', '5', '6', '7'] {
            let Some(line) = read.match_at(clean, at) else { break };
            let value = group(clean, &line, 1);
            if group(clean, &line, 2) != [offset]
                || value == group(clean, &hit, 1)
                || value == input
                || !destinations.insert(value.to_vec())
                || address_taken(part.body(), value)
                || !declared(&part, value, at, header).is_some_and(|(kind, stars)| {
                    stars.is_empty()
                        && matches!(kind.iter().collect::<String>().as_str(), "s16" | "u16" | "s32" | "u32")
                        && scalar(&kind, &context, Some(&arch), &[])
                            .is_some_and(|(bits, _)| bits >= 16)
                })
            {
                break;
            }
            let stop = span(&line, 0).1;
            spans.push((at, stop));
            at = stop;
        }
        if spans.len() == 8
            && re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|u8|s16|u16|s32|u32)\s*;")
                .search(&context, 0)
                .is_none()
            && source[start..at] == clean[start..at]
            && !words.find_all(&clean[start..at]).iter()
                .any(|m| macros.contains(group(&clean[start..at], m, 0)))
        {
            let first_end = spans[0].1;
            let move_end = spans[3].1;
            let replacement = [&source[first_end..move_end], &source[end..first_end]].concat();
            out.push((cs(OVERLAY), edit(source, &[(end, move_end, replacement)])));
            if out.len() == 8 {
                break;
            }
        }
        let mut cursor = end;
        let mut offsets = BTreeSet::new();
        for _ in 0..4 {
            let Some(line) = read.match_at(clean, cursor) else { break };
            let value = group(clean, &line, 1);
            if value == group(clean, &hit, 1)
                || value == input
                || address_taken(part.body(), value)
                || !declared(&part, value, cursor, header).is_some_and(|(kind, stars)| {
                    stars.is_empty()
                        && scalar(&kind, &context, Some(&arch), &[])
                            .is_some_and(|(bits, _)| bits >= 16)
                })
            {
                break;
            }
            let offset = group(clean, &line, 2)[0];
            if offset > '3' {
                break;
            }
            offsets.insert(offset);
            cursor = span(&line, 0).1;
        }
        let region = &clean[start..cursor];
        if offsets.len() != 4 || source[start..cursor] != *region
            || words.find_all(region).iter().any(|m| macros.contains(group(region, m, 0)))
        {
            continue;
        }
        let replacement = [&source[end..cursor], &source[later_start..later_end]].concat();
        out.push((cs(FAMILY), edit(source, &[(later_start, cursor, replacement)])));
        if out.len() == 8 {
            break;
        }
    }
    let paired = re_m(&format!(
        concat!(
            r"^[ \t]*M2C_FIELD\(({id}), u16 \*, 2\) = \(u16\) \(\(({id}) \*\)({id})\)->texture\[[0-3]\];\r?\n",
            r"([ \t]*({id}) = M2C_FIELD\(\1, u8 \*, 0\) \* (?:0x10|16);\r?\n)",
            r"([ \t]*({id}) = M2C_FIELD\(\1, u8 \*, 1\) \* (?:0x10|16);\r?\n)",
            r"([ \t]*({id}) = M2C_FIELD\(\1, u8 \*, 2\) \* (?:0x10|16);\r?\n)",
            r"([ \t]*({id}) = M2C_FIELD\(\1, u8 \*, 3\) \* (?:0x10|16);\r?\n)",
            r"[ \t]*M2C_FIELD\(\1, u16 \*, 4\) = \(u16\) \(\(\2 \*\)\3\)->texture\[[0-3]\];\r?\n",
            r"[ \t]*M2C_FIELD\(\1, u16 \*, 6\) = \(u16\) \(\(\2 \*\)\3\)->texture\[[0-3]\];\r?\n"
        ),
        id = IDENT
    ));
    let volatile_type = re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|u8|s16|u16|s32|u32)\s*;");
    if volatile_type.search(&context, 0).is_none() {
        for hit in finditer(&paired, clean, part.opening, part.end) {
            let (start, end) = span(&hit, 0);
            let (first, _) = span(&hit, 4);
            let (_, last) = span(&hit, 8);
            let mut destinations = BTreeSet::new();
            if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
                || words.find_all(&clean[start..end]).iter().any(|m| {
                    macros.contains(group(&clean[start..end], m, 0))
                })
                || ![5, 7, 9, 11].into_iter().all(|index| {
                    let value = group(clean, &hit, index);
                    value != group(clean, &hit, 1)
                        && value != group(clean, &hit, 3)
                        && destinations.insert(value.to_vec())
                        && !address_taken(part.body(), value)
                        && declared(&part, value, span(&hit, index).0, header)
                            .is_some_and(|(kind, stars)| {
                                stars.is_empty()
                                    && matches!(kind.iter().collect::<String>().as_str(), "s16" | "u16" | "s32" | "u32")
                                    && scalar(&kind, &context, Some(&arch), &[])
                                        .is_some_and(|(bits, _)| bits >= 16)
                            })
                })
            {
                continue;
            }
            let replacement = [&source[span(&hit, 6).0..last], &source[first..span(&hit, 4).1]].concat();
            out.push((cs(OVERLAY), edit(source, &[(first, last, replacement)])));
            if out.len() < 8 {
                let (a, mid) = span(&hit, 8);
                let (second, b) = span(&hit, 10);
                let swapped = [&source[second..b], &source[a..mid]].concat();
                out.push((cs(OVERLAY), edit(source, &[(a, b, swapped)])));
            }
            if out.len() >= 8 {
                break;
            }
        }
    }
    if volatile_type.search(&context, 0).is_none() {
        out.extend(schedule_overlay_word_updates(source, &part, header, &context, &macros));
    }
    out
}

fn schedule_overlay_word_updates(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    context: &[char],
    macros: &BTreeSet<Text>,
) -> Vec<(Text, Text)> {
    use super::integer_repair_support::macro_argument_mentions;
    use super::schedule_scaled_uv_reads::ordinary_global_texture;
    let clean = &part.clean;
    if re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || ["s8", "u8", "s16", "u16", "s32", "u32"].iter().any(|ty| macros.contains(&cs(ty)))
    {
        return vec![];
    }

    let prefix = format!(
        r"^[ \t]*M2C_FIELD\(({IDENT}), u16 \*, 2\) = \(u16\) \(\(({IDENT}) \*\)({IDENT})\)->texture\[[0-3]\];\r?\n"
    );
    let read = |offset| {
        format!(r"[ \t]*({IDENT}) = M2C_FIELD\(\1, u8 \*, {offset}\) \* 0x10;\r?\n")
    };
    let write = |offset| {
        format!(r"[ \t]*M2C_FIELD\(\1, u16 \*, {offset}\) = \(u16\) \(\(\2 \*\)\3\)->texture\[[0-3]\];\r?\n")
    };
    let schedules = [
        (
            ORDER_OVERLAY_WORDS,
            [read(1), read(2), read(0), read(3), write(4), write(6), read(5), read(4), read(6), read(7)],
            [0, 3, 1, 2, 5, 6, 4, 7, 8, 9, 10],
        ),
        (
            ORDER_HIGH_PAIR,
            [read(0), read(1), read(2), write(4), write(6), read(3), read(5), read(4), read(6), read(7)],
            [0, 1, 2, 3, 4, 5, 6, 8, 7, 9, 10],
        ),
        (
            ORDER_OVERLAY_WORDS,
            [write(4), write(6), read(1), read(4), read(2), read(0), read(3), read(5), read(6), read(7)],
            [0, 6, 3, 5, 1, 2, 7, 8, 4, 9, 10],
        ),
        (
            DELAY_PALETTE,
            [read(0), read(1), read(3), read(2), write(4), write(6), read(5), read(4), read(6), read(7)],
            [0, 1, 2, 4, 3, 5, 6, 7, 8, 9, 10],
        ),
    ];
    let words = re(IDENT);
    let arch = cs("mips");
    let mut out = Vec::new();
    for (family, statements, order) in schedules {
        let run = re_m(&format!("{prefix}{}", statements.concat()));
        out.extend(finditer(&run, clean, part.opening + 1, part.end).iter().filter_map(|hit| {
            let (start, end) = span(hit, 0);
            let region = &clean[start..end];
            let buffer = group(clean, hit, 1);
            let input = group(clean, hit, 3);
            let mut names = BTreeSet::new();
            if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != *region
                || words.find_all(region).iter().any(|m| macros.contains(group(region, m, 0)))
                || !ordinary_global_texture(part, context, buffer)
                || !(4..=11).all(|index| {
                    let dest = group(clean, hit, index);
                    dest != buffer && dest != input && names.insert(dest)
                        && !address_taken(part.body(), dest)
                        && declared(part, dest, span(hit, index).0, header).is_some_and(|(kind, stars)| {
                            stars.is_empty()
                                && matches!(kind.iter().collect::<String>().as_str(), "s16" | "u16" | "s32" | "u32")
                                && scalar(&kind, context, Some(&arch), &[]).is_some_and(|(bits, _)| bits >= 16)
                        })
                })
            {
                return None;
            }
            let names = names.into_iter().map(|name| name.iter().collect::<String>())
                .collect::<Vec<_>>().join("|");
            let tokens = re(&format!(r"\b(?:{names})\b"));
            if tokens.search(context, 0).is_some() || macro_argument_mentions(context, part.body(), &tokens) {
                return None;
            }
            let lines: Vec<_> = source[start..end].split_inclusive(|&ch| ch == '\n').collect();
            // Keep the three writes in order. Each byte read stays after the write
            // that covers its offset, though it can cross an unrelated write.
            if family == DELAY_PALETTE {
                let (palette_start, palette_end) = overlay_palette_assignment(
                    source, part, header, context, macros, start, end,
                )?;
                let replacement = order[..9].iter().map(|&i| lines[i])
                    .chain([&source[palette_start..palette_end]])
                    .chain(order[9..].iter().map(|&i| lines[i]))
                    .flatten().copied().collect();
                return Some((cs(family), edit(source, &[
                    (palette_start, palette_end, vec![]), (start, end, replacement),
                ])));
            }
            let replacement = order.iter().flat_map(|&i| lines[i].iter().copied()).collect();
            Some((cs(family), edit(source, &[(start, end, replacement)])))
        }).take(8));
    }
    out
}

fn overlay_palette_assignment(
    source: &[char],
    part: &super::integer_repair_support::View,
    header: &[char],
    context: &[char],
    macros: &BTreeSet<Text>,
    start: usize,
    end: usize,
) -> Option<(usize, usize)> {
    use super::c_scan::enclosing_block;
    let clean = &part.clean;
    let block = usize::try_from(enclosing_block(clean, start as isize, part.opening as isize)?).ok()?;
    let assignment = re_m(&format!(r"^[ \t]*({IDENT}) = ({IDENT}) >> 0xC;\r?\n"));
    let previous = finditer(&assignment, clean, block + 1, start);
    let [palette] = previous.as_slice() else { return None };
    let (from, to) = span(palette, 0);
    let (dest, packed) = (group(clean, palette, 1), group(clean, palette, 2));
    let name = |word: &[char]| word.iter().collect::<String>();
    let (dest_name, packed_name) = (name(dest), name(packed));
    let packed_word = re(&format!(r"\b{packed_name}\b"));
    let masked = re(&format!(r"\(({packed_name}) & 0xFFF\)"));
    let straight = re(&format!(
        r"\A(?:[ \t]*(?:{IDENT}|M2C_FIELD\([^;\r\n]+\)) = [^;{{}}\r\n]+;\r?\n)*\Z"
    ));
    let calls = re(&format!(r"\b(?!M2C_FIELD\b){IDENT}[ \t]*\("));
    let between = &clean[to..start];
    let touched = &clean[to..end];
    if source[from..end] != clean[from..end]
        || !matches!(rstrip(&clean[..from]).last(), Some(';' | '{' | '}'))
        || straight.search(between, 0).is_none()
        || calls.search(between, 0).is_some()
        || dest == packed
        || [dest, packed].into_iter().any(|local| {
            address_taken(part.body(), local)
                || re(&format!(r"\b{}\b", name(local))).search(context, 0).is_some()
                || declared(part, local, from, header) != Some((cs("u16"), vec![]))
        })
        || re(&format!(r"\b{dest_name}\b")).search(touched, 0).is_some()
        || re(IDENT).find_all(between).iter().any(|site| macros.contains(group(between, site, 0)))
        || packed_word.find_all(touched).iter().map(|hit| span(hit, 0))
            .ne(masked.find_all(between).iter().map(|hit| span(hit, 1)))
    {
        return None;
    }
    Some((from, to))
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "interleave_projected_texture_bytes.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "
typedef signed char s8;
typedef unsigned char u8;
typedef unsigned short u16;
typedef signed short s16;
";

    const WRITES: &str = concat!(
        "M2C_FIELD(scratch, u16 *, 4) = (u16) ((Face *)face)->texture[0];\n",
        "M2C_FIELD(scratch, u16 *, 6) = (u16) ((Face *)face)->texture[1];\n"
    );
    const READS: &str = concat!(
        "s0 = M2C_FIELD(scratch, u8 *, 0) * 0x10;\n",
        "t0 = M2C_FIELD(scratch, u8 *, 1) * 0x10;\n",
        "s1 = M2C_FIELD(scratch, u8 *, 2) * 0x10;\n",
        "t1 = M2C_FIELD(scratch, u8 *, 3) * 0x10;\n"
    );

    fn fixture(stores: &str) -> String {
        format!(concat!(
            "{}\nvoid draw(void) {{\ns16 s0;\ns16 t0;\ns16 s1;\ns16 t1;\n",
            "M2C_FIELD(scratch, u16 *, 2) = (u16) ((Face *)face)->texture[2];\n",
            "{}\n}}"
        ), FIELD_ACCESS, stores)
    }

    #[test]
    fn interleaves_only_disjoint_offsets() {
        let source = fixture(&format!("{WRITES}{READS}"));
        let expected = fixture(&format!("{READS}{WRITES}"));
        let result = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert_eq!(result, vec![(cs(FAMILY), cs(&expected))]);
    }

    #[test]
    fn reschedules_a_complete_overlay_read_run_without_moving_writes() {
        let declarations = "s16 s2;\ns16 t2;\ns16 s3;\ns16 t3;\n";
        let line = |name: &str, offset: u8| {
            format!("{name} = M2C_FIELD(scratch, u8 *, {offset}) * 0x10;\n")
        };
        let reads = [( "s0", 0), ("t0", 1), ("s2", 4), ("s1", 2),
                     ("t1", 3), ("t2", 5), ("s3", 6), ("t3", 7)]
            .map(|(name, offset)| line(name, offset));
        let make = |order: &[usize]| {
            let text: String = order.iter().map(|&i| reads[i].as_str()).collect();
            fixture(&format!("{WRITES}{text}"))
                .replace("s16 s0;\n", &format!("{declarations}s16 s0;\n"))
        };
        let source = make(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let expected = make(&[1, 2, 3, 0, 4, 5, 6, 7]);
        assert_eq!(variants(&cs(&source), &cs("draw"), &cs(HEADER)),
                   vec![(cs(OVERLAY), cs(&expected))]);
        let aliased = source.replace("s2 = M2C_FIELD", "s0 = M2C_FIELD");
        assert!(variants(&cs(&aliased), &cs("draw"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn moves_a_read_within_interleaved_first_pairs() {
        let source = fixture(&format!("{READS}{WRITES}"));
        let lines: Vec<_> = READS.lines().collect();
        let expected = fixture(&format!(
            "{}\n{}\n{}\n{}\n{WRITES}", lines[1], lines[2], lines[0], lines[3]
        ));
        let second_pair = fixture(&format!(
            "{}\n{}\n{}\n{}\n{WRITES}", lines[0], lines[1], lines[3], lines[2]
        ));
        assert_eq!(variants(&cs(&source), &cs("draw"), &cs(HEADER)),
                   vec![(cs(OVERLAY), cs(&expected)), (cs(OVERLAY), cs(&second_pair))]);
        let aliased = source.replace("s1 = M2C_FIELD", "s0 = M2C_FIELD");
        assert!(variants(&cs(&aliased), &cs("draw"), &cs(HEADER)).is_empty());
    }

    #[test]
    fn schedules_overlay_palette_after_the_two_later_byte_reads() {
        let first = READS.lines().collect::<Vec<_>>();
        let later = concat!(
            "t2 = M2C_FIELD(scratch, u8 *, 5) * 0x10;\n",
            "s2 = M2C_FIELD(scratch, u8 *, 4) * 0x10;\n",
            "s3 = M2C_FIELD(scratch, u8 *, 6) * 0x10;\n",
            "t3 = M2C_FIELD(scratch, u8 *, 7) * 0x10;\n",
        );
        let original = first.iter().take(2).chain([&first[3], &first[2]])
            .map(|line| format!("{line}\n")).collect::<String>();
        let source = fixture(&format!("{original}{WRITES}{later}"))
            .replace("void draw(void)", "extern void *scratch;\nvoid draw(void)")
            .replace("s16 s0;", "s16 s2;\ns16 t2;\ns16 s3;\ns16 t3;\nu16 packed;\nu16 palette;\ns16 s0;")
            .replace("M2C_FIELD(scratch, u16 *, 2)", "packed = 0;\npalette = packed >> 0xC;\ns3 = (packed & 0xFFF);\nM2C_FIELD(scratch, u16 *, 2)");
        let expected = source.replace(&original, READS)
            .replace("palette = packed >> 0xC;\n", "")
            .replace("s3 = M2C_FIELD", "palette = packed >> 0xC;\ns3 = M2C_FIELD");
        let select = |s: &str| {
            variants(&cs(s), &cs("draw"), &cs(HEADER)).into_iter()
                .filter(|(family, _)| *family == cs(DELAY_PALETTE)).collect::<Vec<_>>()
        };
        assert_eq!(select(&source), [(cs(DELAY_PALETTE), cs(&expected))]);
        assert!(select(&source.replace("s3 = (packed & 0xFFF);", "packed = 0;")).is_empty());
        assert!(select(&source.replace("s3 = (packed & 0xFFF);", "s3 = palette;")).is_empty());
        assert!(select(&source.replace("packed = 0;", "packed = 0;\nescape(&palette);")).is_empty());
    }

    #[test]
    fn schedules_disjoint_overlay_reads_after_the_word_updates() {
        let coords = [
            "t0 = M2C_FIELD(scratch, u8 *, 1) * 0x10;\n",
            "s1 = M2C_FIELD(scratch, u8 *, 2) * 0x10;\n",
            "s0 = M2C_FIELD(scratch, u8 *, 0) * 0x10;\n",
            "t1 = M2C_FIELD(scratch, u8 *, 3) * 0x10;\n",
        ];
        let trailer = concat!(
            "t2 = M2C_FIELD(scratch, u8 *, 5) * 0x10;\n",
            "s2 = M2C_FIELD(scratch, u8 *, 4) * 0x10;\n",
            "s3 = M2C_FIELD(scratch, u8 *, 6) * 0x10;\n",
            "t3 = M2C_FIELD(scratch, u8 *, 7) * 0x10;\n",
        );
        let before = coords.concat();
        let after = [coords[2], coords[0], coords[1], WRITES, coords[3]].concat();
        let source = fixture(&format!("{before}{WRITES}{trailer}"))
            .replace("void draw(void)", "extern void *scratch;\nvoid draw(void)")
            .replace("s16 s0;", "s16 s2;\ns16 t2;\ns16 s3;\ns16 t3;\ns16 s0;");
        let expected = source.replace(&format!("{before}{WRITES}"), &after);
        let select = |s: &str, header: &str| {
            variants(&cs(s), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(ORDER_OVERLAY_WORDS))
                .collect::<Vec<_>>()
        };
        assert_eq!(select(&source, HEADER), [(cs(ORDER_OVERLAY_WORDS), cs(&expected))]);
        let late_reads: Vec<_> = trailer.split_inclusive('\n').collect();
        let word_first = [WRITES, coords[0], late_reads[1], coords[1], coords[2],
                          coords[3], late_reads[0], late_reads[2], late_reads[3]].concat();
        let reordered_source = source.replace(&format!("{before}{WRITES}{trailer}"), &word_first);
        assert_eq!(select(&reordered_source, HEADER), [(cs(ORDER_OVERLAY_WORDS), cs(&expected))]);
        assert!(select(&reordered_source.replace("s16 s2;", "s16 s2;\nescape(&s2);"), HEADER).is_empty());
        let reordered = expected.replace(trailer, &[
            "s2 = M2C_FIELD(scratch, u8 *, 4) * 0x10;\n",
            "t2 = M2C_FIELD(scratch, u8 *, 5) * 0x10;\n",
            "s3 = M2C_FIELD(scratch, u8 *, 6) * 0x10;\n",
            "t3 = M2C_FIELD(scratch, u8 *, 7) * 0x10;\n",
        ].concat());
        let high_pair = |s: &str| {
            variants(&cs(s), &cs("draw"), &cs(HEADER)).into_iter()
                .filter(|(family, _)| *family == cs(ORDER_HIGH_PAIR))
                .collect::<Vec<_>>()
        };
        assert_eq!(high_pair(&expected), [(cs(ORDER_HIGH_PAIR), cs(&reordered))]);
        assert!(high_pair(&reordered).is_empty());
        assert!(high_pair(&expected.replace("s16 t3;", "s16 t3;\nescape(&t3);")).is_empty());
        for invalid in [
            source.replace("extern void *scratch;", "extern void *volatile scratch;"),
            source.replace("s16 t3;", "s16 t3;\nescape(&t3);"),
            source.replace("t3 = M2C_FIELD", "s3 = M2C_FIELD"),
            source.replace("u8 *, 3", "u8 *, 4"),
        ] {
            assert!(select(&invalid, HEADER).is_empty(), "{invalid}");
        }
        let macros = format!("{HEADER}\n#define ESCAPE(x) escape(&(x))\n");
        assert!(select(&source.replace("s16 t3;", "s16 t3;\nESCAPE(t3);"), &macros).is_empty());
    }

    #[test]
    fn rejects_a_crossing_read_or_a_changed_field_macro() {
        for source in [
            fixture(&format!("{WRITES}{}", READS.replace("u8 *, 2", "u8 *, 4"))),
            fixture(&format!("{WRITES}{READS}")).replace("+ (offset)", "- (offset)"),
            fixture(&format!("{WRITES}{READS}")).replace("s16 s0;", "s16 s0;\nescape(&s0);"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
