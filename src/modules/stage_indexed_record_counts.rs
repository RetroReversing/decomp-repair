//! Capture independent counts before publishing an indexed record's pointer.
use super::compiler_phase_repairs::fresh;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_indexed_record_counts";
const WORD: &str = r"s32|u32|int|unsigned[ \t]+int";
const AMOUNT: &str = r"[+-][ \t]*(?:0[xX][0-9A-Fa-f]+|[0-9]+)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 115,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn values(context: &[char], array: &str, count: &str, counter: &str) -> Option<(String, String)> {
    let decl_array = re(&format!(
        r"\bextern\s+({IDENT})\s+{array}\s*\[\s*(?:[0-9]+)?\s*\]\s*;"
    ));
    let array_found = decl_array.search(context, 0)?;
    let record = text(group(context, &array_found, 1));
    let decl_record = re(&format!(
        r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{record}\s*;"
    ));
    let record_found = decl_record.search(context, 0)?;
    let fields = group(context, &record_found, 1);
    let count_decl = re(&format!(r"(?:\A|;)\s*({WORD})\s+{count}\s*;"));
    let field_found = count_decl.search(fields, 0)?;
    let counter_decl = re(&format!(r"\bextern\s+({WORD})\s+{counter}\s*;"));
    let counter_found = counter_decl.search(context, 0)?;
    Some((
        text(group(fields, &field_found, 1)),
        text(group(context, &counter_found, 1)),
    ))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let Some((function_start, _)) = find(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let mut context = blank(header);
    context.push('\n');
    context.extend(&clean[..part.opening]);
    let previous_count = fresh(clean, header, "previousRemaining");
    let previous_counter = fresh(clean, header, "previousDrawCount");
    let cursor_tag = re_m(&format!(
        r"^[ \t]*\{{[ \t]*\n([ \t]*)({IDENT})[ \t]*\*[ \t]*({IDENT})[ \t]*=[ \t]*\(\s*\2\s*\*\s*\)[ \t]*({IDENT});[ \t]*\n"
    ));
    let tails = re_m(&format!(
        r"^([ \t]*)({IDENT})\[({IDENT})\]\.({IDENT}) = \(({IDENT}) \*\)({IDENT});\n[ \t]*\6 = ({IDENT});\n[ \t]*\}}\n[ \t]*({IDENT}) (\+|-)=[ \t]*([0-9]+);\n[ \t]*(\2\[\3\]\.({IDENT})) = \11 ({AMOUNT});"
    ));
    let bindings = finditer(&cursor_tag, clean, part.opening + 1, part.end);
    let mut combined = Vec::new();
    let mut adjacent = Vec::new();
    let two_blocks = re(r"\A[ \t]*\{[^{}]*\}[ \t\n]*\{[^{}]*\}[ \t\n]*\Z");
    for tail in finditer(&tails, clean, part.opening + 1, part.end) {
        let (at, end) = span(&tail, 0);
        let indent = text(group(clean, &tail, 1));
        let table = text(group(clean, &tail, 2));
        let index = text(group(clean, &tail, 3));
        let member = text(group(clean, &tail, 4));
        let pointer_type = text(group(clean, &tail, 5));
        let base = text(group(clean, &tail, 6));
        let cursor = text(group(clean, &tail, 7));
        let counter = text(group(clean, &tail, 8));
        let operator = text(group(clean, &tail, 9));
        let delta = text(group(clean, &tail, 10));
        let entry_count = text(group(clean, &tail, 11));
        let count = text(group(clean, &tail, 12));
        let adjustment = text(group(clean, &tail, 13));
        if counter == table
            || counter == base
            || index == counter
            || index == base
            || member == count
        {
            continue;
        }
        let Some((field_type, counter_type)) = values(&context, &table, &count, &counter) else {
            continue;
        };
        // The table and the counter must resolve to the distinct objects from
        // their declarations, rather than a shadowed binding or a macro.
        let macro_capture = [
            table.as_str(),
            counter.as_str(),
            member.as_str(),
            count.as_str(),
        ]
        .into_iter()
        .any(|id| {
            re_m(&format!(r"^[ 	]*#[ 	]*define[^\n]*\b{id}\b"))
                .search(&context, 0)
                .is_some()
        });
        let visible = &clean[function_start..part.end];
        let shadows = [table.as_str(), counter.as_str()].into_iter().any(|id| {
            let ident = cs(id);
            !super::loaded_byte_repairs::declarators(visible, &ident).is_empty()
                || super::loaded_byte_repairs::complex_declarator(visible, &ident)
        });
        if macro_capture || shadows {
            continue;
        }
        let Some((intro, _)) = bindings.iter().rev().find_map(|binding| {
            let (start, declaration_end) = span(binding, 0);
            if declaration_end > at
                || group(clean, binding, 3) != cs(&cursor)
                || group(clean, binding, 4) != cs(&base)
            {
                return None;
            }
            let block = (start..declaration_end).find(|&i| clean[i] == '{')?;
            let block_end = super::pattern_repairs::close(clean, block, '{', '}')?;
            (block_end > at && clean[at..block_end].iter().filter(|c| **c == '}').count() == 1)
                .then_some((declaration_end, block_end))
        }) else {
            continue;
        };
        let decl = format!(
            "{indent}{field_type} {previous_count};\n{indent}{counter_type} {previous_counter};\n"
        );
        let replacement = format!(
            "{indent}{previous_count} = {entry_count};\n\
             {indent}{previous_counter} = {counter};\n\
             {indent}{table}[{index}].{member} = ({pointer_type} *){base};\n\
             {indent}{base} = {cursor};\n\
             {indent}{counter} = {previous_counter} {operator} {delta};\n\
             {indent}{entry_count} = {previous_count} {adjustment};\n\
             {indent}}}"
        );
        let edits = [(intro, intro, cs(&decl)), (at, end, cs(&replacement))];
        if two_blocks.match_at(&clean[intro..at], 0).is_some() {
            adjacent.extend(edits.iter().cloned());
        }
        combined.extend(edits);
    }
    let mut children = Vec::new();
    if !adjacent.is_empty() && adjacent.len() < combined.len() {
        children.push((cs(FAMILY), edit(source, &adjacent)));
    }
    if !combined.is_empty() {
        children.push((cs(FAMILY), edit(source, &combined)));
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_indexed_record_counts.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { void *packet; s32 remaining; } Bucket;
extern Bucket buckets[];
extern u32 drawn;
void f(int index, void *base) {
    {
        Command *cursor = (Command *)base;
        write(base);
        buckets[index].packet = (Command *)base;
        base = cursor;
    }
    drawn += 1;
    buckets[index].remaining = buckets[index].remaining - 2;
}";

    #[test]
    fn stages_both_counts_after_the_command_and_before_publication() {
        let children = variants(&cs(SOURCE), &cs("f"), &[]);
        assert_eq!(children.len(), 1);
        let child = text(&children[0].1);
        assert!(child.contains("s32 previousRemaining;"));
        assert!(child.contains("u32 previousDrawCount;"));
        assert!(child.contains(
            "write(base);\n        previousRemaining = buckets[index].remaining;\n        previousDrawCount = drawn;\n        buckets[index].packet"
        ));
        assert!(child.contains("drawn = previousDrawCount + 1;"));
        assert!(child.contains("buckets[index].remaining = previousRemaining - 2;"));
    }

    #[test]
    fn skips_pointer_tables_shadowed_counters_and_volatile_counts() {
        for (old, new) in [
            ("extern Bucket buckets[];", "extern Bucket *buckets;"),
            ("s32 remaining;", "volatile s32 remaining;"),
            ("extern u32 drawn;", "extern volatile u32 drawn;"),
            (
                "void f(int index, void *base)",
                "void f(int index, void *base, u32 drawn)",
            ),
            (
                "= buckets[index].remaining - 2;",
                "= buckets[alternate].remaining - 2;",
            ),
            ("base = cursor;", "index = 1;\n        base = cursor;"),
        ] {
            assert!(
                variants(&cs(&SOURCE.replace(old, new)), &cs("f"), &[]).is_empty(),
                "{new}"
            );
        }
    }
}
