//! Reuse the byte-table pointer across four straight-line lookups in
//! sibling blocks, keeping the first load with the first sample.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "reuse_byte_table_pointer";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 127,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn enclosing(part: &View, at: usize) -> Option<usize> {
    super::c_scan::enclosing_block(&part.clean, at as isize, part.opening as isize)
        .and_then(|block| usize::try_from(block).ok())
}

fn declaration_end(part: &View, block: usize) -> Option<(usize, String)> {
    let clean = &part.clean;
    let first = block + clean[block..].iter().position(|&ch| ch == '\n')? + 1;
    let declarations = re_m(&format!(r"^([ \t]*)s(?:16|32) {IDENT};\r?\n"));
    let hits = finditer(&declarations, clean, first, part.end);
    let head = hits.first()?;
    if span(head, 0).0 != first {
        return None;
    }
    let mut end = first;
    for hit in &hits {
        let (start, next) = span(hit, 0);
        if start != end {
            break;
        }
        end = next;
    }
    Some((end, group(clean, head, 1).iter().collect()))
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, " = (u8 *)") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("u8", 8, false), ("s32", 32, true)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let pattern = re_m(&format!(
        concat!(
            r"^(([ \t]*)u8 \*({id}) = \(u8 \*\)[ \t]*({id});\r?\n)",
            r"([ \t]*s32 ({id}) = \({id} >> \d+\) \+ (?:0[xX][0-9a-fA-F]+|\d+);\r?\n)",
            r"(?:[ \t]*(?:do )?\{{[ \t]*\r?\n)?",
            r"[ \t]*{id}(?:\.{id})? = (\3)\[\6 - {id}\];\r?\n",
        ),
        id = IDENT,
    ));
    let gap = re(&format!(
        concat!(
            r"\A(?:[ \t]*(?:\}}(?: while \(0\);)?|\{{|{id} = {id}->z;)\r?\n",
            r"|[ \t]*if \(({id}) < 0\) \{{\r?\n[ \t]*\1 \+= \d+;\r?\n[ \t]*\}}\r?\n)*\Z",
        ),
        id = IDENT,
    ));
    let macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+([A-Za-z_]\w*)").find_all(&context);
    let identifier = re(&format!(r"\b({IDENT})\b"));
    let local: String = fresh(source, &context, &cs("activeFogTable"))
        .into_iter()
        .collect();
    let samples = finditer(&pattern, clean, part.opening + 1, part.end);
    let mut groups = Vec::new();
    let mut parents = BTreeSet::new();
    for run in samples.windows(4) {
        let first = &run[0];
        let start = span(first, 0).0;
        let end = span(&run[3], 0).1;
        let Some(branch) = enclosing(&part, start).and_then(|block| enclosing(&part, block)) else {
            continue;
        };
        let Some(parent) = enclosing(&part, branch) else {
            continue;
        };
        let Some((insert, indent)) = declaration_end(&part, parent) else {
            continue;
        };
        let table_name = group(clean, first, 4);
        let table: String = table_name.iter().collect();
        let table_word = re(&format!(r"\b{table}\b"));
        let branch_decl = re_m(&format!(r"^[ \t]*extern[ \t]+s32[ \t]+{table};"));
        if parents.contains(&parent)
            || branch_decl.find_all(&context).len() != 1
            || table_word.find_all(&clean[start..end]).len() != run.len()
            || re(&format!(
                r"\b(?:s32|u32|int|u8|void|char)\s*\**\s*{table}\s*[;,=\[]"
            ))
            .search(&clean[part.opening..part.end], 0)
            .is_some()
            || source[start..end] != clean[start..end]
            || run.iter().any(|hit| {
                group(clean, hit, 4) != table_name
                    || enclosing(&part, span(hit, 0).0).and_then(|block| enclosing(&part, block))
                        != Some(branch)
            })
            || run.windows(2).any(|pair| {
                let lo = span(&pair[0], 0).1;
                let hi = span(&pair[1], 0).0;
                gap.search(&clean[lo..hi], 0).is_none()
            })
            || identifier.find_all(&clean[start..end]).iter().any(|hit| {
                let name = group(&clean[start..end], hit, 1);
                macros.iter().any(|item| group(&context, item, 1) == name)
            })
        {
            continue;
        }
        let newline = if clean[span(first, 1).1 - 2] == '\r' {
            "\r\n"
        } else {
            "\n"
        };
        let mut edits: Vec<Edit> = vec![(
            insert,
            insert,
            cs(&format!("{indent}u8 *{local};{newline}")),
        )];
        for hit in run {
            let (lo, hi) = span(hit, 1);
            let (name_lo, name_hi) = span(hit, 7);
            edits.push((lo, hi, vec![]));
            edits.push((name_lo, name_hi, cs(&local)));
        }
        let first_sample_indent: String = group(clean, first, 2).iter().collect();
        let read = span(first, 5).1;
        edits.push((
            read,
            read,
            cs(&format!(
                "{first_sample_indent}{local} = (u8 *){table};{newline}"
            )),
        ));
        parents.insert(parent);
        groups.push(edits);
        if groups.len() == 8 {
            break;
        }
    }
    let mut proposals = Vec::new();
    if groups.len() > 1 {
        let combined: Vec<_> = groups.iter().flatten().cloned().collect();
        proposals.push((cs(FAMILY), edit(source, &combined)));
    }
    proposals.extend(
        groups
            .into_iter()
            .map(|edits| (cs(FAMILY), edit(source, &edits))),
    );
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "reuse_byte_table_pointer.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned char u8;\ntypedef int s32;\nextern s32 base;\n";

    const FIRST: &str =
        "{\nu8 *p = (u8 *)base;\ns32 z = (depth >> 2) + 0x1000;\na = p[z - near];\n}\n";
    const SECOND: &str =
        "{\nu8 *q = (u8 *)base;\ns32 z = (depth >> 2) + 0x1000;\nb = q[z - near];\n}\n";
    const THIRD: &str = "{\nu8 *r = (u8 *)base;\ns32 z = (depth >> 2) + 0x1000;\ndo {\nc = r[z - near];\n} while (0);\n}\n";
    const FOURTH: &str =
        "{\nu8 *s = (u8 *)base;\ns32 z = (depth >> 2) + 0x1000;\nd = s[z - near];\n}\n";
    const GAP: &str = "if (depth < 0) {\ndepth += 3;\n}\n";

    fn fixture() -> String {
        format!("void f(void) {{\ns32 depth;\ns32 near;\nu8 a, b, c, d;\n{{\ns32 flag;\nif (flag) {{\n{FIRST}{GAP}{SECOND}{THIRD}{FOURTH}}}\n}}\n}}\n")
    }

    #[test]
    fn shares_one_load_across_four_samples() {
        let source = fixture();
        let expected = source
            .replace("s32 flag;\n", "s32 flag;\nu8 *activeFogTable;\n")
            .replace("u8 *p = (u8 *)base;\n", "")
            .replace("u8 *q = (u8 *)base;\n", "")
            .replace("u8 *r = (u8 *)base;\n", "")
            .replace("u8 *s = (u8 *)base;\n", "")
            .replace(
                "a = p[",
                "activeFogTable = (u8 *)base;\na = activeFogTable[",
            )
            .replace("b = q[", "b = activeFogTable[")
            .replace("c = r[", "c = activeFogTable[")
            .replace("d = s[", "d = activeFogTable[");
        assert_eq!(
            variants(&cs(&source), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn can_stage_two_independent_paths_in_one_proposal() {
        let arm =
            format!("{{\ns32 flag;\nif (flag) {{\n{FIRST}{GAP}{SECOND}{THIRD}{FOURTH}}}\n}}\n");
        let source =
            format!("void f(void) {{\ns32 depth;\ns32 near;\nu8 a, b, c, d;\n{arm}{arm}}}\n");
        let variants = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(variants.len(), 3);
        let combined: String = variants[0].1.iter().collect();
        assert_eq!(combined.matches("u8 *activeFogTable;").count(), 2);
        assert_eq!(combined.matches("activeFogTable = (u8 *)base;").count(), 2);
        assert_eq!(combined.matches("activeFogTable[z - near]").count(), 8);
    }

    #[test]
    fn excludes_mutation_calls_and_unproven_sources() {
        let source = fixture();
        for invalid in [
            source.replace(GAP, "base = cell;\n"),
            source.replace(GAP, "update();\n"),
            source.replace(GAP, "if (flag)\n"),
            source.replace("u8 *q = (u8 *)base;", "u8 *q = (u8 *)other;"),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
        let volatile = HEADER.replace("extern s32 base;", "extern volatile s32 base;");
        assert!(variants(&cs(&source), &cs("f"), &cs(&volatile)).is_empty());
    }

    #[test]
    fn excludes_labels_between_samples_without_excluding_other_jumps() {
        let source = fixture().replace("u8 a, b, c, d;\n", "u8 a, b, c, d;\ngoto start;\nstart:\n");
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)).len(), 1);
        let labeled = source.replace(GAP, "middle:\nif (depth < 0) {\ndepth += 3;\n}\n");
        assert!(variants(&cs(&labeled), &cs("f"), &cs(HEADER)).is_empty());
    }
}
