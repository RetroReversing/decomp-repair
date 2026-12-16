//! Exchange adjacent scalar byte initializations in a mixed scalar/record fallback.
//! A shared literal can still change the order and lifetime of GCC's allocated outputs.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, View, IDENT, NUMBER};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reorder_conditional_byte_fallbacks";
const BOUNDED_COUNTER: &str = "bounded_counter_fallback_order";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, BOUNDED_COUNTER],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(function) = view(source, name) else { return vec![] };
    if !contains(function.body(), "} else if") {
        return vec![];
    }
    let header = super::csource::blank(header);
    let clean = &function.clean;
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some() {
        return vec![];
    }
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_names.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec()).collect();
    let byte_aliases = re(r"\btypedef\b[^;{}]*\bu8\s*;").find_all(&context);
    if macros.contains(&cs("u8")) || byte_aliases.len() != 1
        || re(r"\btypedef\s+unsigned\s+char\s+u8\s*;").search(&context, 0).is_none()
    {
        return vec![];
    }
    let block = re_m(&format!(concat!(
        r"^[ \t]*\}}[ \t]*else[ \t]+if[ \t]*\([^\n]+\)[ \t]*\{{[ \t]*\r?\n",
        r"((?:[ \t]*{id}(?:\.{id})?[ \t]*=[ \t]*{num};[ \t]*\r?\n){{4}})",
        r"[ \t]*\}}"
    ), id = IDENT, num = NUMBER));
    let write = re_m(&format!(r"^[ \t]*({IDENT})(?:\.({IDENT}))?[ \t]*=[ \t]*({NUMBER});[ \t]*\r?\n"));
    let mut candidates = vec![];
    for site in finditer(&block, clean, function.opening + 1, function.end) {
        let (start, end) = span(&site, 1);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let writes = finditer(&write, clean, start, end);
        let [first, ..] = writes.as_slice() else { continue };
        let objects: BTreeSet<_> = writes.iter().map(|hit| group(clean, hit, 1)).collect();
        let literal = group(clean, first, 3);
        if writes.len() != 4 || objects.len() != 4 || writes.iter().any(|hit| group(clean, hit, 3) != literal)
            || writes.iter().filter(|hit| hit[4].is_some()).count() != 2
        {
            continue;
        }
        let mut scalar_writes = writes.iter().filter(|hit| hit[4].is_none());
        let (Some(left), Some(right)) = (scalar_writes.next(), scalar_writes.next()) else { continue };
        let scalars = [group(clean, left, 1), group(clean, right, 1)];
        if !scalars.into_iter().all(|token| {
            let identifier: String = token.iter().collect();
            // Reject other declaration spellings for either moved destination.
            let declarations = re(&format!(
                r"\b{IDENT}[ \t]+\**[ \t]*{identifier}[ \t]*(?=[;=,\[])"
            ));
            let multiple = re_m(&format!(
                r"^[ \t]*{IDENT}[ \t]+[^;(){{}}\n]*,[ \t]*\**[ \t]*{identifier}[ \t]*(?=[;=,\[])"
            ));
            !macros.contains(token) && multiple.search(function.body(), 0).is_none()
                && locals_for(&function).iter().any(|decl| {
                    decl.start < start && decl.name(&function) == token && decl.type_(&function) == cs("u8")
                        && clean[function.opening + 1..decl.start].iter().fold(0i32, |depth, c| {
                            depth + i32::from(*c == '{') - i32::from(*c == '}')
                        }) == 0
                })
                && declarations.find_all(function.body()).len() == 1
        }) {
            continue;
        }
        let (lo, mid) = span(left, 0);
        let (right_start, hi) = span(right, 0);
        if mid == right_start {
            let swapped = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
            candidates.push((cs(FAMILY), edit(source, &[(lo, hi, swapped)])));
        }
        if lo != span(first, 0).0 {
            continue;
        }
        let Some(member) = writes.iter().take(3).find(|hit| hit[4].is_some()) else { continue };
        if let Some(child) = bounded_counter(
            source, &function, &header, &context, &macros,
            (lo, span(member, 0).0, span(member, 0).1),
            scalars,
            (group(clean, member, 1), group(clean, member, 2)),
        ) {
            candidates.push((cs(BOUNDED_COUNTER), child));
        }
    }
    candidates
}

/// A positive signed halfword counter stays in range through a countdown.
/// Moving the independent record byte ahead of the scalar bytes preserves
/// the nearby reload decisions that can otherwise change with the test.
fn bounded_counter(
    source: &[char],
    part: &View,
    header: &[char],
    context: &[char],
    macros: &BTreeSet<Text>,
    (start, moved, stop): (usize, usize, usize),
    scalars: [&[char]; 2],
    (record, field): (&[char], &[char]),
) -> Option<Text> {
    let clean = &part.clean;
    let hidden_control = re_m(
        r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b(?:goto|continue|asm|__asm__?|(?:_+|sig)?setjmp)\b",
    );
    if part.body().contains(&'#')
        || hidden_control.search(context, 0).is_some()
        || contains(part.body(), "typedef")
        || re(r"\b(?:asm|__asm__?|(?:_+|sig)?setjmp)\b|\bgoto\s*\*")
            .search(part.body(), 0).is_some()
        || [("s16", 16, true), ("s32", 32, true), ("u32", 32, false)]
            .into_iter().any(|(ty, bits, signed)| {
                macros.contains(&cs(ty))
                    || scalar(&cs(ty), context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return None;
    }
    let spell = |word: &[char]| word.iter().collect::<String>();
    let macro_mentions = |id: &[char]| {
        re_m(&format!(
            r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*\b{}\b",
            spell(id),
        )).search(context, 0).is_some()
    };
    if [scalars[0], scalars[1], record].iter()
        .any(|id| address_taken(part.body(), id) || macro_mentions(id))
        || macros.contains(field)
    {
        return None;
    }
    let record_name = spell(record);
    let member_name = spell(field);
    let declaration = re_m(&format!(
        r"^[ \t]*struct[ \t]*\{{[ \t]*u8 {member_name};[ \t]*\}} {record_name};[ \t]*\r?$"
    ));
    let defs = finditer(&declaration, clean, part.opening + 1, start);
    let [definition] = defs.as_slice() else { return None };
    let record_at = span(definition, 0).0;
    let outermost = |at: usize| {
        super::c_scan::enclosing_block(clean, at as isize, part.opening as isize)
            == Some(part.opening as isize)
    };
    if !outermost(record_at)
        || super::loaded_byte_repairs::declarators(part.body(), record).len() > 1
        || super::loaded_byte_repairs::complex_declarator(part.body(), record)
    {
        return None;
    }

    // Only infer the signed object load for this exact field accessor.
    let field_macro = re_m(r"^[ \t]*#[ \t]*define M2C_FIELD\(expr, type_ptr, offset\) \(\*\(type_ptr\)\(\(s8 \*\)\(expr\) \+ \(offset\)\)\)[ \t]*\r?$");
    let field_macro_defs = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b");
    if field_macro.find_all(context).len() != 1 || field_macro_defs.find_all(context).len() != 1 {
        return None;
    }
    let seed_pattern = re_m(&format!(concat!(
        r"^[ \t]*({id}) = M2C_FIELD\({id}, s16 \*, {num}\);[ \t]*\r?\n",
        r"(?:[ \t]*{id} \+= {num};[ \t]*\r?\n)?",
        r"[ \t]*({id}) = \(u32\) \1;[ \t]*\r?\n",
        r"(?:[ \t]*{id} = [^;#{{}}\r\n]+;[ \t]*\r?\n){{0,3}}",
        r"[ \t]*if \(\1 > 0\) (\{{)[ \t]*\r?\n",
        r"(?:[ \t]*{id} = [^;#{{}}\r\n]+;[ \t]*\r?\n){{0,2}}",
        r"[ \t]*do (\{{)"
    ), id = IDENT, num = NUMBER));
    let direct_pattern = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(u32\)\(M2C_FIELD\({id}, s16 \*, {num}\)\);[ \t]*\r?\n",
        r"(?:[ \t]*{id} (?:=|\+=) [^;#{{}}\r\n]+;[ \t]*\r?\n){{0,3}}",
        r"[ \t]*if \(\1 > 0\) (\{{)[ \t]*\r?\n",
        r"(?:[ \t]*{id} = [^;#{{}}\r\n]+;[ \t]*\r?\n){{0,2}}",
        r"[ \t]*do (\{{)"
    ), id = IDENT, num = NUMBER));
    let separate = finditer(&seed_pattern, clean, part.opening + 1, start);
    let direct = finditer(&direct_pattern, clean, part.opening + 1, start);
    for (site, separate) in separate.iter().map(|site| (site, true))
        .chain(direct.iter().map(|site| (site, false)))
    {
        let (begin, finish) = span(site, 0);
        let counter_group = if separate { 2 } else { 1 };
        let guard = span(site, counter_group + 1).0;
        let opening = span(site, counter_group + 2).0;
        let seed = group(clean, site, 1);
        let counter = group(clean, site, counter_group);
        if source[begin..finish] != clean[begin..finish] || separate && seed == counter
            || [seed, counter].iter().any(|id| {
                macro_mentions(id) || address_taken(part.body(), id)
                    || declared(part, id, begin, header) != Some((cs("s32"), vec![]))
            })
        {
            continue;
        }
        let Some(loop_end) = close(clean, opening, '{', '}') else { continue };
        let Some(guard_end) = close(clean, guard, '{', '}') else { continue };
        if !(finish < start && stop < loop_end && loop_end < guard_end) {
            continue;
        }
        let whole = &clean[begin..loop_end];
        let word = |id: &[char]| re(&format!(r"\b{}\b", spell(id)));
        // The counter is initialized and decremented exactly once. The
        // positive guard tests the original load or the counter itself.
        if separate && word(seed).find_all(whole).len() != 3
            || word(counter).find_all(whole).len() != if separate { 3 } else { 4 }
            || re(r"\bcontinue\b").search(&clean[opening..loop_end], 0).is_some()
        {
            continue;
        }
        let latch = re_m(&format!(concat!(
            r"^[ \t]*({id}) = {count} - 1;[ \t]*\r?\n",
            r"(?:[ \t]*({id}) \+= {num};[ \t]*\r?\n)?",
            r"[ \t]*{count} = \1;[ \t]*\r?\n",
            r"[ \t]*(\}}) while \(((?:\(s16\) )?)\1 > 0\);"
        ), id = IDENT, num = NUMBER, count = spell(counter)));
        let hits = finditer(&latch, clean, stop, guard_end);
        let [latch_site] = hits.as_slice() else { continue };
        let (latch_at, latch_end) = span(latch_site, 0);
        let (cast, uncast) = span(latch_site, 4);
        let temp = group(clean, latch_site, 1);
        if cast == uncast || source[latch_at..latch_end] != clean[latch_at..latch_end]
            || span(latch_site, 3).1 != loop_end
            || latch_site[4].is_some() && {
                let advance = group(clean, latch_site, 2);
                advance == temp || advance == counter || macro_mentions(advance)
            }
            || macro_mentions(temp) || address_taken(part.body(), temp)
            || declared(part, temp, latch_at, header) != Some((cs("s32"), vec![]))
        {
            continue;
        }
        let labels = re_m(&format!(r"(?<![\w?:])({IDENT})[ \t]*:(?!:)"));
        let jumps = re(&format!(r"\bgoto\s+({IDENT})\s*;|&&\s*({IDENT})\b"));
        let incoming = finditer(&jumps, clean, part.opening + 1, part.end);
        if finditer(&labels, clean, begin, guard_end).iter().any(|label| {
            let label = group(clean, label, 1);
            incoming.iter().any(|jump| {
                (jump[2].is_some() && group(clean, jump, 1) == label
                    && !(opening..loop_end).contains(&span(jump, 0).0))
                    || (jump[4].is_some() && group(clean, jump, 2) == label)
            })
        }) {
            continue;
        }
        let stores = [source[moved..stop].to_vec(), source[start..moved].to_vec()].concat();
        return Some(edit(source, &[(start, stop, stores), (cast, uncast, vec![])]));
    }
    None
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reorder_conditional_byte_fallbacks.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = concat!(
        "void draw(int mode, int depth) {\n",
        "u8 a;\nu8 b;\nstruct { u8 value; } c;\nstruct { u8 value; } d;\n",
        "if (depth) {\nread(&c, &d);\n} else if (mode) {\n",
        "a = 176;\nb = 176;\nc.value = 176;\nd.value = 176;\n}\n",
        "consume(a, b, c.value, d.value);\n}\n",
    );

    fn run(source: &str, header: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("draw"), &cs(&format!("typedef unsigned char u8;\n{header}")))
    }

    #[test]
    fn swaps_only_adjacent_scalar_byte_stores() {
        let result = run(INPUT, "");
        assert_eq!(result, vec![(cs(FAMILY), cs(&INPUT.replace("a = 176;\nb = 176;", "b = 176;\na = 176;")))]);
    }

    const LOOP_TYPES: &str = concat!(
        "typedef short s16; typedef int s32; typedef unsigned int u32;\n",
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n",
    );

    const GUARDED_LOOP: &str = concat!(
        "void draw(int mode, int depth, char *face) {\n",
        "u8 a;\nu8 b;\nstruct { u8 value; } c;\nstruct { u8 value; } d;\n",
        "s32 seed;\ns32 count;\ns32 remaining;\n",
        "seed = M2C_FIELD(face, s16 *, 2);\nface += 4;\ncount = (u32) seed;\n",
        "if (seed > 0) {\ndo {\n",
        "if (depth) {\nfill(&d);\n} else if (mode) {\n",
        "a = 176;\nb = 176;\nc.value = 176;\nd.value = 176;\n}\n",
        "consume(a, b, c.value, d.value);\n",
        "remaining = count - 1;\ncount = remaining;\n} while ((s16) remaining > 0);\n",
        "}\n}\n",
    );

    #[test]
    fn couples_the_bounded_latch_with_member_first_fallback() {
        let expected = GUARDED_LOOP.replace("a = 176;\nb = 176;\nc.value = 176;","c.value = 176;\na = 176;\nb = 176;")
            .replace("(s16) remaining > 0", "remaining > 0");
        assert!(run(GUARDED_LOOP, LOOP_TYPES).contains(&(cs(BOUNDED_COUNTER), cs(&expected))));
    }

    #[test]
    fn handles_a_direct_count_guard_and_an_interleaved_address_step() {
        let input = GUARDED_LOOP
            .replace("seed = M2C_FIELD(face, s16 *, 2);\nface += 4;\ncount = (u32) seed;",
                     "count = (u32)(M2C_FIELD(face, s16 *, 2));\nface += 4;")
            .replace("if (seed > 0)", "if (count > 0)")
            .replace("b = 176;\nc.value = 176;", "c.value = 176;\nb = 176;")
            .replace("count = remaining;", "face += 12;\ncount = remaining;");
        let expected = input.replace("a = 176;\nc.value = 176;", "c.value = 176;\na = 176;")
            .replace("(s16) remaining > 0", "remaining > 0");
        assert_eq!(run(&input, LOOP_TYPES), vec![(cs(BOUNDED_COUNTER), cs(&expected))]);
        for invalid in [
            input.replace("face += 12;", "remaining += 12;"),
            input.replace("face += 4;", "count += 4;"),
            input.replace("if (count > 0)", "if (depth > 0)"),
        ] {
            assert!(run(&invalid, LOOP_TYPES).is_empty());
        }
    }

    #[test]
    fn requires_the_same_ordinary_counter_and_an_unskipped_guard() {
        for (from, to) in [
            ("s16 *, 2", "u16 *, 2"),
            ("remaining = count - 1", "remaining = count + 1"),
            ("if (seed > 0)", "if (seed >= 0)"),
            ("face += 4;", "count = seed;\nface += 4;"),
            ("if (depth)", "if (count)"),
            ("fill(&d);", "if (depth) continue;"),
            ("fill(&d);", "fill(&c);"),
            ("struct { u8 value; } c;", "volatile struct { u8 value; } c;"),
            ("struct { u8 value; } c;", "struct { u8 value; } c;\ngoto label;"),
        ] {
            let source = GUARDED_LOOP.replace(from, to).replace("consume(a", "label:\nconsume(a");
            assert!(run(&source, LOOP_TYPES).iter().all(|(family, _)| family != &cs(BOUNDED_COUNTER)), "{to}");
        }
        assert!(run(GUARDED_LOOP, &LOOP_TYPES.replace(" + (offset)", " - (offset)"))
            .iter().all(|(family, _)| family != &cs(BOUNDED_COUNTER)));
    }

    #[test]
    fn requires_independent_ordinary_byte_destinations_and_one_literal() {
        for (old, new) in [
            ("u8 a;", "volatile u8 a;"),
            ("u8 a;", "static u8 a;"),
            ("a = 176;", "a = 1;"),
            ("b = 176;", "a = 176;"),
            ("read(&c, &d);", "read(&a, &d);"),
            ("if (depth)", "volatile int a;\nif (depth)"),
        ] {
            assert!(run(&INPUT.replace(old, new), "").is_empty(), "{new}");
        }
        assert!(run(INPUT, "#define a write_through_pointer").is_empty());
        assert!(run(INPUT, "typedef volatile unsigned char u8;").is_empty());
    }
}
