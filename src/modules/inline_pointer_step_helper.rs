//! Restore a typed cursor step at the call site so taking its address is unnecessary.
use super::csource::blank;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "inline_pointer_step_helper";
const GROUPED: &str = "inline_pointer_step_helper_cursor_group";
const REUSE_BASE: &str = "inline_pointer_step_helper_reuse_base";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GROUPED, REUSE_BASE],
    needs: &["source", "name", "header"],
    order: 114,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Child = (Vec<char>, Vec<char>);

fn string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn has_macro(source: &[char], header: &[char], name: &str) -> bool {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{name}\b"));
    define.search(source, 0).is_some() || define.search(header, 0).is_some()
}

/// Reuse an automatic base pointer through an isolated cursor block. The local
/// copy still restores the base when leaving, so subsequent reads and loop
/// iterations see the same value even when the compiler can't discard the save.
fn reuse_base(part: &View, header: &[char], typ: &str, function: &str, step: &str) -> Vec<Edit> {
    let clean = &part.clean;
    let initializer = re_m(&format!(
        r"^[ \t]*\{{[ \t]*\n([ \t]*){typ}\s*\*\s*({IDENT})\s*=\s*\(\s*{typ}\s*\*\s*\)\s*({IDENT})\s*;"
    ));
    let early_exit = re_m(r"\b(?:goto|return|break|continue|case|default|asm|__asm__)\b|^[ \t]*[A-Za-z_]\w*[ \t]*:");
    let mut combined = Vec::new();
    let mut reserved_until = 0;
    for init in finditer(&initializer, clean, part.opening + 1, part.end) {
        let (start, init_end) = span(&init, 0);
        if start < reserved_until {
            continue;
        }
        let Some(opening) = (start..init_end).find(|&index| clean[index] == '{') else {
            continue;
        };
        let Some(block_end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let close_brace = block_end - 1;
        let restore_at = (init_end..close_brace)
            .rev()
            .find(|&index| clean[index] == '\n')
            .map_or(init_end, |index| index + 1);
        if !clean[restore_at..close_brace].iter().all(|ch| ch.is_whitespace()) {
            continue;
        }
        let base = string(group(clean, &init, 3));
        let cursor = string(group(clean, &init, 2));
        let variable = re(&format!(r"\b{base}\b"));
        let escaped = re(&format!(r"(?&)\s*(?:\(\s*)*{base}\b"));
        let declaration = re_m(&format!(r"^[ \t]*void[ \t]*\*[ \t]*{base}[ \t]*;"));
        let declarations = finditer(&declaration, clean, part.opening + 1, start);
        let [declared] = declarations.as_slice() else {
            continue;
        };
        let declared_at = span(declared, 0).0;
        let base_name = cs(&base);
        let parenthesized_decl = re(&format!(
            r"\b{IDENT}(?:\s+|[ 	]*\*+)\s*\(\s*\**\s*(?:(?:const|volatile|restrict)\s+)*{base}\s*\)\s*(?:;|=|\(|\[)"
        ));
        let implicit_capture = re_m(&format!(r"^[ \t]*#[ \t]*define[^\n]*\b(?:{base}|{cursor})\b"));
        let body = &clean[init_end..close_brace];
        if base == cursor
            || crate::scan::brace_balance(clean, part.opening as isize, declared_at as isize) != Some(1)
            || super::loaded_byte_repairs::declarators(part.body(), &base_name).len() != 1
            || parenthesized_decl.search(part.body(), 0).is_some()
            || has_macro(clean, header, typ)
            || implicit_capture.search(clean, 0).is_some()
            || implicit_capture.search(header, 0).is_some()
            || escaped.search(part.body(), 0).is_some()
            || variable.search(body, 0).is_some()
            || early_exit.search(body, 0).is_some()
        {
            continue;
        }
        let suffix = if step == "++" { r"\+\+" } else { "--" };
        let take = re_m(&format!(
            r"^([ \t]*)({typ}\s*\*\s*{IDENT}\s*=\s*)(?:{function}\s*\(\s*&\s*({cursor})\s*\)|({cursor})[ \t]*{suffix})[ \t]*;"
        ));
        let uses = re(&format!(r"\b{cursor}\b"));
        let publish = re(&format!(r"=[ \t]*({cursor})[ \t]*(?:[+-][ \t]*[0-9]+[ \t]*)?;"));
        let mut covered = Vec::new();
        let mut edits = Vec::new();
        let operator = if step == "++" { '+' } else { '-' };
        for call in finditer(&take, clean, init_end, close_brace) {
            let (lo, hi) = span(&call, 0);
            let indent = string(group(clean, &call, 1));
            let declaration = string(group(&part.source, &call, 2));
            let replacement = format!(
                "{indent}{declaration}({typ} *){base};\n{indent}{base} = ({typ} *){base} {operator} 1;"
            );
            edits.push((lo, hi, cs(&replacement)));
            covered.push(span(&call, if call[6].is_some() { 3 } else { 4 }));
        }
        if edits.is_empty() {
            continue;
        }
        for publish_site in finditer(&publish, clean, init_end, close_brace) {
            let range = span(&publish_site, 1);
            edits.push((range.0, range.1, cs(&format!("({typ} *){base}"))));
            covered.push(range);
        }
        let expected: Vec<_> = finditer(&uses, clean, init_end, close_brace)
            .iter()
            .map(|hit| span(hit, 0))
            .collect();
        covered.sort_unstable();
        if expected != covered {
            continue;
        }
        let indent = string(group(clean, &init, 1));
        edits.push((restore_at, restore_at, cs(&format!("{indent}{base} = {cursor};\n"))));
        combined.extend(edits);
        reserved_until = block_end;
    }
    combined
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<Child> {
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let clean = &part.clean;
    let header = blank(header);
    let signature = re_m(&format!(
        r"^[ \t]*static\s+(?:inline|__inline|__inline__)\s+({IDENT})\s*\*\s*({IDENT})\s*\(\s*\1\s*\*\s*\*\s*({IDENT})\s*\)\s*\{{\s*return\s*\(\s*\*\s*\3\s*\)\s*(\+\+|--)\s*;\s*\}}"
    ));
    let mut children = Vec::new();
    for helper in finditer(&signature, clean, 0, part.opening) {
        let typ = string(group(clean, &helper, 1));
        let function = string(group(clean, &helper, 2));
        let step = string(group(clean, &helper, 4));
        let definition = re_m(&format!(
            r"^[ \t]*(?:{IDENT}\s+)*{IDENT}\s*\*\s*{function}\s*\([^;{{}}]*\)\s*\{{"
        ));
        let local_function_pointer = re(&format!(r"\(\s*\*\s*{function}\s*\)"));
        if has_macro(clean, &header, &function)
            || definition.find_all(clean).len() != 1
            || local_function_pointer
                .search(&clean[span(&helper, 0).1..part.end], 0)
                .is_some()
        {
            continue;
        }
        let rebased = reuse_base(&part, &header, &typ, &function, &step);
        if !rebased.is_empty() {
            children.push((cs(REUSE_BASE), edit(source, &rebased)));
        }
        let call = re_m(&format!(
            r"^[ \t]*{typ}\s*\*\s*{IDENT}\s*=\s*({function}\s*\(\s*&\s*({IDENT})\s*\))\s*;"
        ));
        let mut by_cursor: Vec<(String, Vec<Edit>)> = Vec::new();
        for callsite in finditer(&call, clean, part.opening + 1, part.end) {
            let cursor = string(group(clean, &callsite, 2));
            if has_macro(clean, &header, &cursor) {
                continue;
            }
            let local = re_m(&format!(r"^[ \t]*{typ}\s*\*\s*{cursor}\s*(?:;|=)"));
            let (start, end) = span(&callsite, 1);
            if finditer(&local, clean, part.opening + 1, start).is_empty() {
                continue;
            }
            let change = (start, end, cs(&format!("{cursor}{step}")));
            if let Some((_, group)) = by_cursor.iter_mut().find(|(key, _)| key == &cursor) {
                group.push(change);
            } else {
                by_cursor.push((cursor, vec![change]));
            }
        }
        if by_cursor.len() > 1 {
            children.extend(
                by_cursor
                    .iter()
                    .take(8)
                    .map(|(_, edits)| (cs(GROUPED), edit(source, edits))),
            );
        }
        let all: Vec<_> = by_cursor.into_iter().flat_map(|(_, edits)| edits).collect();
        if !all.is_empty() {
            children.push((cs(FAMILY), edit(source, &all)));
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "inline_pointer_step_helper.variants" {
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

    const INPUT: &str = "static __inline__ Packet *take(Packet **cursor) { return (*cursor)--; }
void f(Packet *start) {
    Packet *mainCursor = start;
    Packet *otherCursor = start;
    {
        Packet *first = take(&mainCursor);
        Packet *second = take(&mainCursor);
        Packet *other = take(&otherCursor);
        emit(first, second, other);
    }
}";

    #[test]
    fn offers_each_cursor_group_and_all_calls() {
        let output = variants(&cs(INPUT), &cs("f"), &[]);
        assert_eq!(output.len(), 3);
        let direct = string(&output[0].1);
        assert!(direct.contains("first = mainCursor--;"));
        assert!(direct.contains("second = mainCursor--;"));
        assert!(direct.contains("other = take(&otherCursor);"));
        assert!(string(&output[2].1).contains("other = otherCursor--;"));
    }

    #[test]
    fn keeps_the_step_direction_and_checks_the_helper_body() {
        let inc = INPUT.replace("(*cursor)--", "(*cursor)++");
        let result = variants(&cs(&inc), &cs("f"), &[]);
        assert!(string(&result[0].1).contains("first = mainCursor++;"));
        let changes_more = INPUT.replace("return (*cursor)--;", "audit(); return (*cursor)--;");
        assert!(variants(&cs(&changes_more), &cs("f"), &[]).is_empty());
        assert!(variants(&cs(INPUT), &cs("f"), &cs("#define take take_other")).is_empty());
        let shadow = INPUT.replace(
            "Packet *otherCursor = start;",
            "Packet *otherCursor = start;\n    Packet *(*take)(Packet **) = other;",
        );
        assert!(variants(&cs(&shadow), &cs("f"), &[]).is_empty());
    }
    const REUSE_INPUT: &str = "static __inline__ Packet *take(Packet **cursor) { return (*cursor)--; }
void f(Packet *start) {
    void *base;
    base = start;
    {
        Packet *cursor = (Packet *)base;
        {
            Packet *first = take(&cursor);
            first->data = 0;
        }
        published = cursor + 1;
        {
            Packet *second = cursor--;
            second->data = 1;
        }
        saved = cursor;
    }
    consume(base);
}";

    fn rebased(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &[])
            .into_iter()
            .find(|(family, _)| *family == cs(REUSE_BASE))
            .map(|(_, source)| string(&source))
    }

    #[test]
    fn reuses_and_restores_the_base_across_both_steps() {
        let output = rebased(REUSE_INPUT).unwrap();
        assert!(output.contains("Packet *first = (Packet *)base;"));
        assert!(output.contains("Packet *second = (Packet *)base;"));
        assert_eq!(output.matches("base = (Packet *)base - 1;").count(), 2);
        assert!(output.contains("published = (Packet *)base + 1;"));
        assert!(output.contains("saved = (Packet *)base;\n        base = cursor;"));
        let increment = REUSE_INPUT.replace("--", "++");
        assert!(rebased(&increment).unwrap().contains("base = (Packet *)base + 1;"));
    }

    #[test]
    fn skips_cursors_with_other_reads_and_bases_that_can_escape() {
        for (old, new) in [
            ("base = start;", "base = start;\n    expose(&(base));"),
            ("first->data = 0;", "first->data = 0;\n            inspect(base);"),
            ("first->data = 0;", "first->data = 0;\n            inspect(cursor);"),
            ("first->data = 0;", "first->data = 0;\n            return;"),
            ("first->data = 0;", "first->data = 0;\n        entry:;"),
            ("void *base;", "static void *base;"),
            ("void *base;", "{ void *base; }"),
            ("Packet *cursor = (Packet *)base;", "Packet *cursor = (Packet *)base;\n        void *(base);"),
        ] {
            assert!(rebased(&REUSE_INPUT.replace(old, new)).is_none(), "{new}");
        }
    }

}
