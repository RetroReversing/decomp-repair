//! Reuse the short-lived packed texture inputs of sibling face cases.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "reuse_packed_texture_words";
type Text = Vec<char>;
type Range = (usize, usize);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 119,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Word {
    name: Text,
    declaration: Range,
    uses: Vec<Range>,
}

struct Run {
    switch: usize,
    case: usize,
    offsets: [Text; 3],
    words: Vec<Word>,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "case ") || !contains(source, ">> 8") || !contains(source, "& 0xFF") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [header.as_slice(), &['\n'], &clean[..part.opening]].concat();
    if scalar(&cs("u16"), &context, Some(&cs("mips")), &[]) != Some((16, false))
        || re_m(r"^[ \t]*#[ \t]*include\b|##|\b(?:asm|__asm|__asm__|setjmp|longjmp)\b")
            .search(&[context.as_slice(), part.body()].concat(), 0)
            .is_some()
    {
        return vec![];
    }
    let defines = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = defines.find_all(&context);
    let words = re(IDENT);
    let mut macro_tokens = BTreeSet::new();
    for hit in &macros {
        let definition = group(&context, hit, 0);
        for token in words.find_all(definition) {
            macro_tokens.insert(group(definition, &token, 0).to_vec());
        }
    }
    if ["goto", "case", "default", "switch", "if", "else"]
        .iter()
        .any(|token| macro_tokens.contains(&cs(token)))
    {
        return vec![];
    }
    let load = re_m(&format!(
        concat!(
            r"^[ \t]*({id})[ \t]*=[ \t]*({id})\[(-?[0-9]+)\];[ \t]*\r?\n",
            r"[ \t]*({id})[ \t]*=[ \t]*\2\[(-?[0-9]+)\];[ \t]*\r?\n",
            r"[ \t]*({id})[ \t]*=[ \t]*\2\[(-?[0-9]+)\];[ \t]*"
        ),
        id = IDENT
    ));
    let scale = re_m(&format!(
        r"^[ \t]*{IDENT}[ \t]*=[ \t]*\(?[ \t]*\([ \t]*({IDENT})[ \t]*(>>[ \t]*8|&[ \t]*0xFF)[ \t]*\)[ \t]*\*[ \t]*(?:16|0x10)[ \t]*\)?[ \t]*;"
    ));
    let cases = finditer(
        &re(r"\b(?:case\s+[^:\r\n]+|default)\s*:"),
        clean,
        part.opening + 1,
        part.end,
    );
    let label = re(&format!(r"\b({IDENT})\s*:(?!:)"));
    let scales: BTreeMap<usize, bool> = finditer(&scale, clean, part.opening + 1, part.end)
        .iter()
        .map(|hit| (span(hit, 1).0, group(clean, hit, 2).starts_with(&['>'])))
        .collect();
    let declarations = locals_for(&part);
    let block = |at| {
        enclosing_block(clean, at as isize, part.opening as isize)
            .and_then(|open| usize::try_from(open).ok())
    };
    let mut runs = Vec::new();
    for hit in finditer(&load, clean, part.opening + 1, part.end) {
        let (start, _) = span(&hit, 0);
        let Some(load_block) = block(start) else {
            continue;
        };
        let Some(case_index) = cases
            .partition_point(|case| span(case, 0).0 < start)
            .checked_sub(1)
        else {
            continue;
        };
        let case = span(&cases[case_index], 0).0;
        let Some(switch) = block(case) else { continue };
        let case_end = cases
            .get(case_index + 1)
            .map_or(part.end, |hit| span(hit, 0).0);
        if switch >= load_block
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || macro_tokens.contains(group(clean, &hit, 2))
        {
            continue;
        }
        let offsets = [3, 5, 7].map(|i| group(clean, &hit, i).to_vec());
        if offsets.iter().collect::<BTreeSet<_>>().len() != 3 {
            continue;
        }
        let mut inputs = Vec::new();
        for group_index in [1, 4, 6] {
            let word = group(clean, &hit, group_index);
            if macro_tokens.contains(word) {
                break;
            }
            let Some(decl) = declarations.iter().find(|decl| {
                decl.name(&part) == word
                    && decl.type_(&part) == cs("u16")
                    && block(decl.start) == Some(part.opening)
            }) else {
                break;
            };
            let uses = refs(&part, decl);
            let [definition, first, last] = uses.as_slice() else {
                break;
            };
            let token = re(&format!(r"\b{}\b", word.iter().collect::<String>()));
            if *definition != span(&hit, group_index)
                || token.find_all(part.body()).len() != 4
                || scales
                    .get(&first.0)
                    .zip(scales.get(&last.0))
                    .is_none_or(|(a, b)| a == b)
                || last.1 >= case_end
                || block(first.0) != Some(load_block)
                || block(last.0) != Some(load_block)
                || label.search(&clean[start..last.1], 0).is_some()
            {
                break;
            }
            // Remove the declaration's otherwise empty line as well.
            let tail = re(r"[ \t]*\r?\n");
            let Some(line_end) = tail.match_at(clean, decl.end) else {
                break;
            };
            let end = line_end[1].unwrap();
            let line_start = clean[..decl.start]
                .iter()
                .rposition(|&c| c == '\n')
                .map_or(0, |i| i + 1);
            if !clean[line_start..decl.start]
                .iter()
                .all(|&c| matches!(c, ' ' | '\t'))
                || source[line_start..end] != clean[line_start..end]
            {
                break;
            }
            inputs.push(Word {
                name: word.to_vec(),
                declaration: (line_start, end),
                uses,
            });
        }
        if inputs.len() == 3 {
            runs.push(Run {
                case,
                switch,
                offsets,
                words: inputs,
            });
        }
    }

    let mut children = Vec::new();
    for (i, destination) in runs.iter().enumerate() {
        for donor in &runs[..i] {
            if donor.switch != destination.switch
                || donor.case == destination.case
                || donor.offsets != destination.offsets
            {
                continue;
            }
            // Each word has a definite write in its own arm. Offering groups
            // lets the compiler allocate the packed inputs together.
            for group in [&[1, 2][..], &[0, 1, 2], &[0, 1], &[0, 2]] {
                let mut edits = Vec::new();
                for &index in group {
                    let old = &destination.words[index];
                    let new = &donor.words[index].name;
                    edits.push((old.declaration.0, old.declaration.1, Text::new()));
                    edits.extend(
                        old.uses
                            .iter()
                            .map(|&(start, end)| (start, end, new.clone())),
                    );
                }
                children.push((cs(FAMILY), edit(source, &edits)));
                if children.len() == 16 {
                    return children;
                }
            }
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_packed_texture_words.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned short u16;";

    fn fixture() -> String {
        let arm = |tag: u8, a: &str, b: &str, c: &str| {
            format!(
            "case {tag}: {{\n    {a} = words[2];\n    {b} = words[1];\n    {c} = words[-1];\n    step();\n    s0 = (({a} >> 8) * 0x10);\n    t0 = (({a} & 0xFF) * 0x10);\n    s1 = (({b} >> 8) * 0x10);\n    t1 = (({b} & 0xFF) * 0x10);\n    s2 = (({c} >> 8) * 0x10);\n    t2 = (({c} & 0xFF) * 0x10);\n    draw(s0, t0, s1, t1, s2, t2);\n    break;\n}}\n"
        )
        };
        format!(
            "void f(int tag, const u16 *words) {{\n    u16 a0;\n    u16 a1;\n    u16 a2;\n    u16 b0;\n    u16 b1;\n    u16 b2;\n    u16 s0, t0, s1, t1, s2, t2;\n    switch (tag) {{\n{}{}}}\n}}\n",
            arm(0, "a0", "a1", "a2"), arm(1, "b0", "b1", "b2")
        )
    }

    #[test]
    fn offers_the_last_two_packed_words_as_one_change() {
        let source = fixture();
        let expected = source
            .replace("    u16 b1;\n", "")
            .replace("    u16 b2;\n", "")
            .replace("b1", "a1")
            .replace("b2", "a2");
        let children = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(children.len(), 4);
        assert_eq!(children[0], (cs(FAMILY), cs(&expected)));
    }

    #[test]
    fn rejects_nonparallel_loads_and_reads_that_can_skip_a_definition() {
        let source = fixture();
        for unsafe_source in [
            source.replace("b1 = words[1];", "b1 = words[0];"),
            source.replace("    b0 = words[2];", "    if (tag)\n    b0 = words[2];"),
            source.replace("    s2 = ((b2", "bypass:\n    s2 = ((b2"),
            source.replace("    s1 = ((b1", "    escape(&b1);\n    s1 = ((b1"),
            source.replace("    u16 b2;", "    volatile u16 b2;"),
            format!("#define words alias\n{source}"),
        ] {
            assert!(variants(&cs(&unsafe_source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }
}
