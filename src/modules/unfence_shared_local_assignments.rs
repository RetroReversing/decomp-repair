//! Open selected single-iteration blocks that write the same local.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "unfence_shared_local_assignments";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn shared_assignment_scopes(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let fence = re(r"\bdo\s*\{");
    let fence_end = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let assignment = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=(?!=)"));
    let macro_line = re_m(&format!(
        r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*"
    ));
    let context = [header, &['\n'], &clean[..part.opening]].concat();
    let macros: BTreeSet<Text> = finditer(&macro_line, &context, 0, context.len())
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let identifiers = re(IDENT);
    let control = re_m(&format!(r"\b(?:break|continue|goto|case|default)\b|^[ \t]*{IDENT}[ \t]*:"));
    let mut groups: BTreeMap<Text, Vec<[Edit; 2]>> = BTreeMap::new();
    for hit in finditer(&fence, clean, part.opening, part.end) {
        let (start, after_open) = span(&hit, 0);
        let brace = after_open - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        let Some(tail) = fence_end.match_at(clean, end) else { continue };
        let (_, stop) = span(&tail, 0);
        let region = &clean[after_open..end - 1];
        if source[start..after_open] != clean[start..after_open]
            || source[end..stop] != clean[end..stop]
            || control.search(region, 0).is_some()
            || identifiers.find_all(region).iter().any(|m| macros.contains(group(region, m, 0)))
        {
            continue;
        }
        let writes = assignment.find_all(region);
        let [write] = writes.as_slice() else { continue };
        let target = group(region, write, 1);
        let decl = re_m(&format!(
            r"^[ \t]*(?:{INTEGER})[ \t]+{}[ \t]*;",
            target.iter().collect::<String>()
        ));
        let declarations = decl.find_all(body);
        let [definition] = declarations.as_slice() else { continue };
        let declaration = part.opening + 1 + span(definition, 0).0;
        if declaration >= start
            || !super::c_scan::enclosing_block(clean, declaration as isize, part.opening as isize - 1)
                .and_then(|block| close(clean, block as usize, '{', '}'))
                .is_some_and(|block_end| start < block_end)
        {
            continue;
        }
        groups.entry(target.to_vec()).or_default().push([
            (start, brace, vec![]),
            (end, stop, vec![]),
        ]);
    }

    let mut out = vec![];
    for scopes in groups.into_values().filter(|group| group.len() > 1).take(4) {
        let all: Vec<Edit> = scopes.iter().flatten().cloned().collect();
        out.push(edit(source, &all));
        for (i, left) in scopes.iter().take(6).enumerate() {
            out.push(edit(source, left));
            if scopes.len() > 2 {
                for right in scopes.iter().take(6).skip(i + 1) {
                    let pair: Vec<Edit> = left.iter().chain(right).cloned().collect();
                    out.push(edit(source, &pair));
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    shared_assignment_scopes(source, name, header)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "unfence_shared_local_assignments.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod shared_unfence_tests {
    use super::*;

    const SAMPLE: &str = "
void f(int mode) {
    int shade;
    int index;
    if (mode == 1) {
        do {
            shade = fog[index];
        } while (0);
    } else if (mode == 2) {
        do {
            {
                int offset = index * 2;
                shade = fog[offset];
            }
        } while (0);
    } else {
        do {
            shade = fog[0];
        } while (0);
    }
    use(shade);
}";

    #[test]
    fn opens_one_scope_or_two_assigning_the_same_local() {
        let child = SAMPLE
            .replacen("do {", "{", 1)
            .replacen("} while (0);", "}", 1)
            .replacen("do {", "{", 1)
            .replacen("} while (0);", "}", 1);
        let output = shared_assignment_scopes(&cs(SAMPLE), &cs("f"), &[]);
        assert!(output.contains(&cs(&child)));
        assert_eq!(output.len(), 7);
        assert!(output[0].iter().collect::<String>().contains("int offset = index * 2;"));
    }

    #[test]
    fn avoids_macro_control_local_shadows_and_real_loops() {
        for source in [
            SAMPLE.replace("shade = fog[index];", "if (index) continue;\nshade = fog[index];"),
            SAMPLE.replace("shade = fog[index];", "RESTART;\nshade = fog[index];"),
            SAMPLE.replacen("} while (0);", "} while (mode);", 1),
            SAMPLE.replace("    int shade;\n", "    {\n        int shade;\n    }\n"),
        ] {
            for child in shared_assignment_scopes(&cs(&source), &cs("f"), &cs("#define RESTART continue")) {
                let child: String = child.iter().collect();
                if source.contains("if (index) continue;") {
                    assert!(child.contains("do {\n            if (index) continue;"));
                } else if source.contains("RESTART;") {
                    assert!(child.contains("do {\n            RESTART;"));
                } else {
                    assert!(child.contains("} while (mode);"));
                }
            }
        }
        let escaped = SAMPLE.replace("    int shade;\n", "    {\n        int shade;\n    }\n");
        assert!(shared_assignment_scopes(&cs(&escaped), &cs("f"), &[]).is_empty());
    }
}
