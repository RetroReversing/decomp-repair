//! Restore a typed cursor step at the call site so taking its address is unnecessary.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "inline_pointer_step_helper";
const GROUPED: &str = "inline_pointer_step_helper_cursor_group";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, GROUPED],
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
}
