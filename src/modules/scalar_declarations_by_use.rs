//! Order scalar declarations together by first use or by type and first use.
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
