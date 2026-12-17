//! Order scalar declarations by first use, group simple byte records beside halfwords, and group named spill slots.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "scalar_declarations_by_use";
const SHARED_BLUE_ORDER: &str = "place_shared_blue_after_color_input";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SHARED_BLUE_ORDER],
    needs: &["source", "name", "header"],
    order: 157,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Declaration {
    line: (usize, usize),
    kind: Text,
    name: Text,
}

fn spill_offset(name: &[char]) -> Option<usize> {
    let digits: String = name.strip_prefix(&['s', 'p'])?.iter()
        .take_while(|ch| ch.is_ascii_hexdigit()).collect();
    usize::from_str_radix(&digits, 16).ok()
}

/// Keep a narrow halfword bank with the neighboring labeled byte records.
/// Try including the boundary halfword or leaving that slot independent.
fn narrow_spill_runs(
    source: &[char],
    declarations: &[Declaration],
    records: &[((usize, usize), Text, Text)],
) -> Vec<Text> {
    let mut bytes: Vec<_> = records.iter().filter_map(|&(line, _, ref name)| {
        spill_offset(name).filter(|offset| offset % 8 == 7).map(|offset| (offset, line))
    }).collect();
    if !(2..=8).contains(&bytes.len()) {
        return vec![];
    }
    bytes.sort_by_key(|&(offset, _)| offset);
    if bytes.windows(2).any(|pair| pair[1].0 - pair[0].0 != 8) {
        return vec![];
    }

    let is_halfword = |d: &&Declaration| d.kind.ends_with(&['1', '6']);
    let first_record = bytes.iter().map(|&(_, (start, _))| start).min().unwrap();
    let Some(position) = declarations.iter().filter(is_halfword).find(|d| d.line.1 == first_record) else {
        return vec![];
    };
    let anchor = position.line.0;
    let before_bytes = bytes[0].0;
    let mut halves: Vec<_> = declarations.iter().filter(is_halfword).filter_map(|d| {
        spill_offset(&d.name)
            .filter(|&slot| slot < before_bytes && slot % 8 == 6)
            .map(|slot| (slot, d.line))
    }).collect();
    halves.sort_by_key(|&(offset, _)| offset);
    let Some(run) = halves.chunk_by(|left, right| right.0 - left.0 <= 16).last() else {
        return vec![];
    };
    if !(4..=16).contains(&run.len()) || run.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return vec![];
    }

    let last_byte = bytes.last().unwrap().0;
    if let Some(next) = last_byte.checked_add(8).and_then(|offset| {
        declarations.iter().find(|d| d.kind.ends_with(&['8']) && spill_offset(&d.name) == Some(offset))
            .map(|d| (offset, d.line))
    }) {
        bytes.push(next);
    }
    let mut result = vec![];
    for halves in [run, &run[..run.len() - 1]] {
        if halves.len() < 4 || before_bytes - halves.last().unwrap().0 > 17 {
            continue;
        }
        let lines: Vec<_> = halves.iter().chain(&bytes).map(|&(_, line)| line).collect();
        if lines.iter().any(|&(start, _)| start == anchor) {
            continue;
        }
        let combined = lines.iter().flat_map(|&(a, b)| source[a..b].iter().copied()).collect();
        let mut edits: Vec<Edit> = lines.into_iter().map(|(a, b)| (a, b, vec![])).collect();
        edits.push((anchor, anchor, combined));
        let child = edit(source, &edits);
        if child != source {
            result.push(child);
        }
    }
    result
}

// All positions lie in the already parsed, initializer-free declaration
// prefix. Try the shared halfword immediately after a later packed shade.
fn shared_blue_order(
    source: &[char], clean: &[char], body_start: usize, end: usize,
    context: &[char], declarations: &[Declaration],
) -> Vec<Text> {
    if !contains(&clean[body_start..end], "writeSecondNativePayload")
        || contains(&clean[body_start..end], "#")
        || ["__LINE__", "__COUNTER__"].iter().any(|word| contains(context, word))
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b").search(context, 0).is_some()
    {
        return vec![];
    }
    let projected = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* 0x10;\r?$"
    ));
    let native = re_m(&format!(
        r"^[ \t]*({IDENT}) = \({IDENT} & 0x1F\) \* 8;\r?$"
    ));
    let payload = re_m(&format!(
        r"^[ \t]*writeSecondNativePayload\(&({id})->ba, &\1->rg, ({id}), ",
        id=IDENT,
    ));
    let packed_inputs = re_m(&format!(
        concat!(
            r"^[ \t]*{id} = [^;\r\n]*\(({id}) & 0xF800\)[^;\r\n]*;\r?\n",
            r"[ \t]*{id} = [^;\r\n]*\(\1 & 0x7E0\)[^;\r\n]*;\r?\n",
            r"[ \t]*{id} = [^;\r\n]*\(\1 & 0x1F\)[^;\r\n]*;\r?$"
        ),
        id=IDENT,
    ));
    let names = |pattern, group_index| {
        finditer(pattern, clean, body_start, end).iter()
            .map(|hit| group(clean, hit, group_index)).collect::<BTreeSet<_>>()
    };
    let projected = names(&projected, 1);
    let native = names(&native, 1);
    let payload = names(&payload, 2);
    let packed_inputs = names(&packed_inputs, 1);
    let mut proposals = Vec::new();
    for shared in declarations.iter().filter(|decl| {
        decl.kind == cs("s16") && projected.contains(decl.name.as_slice())
            && native.contains(decl.name.as_slice()) && payload.contains(decl.name.as_slice())
    }) {
        for anchor in declarations.iter().filter(|decl| {
            decl.line.0 >= shared.line.1 && decl.kind == cs("u16")
                && packed_inputs.contains(decl.name.as_slice())
        }) {
            let (lo, hi) = shared.line;
            let at = anchor.line.1;
            proposals.push(edit(source, &[(lo, hi, vec![]), (at, at, source[lo..hi].to_vec())]));
            if proposals.len() == 12 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let type_names = re(&format!(
        r"\btypedef\b(?:[^{{}};]|\{{[^{{}}]*\}})*?\b({IDENT})\s*;"
    ));
    let mut types: BTreeSet<Text> = finditer(&type_names, &context, 0, context.len())
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    types.extend(["void", "char", "short", "int", "long", "float", "double"].map(cs));
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&define, &context, 0, context.len())
        .iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let scalar = re(&format!(
        r"^[ \t]*([su](?:8|16|32))[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n$"
    ));
    let byte_record = re(&format!(
        r"^[ \t]*struct[ \t]+\{{[ \t]*[su]8[ \t]+({IDENT})[ \t]*;[ \t]*\}}[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n$"
    ));
    let plain_declaration = re(&format!(
        concat!(
            r"^[ \t]*(?:(?:const|volatile|register|unsigned|signed)[ \t]+)*",
            r"(?:(?:struct|union|enum)[ \t]+(?:{id}|\{{[^{{}}\r\n]+\}})|({id}))[ \t]+",
            r"(?:\*[ \t]*(?:(?:const|volatile)[ \t]+)*)*{id}",
            r"(?:[ \t]*,[ \t]*(?:\*[ \t]*(?:(?:const|volatile)[ \t]+)*)*{id})*[ \t]*;[ \t]*\r?\n$"
        ),
        id = IDENT,
    ));
    let mut at = part.opening + 1;
    let mut declarations = Vec::new();
    let mut records = Vec::new();
    while at < part.end {
        let Some(newline) = clean[at..part.end].iter().position(|&ch| ch == '\n') else {
            break;
        };
        let end = at + newline + 1;
        let line = &clean[at..end];
        if !line.iter().all(|ch| ch.is_whitespace()) {
            if let Some(found) = scalar.match_at(line, 0) {
                let kind = group(line, &found, 1).to_vec();
                let name = group(line, &found, 2).to_vec();
                if macros.contains(&kind) || macros.contains(&name) {
                    break;
                }
                if scalar.match_at(&source[at..end], 0).is_some() {
                    declarations.push(Declaration {
                        line: (at, end),
                        kind,
                        name,
                    });
                }
            } else if let Some(found) = byte_record.match_at(line, 0) {
                let member = group(line, &found, 1);
                let name = group(line, &found, 2);
                if macros.contains(member) || macros.contains(name) {
                    break;
                }
                if byte_record.match_at(&source[at..end], 0).is_some() {
                    records.push(((at, end), member.to_vec(), name.to_vec()));
                }
            } else if let Some(found) = plain_declaration.match_at(line, 0) {
                if found[2].is_some() {
                    let kind = group(line, &found, 1);
                    if !types.contains(kind) || macros.contains(kind) {
                        break;
                    }
                }
            } else {
                break;
            }
        }
        at = end;
    }
    let mut first_use: BTreeMap<Text, usize> = BTreeMap::new();
    let words = re(&format!(r"\b{IDENT}\b"));
    for hit in finditer(&words, clean, at, part.end) {
        let (lo, hi) = span(&hit, 0);
        first_use.entry(clean[lo..hi].to_vec()).or_insert(lo);
    }
    declarations.retain(|decl| first_use.contains_key(&decl.name));
    let mut proposals = vec![];
    for (group_type, halfwords) in [(true, false), (false, false), (false, true)] {
        let slots: Vec<_> = declarations
            .iter()
            .filter(|d| !halfwords || d.kind.ends_with(&['1', '6']))
            .collect();
        let mut by_use = slots.clone();
        by_use.sort_by(|a, b| {
            let type_order = if group_type {
                a.kind.cmp(&b.kind)
            } else {
                std::cmp::Ordering::Equal
            };
            type_order.then_with(|| first_use[&a.name].cmp(&first_use[&b.name]))
        });
        let edits: Vec<Edit> = slots
            .into_iter()
            .zip(by_use)
            .filter(|(from, to)| from.line != to.line)
            .map(|(from, to)| {
                (
                    from.line.0,
                    from.line.1,
                    source[to.line.0..to.line.1].to_vec(),
                )
            })
            .collect();
        if !edits.is_empty() {
            let child = edit(source, &edits);
            if !proposals.iter().any(|(_, saved)| *saved == child) {
                proposals.push((cs(FAMILY), child));
            }
        }
    }
    // One-field byte records keep their own slots. Move them as a group in
    // first-use order, near either end of a run of halfword declarations.
    records.retain(|(_, member, name)| {
        if !first_use.contains_key(name) {
            return false;
        }
        let name: String = name.iter().collect();
        let member: String = member.iter().collect();
        let other_use = re(&format!(r"\b{name}\b(?!\s*\.\s*{member}\b)"));
        finditer(&other_use, clean, at, part.end).is_empty()
    });
    if (2..=8).contains(&records.len()) {
        records.sort_by_key(|(_, _, name)| first_use[name]);
        let group: Text = records
            .iter()
            .flat_map(|((a, b), _, _)| source[*a..*b].iter().copied())
            .collect();
        let mut run = 0;
        let mut first_end = part.opening;
        let mut previous_end = part.opening;
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        let mut ordered = declarations.iter().peekable();
        while let Some(declaration) = ordered.next() {
            let (start, end) = declaration.line;
            if declaration.kind.ends_with(&['1', '6']) {
                if start != previous_end {
                    run = 0;
                }
                if run == 0 {
                    first_end = end;
                }
                run += 1;
            } else {
                run = 0;
            }
            previous_end = end;
            if run >= 3
                && !ordered
                    .peek()
                    .is_some_and(|d| d.line.0 == end && d.kind.ends_with(&['1', '6']))
            {
                ends.push(end);
                starts.push(first_end);
            }
        }
        for anchor in ends.into_iter().take(8).chain(starts.into_iter().take(8)) {
            let mut edits: Vec<Edit> = records
                .iter()
                .map(|((a, b), _, _)| {
                    if anchor == *a {
                        (*a, *b, group.clone())
                    } else {
                        (*a, *b, vec![])
                    }
                })
                .collect();
            if !records.iter().any(|((a, _), _, _)| *a == anchor) {
                edits.push((anchor, anchor, group.clone()));
            }
            let child = edit(source, &edits);
            if child != source && !proposals.iter().any(|(_, saved)| *saved == child) {
                proposals.push((cs(FAMILY), child));
            }
        }
    }
    let after_opening = part.opening + 1;
    if let Some(newline) = clean[after_opening..at].iter().position(|&ch| ch == '\n') {
        let opening_line_end = after_opening + newline + 1;
        let words = re_m(concat!(
            r"^[ \t]*(?:(?:s32|u32|int|unsigned[ \t]+int)[ \t]+|",
            r"(?:void|[su](?:8|16|32))[ \t]*\*[ \t]*)(sp([0-9a-fA-F]+))[ \t]*;[ \t]*\r?\n"
        ));
        let mut by_alignment = [Vec::new(), Vec::new()];
        for found in finditer(&words, clean, opening_line_end, at) {
            let name = group(clean, &found, 1);
            let (begin, end) = span(&found, 0);
            if macros.contains(name) || words.match_at(&source[begin..end], 0).is_none() {
                continue;
            }
            let offset: String = group(clean, &found, 2).iter().collect();
            if let Ok(offset) = usize::from_str_radix(&offset, 16) {
                if offset % 4 == 0 {
                    by_alignment[(offset % 8) / 4].push((offset, begin, end));
                }
            }
        }
        for slots in &mut by_alignment {
            slots.sort_unstable();
            // A nearby word spill run may have a missing offset when a local
            // stayed in a register. Move the labels in slot order, preserving declarations.
            for run in slots.chunk_by(|left, right| right.0 - left.0 <= 16).filter(|run| {
                (3..=16).contains(&run.len()) && run.windows(2).all(|pair| pair[0].0 != pair[1].0)
            }).take(4) {
                let group: Text = run.iter().flat_map(|&(_, a, b)| source[a..b].iter().copied()).collect();
                let mut edits: Vec<Edit> = run.iter().map(|&(_, a, b)| {
                    (a, b, if a == opening_line_end { group.clone() } else { vec![] })
                }).collect();
                if !run.iter().any(|&(_, a, _)| a == opening_line_end) {
                    edits.push((opening_line_end, opening_line_end, group));
                }
                let child = edit(source, &edits);
                if child != source && !proposals.iter().any(|(_, saved)| *saved == child) {
                    proposals.push((cs(FAMILY), child));
                }
            }
        }
    }
    for child in narrow_spill_runs(source, &declarations, &records) {
        if !proposals.iter().any(|(_, saved)| *saved == child) {
            proposals.push((cs(FAMILY), child));
        }
    }
    for child in shared_blue_order(source, clean, at, part.end, &context, &declarations) {
        if !proposals.iter().any(|(_, saved)| *saved == child) {
            proposals.push((cs(SHARED_BLUE_ORDER), child));
        }
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "scalar_declarations_by_use.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_the_shared_blue_declaration_after_a_packed_color_input() {
        let source = r#"void draw(int mode) {
s16 shared;
u16 original;
u16 later;
u16 next;
switch (mode) {
case 1:
shared = (original & 0x1F) * 8;
writeSecondNativePayload(&out->ba, &out->rg, shared, alpha.value, red, green);
break;
case 2:
later = *input;
red = ((u32) (later & 0xF800) >> 8);
green = (u16) ((u32) (later & 0x7E0) >> 3);
blue = ((later & 0x1F) * 8);
break;
case 3:
shared = M2C_FIELD(bytes, u8 *, 5) * 0x10;
out->t = shared;
break;
}
}
"#;
        let expected = source
            .replace("s16 shared;\n", "")
            .replace("u16 later;\n", "u16 later;\ns16 shared;\n");
        let variants_for = |code: &str| variants(&cs(code), &cs("draw"), &[]);
        assert!(variants_for(source).contains(&(cs(SHARED_BLUE_ORDER), cs(&expected))));
        for changed in [
            source.replace("u16 later;", "u16 later = 0;"),
            source.replace("M2C_FIELD(bytes, u8 *, 5)", "M2C_FIELD(bytes, u8 *, 4)"),
            source.replace("(later & 0x7E0)", "(next & 0x7E0)"),
            format!("#define LOC __LINE__\n{source}"),
        ] {
            assert!(variants_for(&changed).iter().all(|(family, _)| *family != cs(SHARED_BLUE_ORDER)));
        }
    }


    #[test]
    fn orders_plain_scalars_around_record_and_pointer_declarations() {
        let src = cs("void draw(void) {\nstruct Point point;\nu16 late;\nstruct { u8 alpha; } color;\ns32 index;\nu16 early;\nconst struct Point *volatile cursor;\nearly = 1;\nindex = readIndex();\nlate = early + index;\n}\n");
        let found = variants(&src, &cs("draw"), &[]);
        let output: Vec<String> = found
            .iter()
            .map(|(_, child)| child.iter().collect())
            .collect();
        assert!(output.iter().any(|child| child
            .contains("s32 index;\nstruct { u8 alpha; } color;\nu16 early;\nu16 late;\n")));
        assert!(output.iter().any(|child| child
            .contains("u16 early;\nstruct { u8 alpha; } color;\ns32 index;\nu16 late;\n")));
        assert!(output
            .iter()
            .all(|child| child.contains("const struct Point *volatile cursor;\nearly = 1;\n")));
    }

    #[test]
    fn groups_byte_records_after_the_halfword_run_in_use_order() {
        let source = cs(concat!(
            "void draw(void) {\n",
            "struct { u8 value; } second;\n",
            "struct { u8 value; } first;\n",
            "u16 a;\nu16 b;\nu16 c;\n",
            "first.value = 1;\nsecond.value = 2;\n",
            "use(a, b, c, first.value, second.value);\n}\n",
        ));
        let expected = cs(concat!(
            "void draw(void) {\n",
            "u16 a;\nu16 b;\nu16 c;\n",
            "struct { u8 value; } first;\n",
            "struct { u8 value; } second;\n",
            "first.value = 1;\nsecond.value = 2;\n",
            "use(a, b, c, first.value, second.value);\n}\n",
        ));
        assert!(variants(&source, &cs("draw"), &[])
            .iter()
            .any(|(_, child)| *child == expected));
        let after_first = cs(concat!(
            "void draw(void) {\n",
            "u16 a;\n",
            "struct { u8 value; } first;\n",
            "struct { u8 value; } second;\n",
            "u16 b;\nu16 c;\n",
            "first.value = 1;\nsecond.value = 2;\n",
            "use(a, b, c, first.value, second.value);\n}\n",
        ));
        assert!(variants(&source, &cs("draw"), &[])
            .iter()
            .any(|(_, child)| *child == after_first));
        let escaped: String = source.iter().collect();
        let escaped = cs(&escaped.replace("first.value, second.value", "&first, second.value"));
        assert!(variants(&escaped, &cs("draw"), &[]).is_empty());
    }

    #[test]
    fn stops_at_executable_statements_and_macro_declarations() {
        // The outer variable can be mentioned before the later declaration.
        let with_goto = cs(
            "void draw(void) {\nu16 before;\ngoto run;\nu16 after;\nrun:\nuse(after, before);\n}\n",
        );
        assert!(variants(&with_goto, &cs("draw"), &[]).is_empty());
        let with_macro = cs("void draw(void) {\nu16 before;\nu16 after;\nuse(after, before);\n}\n");
        assert!(variants(&with_macro, &cs("draw"), &cs("#define after state.value")).is_empty());
    }
}

#[cfg(test)]
mod spill_group_tests {
    use super::*;

    #[test]
    fn groups_the_narrow_spill_banks_and_can_keep_the_boundary_halfword_separate() {
        let source = concat!(
            "void f(void) {\n",
            "    u16 sp36;\n",
            "    int mode;\n",
            "    u16 sp3E;\n",
            "    u16 sp46;\n",
            "    u16 sp4E;\n",
            "    u16 tag;\n",
            "    struct { u8 value; } sp5FRecord;\n",
            "    struct { u8 value; } sp67Record;\n",
            "    u16 sp56;\n",
            "    u8 sp6F;\n",
            "    use(sp36, mode, sp3E, sp46, sp4E, tag, sp5FRecord.value, sp67Record.value, sp56, sp6F);\n",
            "}\n",
        );
        let expected = concat!(
            "void f(void) {\n",
            "    int mode;\n",
            "    u16 sp36;\n",
            "    u16 sp3E;\n",
            "    u16 sp46;\n",
            "    u16 sp4E;\n",
            "    struct { u8 value; } sp5FRecord;\n",
            "    struct { u8 value; } sp67Record;\n",
            "    u8 sp6F;\n",
            "    u16 tag;\n",
            "    u16 sp56;\n",
            "    use(sp36, mode, sp3E, sp46, sp4E, tag, sp5FRecord.value, sp67Record.value, sp56, sp6F);\n",
            "}\n",
        );
        let header = cs("typedef unsigned short u16; typedef unsigned char u8;");
        assert!(variants(&cs(source), &cs("f"), &header).iter().any(|(_, c)| c == &cs(expected)));
        let unaligned = source.replace("sp67Record", "sp68Record");
        let excluded = expected.replace("sp67Record", "sp68Record");
        assert!(!variants(&cs(&unaligned), &cs("f"), &header).iter().any(|(_, c)| c == &cs(&excluded)));
    }

    #[test]
    fn moves_an_aligned_word_spill_run_before_other_locals() {
        let fixture = concat!(
            "void f(void) {\n",
            "    struct Vec vector;\n",
            "    u16 sp22;\n",
            "    u32 sp34;\n",
            "    u32 sp3C;\n",
            "    s16 *sp24;\n",
            "    const void *volatile sp14;\n",
            "    void *sp1C;\n",
            "    u32 sp5C;\n",
            "    consume(sp1C, sp24, sp34, sp5C, sp22, sp14, vector);\n",
            "}\n",
        );
        let expected = concat!(
            "void f(void) {\n",
            "    void *sp1C;\n",
            "    s16 *sp24;\n",
            "    u32 sp34;\n",
            "    u32 sp3C;\n",
            "    struct Vec vector;\n",
            "    u16 sp22;\n",
            "    const void *volatile sp14;\n",
            "    u32 sp5C;\n",
            "    consume(sp1C, sp24, sp34, sp5C, sp22, sp14, vector);\n",
            "}\n",
        );
        let header = cs("typedef unsigned short u16; typedef short s16; typedef unsigned int u32;");
        let children = variants(&cs(fixture), &cs("f"), &header);
        assert!(children.iter().any(|(_, child)| child == &cs(expected)));
        let with_macro = cs(&format!("{}\n#define sp34 renamed", header.iter().collect::<String>()));
        assert!(!variants(&cs(fixture), &cs("f"), &with_macro).iter()
            .any(|(_, child)| child == &cs(expected)));
    }
}
