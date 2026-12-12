//! Order scalar declarations by first use, and group simple byte records beside halfwords.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "scalar_declarations_by_use";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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
