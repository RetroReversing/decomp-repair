//! Inline the duplicated comparison that feeds a label-headed loop.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_comparison_inline";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let offset = part.opening + 1;
    // Both operands must be ordinary local scalars. A comparison can then cross the
    // backedge guard even when the guard reads memory or calls a function.
    let scalar = format!(r"(?:(?:void|{INTEGER})[ \t]*\*+[ \t]*|{INTEGER}[ \t]+)");
    let operand = format!(r"(?:\([ \t]*{INTEGER}[ \t]*\)[ \t]*)?({IDENT})");
    let head = re_m(&format!(
        r"(^[ \t]*({IDENT})[ \t]*=[ \t]*({operand}[ \t]*(?:<=|>=|==|!=|<|>)[ \t]*{operand})[ \t]*;[ \t]*\n)[ \t]*({IDENT})[ \t]*:[ \t]*\n[ \t]*if[ \t]*\([ \t]*(\2[ \t]*!=[ \t]*0)[ \t]*\)[ \t]*\{{[ \t]*\n"
    ));
    let mut out = vec![];
    for hit in finditer(&head, body, 0, body.len()) {
        let as_string = |i| group(body, &hit, i).iter().collect::<String>();
        let (temp, left, right, label) = (as_string(2), as_string(4), as_string(5), as_string(6));
        if left == temp || right == temp {
            continue;
        }
        let init = span(&hit, 1);
        if !matches!(
            super::csource::strip(&body[..init.0]).last(),
            Some(';' | '{' | '}')
        ) {
            continue;
        }
        // An additional entry could use the name with a different reaching assignment.
        if re(&format!(r"\b{label}\b")).find_all(body).len() != 2
            || re(&format!(r"\b{temp}\b")).find_all(body).len() != 4
        {
            continue;
        }
        let declaration = |ty: &str, var: &str| {
            let decl = re_m(&format!(r"^[ \t]*{ty}{var}[ \t]*;[ \t]*\n"));
            let prefix = &body[..span(&hit, 0).0];
            let d = decl.search(prefix, 0)?;
            let (start, end) = span(&d, 0);
            (!prefix[..start].iter().any(|c| matches!(c, '{' | '}'))).then_some((start, end))
        };
        let Some(decl) = declaration(&format!(r"{INTEGER}[ \t]+"), &temp) else {
            continue;
        };
        if [&left, &right].iter().any(|var| {
            declaration(&scalar, var).is_none()
                || re(&format!(r"\b{IDENT}\s+(?:\*\s*)*{var}\b"))
                    .find_all(body)
                    .len()
                    != 1
                || re(&format!(r",\s*(?:\*\s*)*{var}\s*(?:,|=|;)"))
                    .search(body, 0)
                    .is_some()
                || re(&format!(r"&[ \t\r\n]*(?:\([ \t]*)*{var}\b"))
                    .search(body, 0)
                    .is_some()
        }) {
            continue;
        }
        let expr = super::escape(group(body, &hit, 3))
            .iter()
            .collect::<String>();
        let body_start = span(&hit, 0).1;
        // Only straight-line assignments may precede the backedge. In particular
        // there can be no declaration shadowing the operands or jump around the refresh.
        let tail = re(&format!(
            r"\A(?:[ \t]*{IDENT}(?:[ \t]*\([^;{{}}\n]*\))?[ \t]*(?:[+\-*/%&|^]?=)[^;{{}}\n]*;[ \t]*\n)*([ \t]*{temp}[ \t]*=[ \t]*{expr}[ \t]*;[ \t]*\n)[ \t]*if[ \t]*\(([^;{{}}\n]+)\)[ \t]*\{{[ \t\r\n]*goto[ \t]+{label}[ \t]*;[ \t\r\n]*\}}"
        ));
        let Some(backedge) = tail.search(&body[body_start..], 0) else {
            continue;
        };
        let guard = group(&body[body_start..], &backedge, 2);
        if re(r"(?:<<|>>|(?<![=!<>]))=(?!=)|\+\+|--")
            .search(guard, 0)
            .is_some()
        {
            continue;
        }
        let test = span(&hit, 7);
        let refresh = span(&backedge, 1);
        let expression_span = span(&hit, 3);
        let child = edit(
            source,
            &[
                (offset + decl.0, offset + decl.1, vec![]),
                (offset + init.0, offset + init.1, vec![]),
                (
                    offset + test.0,
                    offset + test.1,
                    body[expression_span.0..expression_span.1].to_vec(),
                ),
                (
                    offset + body_start + refresh.0,
                    offset + body_start + refresh.1,
                    vec![],
                ),
            ],
        );
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_comparison_inline.variants" => Some(list(
            &variants(&text(args[0]), &text(args[1])),
            |(family, child)| tuple(&[s(family), s(child)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {\n    int compare;\n    void *cursor;\n    void *limit;\n    cursor = begin();\n    limit = end();\n    if (ready()) {\n        compare = (int) cursor < (int) limit;\nagain:\n        if (compare != 0) {\n            FIELD(cursor) = 3;\n            cursor += 8;\n            compare = (int) cursor < (int) limit;\n            if (next(cursor)) {\n                goto again;\n            }\n        }\n    }\n}\n";

    #[test]
    fn uses_the_comparison_at_the_only_loop_entry() {
        let expected = SOURCE
            .replace("    int compare;\n", "")
            .replace("            compare = (int) cursor < (int) limit;\n", "")
            .replace("        compare = (int) cursor < (int) limit;\n", "")
            .replace("compare != 0", "(int) cursor < (int) limit");
        assert_eq!(
            variants(&cs(SOURCE), &cs("f")),
            vec![(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn refuses_extra_entries_live_temporaries_and_unstable_operands() {
        for (before, after) in [
            ("if (ready())", "if (ready()) goto again;\n    if (ready())"),
            ("cursor += 8;", "cursor += compare;"),
            (
                "cursor = begin();",
                "cursor = begin();\n    escape(&cursor);",
            ),
            ("FIELD(cursor) = 3;", "void *limit = end();"),
            ("void *cursor;", "void *volatile cursor;"),
            ("if (next(cursor))", "if (limit = next(cursor))"),
            ("if (next(cursor))", "if (limit <<= next(cursor))"),
            (
                "if (ready()) {",
                "if (ready()) {\n        int\n            limit;",
            ),
        ] {
            assert!(
                variants(&cs(&SOURCE.replace(before, after)), &cs("f")).is_empty(),
                "{after}"
            );
        }
    }
}
