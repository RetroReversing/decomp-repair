//! Carry a guarded do-loop's signed halfword index in the high half of a word.
//! GCC 2.7.2 can branch on the sign-extended index and repeat the extension
//! in the delay slot on the edge entering the loop body.

use super::integer_repair_support::{address_taken, edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_loop_shifted_index",
    families: &["guarded_loop_shifted_index"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn starts_statement(clean: &[char], start: usize) -> bool {
    matches!(
        clean[..start].iter().rev().find(|c| !c.is_whitespace()),
        Some(';' | '{' | '}')
    )
}

pub fn variants(source: &[char], name: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end];
    let half = r"\(\s*s16\s*\)\s*";
    let head = re(&format!(
        r"(?m)^([ \t]*)({IDENT})\s*=\s*{half}({IDENT})\s*;\s*if\s*\(\s*{half}\3\s*!=\s*(-[0-9]+)\s*\)\s*\{{\s*do\s*\{{"
    ));
    if re(r"\b(?:goto|volatile|__asm__|asm)\b|(?m:^[ \t]*#)")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }
    let locals = locals_for(&part);
    let mut children = Vec::new();
    for hit in finditer(&head, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        if !starts_statement(clean, start) {
            continue;
        }
        let Some(stop) = close(clean, end - 1, '{', '}') else {
            continue;
        };
        let text = |n| group(clean, &hit, n).iter().collect::<String>();
        let (indent, index, first, sentinel) = (text(1), text(2), text(3), text(4));
        if sentinel.parse::<i16>().is_err() || sentinel.starts_with("-0") {
            continue;
        }
        let tail = re(&format!(
            r"(?m)^([ \t]*){index}\s*=\s*{half}({IDENT})\s*;\s*\}}\s*while\s*\(\s*{half}\2\s*!=\s*{sentinel}\s*\)\s*;\s*\}}"
        ));
        let Some(update) = finditer(&tail, clean, end, part.end).into_iter().find(|m| {
            let (a, b) = span(m, 0);
            a < stop
                && stop < b
                && clean[a..stop - 1].iter().filter(|&&x| x == ';').count() == 1
                && starts_statement(clean, a)
        }) else {
            continue;
        };
        let (tail_start, tail_end) = span(&update, 0);
        let Some(decl) = locals.iter().find(|d| {
            d.start < start && d.name(&part) == cs(&index) && d.type_(&part) == cs("s16")
        }) else {
            continue;
        };
        let next = group(clean, &update, 2).iter().collect::<String>();
        if ![&first, &next].into_iter().all(|n| {
            locals
                .iter()
                .any(|d| d.start < start && d.name(&part) == cs(n) && d.type_(&part) == cs("u16"))
        }) {
            continue;
        }
        if address_taken(body, &cs(&index))
            || refs(&part, decl)
                .iter()
                .any(|&(a, _)| a < start || a >= tail_end)
            || re(r"\b(?:continue|case|default)\b")
                .search(&clean[end..tail_start], 0)
                .is_some()
        {
            continue;
        }
        let shifted = format!("{index}_shifted");
        let guard = format!("{index}_guard");
        if [shifted.as_str(), guard.as_str()]
            .into_iter()
            .any(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_some())
        {
            continue;
        }
        let tail_indent = group(clean, &update, 1).iter().collect::<String>();
        let kind_start = decl.type_span.0;
        let declarations = format!("s32 {index};\n{indent}s32 {shifted};\n{indent}s32 {guard}");
        let entry = format!(
            "{indent}{guard} = (s32)((u32){first} << 16);\n{indent}{shifted} = {guard};\n{indent}{guard} >>= 16;\n{indent}if ({guard} != {sentinel}) {{\n{indent}    do {{\n{tail_indent}{index} = {shifted} >> 16;"
        );
        let back = format!(
            "{tail_indent}{shifted} = (s32)((u32){next} << 16);\n{tail_indent}{guard} = {shifted} >> 16;\n{indent}    }} while ({guard} != {sentinel});\n{indent}}}"
        );
        // A widened index is useful to the allocator. Keep its original type
        // as a separate child because body expressions can depend on its type.
        let keep_kind = format!("s16 {index};\n{indent}s32 {shifted};\n{indent}s32 {guard}");
        let loop_body = &clean[end..tail_start];
        let mut forms = vec![keep_kind];
        let changes_type_sensitive = re(&format!(
            r"\b(?:sizeof|_Generic)\b|(?:\+\+|--)\s*{index}\b|\b{index}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^-])?=(?!=))"
        ));
        if changes_type_sensitive.search(loop_body, 0).is_none() {
            forms.push(declarations);
        }
        for decls in forms {
            children.push((
                cs(REPAIR_META.module),
                edit(
                    source,
                    &[
                        (kind_start, decl.name_span.1, cs(&decls)),
                        (start, end, cs(&entry)),
                        (tail_start, tail_end, cs(&back)),
                    ],
                ),
            ));
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_loop_shifted_index.variants" => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {
    s16 cursor;
    u16 first;
    u16 next;
    first = head();
    cursor = (s16)first;
    if ((s16)first != -2) {
        do {
            visit(cursor);
            next = get_next(cursor);
            cursor = (s16)next;
        } while ((s16)next != -2);
    }
}";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn shares_signed_carrier_between_the_entry_and_backedge() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 2);
        assert!(out[1].contains("s32 cursor;"));
        assert!(out[1].contains("cursor_guard = (s32)((u32)first << 16);"));
        assert!(out[1].contains("cursor_shifted = cursor_guard;"));
        assert!(out[1].contains("cursor = cursor_shifted >> 16;"));
        assert!(out[1].contains("cursor_shifted = (s32)((u32)next << 16);"));
        assert!(out[1].contains("} while (cursor_guard != -2);"));
    }

    #[test]
    fn leaves_external_uses_and_skipped_updates_alone() {
        assert!(run(&SOURCE.replace("    }\n}", "    }\n    visit(cursor);\n}")).is_empty());
        assert!(run(&SOURCE.replace(
            "            visit(cursor);",
            "            if (skip) continue;\n            visit(cursor);"
        ))
        .is_empty());
        assert!(run(&SOURCE.replace(
            "    cursor = (s16)first;",
            "    if (skip)\n    cursor = (s16)first;"
        ))
        .is_empty());
    }

    #[test]
    fn keeps_the_type_if_the_body_updates_the_index() {
        let out = run(&SOURCE.replace("visit(cursor);", "visit(++cursor);"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s16 cursor;"));
    }
}
